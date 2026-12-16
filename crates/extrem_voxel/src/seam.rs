//! Crack-free meshing of a level-of-detail leaf next to leaves of other levels.
//!
//! Every cell (cube between eight voxel samples) belongs to the leaf containing its
//! centre and is evaluated at that leaf's level. A surface quad is emitted for each
//! *minimal* sign-changing voxel edge: an edge at level `l` whose four surrounding cells
//! all lie in leaves of level `l` or coarser, and at least one at level `l`. It belongs
//! to the leaf holding its start voxel when that leaf is at level `l`, as in uniform
//! meshing, and otherwise to the leaf of its first level-`l` cell. Edges with
//! a surrounding cell in a finer leaf are left to that finer leaf, whose own edges reach
//! the same surface at higher resolution. When some of the four cells fall in one
//! coarser cell, the quad collapses to a triangle.
//!
//! Each referenced cell vertex is computed by every leaf that uses it from one shared
//! field (see `Field`), so neighbouring leaves share border vertices exactly (up to the float
//! rounding of their different local origins) and join without cracks or overlap. A
//! coarse cell that does not see a sign change that finer samples see contributes no
//! vertex; the polygon needing it is dropped, which can leave a hole smaller than one
//! coarse voxel around features thinner than the coarse sampling.

use std::collections::{BTreeSet, HashMap};

use crate::lod::LodKey;
use crate::map::VoxelMap;
use crate::mesh::VoxelMesh;
use crate::smooth::SMOOTH_SURFACE;
use crate::{AIR, VoxelPos};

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

/// Read-only view of the level-of-detail state needed for seam meshing.
pub(crate) struct SeamContext<'a> {
    pub maps: &'a [VoxelMap],
    pub leaves: &'a BTreeSet<LodKey>,
    pub block_size_po2: u32,
    pub voxel_size: f32,
}

impl SeamContext<'_> {
    /// Leaf containing a point given in half level-0 voxels.
    pub(crate) fn leaf_at(&self, half: [i64; 3]) -> Option<LodKey> {
        for lod in 0..self.maps.len() as u8 {
            let side = 2i64 << (self.block_size_po2 + u32::from(lod));
            let block = half.map(|v| v.div_euclid(side));
            let block = [
                i32::try_from(block[0]).ok()?,
                i32::try_from(block[1]).ok()?,
                i32::try_from(block[2]).ok()?,
            ];
            if self.leaves.contains(&(lod, block)) {
                return Some((lod, block));
            }
        }
        None
    }
}

struct CellVertex {
    /// Level-0 voxel units.
    position: [f64; 3],
    normal: [f32; 3],
    voxel_type: u16,
}

/// The single distance field every leaf meshes against near level changes.
///
/// A lattice point takes its value from the coarsest leaf touching it, interpolated
/// trilinearly in that leaf's level, in level-0 voxel units. Points shared by leaves of
/// different levels therefore read the same value whichever leaf asks, and finer
/// samples on a coarse leaf's faces follow the coarse field, so a fine edge there can
/// only change sign where the coarse cell sees a change too.
struct Field<'a, 'b> {
    ctx: &'a SeamContext<'b>,
    cache: HashMap<(u8, VoxelPos), Option<f32>>,
}

impl Field<'_, '_> {
    fn value(&mut self, lod: u8, voxel: VoxelPos) -> Option<f32> {
        if let Some(value) = self.cache.get(&(lod, voxel)) {
            return *value;
        }
        let value = self.compute(lod, voxel);
        self.cache.insert((lod, voxel), value);
        value
    }

