//! Weighted local-space overrides and deltas relative to a reference pose.
use super::{AnimationError, JointId, LocalPose, Quat, Skeleton, Transform};

#[derive(Clone, Debug, PartialEq)]
pub struct JointMask(Vec<f32>);

impl JointMask {
    pub fn new(weights: Vec<f32>) -> Result<Self, AnimationError> {
        if weights.iter().any(|w| !(0.0..=1.0).contains(w)) {
            return Err(AnimationError::InvalidBlendWeight);
        }
        Ok(Self(weights))
    }

    /// The root and all descendants have full weight, all other joints zero.
    pub fn subtree(skeleton: &Skeleton, root: JointId) -> Result<Self, AnimationError> {
        skeleton.validate()?;
        if root.0 >= skeleton.len() {
            return Err(AnimationError::JointOutOfRange {
                joint: root.0,
                skeleton_len: skeleton.len(),
            });
        }
        let mut weights = vec![0.; skeleton.len()];
        for (i, joint) in skeleton.joints().iter().enumerate() {
            weights[i] = if root.0 == i {
                1.
            } else {
                joint.parent.map_or(0., |p| weights[p.0])
            };
        }
        Ok(Self(weights))
    }

    pub fn weights(&self) -> &[f32] {
        &self.0
    }
}

#[derive(Clone, Copy)]
pub enum Layer<'a> {
    Override,
    /// Translation and scale use differences. Rotation is a local delta
    /// post-multiplied onto the base orientation.
    Additive(&'a LocalPose),
}

impl LocalPose {
    pub fn layered(
        &self,
        source: &Self,
        mask: &JointMask,
        strength: f32,
        mode: Layer<'_>,
    ) -> Result<Self, AnimationError> {
        if !(0.0..=1.0).contains(&strength) {
            return Err(AnimationError::InvalidBlendWeight);
        }
        let count = self.transforms.len();
        let same = |len| {
            if len == count {
                Ok(())
            } else {
                Err(AnimationError::PoseLengthMismatch {
                    left: count,
                    right: len,
                })
            }
        };
        same(mask.0.len())?;
        same(source.transforms.len())?;
        if let Layer::Additive(reference) = mode {
            same(reference.transforms.len())?;
        }
        let mut transforms = Vec::with_capacity(count);
        for (i, (&a, &b)) in self.transforms.iter().zip(&source.transforms).enumerate() {
            let w = strength * mask.0[i];
            if !a.is_valid() || !b.is_valid() {
                return Err(AnimationError::InvalidTransform);
            }
            let t = match mode {
                Layer::Override if w == 0. => a,
                Layer::Override if w == 1. => b,
                Layer::Override => Transform {
                    translation: a.translation.lerp(b.translation, w),
                    rotation: a.rotation.slerp(b.rotation, w),
                    scale: a.scale.lerp(b.scale, w),
                },
                Layer::Additive(reference) => {
                    let r = reference.transforms[i];
                    if !r.is_valid() {
                        return Err(AnimationError::InvalidTransform);
                    }
                    if w == 0. {
                        a
                    } else {
                        Transform {
                            translation: a.translation + (b.translation - r.translation) * w,
                            rotation: a.rotation
                                * Quat::IDENTITY.slerp(r.rotation.inverse() * b.rotation, w),
                            scale: a.scale + (b.scale - r.scale) * w,
                        }
                    }
                }
            };
            if !t.is_valid() {
                return Err(AnimationError::InvalidTransform);
            }
            transforms.push(t);
        }
        Ok(Self { transforms })
    }
}
