//! Humanoid rig fitted to body measurements.
//!
//! The rig is the engine's standard humanoid template (`extrem.rig` format:
//! spine, neck, head and face, clavicles, arms with twist joints, three
//! phalanges per finger, legs, feet and toes, each with its anatomical
//! limit, role, mirror and chain). Its joints are moved onto the measured
//! landmarks. Arms and legs are carried as rigid, uniformly scaled copies of
//! the template limb, rotated onto the measured limb direction, so every
//! joint limit keeps its anatomical meaning in the joint's own frame.

use crate::CharacterError;
use crate::silhouette::BodyMeasurements;
use extrem_animation::rig::templates::{HumanoidOptions, humanoid};
use extrem_animation::rig::{JointLimit, Rig, RigDefinition};
use extrem_animation::{JointId, Skeleton};
use extrem_math::{Quat, Transform, Vec3};

/// Side of a paired body part. Left is the character's own left (+X).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    pub fn sign(self) -> f32 {
        match self {
            Side::Left => 1.0,
            Side::Right => -1.0,
        }
    }

    /// Name suffix used by the rig format.
    pub fn suffix(self) -> &'static str {
        match self {
            Side::Left => "L",
            Side::Right => "R",
        }
    }

    /// `base.L` or `base.R`.
    pub fn name(self, base: &str) -> String {
        format!("{base}.{}", self.suffix())
    }
}

/// Fingers of the rig, from the thumb.
pub const FINGERS: [&str; 5] = ["thumb", "index", "middle", "ring", "little"];

/// Validated rig plus the bind data needed to build and export a body.
#[derive(Clone, Debug)]
pub struct CharacterRig {
    pub rig: Rig,
    /// Bind transform of each joint in model space.
    pub world: Vec<Transform>,
    /// Bind position of each joint in model space.
    pub world_positions: Vec<Vec3>,
    /// End of each joint's bone: its farthest child, or a fixed extension for
    /// leaves (fingertips, head top, toe tips).
    pub bone_tips: Vec<Vec3>,
}

impl CharacterRig {
    pub fn skeleton(&self) -> &Skeleton {
        self.rig.skeleton()
    }

    pub fn definition(&self) -> &RigDefinition {
        self.rig.definition()
    }

    pub fn joint(&self, name: &str) -> Option<JointId> {
        self.rig.joint(name)
    }

    pub fn limit(&self, name: &str) -> Option<&JointLimit> {
        self.rig.limit(self.joint(name)?)
    }

    pub fn position(&self, name: &str) -> Option<Vec3> {
        self.joint(name).map(|id| self.world_positions[id.0])
    }

    pub fn len(&self) -> usize {
        self.rig.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rig.is_empty()
    }
}

/// Shortest rotation taking unit vector `from` onto unit vector `to`.
pub fn rotation_between(from: Vec3, to: Vec3) -> Quat {
    let d = from.dot(to);
    if d < -0.9999 {
        let mut axis = Vec3::X.cross(from);
        if axis.length() < 1e-3 {
            axis = Vec3::Y.cross(from);
        }
        return Quat::from_axis_angle(axis.normalized(), std::f32::consts::PI);
    }
    let c = from.cross(to);
    Quat::new(c.x, c.y, c.z, 1.0 + d).normalized()
}

/// Rotation taking the orthonormal pair `(a1, a2)` onto `(b1, b2)`.
fn rotation_from_frames(a1: Vec3, a2: Vec3, b1: Vec3, b2: Vec3) -> Quat {
    let q1 = rotation_between(a1, b1);
    let a2r = q1.rotate_vec3(a2);
    // Remaining turn around b1 taking a2r onto b2.
    let x = a2r.dot(b2);
    let y = b1.dot(a2r.cross(b2));
    (Quat::from_axis_angle(b1, y.atan2(x)) * q1).normalized()
}