    fn compute(&self, lod: u8, voxel: VoxelPos) -> Option<f32> {
        // Point in half level-0 voxels; probe the eight cells around it.
        let half = voxel.map(|v| (2 * i64::from(v)) << lod);
        let mut level = None;
        for octant in 0..8 {
            let probe =
                [0, 1, 2].map(|axis| half[axis] + if (octant >> axis) & 1 == 1 { 1 } else { -1 });
            if let Some((k, _)) = self.ctx.leaf_at(probe) {
                level = Some(level.map_or(k, |current: u8| current.max(k)));
            }
        }
        let k = level.unwrap_or(lod).max(lod);
        let map = self.ctx.maps.get(usize::from(k))?;
        let scale = f64::from(1u32 << k);
        if k == lod {
            return map.sdf(voxel).map(|v| v * scale as f32);
        }
        // Trilinear interpolation in level k.
        let shift = u32::from(k - lod);
        let base = voxel.map(|v| v >> shift);
        let step = f64::from(1u32 << shift);
        let frac = [0, 1, 2].map(|axis| f64::from(voxel[axis] - (base[axis] << shift)) / step);
        let mut total = 0.0f64;
        for offset in CORNERS.iter() {
            let weight: f64 = (0..3)
                .map(|axis| {
                    if offset[axis] == 1 {
                        frac[axis]
                    } else {
                        1.0 - frac[axis]
                    }
                })
                .product();
            if weight == 0.0 {
                continue;
            }
            let sample = map.sdf([
                base[0] + offset[0],
                base[1] + offset[1],
                base[2] + offset[2],
            ])?;
            total += weight * f64::from(sample);
        }
        Some((total * scale) as f32)
    }
}

fn cell_vertex(field: &mut Field<'_, '_>, lod: u8, cell: VoxelPos) -> Option<CellVertex> {
    let mut values = [0.0f32; 8];
    for (value, offset) in values.iter_mut().zip(CORNERS) {
        *value = field.value(
            lod,
            [
                cell[0] + offset[0],
                cell[1] + offset[1],
                cell[2] + offset[2],
            ],
        )?;
    }
    let inside = values.iter().filter(|&&v| v < 0.0).count();
    if inside == 0 || inside == 8 {
        return None;
    }
    let mut sum = [0.0f32; 3];
    let mut crossings = 0.0f32;
    for [a, b] in EDGES {
        let (va, vb) = (values[a], values[b]);
        if (va < 0.0) == (vb < 0.0) {
            continue;
        }
        let t = (va / (va - vb)).clamp(0.0, 1.0);
        for (total, (&ca, &cb)) in sum.iter_mut().zip(CORNERS[a].iter().zip(&CORNERS[b])) {
            let (pa, pb) = (ca as f32, cb as f32);
            *total += pa + (pb - pa) * t;
        }
        crossings += 1.0;
    }
    let scale = f64::from(1u32 << lod);
    let position =
        [0, 1, 2].map(|axis| (f64::from(cell[axis]) + f64::from(sum[axis] / crossings)) * scale);
    let v = values;
    let gx = (v[1] - v[0]) + (v[3] - v[2]) + (v[5] - v[4]) + (v[7] - v[6]);
    let gy = (v[2] - v[0]) + (v[3] - v[1]) + (v[6] - v[4]) + (v[7] - v[5]);
    let gz = (v[4] - v[0]) + (v[5] - v[1]) + (v[6] - v[2]) + (v[7] - v[3]);
    let length = (gx * gx + gy * gy + gz * gz).sqrt();
    let normal = if length > 1e-6 {
        [gx / length, gy / length, gz / length]
    } else {
        [0.0, 1.0, 0.0]
    };
    let map = &field.ctx.maps[usize::from(lod)];
    let voxel_type = CORNERS
        .iter()
        .zip(values)
        .filter(|(_, value)| *value < 0.0)
        .filter_map(|(o, _)| map.voxel_type([cell[0] + o[0], cell[1] + o[1], cell[2] + o[2]]))
        .find(|&t| t != AIR)
        .unwrap_or(AIR);
    Some(CellVertex {
        position,
        normal,
        voxel_type,
    })
}

