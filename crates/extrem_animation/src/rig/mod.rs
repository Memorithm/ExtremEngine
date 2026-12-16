//! Exchange format and runtime representation of articulated rigs.
//!
//! A [`RigDefinition`] is the data contract shared by every producer of
//! characters (hand-authored files, procedural templates, character
//! generators). Joints reference their parent by name, carry a bind transform
//! relative to that parent, an articulation limit and an optional semantic
//! role. [`Rig::from_definition`] validates the description fail-closed,
//! orders joints so that parents precede children and builds the
//! [`Skeleton`] used by sampling, blending and skinning.
use crate::{AnimationError, Joint, JointId, LocalPose, Skeleton};
use extrem_math::{Mat4, Transform};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

pub mod limits;
pub mod templates;

pub use limits::{JointLimit, LimitError};

/// Value of [`RigDefinition::format`].
pub const RIG_FORMAT: &str = "extrem.rig";
/// Only accepted value of [`RigDefinition::version`].
pub const RIG_FORMAT_VERSION: u32 = 1;
/// Upper bound on joints accepted from external data.
pub const MAX_RIG_JOINTS: usize = 1024;
/// Upper bound on joint and chain name lengths, in bytes.
pub const MAX_NAME_BYTES: usize = 128;

/// Side of the body a joint belongs to. The character faces +Z with +Y up,
/// so its left side is +X.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Center,
    Left,
    Right,
}

impl Side {
    pub fn mirrored(self) -> Self {
        match self {
            Self::Center => Self::Center,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Anatomical meaning of a joint, shared across characters for retargeting,
/// procedural motion and inverse kinematics.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPart {
    Root,
    Pelvis,
    Spine,
    Chest,
    Neck,
    Head,
    Jaw,
    Tongue,
    Eye,
    Eyelid,
    Brow,
    Lip,
    Ear,
    Clavicle,
    UpperArm,
    UpperArmTwist,
    Forearm,
    ForearmTwist,
    Hand,
    Thumb,
    IndexFinger,
    MiddleFinger,
    RingFinger,
    LittleFinger,
    /// First segment of a leg attached to a body segment (multi-legged creatures).
    LegBase,
    Thigh,
    Shin,
    Foot,
    Toes,
    Tail,
    Wing,
    Tentacle,
    Antenna,
    Other,
}

/// Semantic role of a joint. `limb` numbers repeated limbs (for example leg
/// pairs, front to back); `segment` numbers joints along a part, from the
/// body outward.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct JointRole {
    pub part: BodyPart,
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub limb: u8,
    #[serde(default)]
    pub segment: u8,
}

impl JointRole {
    pub const fn new(part: BodyPart, side: Side) -> Self {
        Self {
            part,
            side,
            limb: 0,
            segment: 0,
        }
    }

    pub const fn segment(mut self, segment: u8) -> Self {
        self.segment = segment;
        self
    }

    pub const fn limb(mut self, limb: u8) -> Self {
        self.limb = limb;
        self
    }
}

/// Broad body plan, informative for tools and generators.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    Humanoid,
    Quadruped,
    Multiped,
    Serpentine,
    #[default]
    Custom,
}

/// One joint of a rig description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigJointDef {
    pub name: String,
    /// Parent joint name; exactly one joint per rig has none.
    #[serde(default)]
    pub parent: Option<String>,
    /// Bind transform relative to the parent joint.
    pub bind: Transform,
    #[serde(default = "free_limit")]
    pub limit: JointLimit,
    #[serde(default)]
    pub role: Option<JointRole>,
    /// Symmetric counterpart, used by mirroring tools.
    #[serde(default)]
    pub mirror: Option<String>,
}

fn free_limit() -> JointLimit {
    JointLimit::Free
}

/// Named sequence of joints, each the parent of the next (arm, leg, tail…).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainDef {
    pub name: String,
    pub joints: Vec<String>,
}

/// Serializable rig description (`extrem.rig`, version 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigDefinition {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub archetype: Archetype,
    pub joints: Vec<RigJointDef>,
    #[serde(default)]
    pub chains: Vec<ChainDef>,
}

impl RigDefinition {
    pub fn new(name: impl Into<String>, archetype: Archetype) -> Self {
        Self {
            format: RIG_FORMAT.to_owned(),
            version: RIG_FORMAT_VERSION,
            name: name.into(),
            archetype,
            joints: Vec::new(),
            chains: Vec::new(),
        }
    }
}

