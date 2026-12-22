//! Transfer of poses and clips between different rigs, and pose mirroring.
//!
//! Joints are paired by anatomical role (part, side, limb, segment), then by
//! name. A paired joint reproduces the source joint's model-space rotation
//! change from its bind pose; unpaired target joints keep their bind local
//! rotation. The translation of the pelvis (or of the root when no pelvis is
//! paired) is scaled by the ratio of bind pelvis heights so that strides fit
//! the target's leg length.
use crate::rig::{BodyPart, Rig};
use crate::{
    AnimationClip, AnimationError, InterpolationMode, JointId, Keyframe, LocalPose, ModelPose,
    Track, sample_clip,
};
use extrem_math::{Quat, Vec3};

/// Joint pairing from a source rig to a target rig.
#[derive(Clone, Debug, PartialEq)]
pub struct RetargetMap {
    /// For every target joint, its source joint if any.
    pairs: Vec<Option<JointId>>,
    /// Target joint whose translation follows the source, with its scale.
    mover: Option<(JointId, JointId, f32)>,
}

impl RetargetMap {
    /// Pairs joints by role first, then by identical name.
    pub fn new(source: &Rig, target: &Rig) -> Self {
        let mut pairs = Vec::with_capacity(target.len());
        for i in 0..target.len() {
            let id = JointId(i);
            let by_role = target.role(id).and_then(|r| source.find_role(r));
            let by_name = || target.name(id).and_then(|n| source.joint(n));
            pairs.push(by_role.or_else(by_name));
        }
        let height = |rig: &Rig, joint: JointId| {
            ModelPose::from_local_pose(&rig.bind_pose(), rig.skeleton())
                .map(|m| m.transforms[joint.0].translation.y)
                .unwrap_or(0.)
        };
        let mover = [BodyPart::Pelvis, BodyPart::Root].iter().find_map(|part| {
            let t = (0..target.len())
                .map(JointId)
                .find(|j| target.role(*j).is_some_and(|r| r.part == *part))?;
            let s = pairs[t.0]?;
            let (hs, ht) = (height(source, s), height(target, t));
            let scale = if hs.abs() > 1e-6 && ht.abs() > 1e-6 {
                ht / hs
            } else {
                1.
            };
            Some((t, s, scale))
        });
        Self { pairs, mover }
    }

    pub fn source_of(&self, target: JointId) -> Option<JointId> {
        self.pairs.get(target.0).copied().flatten()
    }

    /// Number of paired target joints.
    pub fn paired(&self) -> usize {
        self.pairs.iter().filter(|p| p.is_some()).count()
    }

    /// Retargets one pose. The result satisfies the target's limits only if
    /// `constrain` is set, in which case limits are applied afterwards.
    pub fn pose(
        &self,
        source: &Rig,
        target: &Rig,
        pose: &LocalPose,
        constrain: bool,
    ) -> Result<LocalPose, AnimationError> {
        let src_model = ModelPose::from_local_pose(pose, source.skeleton())?;
        let src_bind = ModelPose::from_local_pose(&source.bind_pose(), source.skeleton())?;
        let tgt_bind = ModelPose::from_local_pose(&target.bind_pose(), target.skeleton())?;
        if self.pairs.len() != target.len() {
            return Err(AnimationError::PoseSkeletonMismatch {
                pose_len: self.pairs.len(),
                skeleton_len: target.len(),
            });
        }
        let mut out = target.bind_pose();
        let mut model_rot: Vec<Quat> = Vec::with_capacity(target.len());
        for (i, joint) in target.skeleton().joints().iter().enumerate() {
            let parent = joint.parent.map_or(Quat::IDENTITY, |p| model_rot[p.0]);
            let rotation = match self.pairs[i] {
                Some(s) => {
                    if s.0 >= src_model.transforms.len() {
                        return Err(AnimationError::JointOutOfRange {
                            joint: s.0,
                            skeleton_len: src_model.transforms.len(),
                        });
                    }
                    let delta = src_model.transforms[s.0].rotation
                        * src_bind.transforms[s.0].rotation.inverse();
                    let model = delta * tgt_bind.transforms[i].rotation;
                    (parent.inverse() * model).normalized()
                }
                None => joint.bind_pose.rotation,
            };
            out.transforms[i].rotation = rotation;
            model_rot.push((parent * rotation).normalized());
        }
        if let Some((t, s, scale)) = self.mover {
            let src_now = pose.transforms[s.0].translation;
            let src_rest = source.skeleton().joints()[s.0].bind_pose.translation;
            let rest = target.skeleton().joints()[t.0].bind_pose.translation;
            out.transforms[t.0].translation = rest + (src_now - src_rest) * scale;
        }
        if constrain {
            target.constrain(&mut out)?;
        }
        out.validate_for_skeleton(target.skeleton())?;
        Ok(out)
    }

