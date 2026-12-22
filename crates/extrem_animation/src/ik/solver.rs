//! Iterative inverse kinematics on rig chains, respecting articulation limits.
//!
//! All positions are in model space (the character's own frame). Solvers edit
//! local rotations of a [`LocalPose`] and leave translations untouched except
//! for the pelvis offset applied by [`place_feet`].
use super::{IkError, align, two_bone};
use crate::rig::Rig;
use crate::rig::limits::angle_between;
use crate::{AnimationError, JointId, LocalPose, Skeleton};
use extrem_math::{Quat, Transform, Vec3};

/// Reason a solve is refused.
#[derive(Clone, Debug, PartialEq)]
pub enum SolveError {
    EmptyChain,
    /// A chain joint is not the child of the previous one.
    BrokenChain(JointId),
    InvalidOption,
    NonFiniteTarget,
    Ik(IkError),
    Animation(AnimationError),
}

impl From<AnimationError> for SolveError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl From<IkError> for SolveError {
    fn from(e: IkError) -> Self {
        Self::Ik(e)
    }
}

impl std::fmt::Display for SolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SolveError {}

/// Model transform of one joint, walking its ancestors only.
pub fn model_transform(
    skeleton: &Skeleton,
    pose: &LocalPose,
    joint: JointId,
) -> Result<Transform, AnimationError> {
    pose.validate_for_skeleton(skeleton)?;
    let joints = skeleton.joints();
    if joint.0 >= joints.len() {
        return Err(AnimationError::JointOutOfRange {
            joint: joint.0,
            skeleton_len: joints.len(),
        });
    }
    let mut path = vec![joint.0];
    let mut cursor = joints[joint.0].parent;
    while let Some(p) = cursor {
        path.push(p.0);
        cursor = joints[p.0].parent;
    }
    let mut model = Transform::IDENTITY;
    for &i in path.iter().rev() {
        model = Transform::combine(model, pose.transforms[i]);
    }
    Ok(model)
}

fn parent_rotation(
    skeleton: &Skeleton,
    pose: &LocalPose,
    joint: JointId,
) -> Result<Quat, AnimationError> {
    Ok(match skeleton.joints()[joint.0].parent {
        Some(p) => model_transform(skeleton, pose, p)?.rotation,
        None => Quat::IDENTITY,
    })
}

/// Applies a model-space rotation `delta` at `joint`, then clamps the joint
/// to its limit. Returns the local rotation actually applied.
fn rotate_in_model(
    rig: &Rig,
    pose: &mut LocalPose,
    joint: JointId,
    delta: Quat,
    clamp: bool,
) -> Result<(), AnimationError> {
    let skeleton = rig.skeleton();
    let parent = parent_rotation(skeleton, pose, joint)?;
    let local = pose.transforms[joint.0].rotation;
    let mut next = (parent.inverse() * delta * parent * local).normalized();
    if clamp {
        if let Some(limit) = rig.limit(joint) {
            next = limit.clamp(skeleton.joints()[joint.0].bind_pose.rotation, next);
        }
    }
    if !next.is_finite() {
        return Err(AnimationError::InvalidQuaternion);
    }
    pose.transforms[joint.0].rotation = next;
    Ok(())
}

fn validate_chain(rig: &Rig, chain: &[JointId]) -> Result<(), SolveError> {
    if chain.is_empty() {
        return Err(SolveError::EmptyChain);
    }
    let joints = rig.skeleton().joints();
    for (i, id) in chain.iter().enumerate() {
        if id.0 >= joints.len() {
            return Err(AnimationError::JointOutOfRange {
                joint: id.0,
                skeleton_len: joints.len(),
            }
            .into());
        }
        if i > 0 && joints[id.0].parent != Some(chain[i - 1]) {
            return Err(SolveError::BrokenChain(*id));
        }
    }
    Ok(())
}

/// Settings of the iterative chain solver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CcdOptions {
    /// Passes over the chain (1 to 256).
    pub iterations: u32,
    /// Stop when the effector is closer than this distance.
    pub tolerance: f32,
    /// Largest rotation applied to one joint in one pass, in radians.
    pub max_step: f32,
    /// Clamp every touched joint to its articulation limit.
    pub respect_limits: bool,
}

impl Default for CcdOptions {
    fn default() -> Self {
        Self {
            iterations: 24,
            tolerance: 1e-3,
            max_step: 0.6,
            respect_limits: true,
        }
    }
}

impl CcdOptions {
    fn validate(&self) -> Result<(), SolveError> {
        if !(1..=256).contains(&self.iterations)
            || !(self.tolerance.is_finite() && self.tolerance >= 0.)
            || !(self.max_step.is_finite() && self.max_step > 0.)
        {
            return Err(SolveError::InvalidOption);
        }
        Ok(())
    }
}

