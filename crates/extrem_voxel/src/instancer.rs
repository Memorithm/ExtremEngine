//! Deterministic scattering of objects (grass, rocks, trees) on block meshes.
//!
//! Instances are derived from a block's mesh alone, with a hash of the block position,
//! the triangle index and the rule seed as the only source of randomness. Remeshing a
//! block after an edit therefore yields the same instances wherever the surface did not
//! change, and instances never float above carved terrain.

use crate::BlockPos;
use crate::mesh::VoxelMesh;

/// How one kind of object is scattered.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceRule {
    /// Identifier returned with each instance (model, prefab...).
    pub model: u32,
    /// Expected instances per square world unit of eligible surface.
    pub density: f32,
    /// Minimum `normal.y`: 1 accepts only flat ground, 0 accepts vertical walls.
    pub min_up: f32,
    /// Accepted voxel types; empty accepts all.
    pub voxel_types: Vec<u16>,
    /// Uniform scale range.
    pub scale: [f32; 2],
    /// Distance to push instances along the surface normal (negative sinks them).
    pub normal_offset: f32,
    pub seed: u32,
}

impl Default for InstanceRule {
    fn default() -> Self {
        Self {
            model: 0,
            density: 0.5,
            min_up: 0.7,
            voxel_types: Vec::new(),
            scale: [0.8, 1.2],
            normal_offset: 0.0,
            seed: 0,
        }
    }
}

/// One placed object, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub model: u32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Rotation around the vertical axis, in radians.
    pub yaw: f32,
    pub scale: f32,
}

/// Upper bound on instances produced for one block and rule.
pub const MAX_INSTANCES_PER_BLOCK: usize = 4096;

fn hash(seed: u32, block: BlockPos, triangle: u32, salt: u32) -> u32 {
    let mut h = seed ^ 0x2545_F491;
    for value in [
        block[0] as u32,
        block[1] as u32,
        block[2] as u32,
        triangle,
        salt,
    ] {
        h ^= value.wrapping_mul(0x9E37_79B1);
        h = h.rotate_left(15).wrapping_mul(0x85EB_CA77);
        h ^= h >> 13;
    }
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^ (h >> 16)
}

fn unit(value: u32) -> f32 {
    (value >> 8) as f32 / (1u32 << 24) as f32
}

/// Scatters instances of `rule` on a block mesh whose world origin is `origin`.
pub fn scatter(
    mesh: &VoxelMesh,
    block: BlockPos,
    origin: [f32; 3],
    rule: &InstanceRule,
) -> Vec<Instance> {
    let mut out = Vec::new();
    if !(rule.density.is_finite() && rule.density > 0.0) {
        return out;
    }
    let mut triangle_id = 0u32;
    for surface in mesh.surfaces.values() {
        for tri in surface.indices.chunks_exact(3) {
            let id = triangle_id;
            triangle_id = triangle_id.wrapping_add(1);
            let [a, b, c] = [0, 1, 2].map(|k| surface.positions[tri[k] as usize]);
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cross = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let length = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
            if length <= 1e-12 {
                continue;
            }
            let normal = cross.map(|v| v / length);
            if normal[1] < rule.min_up {
                continue;
            }
            let voxel_type = surface.voxel_types[tri[0] as usize];
            if !rule.voxel_types.is_empty() && !rule.voxel_types.contains(&voxel_type) {
                continue;
            }
            // Expected count = area * density; the fraction becomes a probability.
            let expected = 0.5 * length * rule.density;
            let mut count = expected.floor() as u32;
            if unit(hash(rule.seed, block, id, 0)) < expected.fract() {
                count += 1;
            }
            for k in 0..count {
                if out.len() >= MAX_INSTANCES_PER_BLOCK {
                    return out;
                }
                let salt = 1 + k * 4;
                let (mut u, mut v) = (
                    unit(hash(rule.seed, block, id, salt)),
                    unit(hash(rule.seed, block, id, salt + 1)),
                );
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let position = [0, 1, 2].map(|axis| {
                    origin[axis]
                        + a[axis]
                        + e1[axis] * u
                        + e2[axis] * v
                        + normal[axis] * rule.normal_offset
                });
                let t = unit(hash(rule.seed, block, id, salt + 2));
                out.push(Instance {
                    model: rule.model,
                    position,
                    normal,
                    yaw: unit(hash(rule.seed, block, id, salt + 3)) * std::f32::consts::TAU,
                    scale: rule.scale[0] + (rule.scale[1] - rule.scale[0]) * t,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoxelGenerator;
    use crate::buffer::VoxelBuffer;
    use crate::generator::{FlatGenerator, SphereGenerator};
    use crate::map::{MESH_PAD_MAX, MESH_PAD_MIN};
    use crate::smooth::mesh_smooth;
    use extrem_math::Vec3;

    fn mesh_of(generator: &impl VoxelGenerator) -> VoxelMesh {
        let mut padded = VoxelBuffer::new([(8 + MESH_PAD_MIN + MESH_PAD_MAX) as u32; 3]).unwrap();
        generator.generate([-MESH_PAD_MIN; 3], 0, &mut padded);
        mesh_smooth(&padded, 8, 1.0)
    }

    #[test]
    fn density_matches_area_and_is_deterministic() {
        let mesh = mesh_of(&FlatGenerator {
            height: 4.5,
            voxel_type: 2,
        });
        let rule = InstanceRule {
            density: 2.0,
            ..InstanceRule::default()
        };
        let first = scatter(&mesh, [0, 0, 0], [10.0, 0.0, 0.0], &rule);
        // 8 x 8 world units of flat ground at two per unit.
        assert_eq!(first.len(), 128);
        assert_eq!(first, scatter(&mesh, [0, 0, 0], [10.0, 0.0, 0.0], &rule));
        assert_ne!(first, scatter(&mesh, [1, 0, 0], [10.0, 0.0, 0.0], &rule));
        for instance in &first {
            assert!((instance.position[1] - 4.5).abs() < 1e-4);
            // Smooth vertices sit at cell centres, half a voxel before the block corner.
            assert!((9.5..=17.5).contains(&instance.position[0]));
            assert!((0.8..=1.2).contains(&instance.scale));
        }
    }

    #[test]
    fn slope_and_type_filters() {
        let sphere = mesh_of(&SphereGenerator {
            center: Vec3::new(4.0, 4.0, 4.0),
            radius: 3.5,
            voxel_type: 5,
        });
        let rule = InstanceRule {
            density: 4.0,
            min_up: 0.9,
            ..InstanceRule::default()
        };
        let top = scatter(&sphere, [0; 3], [0.0; 3], &rule);
        assert!(!top.is_empty());
        assert!(
            top.iter()
                .all(|i| i.normal[1] >= 0.9 && i.position[1] > 6.0)
        );
        let wrong_type = InstanceRule {
            voxel_types: vec![1],
            ..rule
        };
        assert!(scatter(&sphere, [0; 3], [0.0; 3], &wrong_type).is_empty());
    }
}
