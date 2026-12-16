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

/// Shoulder, elbow-free wrist target: the wrist sits at 77 % of the reach.
fn measured_wrist(m: &BodyMeasurements, side: Side) -> Vec3 {
    let shoulder = m.shoulder(side.sign());
    shoulder + (m.hand_tip(side.sign()) - shoulder) * 0.77
}

/// Hip and ankle targets for `side`.
pub fn measured_leg(m: &BodyMeasurements, side: Side) -> (Vec3, Vec3) {
    let x = match side {
        Side::Left => m.left_foot_x,
        Side::Right => m.right_foot_x,
    };
    (
        Vec3::new(side.sign() * m.hip_half_width * 0.55, m.hip_y, 0.0),
        Vec3::new(x, m.ankle_y, 0.0),
    )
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

/// Rigid limb placement: template subtree root, measured root and end.
struct Limb {
    root: usize,
    q: Quat,
    k: f32,
    template_root: Vec3,
    target_root: Vec3,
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
        let pairs = [
            (
                side.name("upper_arm"),
                side.name("hand"),
                m.shoulder(side.sign()),
                measured_wrist(m, side),
            ),
            (
                side.name("thigh"),
                side.name("foot"),
                measured_leg(m, side).0,
                measured_leg(m, side).1,
            ),
        ];
        for (root_name, end_name, target_root, target_end) in pairs {
            let (Some(root), Some(end)) = (index(&root_name), index(&end_name)) else {
                return Err(CharacterError::MissingJoint(root_name));
            };
            let template_root = tworld[root].translation;
            let template_vec = tworld[end].translation - template_root;
            let target_vec = target_end - target_root;
            limbs.push(Limb {
                root,
                q: rotation_between(template_vec.normalized(), target_vec.normalized()),
                k: target_vec.length() / template_vec.length().max(1e-6),
                template_root,
                target_root,
            });
        }
    }
    let limb_of = |mut i: usize| -> Option<&Limb> {
        loop {
            if let Some(limb) = limbs.iter().find(|l| l.root == i) {
                return Some(limb);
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
        } else if let Some(limb) = limb_of(i) {
            let t = tworld[i];
            Transform {
                translation: limb.target_root
                    + limb
                        .q
                        .rotate_vec3((t.translation - limb.template_root) * limb.k),
                rotation: limb.q * t.rotation,
                scale: Vec3::ONE,
            }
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