/// Goal for one chain: the point `offset` (in the last joint's frame) should
/// reach `target`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainGoal {
    /// Joints from the chain root to its end.
    pub chain: Vec<JointId>,
    pub offset: Vec3,
    pub target: Vec3,
}

/// Outcome of a solve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolveReport {
    pub iterations: u32,
    /// Largest remaining distance between an effector and its target.
    pub error: f32,
    pub reached: bool,
}

fn effector(rig: &Rig, pose: &LocalPose, goal: &ChainGoal) -> Result<Vec3, AnimationError> {
    let end = *goal.chain.last().unwrap_or(&JointId(0));
    Ok(model_transform(rig.skeleton(), pose, end)?.transform_point(goal.offset))
}

fn ccd_pass(
    rig: &Rig,
    pose: &mut LocalPose,
    goal: &ChainGoal,
    options: &CcdOptions,
) -> Result<(), SolveError> {
    // The end joint only moves the effector when it carries an offset.
    let movable = if goal.offset.length_squared() > 0. {
        goal.chain.len()
    } else {
        goal.chain.len() - 1
    };
    for &joint in goal.chain[..movable].iter().rev() {
        let pivot = model_transform(rig.skeleton(), pose, joint)?.translation;
        let tip = effector(rig, pose, goal)?;
        let (from, to) = (tip - pivot, goal.target - pivot);
        if from.length_squared() < 1e-12 || to.length_squared() < 1e-12 {
            continue;
        }
        let full = align(from, to)?;
        let angle = angle_between(Quat::IDENTITY, full);
        let delta = if angle > options.max_step {
            Quat::IDENTITY.slerp(full, options.max_step / angle)
        } else {
            full
        };
        rotate_in_model(rig, pose, joint, delta, options.respect_limits)?;
    }
    Ok(())
}

/// Solves several chain goals together: each pass visits every goal in
/// order. Chains may share joints (for example a spine shared by both arms).
pub fn solve_goals(
    rig: &Rig,
    pose: &mut LocalPose,
    goals: &[ChainGoal],
    options: CcdOptions,
) -> Result<SolveReport, SolveError> {
    options.validate()?;
    pose.validate_for_skeleton(rig.skeleton())?;
    for goal in goals {
        validate_chain(rig, &goal.chain)?;
        if !goal.target.is_finite() || !goal.offset.is_finite() {
            return Err(SolveError::NonFiniteTarget);
        }
    }
    let error = |pose: &LocalPose| -> Result<f32, SolveError> {
        let mut worst = 0f32;
        for g in goals {
            worst = worst.max((effector(rig, pose, g)? - g.target).length());
        }
        Ok(worst)
    };
    let mut current = error(pose)?;
    let mut iterations = 0;
    while iterations < options.iterations && current > options.tolerance {
        for goal in goals {
            ccd_pass(rig, pose, goal, &options)?;
        }
        iterations += 1;
        current = error(pose)?;
    }
    Ok(SolveReport {
        iterations,
        error: current,
        reached: current <= options.tolerance,
    })
}

/// Single-chain convenience wrapper over [`solve_goals`].
pub fn solve_chain(
    rig: &Rig,
    pose: &mut LocalPose,
    chain: &[JointId],
    target: Vec3,
    options: CcdOptions,
) -> Result<SolveReport, SolveError> {
    solve_goals(
        rig,
        pose,
        &[ChainGoal {
            chain: chain.to_vec(),
            offset: Vec3::ZERO,
            target,
        }],
        options,
    )
}

/// Position-based chain solver without limits: returns new joint positions
/// for `positions` (root first) so that the last reaches `target` while every
/// segment keeps its length. The root stays fixed. Out-of-reach targets
/// stretch the chain straight toward them.
pub fn fabrik(
    positions: &[Vec3],
    target: Vec3,
    iterations: u32,
    tolerance: f32,
) -> Result<Vec<Vec3>, SolveError> {
    if positions.len() < 2 {
        return Err(SolveError::EmptyChain);
    }
    if !target.is_finite() || positions.iter().any(|p| !p.is_finite()) {
        return Err(SolveError::NonFiniteTarget);
    }
    if !(1..=256).contains(&iterations) || !(tolerance.is_finite() && tolerance >= 0.) {
        return Err(SolveError::InvalidOption);
    }
    let lengths: Vec<f32> = positions
        .windows(2)
        .map(|w| (w[1] - w[0]).length())
        .collect();
    let mut p = positions.to_vec();
    let root = p[0];
    let reach: f32 = lengths.iter().sum();
    let toward = |from: Vec3, to: Vec3, len: f32| {
        let d = to - from;
        let l = d.length();
        if l <= 1e-12 {
            from
        } else {
            from + d * (len / l)
        }
    };
    if (target - root).length() >= reach {
        for i in 1..p.len() {
            p[i] = toward(p[i - 1], target, lengths[i - 1]);
        }
        return Ok(p);
    }
    let last = p.len() - 1;
    for _ in 0..iterations {
        if (p[last] - target).length() <= tolerance {
            break;
        }
        p[last] = target;
        for i in (0..last).rev() {
            p[i] = toward(p[i + 1], p[i], lengths[i]);
        }
        p[0] = root;
        for i in 1..=last {
            p[i] = toward(p[i - 1], p[i], lengths[i - 1]);
        }
    }
    Ok(p)
}

