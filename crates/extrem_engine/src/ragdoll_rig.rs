//! Physical bodies for animated rigs.
//!
//! [`RigRagdoll::build`] turns any validated [`Rig`] into ragdoll settings for
//! the rigid-body world: one capsule per load-bearing bone, joined by the
//! physical counterpart of each articulation limit (charnière → hinge,
//! rotule → swing-twist, fixe → fixed). The returned mapping converts in both
//! directions between animation poses and body poses, so a character can
//! fall limp, be driven toward its animation while reacting to hits, or blend
//! back from physics into animation.
use extrem_animation::ik::align;
use extrem_animation::rig::{BodyPart, JointLimit, JointRole, Rig};
use extrem_animation::{AnimationError, JointId, LocalPose, ModelPose, blend::blend_many};
use extrem_math::{Quat, Transform, Vec3};
use extrem_physics::rigid::{
    CollisionLayer, RagdollJoint, RagdollPart, RagdollSettings, RigidError, Shape,
};

/// Settings of [`RigRagdoll::build`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RagdollOptions {
    /// Total mass in kilograms, shared by bone volume.
    pub mass: f32,
    /// Capsule radius of limb bones, as a fraction of their length.
    pub limb_radius: f32,
    /// Capsule radius of trunk bones (pelvis, spine, chest), as a fraction of
    /// the rig's largest bind extent.
    pub trunk_radius: f32,
    /// Bones shorter than this fraction of the extent get no body.
    pub min_length: f32,
    pub layer: CollisionLayer,
    pub friction: f32,
}

impl Default for RagdollOptions {
    fn default() -> Self {
        Self {
            mass: 70.,
            limb_radius: 0.18,
            trunk_radius: 0.045,
            min_length: 0.02,
            layer: CollisionLayer(1),
            friction: 0.6,
        }
    }
}

/// Reason a ragdoll cannot be derived or mapped.
#[derive(Clone, Debug, PartialEq)]
pub enum RagdollRigError {
    NoBody,
    InvalidOptions,
    PoseLength { expected: usize, actual: usize },
    Rigid(RigidError),
    Animation(AnimationError),
}

impl From<RigidError> for RagdollRigError {
    fn from(e: RigidError) -> Self {
        Self::Rigid(e)
    }
}

impl From<AnimationError> for RagdollRigError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl std::fmt::Display for RagdollRigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RagdollRigError {}

/// One body of the ragdoll and the joint that carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyBinding {
    pub joint: JointId,
    /// Body origin in the joint's frame, before the joint's model scale.
    pub offset: Vec3,
    /// Body rotation in the joint's frame.
    pub rotation: Quat,
}

/// Ragdoll derived from a rig, with its pose mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct RigRagdoll {
    pub settings: RagdollSettings,
    /// One entry per ragdoll part, in part order.
    pub bindings: Vec<BodyBinding>,
}

fn carries_body(part: Option<BodyPart>) -> Option<bool> {
    use BodyPart::*;
    Some(matches!(
        part?,
        Pelvis
            | Spine
            | Chest
            | Neck
            | Head
            | UpperArm
            | Forearm
            | Hand
            | LegBase
            | Thigh
            | Shin
            | Foot
            | Tail
            | Wing
            | Tentacle
    ))
}

fn is_trunk(part: Option<BodyPart>) -> bool {
    matches!(
        part,
        Some(BodyPart::Pelvis | BodyPart::Spine | BodyPart::Chest)
    )
}

