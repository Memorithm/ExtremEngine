//! Triangle shapes and metallic-roughness materials shared by both renderers.
use extrem_math::{Mat4, Vec3};
use std::f32::consts::PI;
use std::sync::Arc;

/// Lowest roughness accepted, so that the specular lobe stays representable by
/// a finite-precision real-time shader as well as by the path tracer.
pub const MIN_ROUGHNESS: f32 = 0.05;

/// Metallic-roughness material with linear (not display-encoded) base colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub base_color: [f32; 3],
    pub metallic: f32,
    /// Perceptual roughness; the distribution uses `roughness²`.
    pub roughness: f32,
    /// Emitted radiance, added when a path hits the surface.
    pub emission: [f32; 3],
}

impl Material {
    pub const fn dielectric(base_color: [f32; 3], roughness: f32) -> Self {
        Self {
            base_color,
            metallic: 0.0,
            roughness,
            emission: [0.0; 3],
        }
    }

    pub const fn metal(base_color: [f32; 3], roughness: f32) -> Self {
        Self {
            base_color,
            metallic: 1.0,
            roughness,
            emission: [0.0; 3],
        }
    }

    pub fn is_valid(&self) -> bool {
        self.base_color.iter().all(|c| (0.0..=1.0).contains(c))
            && (0.0..=1.0).contains(&self.metallic)
            && (MIN_ROUGHNESS..=1.0).contains(&self.roughness)
            && self.emission.iter().all(|e| e.is_finite() && *e >= 0.0)
    }
}

/// Indexed triangle list in object space, counter-clockwise seen from the
/// side the normals point to, with one unit normal per vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl Shape {
    /// Axis-aligned box centred on the origin with flat faces.
    pub fn cuboid(size: [f32; 3]) -> Self {
        let h = size.map(|s| s * 0.5);
        let mut shape = Self {
            positions: Vec::with_capacity(24),
            normals: Vec::with_capacity(24),
            indices: Vec::with_capacity(36),
        };
        // (normal axis, sign); the two other axes span the face.
        for axis in 0..3 {
            for sign in [1.0_f32, -1.0] {
                let u = (axis + 1) % 3;
                let v = (axis + 2) % 3;
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                let base = shape.positions.len() as u32;
                for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut p = [0.0; 3];
                    p[axis] = sign * h[axis];
                    p[u] = su * h[u];
                    p[v] = sv * h[v];
                    shape.positions.push(p);
                    shape.normals.push(normal);
                }
                // u × v = +axis, so the quad is counter-clockwise for +sign.
                if sign > 0.0 {
                    shape
                        .indices
                        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                } else {
                    shape
                        .indices
                        .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
                }
            }
        }
        shape
    }

    /// Latitude-longitude sphere centred on the origin with smooth normals.
    pub fn sphere(radius: f32, segments: u32, rings: u32) -> Self {
        let segments = segments.max(3);
        let rings = rings.max(2);
        let mut shape = Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
        };
        for ring in 0..=rings {
            let theta = PI * ring as f32 / rings as f32;
            let (sin_t, cos_t) = theta.sin_cos();
            for segment in 0..=segments {
                let phi = 2.0 * PI * segment as f32 / segments as f32;
                let (sin_p, cos_p) = phi.sin_cos();
                let n = [sin_t * cos_p, cos_t, -sin_t * sin_p];
                shape.normals.push(n);
                shape.positions.push(n.map(|c| c * radius));
            }
        }
        let stride = segments + 1;
        for ring in 0..rings {
            for segment in 0..segments {
                let a = ring * stride + segment;
                let b = a + stride;
                if ring != 0 {
                    shape.indices.extend([a, b, a + 1]);
                }
                if ring != rings - 1 {
                    shape.indices.extend([a + 1, b, b + 1]);
                }
            }
        }
        shape
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_valid(&self) -> bool {
        !self.indices.is_empty()
            && self.indices.chunks_exact(3).remainder().is_empty()
            && self.positions.len() == self.normals.len()
            && self
                .indices
                .iter()
                .all(|&i| (i as usize) < self.positions.len())
            && self
                .positions
                .iter()
                .chain(&self.normals)
                .flatten()
                .all(|c| c.is_finite())
    }
}

/// One shape placed in the world with a material.
#[derive(Clone, Debug)]
pub struct Object {
    pub shape: Arc<Shape>,
    /// Column-major object-to-world matrix (rigid transform and scale).
    pub model: Mat4,
    pub material: Material,
}

impl Object {
    pub fn new(shape: Arc<Shape>, translation: [f32; 3], material: Material) -> Self {
        Self {
            shape,
            model: Mat4::translation(Vec3::new(translation[0], translation[1], translation[2])),
            material,
        }
    }

    pub fn world_position(&self, p: [f32; 3]) -> Vec3 {
        let m = &self.model.data;
        Vec3::new(
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        )
    }

    /// Normals use the inverse transpose of the upper 3×3 block.
    pub fn world_normal(&self, n: [f32; 3]) -> Vec3 {
        let m = &self.model.data;
        let a = Vec3::new(m[0], m[1], m[2]);
        let b = Vec3::new(m[4], m[5], m[6]);
        let c = Vec3::new(m[8], m[9], m[10]);
        // Rows of the inverse transpose are the cofactor columns.
        let ca = b.cross(c);
        let cb = c.cross(a);
        let cc = a.cross(b);
        let det = a.dot(ca);
        let sign = if det < 0.0 { -1.0 } else { 1.0 };
        ((ca * n[0]) + (cb * n[1]) + (cc * n[2])).normalized() * sign
    }
}

/// Array to vector conversion used throughout the crate.
#[inline]
pub fn v3(a: [f32; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}