/// Turns a joint chain toward a point. `joints` lists the contributing
/// joints from the base (for example spine, neck, head) with their share of
/// the remaining correction in `[0, 1]`; the last share is usually 1.
/// `forward` is the looking direction in the last joint's frame. Every joint
/// is clamped to its limit. Returns the remaining angle, in radians.
pub fn look_at(
    rig: &Rig,
    pose: &mut LocalPose,
    joints: &[(JointId, f32)],
    forward: Vec3,
    target: Vec3,
) -> Result<f32, SolveError> {
    let Some(&(tip, _)) = joints.last() else {
        return Err(SolveError::EmptyChain);
    };
    if !target.is_finite() || !forward.is_finite() || forward.length_squared() < 1e-12 {
        return Err(SolveError::NonFiniteTarget);
    }
    if joints.iter().any(|(_, w)| !(0.0..=1.0).contains(w)) {
        return Err(SolveError::InvalidOption);
    }
    pose.validate_for_skeleton(rig.skeleton())?;
    let skeleton = rig.skeleton();
    let gaze = |pose: &LocalPose| -> Result<(Vec3, Vec3), AnimationError> {
        let m = model_transform(skeleton, pose, tip)?;
        Ok((m.rotation.rotate_vec3(forward), target - m.translation))
    };
    for &(joint, share) in joints {
        if joint.0 >= skeleton.len() {
            return Err(AnimationError::JointOutOfRange {
                joint: joint.0,
                skeleton_len: skeleton.len(),
            }
            .into());
        }
        let (current, wanted) = gaze(pose)?;
        if wanted.length_squared() < 1e-12 {
            return Err(IkError::UndefinedDirection.into());
        }
        let full = align(current, wanted)?;
        let delta = Quat::IDENTITY.slerp(full, share);
        rotate_in_model(rig, pose, joint, delta, true)?;
    }
    let (current, wanted) = gaze(pose)?;
    Ok(align(current, wanted).map_or(0., |q| angle_between(Quat::IDENTITY, q)))
}

/// One leg for [`place_feet`]: hip (thigh), knee (shin) and ankle (foot) joints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub hip: JointId,
    pub knee: JointId,
    pub ankle: JointId,
}

/// Settings of [`place_feet`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootOptions {
    /// Largest downward pelvis shift, in units.
    pub max_pelvis_drop: f32,
    /// Largest foot tilt toward the ground normal, in radians.
    pub max_tilt: f32,
}

impl Default for FootOptions {
    fn default() -> Self {
        Self {
            max_pelvis_drop: 0.35,
            max_tilt: 0.6,
        }
    }
}

/// Ground sample: height and upward normal under a model-space point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundHit {
    pub height: f32,
    pub normal: Vec3,
}

/// Result of [`place_feet`].
#[derive(Clone, Debug, PartialEq)]
pub struct FootReport {
    pub pelvis_offset: f32,
    /// Remaining vertical error per leg (ankle versus its target).
    pub errors: Vec<f32>,
}