impl RigRagdoll {
    /// Derives the ragdoll from the rig's bind pose. Joints with a role
    /// carry a body when their part is load-bearing (trunk, neck, head,
    /// limbs, tail, wings, tentacles); joints without a role carry one when
    /// their bone is long enough. Each body is a capsule from the joint to its
    /// main child (the first selected child on the same side, else the first
    /// selected child); end bones reach their farthest descendant.
    pub fn build(rig: &Rig, options: RagdollOptions) -> Result<Self, RagdollRigError> {
        let positive = |v: f32| v.is_finite() && v > 0.;
        let non_negative = |v: f32| v.is_finite() && v >= 0.;
        if !positive(options.mass)
            || !positive(options.limb_radius)
            || !positive(options.trunk_radius)
            || !non_negative(options.min_length)
            || !non_negative(options.friction)
        {
            return Err(RagdollRigError::InvalidOptions);
        }
        let skeleton = rig.skeleton();
        let model = ModelPose::from_local_pose(&rig.bind_pose(), skeleton)?;
        let positions: Vec<Vec3> = model.transforms.iter().map(|t| t.translation).collect();
        let (mut lo, mut hi) = (positions[0], positions[0]);
        for p in &positions {
            lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        let span = hi - lo;
        let extent = span.x.max(span.y).max(span.z).max(1e-3);
        let min_length = options.min_length * extent;

        let part_of = |j: usize| rig.role(JointId(j)).map(|r| r.part);
        let side_of = |j: usize| rig.role(JointId(j)).map(|r| r.side);
        let children: Vec<Vec<usize>> = (0..rig.len())
            .map(|j| rig.children(JointId(j)).into_iter().map(|c| c.0).collect())
            .collect();
        let farthest = |j: usize| -> Option<Vec3> {
            let mut stack = children[j].clone();
            let mut best: Option<Vec3> = None;
            while let Some(c) = stack.pop() {
                let d = positions[c] - positions[j];
                if best.is_none_or(|b| d.length() > b.length()) {
                    best = Some(d);
                }
                stack.extend(&children[c]);
            }
            best
        };
        // Bone vector of every joint (model space).
        let bone = |j: usize| -> Option<Vec3> {
            let selected_child = |c: &usize| carries_body(part_of(*c)).unwrap_or(true);
            let main = children[j]
                .iter()
                .filter(|c| selected_child(c))
                .find(|c| side_of(**c) == side_of(j))
                .or_else(|| children[j].iter().find(|c| selected_child(c)));
            let v = match main {
                Some(&c) => positions[c] - positions[j],
                None => farthest(j)?,
            };
            (v.length() >= min_length.max(1e-6)).then_some(v)
        };
        let mut selected: Vec<Option<Vec3>> = vec![None; rig.len()];
        for (j, slot) in selected.iter_mut().enumerate() {
            let wanted = carries_body(part_of(j));
            if wanted == Some(false) {
                continue;
            }
            *slot = bone(j);
        }
        if selected.iter().all(Option::is_none) {
            return Err(RagdollRigError::NoBody);
        }

        let mut parts: Vec<RagdollPart> = Vec::new();
        let mut bindings = Vec::new();
        let mut part_index: Vec<Option<usize>> = vec![None; rig.len()];
        let mut volumes = Vec::new();
        for (j, bone) in selected.iter().enumerate() {
            let Some(bone) = *bone else { continue };
            let joint_model = model.transforms[j];
            let length = bone.length();
            let radius = if is_trunk(part_of(j)) {
                options.trunk_radius * extent
            } else {
                (options.limb_radius * length).min(0.25 * length.max(1e-3) + 0.02 * extent)
            };
            let half_height = (length * 0.5 - radius).max(length * 0.05).max(1e-4);
            let rotation_model = align(Vec3::Y, bone).map_err(|_| RagdollRigError::NoBody)?;
            let centre = positions[j] + bone * 0.5;
            let inv = joint_model.rotation.inverse();
            // The offset lives in the joint's unscaled frame: transforms apply
            // the joint's model scale again.
            let local = inv.rotate_vec3(centre - positions[j]);
            let s = joint_model.scale;
            bindings.push(BodyBinding {
                joint: JointId(j),
                offset: Vec3::new(local.x / s.x, local.y / s.y, local.z / s.z),
                rotation: (inv * rotation_model).normalized(),
            });
            // Nearest ancestor carrying a body.
            let mut ancestor = skeleton.joints()[j].parent;
            while let Some(a) = ancestor {
                if part_index[a.0].is_some() {
                    break;
                }
                ancestor = skeleton.joints()[a.0].parent;
            }
            let parent = ancestor.and_then(|a| part_index[a.0]);
            let joint = parent.map(|_| physical_joint(rig, JointId(j), joint_model, positions[j]));
            part_index[j] = Some(parts.len());
            volumes.push(length * radius * radius);
            parts.push(RagdollPart {
                name: rig.name(JointId(j)).unwrap_or("joint").to_owned(),
                shape: Shape::capsule(half_height, radius)?,
                position: centre,
                rotation: rotation_model,
                mass: 0.,
                parent,
                joint,
            });
        }
        let total: f32 = volumes.iter().sum();
        for (p, v) in parts.iter_mut().zip(volumes) {
            p.mass = options.mass * v / total;
        }
        let mut settings = RagdollSettings::new(parts);
        settings.layer = options.layer;
        settings.friction = options.friction;
        Ok(Self { settings, bindings })
    }

    /// Ragdoll settings of the character enlarged by `scale` once `origin`, a point of the
    /// rig's model space such as the ground between the feet, is brought to zero. The pose
    /// conversions then take a `world` with the same scale.
    pub fn scaled_settings(
        &self,
        scale: f32,
        origin: Vec3,
    ) -> Result<RagdollSettings, RagdollRigError> {
        if !scale.is_finite() || scale <= 0. || !origin.is_finite() {
            return Err(RagdollRigError::InvalidOptions);
        }
        let place = |p: Vec3| (p - origin) * scale;
        let mut settings = self.settings.clone();
        for part in &mut settings.parts {
            part.position = place(part.position);
            if let Shape::Capsule {
                half_height,
                radius,
            } = part.shape
            {
                part.shape = Shape::capsule(half_height * scale, radius * scale)?;
            }
            match &mut part.joint {
                Some(
                    RagdollJoint::SwingTwist { pivot, .. }
                    | RagdollJoint::Hinge { pivot, .. }
                    | RagdollJoint::Fixed { pivot },
                ) => *pivot = place(*pivot),
                None => {}
            }
        }
        Ok(settings)
    }

    /// Role of the joint carrying each body, in part order.
    pub fn roles(&self, rig: &Rig) -> Vec<Option<JointRole>> {
        self.bindings.iter().map(|b| rig.role(b.joint)).collect()
    }

    /// World poses of the bodies for an animation pose of the character
    /// placed at `world`, ready for `Ragdoll::set_pose` or `drive_to_pose`.
    pub fn body_targets(
        &self,
        rig: &Rig,
        pose: &LocalPose,
        world: Transform,
    ) -> Result<Vec<(Vec3, Quat)>, RagdollRigError> {
        let model = ModelPose::from_local_pose(pose, rig.skeleton())?;
        Ok(self
            .bindings
            .iter()
            .map(|b| {
                let m = Transform::combine(world, model.transforms[b.joint.0]);
                (
                    m.transform_point(b.offset),
                    (m.rotation * b.rotation).normalized(),
                )
            })
            .collect())
    }

    /// Animation pose matching body poses. Joints carrying a body take its
    /// orientation; the first body also gives the position of its joint.
    /// Other joints keep their local transform from `base`.
    pub fn pose_from_bodies(
        &self,
        rig: &Rig,
        bodies: &[(Vec3, Quat)],
        world: Transform,
        base: &LocalPose,
    ) -> Result<LocalPose, RagdollRigError> {
        if bodies.len() != self.bindings.len() {
            return Err(RagdollRigError::PoseLength {
                expected: self.bindings.len(),
                actual: bodies.len(),
            });
        }
        base.validate_for_skeleton(rig.skeleton())?;
        let to_model = world.rotation.inverse();
        let mut wanted: Vec<Option<(Vec3, Quat)>> = vec![None; rig.len()];
        for (b, &(p, q)) in self.bindings.iter().zip(bodies) {
            if !p.is_finite() || !q.is_finite() {
                return Err(AnimationError::InvalidTransform.into());
            }
            let rotation = (to_model * q.normalized() * b.rotation.inverse()).normalized();
            let s = world.scale;
            let local = to_model.rotate_vec3(p - world.translation);
            let body_model = Vec3::new(local.x / s.x, local.y / s.y, local.z / s.z);
            wanted[b.joint.0] = Some((body_model, rotation));
        }
        let first = self.bindings.first().map(|b| b.joint);
        let mut out = base.clone();
        let mut model: Vec<Transform> = Vec::with_capacity(rig.len());
        for (i, joint) in rig.skeleton().joints().iter().enumerate() {
            let parent = joint.parent.map_or(Transform::IDENTITY, |p| model[p.0]);
            if let Some((body, rotation)) = wanted[i] {
                out.transforms[i].rotation = (parent.rotation.inverse() * rotation).normalized();
                if Some(JointId(i)) == first {
                    let scale = parent.scale.component_mul(out.transforms[i].scale);
                    let offset = self
                        .bindings
                        .iter()
                        .find(|b| b.joint.0 == i)
                        .map_or(Vec3::ZERO, |b| b.offset.component_mul(scale));
                    let origin = body - rotation.rotate_vec3(offset);
                    let local = parent
                        .rotation
                        .inverse()
                        .rotate_vec3(origin - parent.translation);
                    let s = parent.scale;
                    out.transforms[i].translation =
                        Vec3::new(local.x / s.x, local.y / s.y, local.z / s.z);
                }
            }
            model.push(Transform::combine(parent, out.transforms[i]));
        }
        out.validate_for_skeleton(rig.skeleton())?;
        Ok(out)
    }
}

/// Blends an animation pose toward the ragdoll pose (`weight` 0 keeps the
/// animation, 1 follows the bodies), for falls and recoveries.
pub fn blend_with_physics(
    animation: &LocalPose,
    physics: &LocalPose,
    weight: f32,
) -> Result<LocalPose, AnimationError> {
    if !(0.0..=1.0).contains(&weight) {
        return Err(AnimationError::InvalidBlendWeight);
    }
    blend_many(&[(animation, 1. - weight), (physics, weight)])
}

fn perpendicular(axis: Vec3) -> Vec3 {
    let a = axis.normalized();
    let pick = if a.x.abs() < 0.8 { Vec3::X } else { Vec3::Y };
    (pick - a * a.dot(pick)).normalized()
}

/// Physical joint for a rig articulation, expressed in model space at bind.
fn physical_joint(rig: &Rig, joint: JointId, model: Transform, pivot: Vec3) -> RagdollJoint {
    // Limit axes live in the joint's bind frame, which is its model frame at bind.
    let to_model = |v: Vec3| model.rotation.rotate_vec3(v).normalized();
    match rig.limit(joint).copied().unwrap_or(JointLimit::Free) {
        JointLimit::Fixed => RagdollJoint::Fixed { pivot },
        JointLimit::Hinge { axis, min, max } => {
            let axis = to_model(axis);
            RagdollJoint::Hinge {
                pivot,
                axis,
                normal: perpendicular(axis),
                min,
                max,
            }
        }
        limit @ (JointLimit::BallSocket {
            twist_axis,
            swing_axis,
            twist_min,
            twist_max,
            ..
        }
        | JointLimit::AsymmetricSocket {
            twist_axis,
            swing_axis,
            twist_min,
            twist_max,
            ..
        }) => {
            let axis = to_model(twist_axis);
            let normal = to_model(swing_axis);
            RagdollJoint::SwingTwist {
                pivot,
                twist_axis: axis,
                normal: (normal - axis * axis.dot(normal)).normalized(),
                swing_half_angle: limit.max_swing().unwrap_or(0.).min(std::f32::consts::PI),
                twist_min,
                twist_max,
            }
        }
        JointLimit::Free => {
            let axis = Vec3::Y;
            RagdollJoint::SwingTwist {
                pivot,
                twist_axis: axis,
                normal: perpendicular(axis),
                swing_half_angle: std::f32::consts::PI,
                twist_min: -std::f32::consts::PI,
                twist_max: std::f32::consts::PI,
            }
        }
    }
}
