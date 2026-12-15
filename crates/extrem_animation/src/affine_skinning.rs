//! Affine CPU reference for positions. A chain of local TRS transforms need not
//! admit an equivalent model-space TRS. Keep the matrix chain intact.

use crate::{AnimationError, LocalPose, QUATERNION_NORM_TOLERANCE, Skeleton};
use extrem_math::Mat4;
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum PaletteError {
    Animation(AnimationError),
    InvalidRotation { joint: usize },
    NonAffineInverseBind { joint: usize },
    NonFiniteMatrix { joint: usize },
}

impl From<AnimationError> for PaletteError {
    fn from(error: AnimationError) -> Self {
        Self::Animation(error)
    }
}

impl fmt::Display for PaletteError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Animation(e) => e.fmt(out),
            Self::InvalidRotation { joint } => write!(out, "non-unit rotation for joint {joint}"),
            Self::NonAffineInverseBind { joint } => {
                write!(out, "non-affine inverse bind for joint {joint}")
            }
            Self::NonFiniteMatrix { joint } => write!(out, "matrix overflow for joint {joint}"),
        }
    }
}

impl std::error::Error for PaletteError {}

fn finite(matrix: Mat4) -> bool {
    matrix.data.iter().all(|v| v.is_finite())
}

fn affine(matrix: Mat4) -> bool {
    let m = matrix.data;
    m[3] == 0.0 && m[7] == 0.0 && m[11] == 0.0 && m[15] == 1.0
}

/// Model-space and skinning matrices in the original joint order.
/// This is distinct from the convenience TRS model pose.
#[derive(Debug)]
pub struct AffinePalette {
    model: Vec<Mat4>,
    skin: Vec<Mat4>,
}

impl AffinePalette {
    pub fn from_local_pose(skeleton: &Skeleton, pose: &LocalPose) -> Result<Self, PaletteError> {
        // Skeleton's derived deserializer can bypass the constructor. Validate
        // before any parent index; the function is also used directly by tests.
        skeleton.validate()?;
        pose.validate_for_skeleton(skeleton)?;
        let mut model: Vec<Mat4> = Vec::with_capacity(skeleton.len());
        let mut skin = Vec::with_capacity(skeleton.len());
        for (i, (joint, local)) in skeleton.joints().iter().zip(&pose.transforms).enumerate() {
            if !local.rotation.is_normalized(QUATERNION_NORM_TOLERANCE) {
                return Err(PaletteError::InvalidRotation { joint: i });
            }
            if !affine(joint.inverse_bind_matrix) {
                return Err(PaletteError::NonAffineInverseBind { joint: i });
            }
            let local_matrix = local.to_mat4();
            let global = joint
                .parent
                .map_or(local_matrix, |p| model[p.0].multiply(local_matrix));
            let deform = global.multiply(joint.inverse_bind_matrix);
            if !finite(global) || !finite(deform) {
                return Err(PaletteError::NonFiniteMatrix { joint: i });
            }
            model.push(global);
            skin.push(deform);
        }
        Ok(Self { model, skin })
    }

    pub fn model_matrices(&self) -> &[Mat4] {
        &self.model
    }

    pub fn skin_matrices(&self) -> &[Mat4] {
        &self.skin
    }
}