fn world_transforms(definition: &RigDefinition, rig: &Rig) -> Vec<Transform> {
    let mut world: Vec<Transform> = Vec::with_capacity(rig.len());
    for (joint, def) in rig.skeleton().joints().iter().zip(&definition.joints) {
        let w = match joint.parent {
            Some(p) => Transform::combine(world[p.0], def.bind),
            None => def.bind,
        };
        world.push(w);
    }
    world
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Two-segment limb placement (upper arm and forearm, or thigh and shin).
/// The upper segment is turned so that the middle joint's hinge axis is the
/// bend axis of the target limb; the lower segment then differs from it by a
/// pure hinge rotation, which keeps the bind pose inside the hinge range.
struct Limb {
    root: usize,
    mid: usize,
    upper: Segment,
    lower: Segment,
}

struct Segment {
    q: Quat,
    k: f32,
    template_origin: Vec3,
    target_origin: Vec3,
}

impl Segment {
    fn place(&self, template: Transform) -> Transform {
        Transform {
            translation: self.target_origin
                + self
                    .q
                    .rotate_vec3((template.translation - self.template_origin) * self.k),
            rotation: (self.q * template.rotation).normalized(),
            scale: Vec3::ONE,
        }
    }
}

/// Smallest bend, in radians, treated as a bent limb.
const MIN_BEND: f32 = 0.05;

fn fit_limb(
    tworld: &[Transform],
    hinge: Option<(Vec3, f32, f32)>,
    (root, mid, end): (usize, usize, usize),
    (target_root, target_mid, target_end): (Vec3, Vec3, Vec3),
) -> Limb {
    let (troot, tmid, tend) = (
        tworld[root].translation,
        tworld[mid].translation,
        tworld[end].translation,
    );
    let t_upper = tmid - troot;
    let t_lower = tend - tmid;
    let u = target_mid - target_root;
    let f = target_end - target_mid;
    let (tu, tl) = (t_upper.normalized(), t_lower.normalized());
    let (un, fn_) = (u.normalized(), f.normalized());
    let bend = un.dot(fn_).clamp(-1.0, 1.0).acos();
    // Hinge axis in model space for the template, which has identity bind
    // rotations along its limbs.
    let (q_upper, q_lower) = match hinge {
        Some((axis, min, max)) if bend > MIN_BEND && axis.cross(tu).length() > 0.5 => {
            let axis_world = tworld[mid].rotation.rotate_vec3(axis).normalized();
            let bend_axis = un.cross(fn_).normalized();
            let a2 = (axis_world - tu * axis_world.dot(tu)).normalized();
            let q1 = rotation_from_frames(tu, a2, un, bend_axis);
            let angle = bend.clamp(min.max(0.0), max);
            let q2 = (q1 * Quat::from_axis_angle(a2, angle)).normalized();
            // The template limb is straight; correct any residual between
            // the template lower direction and the upper one.
            let fix = rotation_between(q2.rotate_vec3(tl), fn_);
            (q1, (fix * q2).normalized())
        }
        _ => {
            let q = rotation_between(tu, un);
            (q, rotation_between(tl, fn_))
        }
    };
    Limb {
        root,
        mid,
        upper: Segment {
            q: q_upper,
            k: u.length() / t_upper.length().max(1e-6),
            template_origin: troot,
            target_origin: target_root,
        },
        lower: Segment {
            q: q_lower,
            k: f.length() / t_lower.length().max(1e-6),
            template_origin: tmid,
            target_origin: target_mid,
        },
    }
}

/// Fit the standard humanoid rig to `m`.
pub fn build_rig(m: &BodyMeasurements) -> Result<CharacterRig, CharacterError> {
    let h = m.height;
    let options = HumanoidOptions {
        height: h,
        ..HumanoidOptions::default()
    };
    let mut template_def = humanoid(options);
    template_def.name = "character".into();
    let template = Rig::from_definition(template_def).map_err(CharacterError::Rig)?;
    let tdef = template.definition().clone();
    let tworld = world_transforms(&tdef, &template);
    let count = tdef.joints.len();
    let index = |name: &str| template.joint(name).map(|j| j.0);
    let parent = |i: usize| template.skeleton().joints()[i].parent.map(|p| p.0);

    let spine_n = tdef
        .joints
        .iter()
        .filter(|j| j.name.starts_with("spine."))
        .count();
    let neck_n = tdef
        .joints
        .iter()
        .filter(|j| j.name.starts_with("neck."))
        .count();

    let mut limbs = Vec::new();
    for side in Side::BOTH {
        let limb = m.limb(side.sign());
        let chains = [
            (
                ["upper_arm", "forearm", "hand"],
                (limb.shoulder, limb.elbow, limb.wrist),
            ),
            (["thigh", "shin", "foot"], (limb.hip, limb.knee, limb.ankle)),
        ];
        for (names, targets) in chains {
            let mut ids = [0usize; 3];
            for (slot, base) in names.iter().enumerate() {
                let name = side.name(base);
                ids[slot] = index(&name).ok_or(CharacterError::MissingJoint(name))?;
            }
            let hinge = match tdef.joints[ids[1]].limit {
                JointLimit::Hinge { axis, min, max } => Some((axis, min, max)),
                _ => None,
            };
            limbs.push(fit_limb(&tworld, hinge, (ids[0], ids[1], ids[2]), targets));
        }
    }
    // Segment owning joint `i`: the nearest limb root or middle joint above it.
    let segment_of = |mut i: usize| -> Option<&Segment> {
        loop {
            for limb in &limbs {
                if limb.mid == i {
                    return Some(&limb.lower);
                }
                if limb.root == i {
                    return Some(&limb.upper);
                }
            }
            i = parent(i)?;
        }
    };

    let mut world: Vec<Transform> = Vec::with_capacity(count);
    for (i, def) in tdef.joints.iter().enumerate() {
        let name = def.name.as_str();
        let at = |p: Vec3| Some(Transform::from_translation(p));
        let fixed = if name == "root" {
            at(Vec3::ZERO)
        } else if name == "pelvis" {
            at(Vec3::new(0.0, m.hip_y, 0.0))
        } else if let Some(k) = name.strip_prefix("spine.") {
            let k: f32 = k.parse().unwrap_or(0.0);
            let t = (k + 1.0) / (spine_n as f32 + 1.0);
            at(Vec3::new(0.0, lerp(m.hip_y, m.chest_y, t), -0.01 * h))
        } else if name == "chest" {
            at(Vec3::new(0.0, m.chest_y, -0.01 * h))
        } else if let Some(k) = name.strip_prefix("neck.") {
            let k: f32 = k.parse().unwrap_or(0.0);
            let t = k / neck_n.max(1) as f32;
            at(Vec3::new(
                0.0,
                lerp(m.shoulder_y - 0.005 * h, m.neck_y, t),
                -0.008 * h,
            ))
        } else if name == "head" {
            at(Vec3::new(0.0, m.neck_y + 0.01 * h, 0.0))
        } else if name == "clavicle.L" || name == "clavicle.R" {
            let s = if name.ends_with(".L") { 1.0 } else { -1.0 };
            at(Vec3::new(s * 0.025 * h, m.shoulder_y - 0.02 * h, 0.0))
        } else {
            None
        };
        let w = if let Some(w) = fixed {
            w
        } else if let Some(segment) = segment_of(i) {
            segment.place(tworld[i])
        } else {
            match parent(i) {
                Some(p) => Transform::combine(world[p], def.bind),
                None => def.bind,
            }
        };
        world.push(w);
    }

    let mut definition = tdef.clone();
    for (i, joint) in definition.joints.iter_mut().enumerate() {
        joint.bind = match parent(i) {
            Some(p) => {
                let inv = world[p].rotation.inverse();
                Transform {
                    translation: inv.rotate_vec3(world[i].translation - world[p].translation),
                    rotation: (inv * world[i].rotation).normalized(),
                    scale: Vec3::ONE,
                }
            }
            None => world[i],
        };
    }
    let rig = Rig::from_definition(definition).map_err(CharacterError::Rig)?;
    let world = world_transforms(rig.definition(), &rig);
    let positions: Vec<Vec3> = world.iter().map(|w| w.translation).collect();

    let joints = rig.skeleton().joints();
    let tips = (0..joints.len())
        .map(|i| {
            let name = joints[i].name.as_str();
            let farthest = (0..joints.len())
                .filter(|&c| joints[c].parent == Some(JointId(i)))
                .max_by(|&a, &b| {
                    let da = (positions[a] - positions[i]).length_squared();
                    let db = (positions[b] - positions[i]).length_squared();
                    da.total_cmp(&db)
                });
            if name == "head" {
                return Vec3::new(0.0, m.head_top_y, positions[i].z);
            }
            if let Some(c) = farthest {
                return positions[c];
            }
            match joints[i].parent {
                Some(p) if FINGERS.iter().any(|f| name.starts_with(f)) => {
                    let d = positions[i] - positions[p.0];
                    positions[i] + d * 0.85
                }
                Some(_) if name.starts_with("toes.") => {
                    positions[i] + world[i].rotation.rotate_vec3(Vec3::Z * (0.05 * h))
                }
                _ => positions[i] + world[i].rotation.rotate_vec3(Vec3::Z * (0.01 * h)),
            }
        })
        .collect();

    Ok(CharacterRig {
        rig,
        world,
        world_positions: positions,
        bone_tips: tips,
    })
}