/// Reason a rig description is rejected.
#[derive(Clone, Debug, PartialEq)]
pub enum RigError {
    UnknownFormat(String),
    UnsupportedVersion(u32),
    Empty,
    TooManyJoints(usize),
    InvalidName(String),
    DuplicateJoint(String),
    UnknownParent { joint: String, parent: String },
    MultipleRoots(String),
    Cycle(String),
    InvalidBind(String),
    InvalidLimit { joint: String, error: LimitError },
    UnknownMirror { joint: String, mirror: String },
    DuplicateChain(String),
    UnknownChainJoint { chain: String, joint: String },
    BrokenChain { chain: String, joint: String },
    Animation(AnimationError),
}

impl fmt::Display for RigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat(v) => write!(f, "unknown rig format {v:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported rig version {v}"),
            Self::Empty => write!(f, "rig has no joint"),
            Self::TooManyJoints(n) => write!(f, "rig has {n} joints, limit {MAX_RIG_JOINTS}"),
            Self::InvalidName(n) => write!(f, "invalid name {n:?}"),
            Self::DuplicateJoint(n) => write!(f, "duplicate joint {n:?}"),
            Self::UnknownParent { joint, parent } => {
                write!(f, "joint {joint:?} references unknown parent {parent:?}")
            }
            Self::MultipleRoots(n) => write!(f, "second root joint {n:?}"),
            Self::Cycle(n) => write!(f, "joint {n:?} is part of a parent cycle"),
            Self::InvalidBind(n) => write!(f, "joint {n:?} has an invalid bind transform"),
            Self::InvalidLimit { joint, error } => {
                write!(f, "joint {joint:?} has an invalid limit: {error:?}")
            }
            Self::UnknownMirror { joint, mirror } => {
                write!(f, "joint {joint:?} mirrors unknown joint {mirror:?}")
            }
            Self::DuplicateChain(n) => write!(f, "duplicate chain {n:?}"),
            Self::UnknownChainJoint { chain, joint } => {
                write!(f, "chain {chain:?} references unknown joint {joint:?}")
            }
            Self::BrokenChain { chain, joint } => {
                write!(
                    f,
                    "in chain {chain:?}, joint {joint:?} is not a child of the previous one"
                )
            }
            Self::Animation(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RigError {}

impl From<AnimationError> for RigError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

/// Validated rig: skeleton, limits, roles, mirrors and chains, all indexed by [`JointId`].
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    definition: RigDefinition,
    skeleton: Skeleton,
    limits: Vec<JointLimit>,
    roles: Vec<Option<JointRole>>,
    mirrors: Vec<Option<JointId>>,
    chains: Vec<(String, Vec<JointId>)>,
    by_name: HashMap<String, JointId>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && !name.chars().any(|c| c.is_control() || c.is_whitespace())
}

impl Rig {
    /// Validates a description. Joints may be listed in any order; the
    /// resulting skeleton orders them parents first, keeping the listed
    /// order among siblings.
    pub fn from_definition(definition: RigDefinition) -> Result<Self, RigError> {
        if definition.format != RIG_FORMAT {
            return Err(RigError::UnknownFormat(definition.format));
        }
        if definition.version != RIG_FORMAT_VERSION {
            return Err(RigError::UnsupportedVersion(definition.version));
        }
        let count = definition.joints.len();
        if count == 0 {
            return Err(RigError::Empty);
        }
        if count > MAX_RIG_JOINTS {
            return Err(RigError::TooManyJoints(count));
        }

        let mut listed: HashMap<&str, usize> = HashMap::with_capacity(count);
        for (i, joint) in definition.joints.iter().enumerate() {
            if !valid_name(&joint.name) {
                return Err(RigError::InvalidName(joint.name.clone()));
            }
            if listed.insert(joint.name.as_str(), i).is_some() {
                return Err(RigError::DuplicateJoint(joint.name.clone()));
            }
            let b = &joint.bind;
            if !b.is_valid() || b.scale.x <= 0. || b.scale.y <= 0. || b.scale.z <= 0. {
                return Err(RigError::InvalidBind(joint.name.clone()));
            }
            joint
                .limit
                .validate()
                .map_err(|error| RigError::InvalidLimit {
                    joint: joint.name.clone(),
                    error,
                })?;
        }

        // Parent indices in listing order, plus the single root.
        let mut parent_of = vec![None; count];
        let mut root = None;
        for (i, joint) in definition.joints.iter().enumerate() {
            match &joint.parent {
                Some(p) => {
                    let Some(&pi) = listed.get(p.as_str()) else {
                        return Err(RigError::UnknownParent {
                            joint: joint.name.clone(),
                            parent: p.clone(),
                        });
                    };
                    if pi == i {
                        return Err(RigError::Cycle(joint.name.clone()));
                    }
                    parent_of[i] = Some(pi);
                }
                None if root.is_some() => {
                    return Err(RigError::MultipleRoots(joint.name.clone()));
                }
                None => root = Some(i),
            }
        }
        let Some(root) = root else {
            return Err(RigError::Cycle(definition.joints[0].name.clone()));
        };

        // Depth-first from the root, children in listing order.
        let mut children = vec![Vec::new(); count];
        for (i, parent) in parent_of.iter().enumerate() {
            if let Some(p) = parent {
                children[*p].push(i);
            }
        }
        let mut order = Vec::with_capacity(count);
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            order.push(i);
            stack.extend(children[i].iter().rev());
        }
        if order.len() != count {
            let mut reached = vec![false; count];
            for &i in &order {
                reached[i] = true;
            }
            let lost = reached.iter().position(|r| !r).unwrap_or(0);
            return Err(RigError::Cycle(definition.joints[lost].name.clone()));
        }
        let mut new_index = vec![0; count];
        for (new, &old) in order.iter().enumerate() {
            new_index[old] = new;
        }