/// Adapts legs to uneven ground. The bind pose defines the ankle height
/// above a flat floor at `y = 0`. For every leg the ground is sampled under
/// the ankle; the pelvis is lowered so that the lowest foot can reach, then
/// each leg is solved analytically in its current bend plane and the foot is
/// tilted toward the ground normal within its limit. Legs without ground
/// below keep their pose.
pub fn place_feet(
    rig: &Rig,
    pose: &mut LocalPose,
    pelvis: JointId,
    legs: &[Leg],
    options: FootOptions,
    ground: impl Fn(Vec3) -> Option<GroundHit>,
) -> Result<FootReport, SolveError> {
    if !(options.max_pelvis_drop.is_finite() && options.max_pelvis_drop >= 0.)
        || !(options.max_tilt.is_finite() && options.max_tilt >= 0.)
    {
        return Err(SolveError::InvalidOption);
    }
    pose.validate_for_skeleton(rig.skeleton())?;
    let skeleton = rig.skeleton();
    let bind = rig.bind_pose();
    for leg in legs {
        validate_chain(rig, &[leg.hip, leg.knee, leg.ankle])?;
    }
    if pelvis.0 >= skeleton.len() {
        return Err(AnimationError::JointOutOfRange {
            joint: pelvis.0,
            skeleton_len: skeleton.len(),
        }
        .into());
    }

    // Targets per leg: ground height plus the bind ankle height.
    let mut targets = Vec::with_capacity(legs.len());
    let mut lowest = 0f32;
    for leg in legs {
        let ankle = model_transform(skeleton, pose, leg.ankle)?.translation;
        let rest = model_transform(skeleton, &bind, leg.ankle)?.translation.y;
        let hit = ground(ankle).filter(|h| h.height.is_finite() && h.normal.is_finite());
        if let Some(h) = hit {
            let y = h.height + rest;
            lowest = lowest.min(y - ankle.y);
            targets.push(Some((y, h.normal)));
        } else {
            targets.push(None);
        }
    }
    let drop = lowest.max(-options.max_pelvis_drop);
    if drop != 0. {
        let parent = match skeleton.joints()[pelvis.0].parent {
            Some(p) => model_transform(skeleton, pose, p)?,
            None => Transform::IDENTITY,
        };
        let local = parent
            .rotation
            .inverse()
            .rotate_vec3(Vec3::new(0., drop, 0.));
        let s = parent.scale;
        pose.transforms[pelvis.0].translation +=
            Vec3::new(local.x / s.x, local.y / s.y, local.z / s.z);
    }

    let mut errors = Vec::with_capacity(legs.len());
    for (leg, target) in legs.iter().zip(targets) {
        let Some((y, normal)) = target else {
            errors.push(0.);
            continue;
        };
        let hip = model_transform(skeleton, pose, leg.hip)?.translation;
        let knee = model_transform(skeleton, pose, leg.knee)?.translation;
        let ankle = model_transform(skeleton, pose, leg.ankle)?.translation;
        let goal = Vec3::new(ankle.x, y, ankle.z);
        let upper = (knee - hip).length();
        let lower = (ankle - knee).length();
        // Keep the current bend plane; a straight leg bends forward.
        let mid = (hip + ankle) * 0.5;
        let bend = knee - mid;
        let pole = if bend.length_squared() > 1e-8 {
            knee + bend
        } else {
            knee + Vec3::Z
        };
        let reach = two_bone(hip, goal, pole, upper, lower)?;
        rotate_in_model(
            rig,
            pose,
            leg.hip,
            align(knee - hip, reach.bend - hip)?,
            false,
        )?;
        let knee_now = model_transform(skeleton, pose, leg.knee)?.translation;
        let ankle_now = model_transform(skeleton, pose, leg.ankle)?.translation;
        rotate_in_model(
            rig,
            pose,
            leg.knee,
            align(ankle_now - knee_now, reach.end - knee_now)?,
            false,
        )?;
        // Tilt the foot toward the ground normal.
        let foot = model_transform(skeleton, pose, leg.ankle)?;
        let up = foot.rotation.rotate_vec3(Vec3::Y);
        if normal.length_squared() > 1e-12 {
            let full = align(up, normal)?;
            let angle = angle_between(Quat::IDENTITY, full);
            let tilt = if angle > options.max_tilt {
                Quat::IDENTITY.slerp(full, options.max_tilt / angle)
            } else {
                full
            };
            rotate_in_model(rig, pose, leg.ankle, tilt, true)?;
        }
        let ankle_final = model_transform(skeleton, pose, leg.ankle)?.translation;
        errors.push((ankle_final.y - y).abs());
    }
    Ok(FootReport {
        pelvis_offset: drop,
        errors,
    })
}

/// Orients each joint of a chain so that the bone toward the next chain joint
/// points at the matching entry of `points` (model space, one per chain
/// joint; the first is ignored since the root does not move). With
/// `respect_limits`, each joint is clamped after its turn.
pub fn orient_chain_to_points(
    rig: &Rig,
    pose: &mut LocalPose,
    chain: &[JointId],
    points: &[Vec3],
    respect_limits: bool,
) -> Result<(), SolveError> {
    validate_chain(rig, chain)?;
    if points.len() != chain.len() {
        return Err(SolveError::InvalidOption);
    }
    if points.iter().any(|p| !p.is_finite()) {
        return Err(SolveError::NonFiniteTarget);
    }
    pose.validate_for_skeleton(rig.skeleton())?;
    let skeleton = rig.skeleton();
    for i in 0..chain.len().saturating_sub(1) {
        let here = model_transform(skeleton, pose, chain[i])?.translation;
        let next = model_transform(skeleton, pose, chain[i + 1])?.translation;
        let (from, to) = (next - here, points[i + 1] - here);
        if from.length_squared() < 1e-12 || to.length_squared() < 1e-12 {
            continue;
        }
        rotate_in_model(rig, pose, chain[i], align(from, to)?, respect_limits)?;
    }
    Ok(())
}
