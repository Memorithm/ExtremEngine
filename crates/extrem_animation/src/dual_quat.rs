//! Dual-quaternion skinning: CPU reference and palette for the GPU pass.
//!
//! Blending unit dual quaternions keeps volume around twisting joints, where
//! linear blending collapses. The method only represents rigid motion, so
//! every palette entry must be a rotation plus a translation: a skinning
//! matrix whose linear part departs from orthonormal by more than
//! [`RIGID_TOLERANCE`] is refused.
use crate::skin::{Deformed, SkinError, SkinVertex};
use crate::{ModelPose, Skeleton};
use extrem_math::{Mat4, Quat, Vec3};

/// Largest deviation of a palette matrix column from unit length or orthogonality.
pub const RIGID_TOLERANCE: f32 = 1e-3;

/// Unit dual quaternion `real + ε·dual` describing a rigid transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DualQuat {
    pub real: Quat,
    pub dual: Quat,
}

/// Raw Hamilton product. The `Quat` operator normalises its result, which
/// would corrupt the non-unit dual part.
fn mul(a: Quat, b: Quat) -> Quat {
    Quat::new(
        a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
        a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
        a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    )
}

fn scale(q: Quat, s: f32) -> Quat {
    Quat::new(q.x * s, q.y * s, q.z * s, q.w * s)
}

fn add(a: Quat, b: Quat) -> Quat {
    Quat::new(a.x + b.x, a.y + b.y, a.z + b.z, a.w + b.w)
}

impl DualQuat {
    pub const IDENTITY: Self = Self {
        real: Quat::IDENTITY,
        dual: Quat::new(0., 0., 0., 0.),
    };

    pub fn from_rotation_translation(rotation: Quat, translation: Vec3) -> Self {
        let real = rotation.normalized();
        let t = Quat::new(translation.x, translation.y, translation.z, 0.);
        Self {
            real,
            dual: scale(mul(t, real), 0.5),
        }
    }

    /// Converts a rigid affine matrix (column-major). Fails on scale, shear
    /// or projective terms.
    pub fn from_matrix(m: &Mat4) -> Result<Self, SkinError> {
        let d = &m.data;
        if d.iter().any(|v| !v.is_finite()) || [d[3], d[7], d[11], d[15]] != [0., 0., 0., 1.] {
            return Err(SkinError::InvalidMatrix);
        }
        let c0 = Vec3::new(d[0], d[1], d[2]);
        let c1 = Vec3::new(d[4], d[5], d[6]);
        let c2 = Vec3::new(d[8], d[9], d[10]);
        let unit = |c: Vec3| (c.length() - 1.).abs() <= RIGID_TOLERANCE;
        if !unit(c0)
            || !unit(c1)
            || !unit(c2)
            || c0.dot(c1).abs() > RIGID_TOLERANCE
            || c0.dot(c2).abs() > RIGID_TOLERANCE
            || c1.dot(c2).abs() > RIGID_TOLERANCE
            || c0.cross(c1).dot(c2) < 0.
        {
            return Err(SkinError::NonRigid);
        }
        // Rotation matrix to quaternion, choosing the largest pivot.
        let (m00, m11, m22) = (c0.x, c1.y, c2.z);
        let trace = m00 + m11 + m22;
        let q = if trace > 0. {
            let s = (trace + 1.).sqrt() * 2.;
            Quat::new(
                (c1.z - c2.y) / s,
                (c2.x - c0.z) / s,
                (c0.y - c1.x) / s,
                s / 4.,
            )
        } else if m00 > m11 && m00 > m22 {
            let s = (1. + m00 - m11 - m22).sqrt() * 2.;
            Quat::new(
                s / 4.,
                (c1.x + c0.y) / s,
                (c2.x + c0.z) / s,
                (c1.z - c2.y) / s,
            )
        } else if m11 > m22 {
            let s = (1. + m11 - m00 - m22).sqrt() * 2.;
            Quat::new(
                (c1.x + c0.y) / s,
                s / 4.,
                (c2.y + c1.z) / s,
                (c2.x - c0.z) / s,
            )
        } else {
            let s = (1. + m22 - m00 - m11).sqrt() * 2.;
            Quat::new(
                (c2.x + c0.z) / s,
                (c2.y + c1.z) / s,
                s / 4.,
                (c0.y - c1.x) / s,
            )
        };
        Ok(Self::from_rotation_translation(
            q,
            Vec3::new(d[12], d[13], d[14]),
        ))
    }

