//! Affine CPU reference for positions. A chain of local TRS transforms need not
//! admit an equivalent model-space TRS. Keep the matrix chain intact.

use crate::{AnimationError, JointId, LocalPose, QUATERNION_NORM_TOLERANCE, Skeleton};
use extrem_math::{Mat4, Vec3};
use std::fmt;

const WEIGHT_SUM_TOLERANCE: f64 = 1.0e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinVertex {
    pub bind_position: Vec3,
    pub joints: [JointId; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, PartialEq, Eq)]
pub enum SkinningError {
    Animation(AnimationError),
    InvalidRotation { joint: usize },
    NonAffineInverseBind { joint: usize },
    NonFiniteMatrix { joint: usize },
    InvalidPosition { vertex: usize },
    InvalidWeights { vertex: usize },
    InvalidInfluence { vertex: usize, joint: usize },
    SkeletonMismatch,
    NonFiniteOutput { vertex: usize },
}

impl From<AnimationError> for SkinningError {
    fn from(error: AnimationError) -> Self {
        Self::Animation(error)
    }
}

impl fmt::Display for SkinningError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Animation(e) => e.fmt(out),
            Self::InvalidRotation { joint } => write!(out, "non-unit rotation for joint {joint}"),
            Self::NonAffineInverseBind { joint } => {
                write!(out, "non-affine inverse bind for joint {joint}")
            }
            Self::NonFiniteMatrix { joint } => write!(out, "matrix overflow for joint {joint}"),
            Self::InvalidPosition { vertex } => {
                write!(out, "non-finite bind position for vertex {vertex}")
            }
            Self::InvalidWeights { vertex } => write!(out, "invalid weights for vertex {vertex}"),
            Self::InvalidInfluence { vertex, joint } => {
                write!(out, "vertex {vertex} references absent joint {joint}")
            }
            Self::SkeletonMismatch => {
                out.write_str("palette and mesh must use the same validated skeleton instance")
            }
            Self::NonFiniteOutput { vertex } => {
                write!(out, "skinning overflow for vertex {vertex}")
            }
        }
    }
}

impl std::error::Error for SkinningError {}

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
pub struct AffinePalette<'s> {
    skeleton: &'s Skeleton,
    model: Vec<Mat4>,
    skin: Vec<Mat4>,
}

impl<'s> AffinePalette<'s> {
    pub fn from_local_pose(
        skeleton: &'s Skeleton,
        pose: &LocalPose,
    ) -> Result<Self, SkinningError> {
        // Skeleton's derived deserializer can bypass the constructor. Validate
        // before any parent index; the function is also used directly by tests.
        skeleton.validate()?;
        pose.validate_for_skeleton(skeleton)?;
        let mut model: Vec<Mat4> = Vec::with_capacity(skeleton.len());
        let mut skin = Vec::with_capacity(skeleton.len());
        for (i, (joint, local)) in skeleton.joints().iter().zip(&pose.transforms).enumerate() {
            if !local.rotation.is_normalized(QUATERNION_NORM_TOLERANCE) {
                return Err(SkinningError::InvalidRotation { joint: i });
            }
            if !affine(joint.inverse_bind_matrix) {
                return Err(SkinningError::NonAffineInverseBind { joint: i });
            }
            let local_matrix = local.to_mat4();
            let global = joint
                .parent
                .map_or(local_matrix, |p| model[p.0].multiply(local_matrix));
            let deform = global.multiply(joint.inverse_bind_matrix);
            if !finite(global) || !finite(deform) {
                return Err(SkinningError::NonFiniteMatrix { joint: i });
            }
            model.push(global);
            skin.push(deform);
        }
        Ok(Self {
            skeleton,
            model,
            skin,
        })
    }

    pub fn model_matrices(&self) -> &[Mat4] {
        &self.model
    }

    pub fn skin_matrices(&self) -> &[Mat4] {
        &self.skin
    }
}

/// Validated four-influence position binding. Asset import is deliberately
/// outside this layer. Positions and inverse binds must use the same bind space.
#[derive(Debug)]
pub struct PositionSkin<'s> {
    skeleton: &'s Skeleton,
    vertices: Vec<SkinVertex>,
}

impl<'s> PositionSkin<'s> {
    pub fn new(
        skeleton: &'s Skeleton,
        mut vertices: Vec<SkinVertex>,
    ) -> Result<Self, SkinningError> {
        skeleton.validate()?;
        for (vertex, input) in vertices.iter_mut().enumerate() {
            if !input.bind_position.is_finite() {
                return Err(SkinningError::InvalidPosition { vertex });
            }
            let mut sum = 0.0_f64;
            for (id, w) in input.joints.iter().zip(input.weights) {
                if !w.is_finite() || w < 0.0 {
                    return Err(SkinningError::InvalidWeights { vertex });
                }
                if w > 0.0 && id.0 >= skeleton.len() {
                    return Err(SkinningError::InvalidInfluence {
                        vertex,
                        joint: id.0,
                    });
                }
                sum += f64::from(w);
            }
            if (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
                return Err(SkinningError::InvalidWeights { vertex });
            }
            for w in &mut input.weights {
                *w = (f64::from(*w) / sum) as f32;
            }
        }
        Ok(Self { skeleton, vertices })
    }

    /// Returns all positions or no result. Callers must not publish half a frame.
    pub fn deform(&self, palette: &AffinePalette<'_>) -> Result<Vec<Vec3>, SkinningError> {
        if !std::ptr::eq(self.skeleton, palette.skeleton) {
            return Err(SkinningError::SkeletonMismatch);
        }
        let mut out = Vec::with_capacity(self.vertices.len());
        for (vertex, binding) in self.vertices.iter().enumerate() {
            let mut point = Vec3::ZERO;
            for (joint, weight) in binding.joints.iter().zip(binding.weights) {
                if weight > 0.0 {
                    let posed = palette.skin[joint.0].transform_point3(binding.bind_position);
                    point += posed * weight;
                }
            }
            if !point.is_finite() {
                return Err(SkinningError::NonFiniteOutput { vertex });
            }
            out.push(point);
        }
        Ok(out)
    }
}