        let mut joints_def: Vec<RigJointDef> = Vec::with_capacity(count);
        let mut model: Vec<Transform> = Vec::with_capacity(count);
        let mut joints = Vec::with_capacity(count);
        for &old in &order {
            let def = definition.joints[old].clone();
            let parent = parent_of[old].map(|p| JointId(new_index[p]));
            let world = match parent {
                Some(p) => Transform::combine(model[p.0], def.bind),
                None => def.bind,
            };
            let inverse =
                invert(world.to_mat4()).ok_or_else(|| RigError::InvalidBind(def.name.clone()))?;
            model.push(world);
            joints.push(Joint {
                name: def.name.clone(),
                parent,
                bind_pose: def.bind,
                inverse_bind_matrix: inverse,
            });
            joints_def.push(def);
        }
        let skeleton = Skeleton::new(joints)?;
        let by_name: HashMap<String, JointId> = joints_def
            .iter()
            .enumerate()
            .map(|(i, j)| (j.name.clone(), JointId(i)))
            .collect();

        let mut mirrors = Vec::with_capacity(count);
        for joint in &joints_def {
            mirrors.push(match &joint.mirror {
                None => None,
                Some(m) => Some(*by_name.get(m).ok_or_else(|| RigError::UnknownMirror {
                    joint: joint.name.clone(),
                    mirror: m.clone(),
                })?),
            });
        }

        let mut chains: Vec<(String, Vec<JointId>)> = Vec::with_capacity(definition.chains.len());
        for chain in &definition.chains {
            if !valid_name(&chain.name) {
                return Err(RigError::InvalidName(chain.name.clone()));
            }
            if chains.iter().any(|(n, _)| *n == chain.name) {
                return Err(RigError::DuplicateChain(chain.name.clone()));
            }
            let mut ids: Vec<JointId> = Vec::with_capacity(chain.joints.len());
            for name in &chain.joints {
                let id = *by_name
                    .get(name)
                    .ok_or_else(|| RigError::UnknownChainJoint {
                        chain: chain.name.clone(),
                        joint: name.clone(),
                    })?;
                if let Some(&previous) = ids.last() {
                    if skeleton.joints()[id.0].parent != Some(previous) {
                        return Err(RigError::BrokenChain {
                            chain: chain.name.clone(),
                            joint: name.clone(),
                        });
                    }
                }
                ids.push(id);
            }
            chains.push((chain.name.clone(), ids));
        }