    pub fn translation(&self) -> Vec3 {
        let t = scale(mul(self.dual, self.real.conjugate()), 2.);
        Vec3::new(t.x, t.y, t.z)
    }

    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.real.rotate_vec3(p) + self.translation()
    }

    /// `[real.x, real.y, real.z, real.w, dual.x, dual.y, dual.z, dual.w]`, the GPU layout.
    pub fn to_array(&self) -> [f32; 8] {
        let (r, d) = (self.real, self.dual);
        [r.x, r.y, r.z, r.w, d.x, d.y, d.z, d.w]
    }
}

/// Dual-quaternion palette (`model × inverse bind` per joint).
pub fn dual_quaternion_palette(
    pose: &ModelPose,
    skeleton: &Skeleton,
) -> Result<Vec<DualQuat>, SkinError> {
    pose.matrix_palette(skeleton)
        .map_err(|_| SkinError::InvalidMatrix)?
        .iter()
        .map(DualQuat::from_matrix)
        .collect()
}

impl SkinVertex {
    /// Dual-quaternion deformation. Influences are aligned with the
    /// hemisphere of the first active one before blending; the blend is
    /// normalised by the length of its real part.
    pub fn deform_dual_quaternion(&self, palette: &[DualQuat]) -> Result<Deformed, SkinError> {
        if !self.position.is_finite()
            || !self.normal.is_finite()
            || self.normal.normalized() == Vec3::ZERO
        {
            return Err(SkinError::InvalidVertex);
        }
        let mut real = Quat::new(0., 0., 0., 0.);
        let mut dual = Quat::new(0., 0., 0., 0.);
        let mut pivot: Option<Quat> = None;
        let mut sum = 0.;
        for (joint, weight) in self.influences {
            if !(0.0..=1.0).contains(&weight) {
                return Err(SkinError::Weight);
            }
            if weight == 0. {
                continue;
            }
            let dq = palette.get(joint.0).ok_or(SkinError::MissingJoint(joint))?;
            if !dq.real.is_finite() || !dq.dual.is_finite() {
                return Err(SkinError::InvalidMatrix);
            }
            let reference = *pivot.get_or_insert(dq.real);
            let w = if reference.dot(dq.real) < 0. {
                -weight
            } else {
                weight
            };
            real = add(real, scale(dq.real, w));
            dual = add(dual, scale(dq.dual, w));
            sum += weight;
        }
        if (sum - 1.0_f32).abs() > 1e-4 {
            return Err(SkinError::Weight);
        }
        let len = real.length();
        if !len.is_finite() || len <= 1e-6 {
            return Err(SkinError::Singular);
        }
        let blended = DualQuat {
            real: scale(real, 1. / len),
            dual: scale(dual, 1. / len),
        };
        let position = blended.transform_point(self.position);
        let normal = blended.real.rotate_vec3(self.normal).normalized();
        if !position.is_finite() || normal == Vec3::ZERO {
            return Err(SkinError::InvalidVertex);
        }
        Ok(Deformed { position, normal })
    }
}

/// Dual-quaternion counterpart of [`crate::skin::deform`].
pub fn deform_dual_quaternion(
    vertices: &[SkinVertex],
    palette: &[DualQuat],
) -> Result<Vec<Deformed>, (usize, SkinError)> {
    vertices
        .iter()
        .enumerate()
        .map(|(i, v)| v.deform_dual_quaternion(palette).map_err(|e| (i, e)))
        .collect()
}
