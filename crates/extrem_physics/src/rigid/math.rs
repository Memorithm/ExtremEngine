//! Small linear-algebra helpers used by the rigid-body solver.

use extrem_math::{Quat, Vec3};

/// Column-major 3x3 matrix used for inertia tensors and rotations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    pub cols: [Vec3; 3],
}

impl Default for Mat3 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat3 {
    pub const IDENTITY: Self = Self {
        cols: [Vec3::X, Vec3::Y, Vec3::Z],
    };
    pub const ZERO: Self = Self {
        cols: [Vec3::ZERO, Vec3::ZERO, Vec3::ZERO],
    };

    pub const fn from_cols(c0: Vec3, c1: Vec3, c2: Vec3) -> Self {
        Self { cols: [c0, c1, c2] }
    }

    pub const fn diagonal(d: Vec3) -> Self {
        Self::from_cols(
            Vec3::new(d.x, 0.0, 0.0),
            Vec3::new(0.0, d.y, 0.0),
            Vec3::new(0.0, 0.0, d.z),
        )
    }

    pub fn from_quat(q: Quat) -> Self {
        let q = q.normalized();
        Self::from_cols(
            q.rotate_vec3(Vec3::X),
            q.rotate_vec3(Vec3::Y),
            q.rotate_vec3(Vec3::Z),
        )
    }

    pub fn row(&self, index: usize) -> Vec3 {
        let pick = |v: Vec3| match index {
            0 => v.x,
            1 => v.y,
            _ => v.z,
        };
        Vec3::new(pick(self.cols[0]), pick(self.cols[1]), pick(self.cols[2]))
    }

    pub fn transpose(&self) -> Self {
        Self::from_cols(self.row(0), self.row(1), self.row(2))
    }

    pub fn mul_vec(&self, v: Vec3) -> Vec3 {
        self.cols[0] * v.x + self.cols[1] * v.y + self.cols[2] * v.z
    }

    pub fn mul_mat(&self, rhs: &Self) -> Self {
        Self::from_cols(
            self.mul_vec(rhs.cols[0]),
            self.mul_vec(rhs.cols[1]),
            self.mul_vec(rhs.cols[2]),
        )
    }

    pub fn add(&self, rhs: &Self) -> Self {
        Self::from_cols(
            self.cols[0] + rhs.cols[0],
            self.cols[1] + rhs.cols[1],
            self.cols[2] + rhs.cols[2],
        )
    }

    pub fn scale(&self, s: f32) -> Self {
        Self::from_cols(self.cols[0] * s, self.cols[1] * s, self.cols[2] * s)
    }

    pub fn determinant(&self) -> f32 {
        self.cols[0].dot(self.cols[1].cross(self.cols[2]))
    }

    /// Inverse, or `None` when the matrix is singular or not finite.
    pub fn inverse(&self) -> Option<Self> {
        let det = self.determinant();
        if !det.is_finite() || det.abs() <= f32::MIN_POSITIVE {
            return None;
        }
        let [a, b, c] = self.cols;
        let r0 = b.cross(c) / det;
        let r1 = c.cross(a) / det;
        let r2 = a.cross(b) / det;
        Some(Self::from_cols(r0, r1, r2).transpose())
    }

    /// `R * self * R^T`.
    pub fn rotated(&self, rotation: &Self) -> Self {
        rotation.mul_mat(self).mul_mat(&rotation.transpose())
    }

    /// Outer product `a * b^T`.
    pub fn outer(a: Vec3, b: Vec3) -> Self {
        Self::from_cols(a * b.x, a * b.y, a * b.z)
    }

    pub fn is_finite(&self) -> bool {
        self.cols.iter().all(|c| c.is_finite())
    }
}

pub(crate) fn neg(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, -v.y, -v.z)
}

pub(crate) fn min_v(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

pub(crate) fn max_v(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

pub(crate) fn abs_v(a: Vec3) -> Vec3 {
    Vec3::new(a.x.abs(), a.y.abs(), a.z.abs())
}

pub(crate) fn axis(v: Vec3, index: usize) -> f32 {
    match index {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// Two unit vectors orthogonal to `n` and to each other.
pub(crate) fn orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    let t1 = if n.x.abs() > 0.57 {
        Vec3::new(n.y, -n.x, 0.0).normalized()
    } else {
        Vec3::new(0.0, n.z, -n.y).normalized()
    };
    (t1, n.cross(t1))
}

/// Integrates an orientation by an angular velocity over `dt`.
pub(crate) fn integrate_rotation(rotation: Quat, omega: Vec3, dt: f32) -> Quat {
    let angle = omega.length() * dt;
    if angle <= 1.0e-9 {
        return rotation.normalized();
    }
    let delta = Quat::from_axis_angle(omega.normalized(), angle);
    (delta * rotation).normalized()
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn expanded(self, margin: f32) -> Self {
        let m = Vec3::new(margin, margin, margin);
        Self::new(self.min - m, self.max + m)
    }

    pub fn swept(self, displacement: Vec3) -> Self {
        Self::new(
            min_v(self.min, self.min + displacement),
            max_v(self.max, self.max + displacement),
        )
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Entry fraction of the ray `origin + t * dir`, `t` in `[0, max_t]`.
    pub fn ray_entry(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut t0 = 0.0_f32;
        let mut t1 = max_t;
        for i in 0..3 {
            let o = axis(origin, i);
            let d = axis(dir, i);
            let lo = axis(self.min, i);
            let hi = axis(self.max, i);
            if d.abs() < 1.0e-12 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let mut a = (lo - o) * inv;
                let mut b = (hi - o) * inv;
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                t0 = t0.max(a);
                t1 = t1.min(b);
                if t0 > t1 {
                    return None;
                }
            }
        }
        Some(t0)
    }
}

/// Rotation whose columns are the orthonormal axes `x`, `y`, `z`.
pub(crate) fn quat_from_basis(x: Vec3, y: Vec3, z: Vec3) -> Quat {
    let trace = x.x + y.y + z.z;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        Quat::new((y.z - z.y) / s, (z.x - x.z) / s, (x.y - y.x) / s, 0.25 * s)
    } else if x.x > y.y && x.x > z.z {
        let s = (1.0 + x.x - y.y - z.z).sqrt() * 2.0;
        Quat::new(0.25 * s, (y.x + x.y) / s, (z.x + x.z) / s, (y.z - z.y) / s)
    } else if y.y > z.z {
        let s = (1.0 + y.y - x.x - z.z).sqrt() * 2.0;
        Quat::new((y.x + x.y) / s, 0.25 * s, (z.y + y.z) / s, (z.x - x.z) / s)
    } else {
        let s = (1.0 + z.z - x.x - y.y).sqrt() * 2.0;
        Quat::new((z.x + x.z) / s, (z.y + y.z) / s, 0.25 * s, (x.y - y.x) / s)
    };
    q.normalized()
}

/// Wraps an angle to `[-pi, pi]`.
pub(crate) fn wrap_angle(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let a = (angle + PI).rem_euclid(TAU) - PI;
    if a < -PI { a + TAU } else { a }
}