    /// Resamples a source clip at `rate` frames per second and retargets
    /// every frame. The result animates every target joint's rotation and
    /// the mover's translation with linear keys.
    pub fn clip(
        &self,
        source: &Rig,
        target: &Rig,
        clip: &AnimationClip,
        rate: f32,
        constrain: bool,
    ) -> Result<AnimationClip, AnimationError> {
        if !(rate.is_finite() && rate > 0.) {
            return Err(AnimationError::InvalidPlaybackRate);
        }
        let frames = ((clip.duration * rate).ceil() as usize).clamp(1, 100_000);
        let mut rotations: Vec<Vec<Keyframe<Quat>>> =
            vec![Vec::with_capacity(frames + 1); target.len()];
        let mut moves = Vec::with_capacity(frames + 1);
        for f in 0..=frames {
            let time = (f as f32 / frames as f32) * clip.duration;
            let pose = sample_clip(clip, source.skeleton(), time, false)?;
            let out = self.pose(source, target, &pose, constrain)?;
            for (i, t) in out.transforms.iter().enumerate() {
                rotations[i].push(Keyframe {
                    time,
                    value: t.rotation,
                });
            }
            if let Some((t, _, _)) = self.mover {
                moves.push(Keyframe {
                    time,
                    value: out.transforms[t.0].translation,
                });
            }
            if clip.duration <= f32::EPSILON {
                break;
            }
        }
        let rotation_tracks = rotations
            .into_iter()
            .enumerate()
            .map(|(i, keyframes)| Track {
                joint: JointId(i),
                interpolation: InterpolationMode::Linear,
                keyframes,
            })
            .collect();
        let translation_tracks = self
            .mover
            .map(|(t, _, _)| Track {
                joint: t,
                interpolation: InterpolationMode::Linear,
                keyframes: moves,
            })
            .into_iter()
            .collect();
        AnimationClip::new(
            format!("{} (retarget)", clip.name),
            clip.duration,
            translation_tracks,
            rotation_tracks,
            vec![],
        )
    }
}

/// Mirrors a pose across the character's YZ plane using the rig's mirror
/// pairs. Joints without a counterpart are reflected in place. Exact for rigs
/// whose bind pose is itself symmetric with identity bind rotations, as
/// produced by the templates.
pub fn mirror_pose(rig: &Rig, pose: &LocalPose) -> Result<LocalPose, AnimationError> {
    pose.validate_for_skeleton(rig.skeleton())?;
    let reflect_q = |q: Quat| Quat::new(q.x, -q.y, -q.z, q.w);
    let reflect_v = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
    let mut out = pose.clone();
    for (i, target) in out.transforms.iter_mut().enumerate().take(rig.len()) {
        let from = rig.mirror_of(JointId(i)).unwrap_or(JointId(i));
        let t = pose.transforms[from.0];
        target.rotation = reflect_q(t.rotation);
        target.translation = reflect_v(t.translation);
        target.scale = t.scale;
    }
    Ok(out)
}