/// Meshes leaf `key` with minimal-edge ownership across level changes. Positions are
/// local to the leaf's world origin.
pub(crate) fn mesh_leaf_with_seams(ctx: &SeamContext<'_>, key: LodKey) -> VoxelMesh {
    let (lod, block) = key;
    let mut mesh = VoxelMesh::default();
    if ctx.maps.get(usize::from(lod)).is_none() {
        return mesh;
    }
    let size = 1i32 << ctx.block_size_po2;
    let first = block.map(|b| b * size);
    let origin0 = first.map(|v| f64::from(v) * f64::from(1u32 << lod));
    let mut vertices: HashMap<(u8, VoxelPos), Option<u32>> = HashMap::new();
    let surface = mesh.surfaces.entry(SMOOTH_SURFACE).or_default();
    let mut field = Field {
        ctx,
        cache: HashMap::new(),
    };

    // Edges owned by this leaf start within one voxel of its range.
    for z in first[2] - 1..=first[2] + size {
        for y in first[1] - 1..=first[1] + size {
            for x in first[0] - 1..=first[0] + size {
                let v = [x, y, z];
                let Some(v_solid) = field.value(lod, v).map(|value| value < 0.0) else {
                    continue;
                };
                for axis in 0..3 {
                    let mut q = v;
                    q[axis] += 1;
                    match field.value(lod, q).map(|value| value < 0.0) {
                        Some(q_solid) if q_solid != v_solid => {}
                        _ => continue,
                    }
                    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
                    let mut cells = [(0u8, [0i32; 3], (0u8, [0i32; 3])); 4];
                    let mut valid = true;
                    for (slot, [db, dc]) in
                        cells.iter_mut().zip([[-1, -1], [0, -1], [0, 0], [-1, 0]])
                    {
                        let mut cell = v;
                        cell[b] += db;
                        cell[c] += dc;
                        // Cell centre in half level-0 voxels.
                        let half = cell.map(|c| (2 * i64::from(c) + 1) << lod);
                        let Some(leaf) = ctx.leaf_at(half) else {
                            valid = false;
                            break;
                        };
                        let shift = u32::from(leaf.0) + 1;
                        let index = half.map(|h| (h >> shift) as i32);
                        *slot = (leaf.0, index, leaf);
                    }
                    if !valid || cells.iter().any(|cell| cell.0 < lod) {
                        continue;
                    }
                    // The edge belongs to the leaf holding its start voxel when that leaf is
                    // at this level (as in uniform meshing), otherwise to the first cell's
                    // leaf at this level.
                    let start_leaf = (lod, v.map(|c| c >> ctx.block_size_po2));
                    let owner = if ctx.leaves.contains(&start_leaf) {
                        Some(start_leaf)
                    } else {
                        cells.iter().find(|cell| cell.0 == lod).map(|cell| cell.2)
                    };
                    if !cells.iter().any(|cell| cell.0 == lod) || owner != Some(key) {
                        continue;
                    }
                    let mut ring: Vec<u32> = Vec::with_capacity(4);
                    let mut missing = false;
                    let mut seen: Vec<(u8, VoxelPos)> = Vec::with_capacity(4);
                    for &(level, index, _) in &cells {
                        if seen.last() == Some(&(level, index))
                            || (seen.len() == 3 && seen[0] == (level, index))
                        {
                            continue;
                        }
                        seen.push((level, index));
                        let slot = match vertices.get(&(level, index)) {
                            Some(slot) => *slot,
                            None => {
                                let slot = cell_vertex(&mut field, level, index).map(|vertex| {
                                    let local = [0, 1, 2].map(|axis| {
                                        ((vertex.position[axis] - origin0[axis])
                                            * f64::from(ctx.voxel_size))
                                            as f32
                                    });
                                    surface.push_vertex(
                                        local,
                                        vertex.normal,
                                        [1.0; 4],
                                        vertex.voxel_type,
                                    )
                                });
                                vertices.insert((level, index), slot);
                                slot
                            }
                        };
                        match slot {
                            Some(index) => ring.push(index),
                            None => missing = true,
                        }
                    }
                    if missing {
                        continue;
                    }
                    if ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
                        ring.pop();
                    }
                    if !v_solid {
                        ring.reverse();
                    }
                    match ring.len() {
                        3 => surface.indices.extend([ring[0], ring[1], ring[2]]),
                        4 => {
                            let p = |i: usize| surface.positions[ring[i] as usize];
                            let d = |a: [f32; 3], b: [f32; 3]| {
                                (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>()
                            };
                            if d(p(0), p(2)) <= d(p(1), p(3)) {
                                surface
                                    .indices
                                    .extend([ring[0], ring[1], ring[2], ring[0], ring[2], ring[3]]);
                            } else {
                                surface
                                    .indices
                                    .extend([ring[1], ring[2], ring[3], ring[1], ring[3], ring[0]]);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    mesh.surfaces
        .retain(|_, surface| !surface.indices.is_empty());
    mesh
}