        let limits = joints_def.iter().map(|j| j.limit).collect();
        let roles = joints_def.iter().map(|j| j.role).collect();
        Ok(Self {
            definition: RigDefinition {
                joints: joints_def,
                ..definition
            },
            skeleton,
            limits,
            roles,
            mirrors,
            chains,
            by_name,
        })
    }

    /// Normalised description (joints in skeleton order), ready to serialize.
    pub fn definition(&self) -> &RigDefinition {
        &self.definition
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn len(&self) -> usize {
        self.skeleton.len()
    }

    pub fn is_empty(&self) -> bool {
        self.skeleton.is_empty()
    }

    pub fn joint(&self, name: &str) -> Option<JointId> {
        self.by_name.get(name).copied()
    }

    pub fn name(&self, joint: JointId) -> Option<&str> {
        self.skeleton.joints().get(joint.0).map(|j| j.name.as_str())
    }

    pub fn limit(&self, joint: JointId) -> Option<&JointLimit> {
        self.limits.get(joint.0)
    }

    pub fn role(&self, joint: JointId) -> Option<JointRole> {
        self.roles.get(joint.0).copied().flatten()
    }

    /// First joint carrying exactly this role.
    pub fn find_role(&self, role: JointRole) -> Option<JointId> {
        self.roles
            .iter()
            .position(|r| *r == Some(role))
            .map(JointId)
    }

    /// All joints whose part and side match, in skeleton order.
    pub fn joints_with(&self, part: BodyPart, side: Side) -> Vec<JointId> {
        self.roles
            .iter()
            .enumerate()
            .filter(|(_, r)| r.is_some_and(|r| r.part == part && r.side == side))
            .map(|(i, _)| JointId(i))
            .collect()
    }

    pub fn mirror_of(&self, joint: JointId) -> Option<JointId> {
        self.mirrors.get(joint.0).copied().flatten()
    }

    pub fn chain(&self, name: &str) -> Option<&[JointId]> {
        self.chains
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, ids)| ids.as_slice())
    }

    pub fn chains(&self) -> impl Iterator<Item = (&str, &[JointId])> {
        self.chains
            .iter()
            .map(|(n, ids)| (n.as_str(), ids.as_slice()))
    }

    /// Children of `joint`, in skeleton order.
    pub fn children(&self, joint: JointId) -> Vec<JointId> {
        self.skeleton
            .joints()
            .iter()
            .enumerate()
            .filter(|(_, j)| j.parent == Some(joint))
            .map(|(i, _)| JointId(i))
            .collect()
    }

    pub fn bind_pose(&self) -> LocalPose {
        LocalPose::from_bind_pose(&self.skeleton)
    }

    /// Clamps every local rotation of `pose` to its articulation limit and
    /// returns how many joints were moved by more than `1e-4` radians.
    pub fn constrain(&self, pose: &mut LocalPose) -> Result<usize, AnimationError> {
        pose.validate_for_skeleton(&self.skeleton)?;
        let mut moved = 0;
        for ((transform, joint), limit) in pose
            .transforms
            .iter_mut()
            .zip(self.skeleton.joints())
            .zip(&self.limits)
        {
            let clamped = limit.clamp(joint.bind_pose.rotation, transform.rotation);
            if !clamped.is_finite() {
                return Err(AnimationError::InvalidQuaternion);
            }
            if limits::angle_between(clamped, transform.rotation) > 1e-4 {
                moved += 1;
            }
            transform.rotation = clamped;
        }
        Ok(moved)
    }

    /// True when every joint of `pose` satisfies its limit within `tolerance` radians.
    pub fn admits(&self, pose: &LocalPose, tolerance: f32) -> Result<bool, AnimationError> {
        pose.validate_for_skeleton(&self.skeleton)?;
        Ok(pose
            .transforms
            .iter()
            .zip(self.skeleton.joints())
            .zip(&self.limits)
            .all(|((t, j), l)| l.admits(j.bind_pose.rotation, t.rotation, tolerance)))
    }
}

/// General 4×4 inverse by Gauss-Jordan elimination in double precision.
fn invert(m: Mat4) -> Option<Mat4> {
    let mut a = [[0f64; 8]; 4];
    for (r, row) in a.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().take(4).enumerate() {
            *v = f64::from(m.data[c * 4 + r]);
        }
        row[4 + r] = 1.;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let p = a[col][col];
        for v in &mut a[col] {
            *v /= p;
        }
        for r in 0..4 {
            if r != col {
                let factor = a[r][col];
                if factor != 0. {
                    let pivot_row = a[col];
                    for (v, pv) in a[r].iter_mut().zip(pivot_row) {
                        *v -= factor * pv;
                    }
                }
            }
        }
    }
    let mut out = Mat4::IDENTITY;
    for (r, row) in a.iter().enumerate() {
        for c in 0..4 {
            out.data[c * 4 + r] = row[4 + c] as f32;
        }
    }
    out.data.iter().all(|v| v.is_finite()).then_some(out)
}
