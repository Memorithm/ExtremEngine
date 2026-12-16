//! Smooth surface extraction from the signed distance channel.
//!
//! One vertex is placed in every cell (cube of 8 voxels) crossed by the surface, at
//! the mean of the interpolated zero crossings on its edges. Each voxel edge whose
//! end points differ in sign emits a quad joining the four cells around it. A block
//! emits quads only for edges starting on its own voxels while computing the shared
//! border vertices identically to its neighbours, so adjacent blocks join without
//! cracks.

use crate::buffer::VoxelBuffer;
use crate::map::{MESH_PAD_MAX, MESH_PAD_MIN};
use crate::mesh::VoxelMesh;
use crate::{AIR, SDF_CLAMP};

/// Cell corner offsets, bit i of the index selecting axis i.
const CORNERS: [[i32; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [0, 1, 0],
    [1, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [0, 1, 1],
    [1, 1, 1],
];

/// Cell edges as pairs of corner indices.
const EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [0, 2],
    [1, 3],
    [4, 6],
    [5, 7],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// Surface material id used for smooth meshes. Per-vertex voxel types let shaders
/// blend textures instead of splitting the mesh.
pub const SMOOTH_SURFACE: u32 = 0;

/// Meshes the block held in `padded` (see [`crate::VoxelMap::padded_block`]).
/// Positions are block-local, multiplied by `voxel_scale` world units per voxel.
pub fn mesh_smooth(padded: &VoxelBuffer, block_size: i32, voxel_scale: f32) -> VoxelMesh {
    mesh_smooth_with_overlap(padded, block_size, voxel_scale, [false; 6])
}

/// Like [`mesh_smooth`], but extends the surface one voxel past each block face whose
/// flag is set (faces in [`crate::blocky::FACE_NORMALS`] order). Blocks next to a
/// neighbour of another level of detail overlap it instead of leaving a crack.
pub fn mesh_smooth_with_overlap(
    padded: &VoxelBuffer,
    block_size: i32,
    voxel_scale: f32,
    overlap: [bool; 6],
) -> VoxelMesh {
    let mut mesh = VoxelMesh::default();
    let size = padded.size().map(|axis| axis as i32);
    if size
        .iter()
        .any(|&axis| axis < block_size + MESH_PAD_MIN + MESH_PAD_MAX)
    {
        return mesh;
    }
    if padded.is_uniform(crate::Channel::Sdf) {
        return mesh;
    }
    let sdf = |p: [i32; 3]| padded.sdf(p).unwrap_or(SDF_CLAMP);
    let solid = |p: [i32; 3]| sdf(p) < 0.0;

    // Cells touched by owned edges, including the optional overlap ring.
    let cells = block_size + MESH_PAD_MIN + 1;
    let cell_index = |c: [i32; 3]| (c[0] + cells * (c[1] + cells * c[2])) as usize;
    let mut cell_vertex = vec![u32::MAX; (cells * cells * cells) as usize];
    let surface = mesh.surfaces.entry(SMOOTH_SURFACE).or_default();

    for z in 0..cells {
        for y in 0..cells {
            for x in 0..cells {
                let values = CORNERS.map(|o| sdf([x + o[0], y + o[1], z + o[2]]));
                let inside = values.iter().filter(|&&v| v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let mut sum = [0.0f32; 3];
                let mut crossings = 0.0;
                for [a, b] in EDGES {
                    let (va, vb) = (values[a], values[b]);
                    if (va < 0.0) == (vb < 0.0) {
                        continue;
                    }
                    let t = (va / (va - vb)).clamp(0.0, 1.0);
                    for (total, (&ca, &cb)) in
                        sum.iter_mut().zip(CORNERS[a].iter().zip(&CORNERS[b]))
                    {
                        let (pa, pb) = (ca as f32, cb as f32);
                        *total += pa + (pb - pa) * t;
                    }
                    crossings += 1.0;
                }
                let local = [
                    x as f32 + sum[0] / crossings - MESH_PAD_MIN as f32,
                    y as f32 + sum[1] / crossings - MESH_PAD_MIN as f32,
                    z as f32 + sum[2] / crossings - MESH_PAD_MIN as f32,
                ];
                // Gradient from the four parallel edges per axis.
                let gx = (values[1] - values[0])
                    + (values[3] - values[2])
                    + (values[5] - values[4])
                    + (values[7] - values[6]);
                let gy = (values[2] - values[0])
                    + (values[3] - values[1])
                    + (values[6] - values[4])
                    + (values[7] - values[5]);
                let gz = (values[4] - values[0])
                    + (values[5] - values[1])
                    + (values[6] - values[2])
                    + (values[7] - values[3]);
                let length = (gx * gx + gy * gy + gz * gz).sqrt();
                let normal = if length > 1e-6 {
                    [gx / length, gy / length, gz / length]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let voxel_type = CORNERS
                    .iter()
                    .zip(values)
                    .filter(|(_, v)| *v < 0.0)
                    .map(|(o, _)| {
                        padded
                            .voxel_type([x + o[0], y + o[1], z + o[2]])
                            .unwrap_or(AIR)
                    })
                    .find(|&t| t != AIR)
                    .unwrap_or(AIR);
                cell_vertex[cell_index([x, y, z])] = surface.push_vertex(
                    local.map(|c| c * voxel_scale),
                    normal,
                    [1.0; 4],
                    voxel_type,
                );
            }
        }
    }

    // Owned edges start on padded voxels [PAD_MIN, PAD_MIN + block_size), widened by
    // one voxel on overlapping faces.
    let first = [0, 1, 2].map(|axis| MESH_PAD_MIN - i32::from(overlap[2 * axis]));
    let last = [0, 1, 2].map(|axis| MESH_PAD_MIN + block_size + i32::from(overlap[2 * axis + 1]));
    for z in first[2]..last[2] {
        for y in first[1]..last[1] {
            for x in first[0]..last[0] {
                let p = [x, y, z];
                let p_solid = solid(p);
                for axis in 0..3 {
                    let mut q = p;
                    q[axis] += 1;
                    if p_solid == solid(q) {
                        continue;
                    }
                    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
                    let around = [[-1, -1], [0, -1], [0, 0], [-1, 0]].map(|[db, dc]| {
                        let mut cell = p;
                        cell[b] += db;
                        cell[c] += dc;
                        cell_vertex[cell_index(cell)]
                    });
                    if around.contains(&u32::MAX) {
                        continue;
                    }
                    // Counter-clockwise around +axis; reverse when matter lies beyond.
                    let quad = if p_solid {
                        around
                    } else {
                        [around[3], around[2], around[1], around[0]]
                    };
                    let d02 = distance2(
                        surface.positions[quad[0] as usize],
                        surface.positions[quad[2] as usize],
                    );
                    let d13 = distance2(
                        surface.positions[quad[1] as usize],
                        surface.positions[quad[3] as usize],
                    );
                    if d02 <= d13 {
                        surface
                            .indices
                            .extend([quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]);
                    } else {
                        surface
                            .indices
                            .extend([quad[1], quad[2], quad[3], quad[1], quad[3], quad[0]]);
                    }
                }
            }
        }
    }
    compact(&mut mesh);
    mesh
}

fn keep<T: Copy + Default>(values: &mut Vec<T>, remap: &[u32], count: u32) {
    let mut kept = vec![T::default(); count as usize];
    for (old, value) in values.drain(..).enumerate() {
        if remap[old] != u32::MAX {
            kept[remap[old] as usize] = value;
        }
    }
    *values = kept;
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum()
}

/// Drops vertices no triangle references (border cells only used by neighbours).
fn compact(mesh: &mut VoxelMesh) {
    for surface in mesh.surfaces.values_mut() {
        let mut remap = vec![u32::MAX; surface.positions.len()];
        let mut next = 0u32;
        for index in &surface.indices {
            let slot = &mut remap[*index as usize];
            if *slot == u32::MAX {
                *slot = next;
                next += 1;
            }
        }
        keep(&mut surface.positions, &remap, next);
        keep(&mut surface.normals, &remap, next);
        keep(&mut surface.colors, &remap, next);
        keep(&mut surface.voxel_types, &remap, next);
        for index in &mut surface.indices {
            *index = remap[*index as usize];
        }
    }
    mesh.surfaces
        .retain(|_, surface| !surface.indices.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoxelGenerator;
    use crate::generator::{FlatGenerator, SphereGenerator};
    use extrem_math::Vec3;

    fn padded_from(generator: &impl VoxelGenerator, block: i32, origin: [i32; 3]) -> VoxelBuffer {
        let mut buffer =
            VoxelBuffer::new([(block + MESH_PAD_MIN + MESH_PAD_MAX) as u32; 3]).unwrap();
        generator.generate(origin.map(|a| a - MESH_PAD_MIN), 0, &mut buffer);
        buffer
    }

    #[test]
    fn flat_ground_gives_a_flat_upward_sheet() {
        let generator = FlatGenerator {
            height: 4.5,
            voxel_type: 3,
        };
        let mesh = mesh_smooth(&padded_from(&generator, 8, [0, 0, 0]), 8, 1.0);
        let surface = &mesh.surfaces[&SMOOTH_SURFACE];
        // 8x8 owned vertical edges, two triangles each.
        assert_eq!(surface.triangle_count(), 128);
        for (p, n) in surface.positions.iter().zip(&surface.normals) {
            assert!((p[1] - 4.5).abs() < 1e-4);
            assert!(n[1] > 0.999);
        }
        assert!(surface.voxel_types.iter().all(|&t| t == 3));
        for tri in surface.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| surface.positions[tri[i] as usize]);
            let e1 = [b[0] - a[0], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[2] - a[2]];
            // Upward normal: (e1 x e2).y = e1.z * e2.x - e1.x * e2.z > 0.
            assert!(e1[1] * e2[0] - e1[0] * e2[1] > 0.0);
        }
    }

    #[test]
    fn sphere_vertices_lie_near_the_surface() {
        let center = Vec3::new(6.3, 5.7, 6.1);
        let generator = SphereGenerator {
            center,
            radius: 3.6,
            voxel_type: 1,
        };
        let mesh = mesh_smooth(&padded_from(&generator, 12, [0, 0, 0]), 12, 1.0);
        let surface = &mesh.surfaces[&SMOOTH_SURFACE];
        assert!(surface.triangle_count() > 100);
        for (p, n) in surface.positions.iter().zip(&surface.normals) {
            let offset = Vec3::new(p[0], p[1], p[2]) - center;
            assert!((offset.length() - 3.6).abs() < 0.35, "{p:?}");
            assert!(offset.normalized().dot(Vec3::new(n[0], n[1], n[2])) > 0.8);
        }
    }

    #[test]
    fn neighbouring_blocks_share_border_vertices() {
        let generator = SphereGenerator {
            center: Vec3::new(8.0, 4.3, 4.2),
            radius: 3.1,
            voxel_type: 1,
        };
        let left = mesh_smooth(&padded_from(&generator, 8, [0, 0, 0]), 8, 1.0);
        let right = mesh_smooth(&padded_from(&generator, 8, [8, 0, 0]), 8, 1.0);
        let border = |mesh: &VoxelMesh, offset: f32| {
            let mut points: Vec<[i64; 3]> = mesh.surfaces[&SMOOTH_SURFACE]
                .positions
                .iter()
                .filter(|p| (p[0] + offset - 8.0).abs() < 0.999)
                .map(|p| {
                    [
                        ((p[0] + offset) * 1e4) as i64,
                        (p[1] * 1e4) as i64,
                        (p[2] * 1e4) as i64,
                    ]
                })
                .collect();
            points.sort_unstable();
            points
        };
        let shared_left = border(&left, 0.0);
        let shared_right = border(&right, 8.0);
        assert!(!shared_left.is_empty());
        // Every vertex of the right block in the seam cells exists on the left.
        for p in shared_right.iter().filter(|p| p[0] < 80_000) {
            assert!(
                shared_left.binary_search(p).is_ok(),
                "missing seam vertex {p:?}"
            );
        }
    }

    #[test]
    fn overlap_extends_one_voxel_past_flagged_faces() {
        let generator = FlatGenerator {
            height: 4.5,
            voxel_type: 3,
        };
        let padded = padded_from(&generator, 8, [0, 0, 0]);
        let mut overlap = [false; 6];
        overlap[1] = true; // +X
        let mesh = mesh_smooth_with_overlap(&padded, 8, 1.0, overlap);
        let surface = &mesh.surfaces[&SMOOTH_SURFACE];
        assert_eq!(surface.triangle_count(), 9 * 8 * 2);
        let max_x = surface
            .positions
            .iter()
            .map(|p| p[0])
            .fold(f32::MIN, f32::max);
        assert!(max_x > 8.4);
    }

    #[test]
    fn uniform_blocks_produce_nothing() {
        let buffer = VoxelBuffer::new([12; 3]).unwrap();
        assert!(mesh_smooth(&buffer, 8, 1.0).is_empty());
    }
}
