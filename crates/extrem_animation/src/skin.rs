//! CPU reference for linear blend skinning. Coordinates are in mesh space.
use super::{JointId, Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinVertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// Zero weights denote unused slots. Active weights must sum to one.
    pub influences: [(JointId, f32); 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deformed {
    pub position: Vec3,
    pub normal: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinError {
    Weight,
    MissingJoint(JointId),
    InvalidVertex,
    InvalidMatrix,
    Singular,
    /// A dual-quaternion palette entry carries scale, shear or reflection.
    NonRigid,
}

impl SkinVertex {
    /// Normals use the inverse transpose of the blended linear map. A
    /// collapsed map has no unique normal and never yields a partial vertex.
    pub fn deform(&self, palette: &[Mat4]) -> Result<Deformed, SkinError> {
        if !self.position.is_finite()
            || !self.normal.is_finite()
            || self.normal.normalized() == Vec3::ZERO
        {
            return Err(SkinError::InvalidVertex);
        }
        let mut cols = [Vec3::ZERO; 4];
        let mut sum = 0.;
        for (joint, weight) in self.influences {
            if !(0.0..=1.0).contains(&weight) {
                return Err(SkinError::Weight);
            }
            if weight == 0. {
                continue;
            }
            let m = &palette
                .get(joint.0)
                .ok_or(SkinError::MissingJoint(joint))?
                .data;
            if m.iter().any(|v| !v.is_finite()) || [m[3], m[7], m[11], m[15]] != [0., 0., 0., 1.] {
                return Err(SkinError::InvalidMatrix);
            }
            sum += weight;
            for (dst, col) in cols.iter_mut().zip(m.chunks_exact(4)) {
                *dst += Vec3::new(col[0], col[1], col[2]) * weight;
            }
        }
        if (sum - 1.0_f32).abs() > 1e-4 {
            return Err(SkinError::Weight);
        }
        let [a, b, c, t] = cols.map(|v| v / sum);
        let bc = b.cross(c);
        let det = a.dot(bc);
        if !det.is_finite() || det.abs() <= f32::EPSILON * a.length() * b.length() * c.length() {
            return Err(SkinError::Singular);
        }
        let p = self.position;
        let n = self.normal;
        let position = a * p.x + b * p.y + c * p.z + t;
        let normal = ((bc * n.x + c.cross(a) * n.y + a.cross(b) * n.z) / det).normalized();
        if !position.is_finite() || normal == Vec3::ZERO {
            return Err(SkinError::InvalidVertex);
        }
        Ok(Deformed { position, normal })
    }
}

/// Return the index and cause of the first invalid vertex. No output is
/// published unless the entire mesh passes.
pub fn deform(
    vertices: &[SkinVertex],
    palette: &[Mat4],
) -> Result<Vec<Deformed>, (usize, SkinError)> {
    vertices
        .iter()
        .enumerate()
        .map(|(i, v)| v.deform(palette).map_err(|e| (i, e)))
        .collect()
}
