//! Levels of detail for large voxel worlds.
//!
//! Level `l` stores blocks of the same voxel count whose voxels are `2^l` world voxels
//! wide, so a block at level `l` covers `2^l` times more space per axis. Around the
//! viewer, an octree is refined from the coarsest level: a node splits into its eight
//! children while the viewer is closer to it than `split_ratio` times its size. The
//! leaves partition the loaded space exactly; each is meshed at its own level.
//!
//! Smooth leaves next to a leaf of another level are meshed with minimal-edge
//! ownership across the level change (see [`crate::seam`]): border vertices are shared
//! exactly, so levels join without cracks or overlap. While a region changes level, the previous meshes stay visible until every leaf
//! replacing them is meshed.
//!
//! Edits are applied at level 0 and propagated to coarser levels by decimation, so
//! distant views reflect them; every edited level is saved through the stream.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::blocky::{BlockyLibrary, mesh_blocky};
use crate::buffer::VoxelBuffer;
use crate::edit::{EditMode, EditReport, VoxelTool};
use crate::generator::VoxelGenerator;
use crate::map::VoxelMap;
use crate::mesh::{TriangleSoup, VoxelMesh};
use crate::parallel::parallel_map;
use crate::raycast::{RayHit, raycast_blocky, raycast_sdf, sample_sdf};
use crate::seam::{SeamContext, mesh_leaf_with_seams};
use crate::smooth::mesh_smooth;
use crate::stream::VoxelStream;
use crate::terrain::MesherKind;
use crate::{BlockPos, SDF_CLAMP, VoxelError, VoxelPos};
use extrem_math::Vec3;

/// A block at a level of detail.
pub type LodKey = (u8, BlockPos);

/// Most levels a terrain may use.
pub const MAX_LODS: u8 = 10;

/// Configuration of a [`VoxelLodTerrain`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodSettings {
    /// Block side as a power of two (2..=6), identical at every level.
    pub block_size_po2: u32,
    /// World units per level-0 voxel.
    pub voxel_size: f32,
    /// Number of levels, 1..=[`MAX_LODS`].
    pub lod_count: u8,
    /// Horizontal radius, in coarsest-level blocks, of the octree roots.
    pub root_view_distance: u32,
    /// Vertical radius, in coarsest-level blocks, of the octree roots.
    pub root_vertical_view_distance: u32,
    /// A node splits while the viewer is closer to it than this many node sizes.
    pub split_ratio: f32,
    pub max_loads_per_update: usize,
    pub max_meshes_per_update: usize,
    pub mesher: MesherKind,
    /// Threads used for generation and meshing: `0` uses every core, `1` stays on
    /// the calling thread. Results do not depend on this value.
    pub worker_threads: usize,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self {
            block_size_po2: 4,
            voxel_size: 1.0,
            lod_count: 4,
            root_view_distance: 2,
            root_vertical_view_distance: 1,
            split_ratio: 1.5,
            max_loads_per_update: 64,
            max_meshes_per_update: 32,
            mesher: MesherKind::Smooth,
            worker_threads: 0,
        }
    }
}

impl LodSettings {
    fn validate(&self) -> Result<(), VoxelError> {
        if !(2..=6).contains(&self.block_size_po2) {
            return Err(VoxelError::InvalidBlockSize(
                1u32.checked_shl(self.block_size_po2).unwrap_or(0),
            ));
        }
        if !(self.voxel_size.is_finite() && self.voxel_size > 0.0) {
            return Err(VoxelError::InvalidSettings(
                "voxel_size must be positive and finite",
            ));
        }
        if !(1..=MAX_LODS).contains(&self.lod_count) {
            return Err(VoxelError::InvalidSettings("lod_count must be in 1..=10"));
        }
        if self.root_view_distance > 16 || self.root_vertical_view_distance > 16 {
            return Err(VoxelError::InvalidSettings(
                "root view distance above 16 blocks",
            ));
        }
        if !(self.split_ratio.is_finite() && (0.5..=8.0).contains(&self.split_ratio)) {
            return Err(VoxelError::InvalidSettings(
                "split_ratio must be in 0.5..=8",
            ));
        }
        if self.max_loads_per_update == 0 || self.max_meshes_per_update == 0 {
            return Err(VoxelError::InvalidSettings(
                "per-update budgets must be positive",
            ));
        }
        Ok(())
    }
}

/// What changed during one update.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodUpdate {
    pub loaded: Vec<LodKey>,
    pub unloaded: Vec<LodKey>,
    /// Keys whose mesh was replaced (possibly by nothing, see `mesh_removed`).
    pub meshed: Vec<LodKey>,
    /// Keys that no longer have a mesh.
    pub mesh_removed: Vec<LodKey>,
    /// Loads and meshes left for later updates.
    pub pending: usize,
    pub errors: Vec<(LodKey, VoxelError)>,
}

/// Level of the leaves around a leaf, per neighbour direction: 0 when the same-level
/// block is a leaf, `k + 1` when a coarser leaf of level `k` covers it, `u8::MAX` when
/// finer leaves (or nothing) cover it.
pub type NeighbourSignature = [u8; 26];

struct LodMesh {
    mesh: VoxelMesh,
    seam: bool,
}

/// Streamed, editable voxel terrain with octree levels of detail.
pub struct VoxelLodTerrain<G> {
    settings: LodSettings,
    maps: Vec<VoxelMap>,
    generator: G,
    library: BlockyLibrary,
    stream: Option<Box<dyn VoxelStream>>,
    leaves: BTreeSet<LodKey>,
    /// Leaves meshed with their current neighbour signature, empty or not.
    ready: HashMap<LodKey, NeighbourSignature>,
    meshes: HashMap<LodKey, LodMesh>,
}

impl<G: VoxelGenerator> VoxelLodTerrain<G> {
    pub fn new(settings: LodSettings, generator: G) -> Result<Self, VoxelError> {
        settings.validate()?;
        let maps = (0..settings.lod_count)
            .map(|_| VoxelMap::new(settings.block_size_po2))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            settings,
            maps,
            generator,
            library: BlockyLibrary::new(),
            stream: None,
            leaves: BTreeSet::new(),
            ready: HashMap::new(),
            meshes: HashMap::new(),
        })
    }

    pub fn with_library(mut self, library: BlockyLibrary) -> Self {
        self.library = library;
        self
    }

    pub fn with_stream(mut self, stream: Box<dyn VoxelStream>) -> Self {
        self.stream = Some(stream);
        self
    }

    pub fn library(&self) -> &BlockyLibrary {
        &self.library
    }

    pub fn settings(&self) -> &LodSettings {
        &self.settings
    }

    /// Voxels of one level. Level 0 is the editable full-resolution data.
    pub fn map(&self, lod: u8) -> Option<&VoxelMap> {
        self.maps.get(usize::from(lod))
    }

    /// Current octree leaves.
    pub fn leaves(&self) -> impl Iterator<Item = LodKey> + '_ {
        self.leaves.iter().copied()
    }

    /// Meshes to draw now: ready leaves plus older meshes still covering leaves that are
    /// not meshed yet. Positions are local to [`Self::block_world_origin`].
    pub fn visible_meshes(&self) -> impl Iterator<Item = (LodKey, &VoxelMesh)> {
        self.meshes.iter().map(|(key, entry)| (*key, &entry.mesh))
    }

    fn block_side(&self, lod: u8) -> i64 {
        (1i64 << self.settings.block_size_po2) << lod
    }

    /// World position of a block's minimum corner.
    pub fn block_world_origin(&self, key: LodKey) -> [f32; 3] {
        let side = self.block_side(key.0);
        key.1
            .map(|b| (i64::from(b) * side) as f32 * self.settings.voxel_size)
    }

    fn block_bounds(&self, key: LodKey) -> ([i64; 3], [i64; 3]) {
        let side = self.block_side(key.0);
        let min = key.1.map(|b| i64::from(b) * side);
        (min, min.map(|m| m + side))
    }

    /// Octree leaves around a viewer given in level-0 voxel space.
    pub fn compute_leaves(&self, viewer: Vec3) -> BTreeSet<LodKey> {
        let top = self.settings.lod_count - 1;
        let side = self.block_side(top) as f32;
        let center = [viewer.x, viewer.y, viewer.z].map(|c| (c / side).floor() as i32);
        let h = self.settings.root_view_distance as i32;
        let v = self.settings.root_vertical_view_distance as i32;
        let mut leaves = BTreeSet::new();
        for dz in -h..=h {
            for dy in -v..=v {
                for dx in -h..=h {
                    self.refine(
                        (top, [center[0] + dx, center[1] + dy, center[2] + dz]),
                        viewer,
                        &mut leaves,
                    );
                }
            }
        }
        leaves
    }

    fn refine(&self, key: LodKey, viewer: Vec3, leaves: &mut BTreeSet<LodKey>) {
        let (lod, block) = key;
        if lod == 0 {
            leaves.insert(key);
            return;
        }
        let (min, max) = self.block_bounds(key);
        let p = [viewer.x, viewer.y, viewer.z];
        let distance = (0..3)
            .map(|axis| {
                let d = (min[axis] as f32 - p[axis])
                    .max(p[axis] - max[axis] as f32)
                    .max(0.0);
                d * d
            })
            .sum::<f32>()
            .sqrt();
        if distance >= self.settings.split_ratio * self.block_side(lod) as f32 {
            leaves.insert(key);
            return;
        }
        for octant in 0..8 {
            let child = [0, 1, 2].map(|axis| block[axis] * 2 + ((octant >> axis) & 1));
            self.refine((lod - 1, child), viewer, leaves);
        }
    }

    /// Refines the octree, streams blocks and meshes leaves around `viewer` (world).
    pub fn update(&mut self, viewer: Vec3) -> LodUpdate {
        let mut report = LodUpdate::default();
        if !viewer.is_finite() {
            report.errors.push(((0, [0; 3]), VoxelError::NonFinite));
            return report;
        }
        let viewer_voxel = viewer * (1.0 / self.settings.voxel_size);
        self.leaves = self.compute_leaves(viewer_voxel);

        // Every leaf needs its 3x3x3 neighbourhood for padding.
        let mut needed: HashSet<LodKey> = HashSet::new();
        for &(lod, b) in &self.leaves {
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        needed.insert((lod, [b[0] + dx, b[1] + dy, b[2] + dz]));
                    }
                }
            }
        }

        self.unload_unneeded(&needed, &mut report);

        let distance_to = |this: &Self, key: LodKey| {
            let (min, max) = this.block_bounds(key);
            let p = [viewer_voxel.x, viewer_voxel.y, viewer_voxel.z];
            (0..3)
                .map(|axis| {
                    let c = (min[axis] + max[axis]) as f32 * 0.5 - p[axis];
                    c * c
                })
                .sum::<f32>()
        };
        let mut missing: Vec<(f32, LodKey)> = needed
            .iter()
            .filter(|(lod, b)| !self.maps[usize::from(*lod)].has_block(*b))
            .map(|&key| (distance_to(self, key), key))
            .collect();
        missing.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        report.pending += missing
            .len()
            .saturating_sub(self.settings.max_loads_per_update);
        let batch: Vec<LodKey> = missing
            .into_iter()
            .take(self.settings.max_loads_per_update)
            .map(|(_, key)| key)
            .collect();
        self.load_blocks(&batch, &mut report);

        // Mesh leaves that are new, dirty or whose neighbour levels changed.
        let dirty: HashSet<LodKey> = self
            .maps
            .iter()
            .enumerate()
            .flat_map(|(lod, map)| map.dirty_blocks().map(move |b| (lod as u8, b)))
            .collect();
        let mut candidates: Vec<(f32, LodKey, NeighbourSignature)> = Vec::new();
        for &key in &self.leaves {
            let signature = self.neighbour_signature(key);
            let stale = dirty.contains(&key) || self.ready.get(&key) != Some(&signature);
            if stale && self.seam_inputs_loaded(key, &signature) {
                candidates.push((distance_to(self, key), key, signature));
            }
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        report.pending += candidates
            .len()
            .saturating_sub(self.settings.max_meshes_per_update);
        let batch: Vec<(LodKey, NeighbourSignature)> = candidates
            .into_iter()
            .take(self.settings.max_meshes_per_update)
            .map(|(_, key, signature)| (key, signature))
            .collect();
        let (maps, library, settings, leaves) =
            (&self.maps, &self.library, &self.settings, &self.leaves);
        let built = parallel_map(&batch, settings.worker_threads, |&(key, signature)| {
            build_mesh(maps, library, settings, leaves, key, &signature)
        });
        for ((key, signature), mesh) in batch.into_iter().zip(built) {
            self.maps[usize::from(key.0)].clear_dirty(key.1);
            match mesh {
                Ok(mesh) => {
                    report.meshed.push(key);
                    self.ready.insert(key, signature);
                    if mesh.is_empty() {
                        if self.meshes.remove(&key).is_some() {
                            report.mesh_removed.push(key);
                        }
                    } else {
                        let seam = needs_seams(self.settings.mesher, &signature);
                        self.meshes.insert(key, LodMesh { mesh, seam });
                    }
                }
                Err(error) => report.errors.push((key, error)),
            }
        }

        self.retire_replaced_meshes(&mut report);
        report
    }

    fn unload_unneeded(&mut self, needed: &HashSet<LodKey>, report: &mut LodUpdate) {
        for lod in 0..self.settings.lod_count {
            let map = &self.maps[usize::from(lod)];
            let mut leaving: Vec<BlockPos> = map
                .block_positions()
                .filter(|b| !needed.contains(&(lod, *b)))
                .collect();
            leaving.sort_unstable();
            for block in leaving {
                let map = &self.maps[usize::from(lod)];
                if map.is_modified(block) {
                    let saved = match (self.stream.as_mut(), map.block(block)) {
                        (Some(stream), Some(voxels)) => stream.save_block(lod, block, voxels),
                        _ => Ok(()),
                    };
                    if let Err(error) = saved {
                        report.errors.push(((lod, block), error));
                        continue;
                    }
                }
                self.maps[usize::from(lod)].remove_block(block);
                report.unloaded.push((lod, block));
            }
        }
    }

    /// Drops meshes that are no longer leaves once every leaf overlapping them is ready.
    fn retire_replaced_meshes(&mut self, report: &mut LodUpdate) {
        self.ready.retain(|key, _| self.leaves.contains(key));
        let stale: Vec<LodKey> = self
            .meshes
            .keys()
            .filter(|key| !self.leaves.contains(key))
            .copied()
            .collect();
        let mut retired = Vec::new();
        for key in stale {
            let (min, max) = self.block_bounds(key);
            let still_needed = self.leaves.iter().any(|&leaf| {
                let (lmin, lmax) = self.block_bounds(leaf);
                let overlaps = (0..3).all(|axis| lmin[axis] < max[axis] && min[axis] < lmax[axis]);
                overlaps && !self.ready.contains_key(&leaf)
            });
            if !still_needed {
                retired.push(key);
            }
        }
        retired.sort_unstable();
        for key in retired {
            self.meshes.remove(&key);
            report.mesh_removed.push(key);
        }
    }

    /// Levels of the leaves around `key` (see [`NeighbourSignature`]).
    pub fn neighbour_signature(&self, (lod, b): LodKey) -> NeighbourSignature {
        let mut signature = [u8::MAX; 26];
        let mut slot = 0;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if (dx, dy, dz) == (0, 0, 0) {
                        continue;
                    }
                    let n = [b[0] + dx, b[1] + dy, b[2] + dz];
                    signature[slot] = if self.leaves.contains(&(lod, n)) {
                        0
                    } else {
                        (lod + 1..self.settings.lod_count)
                            .find(|&k| self.leaves.contains(&(k, n.map(|v| v >> (k - lod)))))
                            .map_or(u8::MAX, |k| k + 1)
                    };
                    slot += 1;
                }
            }
        }
        signature
    }

    /// True when the leaf and every coarser leaf it borrows cells from are loaded.
    fn seam_inputs_loaded(&self, (lod, b): LodKey, signature: &NeighbourSignature) -> bool {
        if !self.neighbourhood_loaded((lod, b)) {
            return false;
        }
        let mut slot = 0;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if (dx, dy, dz) == (0, 0, 0) {
                        continue;
                    }
                    let entry = signature[slot];
                    slot += 1;
                    if entry == 0 || entry == u8::MAX {
                        continue;
                    }
                    let k = entry - 1;
                    let n = [b[0] + dx, b[1] + dy, b[2] + dz].map(|v| v >> (k - lod));
                    if !self.neighbourhood_loaded((k, n)) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// True when a visible mesh was built with cross-level seams.
    pub fn has_seam(&self, key: LodKey) -> Option<bool> {
        self.meshes.get(&key).map(|entry| entry.seam)
    }

    fn neighbourhood_loaded(&self, (lod, b): LodKey) -> bool {
        let map = &self.maps[usize::from(lod)];
        (-1..=1).all(|dz| {
            (-1..=1).all(|dy| (-1..=1).all(|dx| map.has_block([b[0] + dx, b[1] + dy, b[2] + dz])))
        })
    }

    /// Reads saved blocks first, then generates the rest in parallel.
    fn load_blocks(&mut self, batch: &[LodKey], report: &mut LodUpdate) {
        let side = 1u32 << self.settings.block_size_po2;
        let mut to_generate = Vec::new();
        for &(lod, block) in batch {
            let saved = match self.stream.as_mut() {
                Some(stream) => stream.load_block(lod, block),
                None => Ok(None),
            };
            match saved {
                Ok(Some(voxels)) if voxels.size() == [side; 3] => {
                    match self.maps[usize::from(lod)].insert_block(block, voxels) {
                        Ok(()) => report.loaded.push((lod, block)),
                        Err(error) => report.errors.push(((lod, block), error)),
                    }
                }
                Ok(Some(_)) => report.errors.push(((lod, block), VoxelError::SizeMismatch)),
                Ok(None) => to_generate.push((lod, block)),
                Err(error) => report.errors.push(((lod, block), error)),
            }
        }
        let origins: Vec<(LodKey, Option<VoxelPos>)> = to_generate
            .iter()
            .map(|&key| {
                let origin = self.block_bounds(key).0;
                let origin = [0, 1, 2].map(|axis| i32::try_from(origin[axis]).ok());
                (
                    key,
                    origin
                        .iter()
                        .all(Option::is_some)
                        .then(|| origin.map(|v| v.unwrap_or(0))),
                )
            })
            .collect();
        let generator = &self.generator;
        let generated = parallel_map(
            &origins,
            self.settings.worker_threads,
            |&((lod, _), origin)| {
                let origin = origin.ok_or(VoxelError::OutOfBounds)?;
                let mut voxels = VoxelBuffer::new([side; 3])?;
                generator.generate(origin, lod, &mut voxels);
                Ok::<_, VoxelError>(voxels)
            },
        );
        for ((key, _), voxels) in origins.into_iter().zip(generated) {
            match voxels
                .and_then(|voxels| self.maps[usize::from(key.0)].insert_block(key.1, voxels))
            {
                Ok(()) => report.loaded.push(key),
                Err(error) => report.errors.push((key, error)),
            }
        }
    }

    /// Applies a sphere edit (world units) at level 0 and propagates it to every level.
    pub fn edit_sphere(&mut self, center: Vec3, radius: f32, mode: EditMode) -> EditReport {
        let scale = 1.0 / self.settings.voxel_size;
        let (c, r) = (center * scale, radius * scale);
        let report = VoxelTool::new(&mut self.maps[0]).sphere(c, r, mode);
        let reach = r + SDF_CLAMP + 1.0;
        let min = [c.x - reach, c.y - reach, c.z - reach].map(|v| v.floor() as i32);
        let max = [c.x + reach, c.y + reach, c.z + reach].map(|v| v.ceil() as i32);
        self.propagate(min, max);
        report
    }

    /// Applies a box edit over level-0 voxels `min..=max` and propagates it.
    pub fn edit_box(&mut self, min: VoxelPos, max: VoxelPos, mode: EditMode) -> EditReport {
        let report = VoxelTool::new(&mut self.maps[0]).aabb(min, max, mode);
        let pad = SDF_CLAMP as i32 + 1;
        self.propagate(min.map(|v| v - pad), max.map(|v| v + pad));
        report
    }

    /// Rebuilds coarser levels from finer ones over a level-0 voxel box by keeping every
    /// second voxel. Only voxels loaded at both levels change.
    fn propagate(&mut self, min: VoxelPos, max: VoxelPos) {
        for lod in 1..usize::from(self.settings.lod_count) {
            let lo = min.map(|v| v >> lod);
            let hi = max.map(|v| v >> lod);
            let (finer, coarser) = self.maps.split_at_mut(lod);
            let finer = &finer[lod - 1];
            let coarser = &mut coarser[0];
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        let src = [x * 2, y * 2, z * 2];
                        let (Some(t), Some(d)) = (finer.voxel_type(src), finer.sdf(src)) else {
                            continue;
                        };
                        let d = (d * 0.5).clamp(-SDF_CLAMP, SDF_CLAMP);
                        let pos = [x, y, z];
                        if coarser.voxel_type(pos).is_some_and(|old| old != t)
                            || coarser.sdf(pos).is_some_and(|old| old != d)
                        {
                            // Loaded and finite: the write cannot fail.
                            let _ = coarser.set_voxel(pos, t, d);
                        }
                    }
                }
            }
        }
    }

    /// Saves every edited block of every level.
    pub fn save_modified(&mut self) -> Result<usize, VoxelError> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(0);
        };
        let mut count = 0;
        for (lod, map) in self.maps.iter().enumerate() {
            let mut blocks: Vec<BlockPos> = map
                .block_positions()
                .filter(|&b| map.is_modified(b))
                .collect();
            blocks.sort_unstable();
            for block in blocks {
                if let Some(voxels) = map.block(block) {
                    stream.save_block(lod as u8, block, voxels)?;
                    count += 1;
                }
            }
        }
        Ok(count)
    }

    /// Triangles, in world units, of visible meshes up to `max_lod` overlapping the
    /// world box. Use `max_lod = 0` for navigation and collision near the viewer.
    pub fn collect_triangles(&self, min: Vec3, max: Vec3, max_lod: u8) -> TriangleSoup {
        let mut keys: Vec<LodKey> = self
            .meshes
            .keys()
            .filter(|key| key.0 <= max_lod && self.leaves.contains(key))
            .filter(|&&key| {
                let o = self.block_world_origin(key);
                let side = self.block_side(key.0) as f32 * self.settings.voxel_size;
                o[0] <= max.x
                    && o[1] <= max.y
                    && o[2] <= max.z
                    && o[0] + side >= min.x
                    && o[1] + side >= min.y
                    && o[2] + side >= min.z
            })
            .copied()
            .collect();
        keys.sort_unstable();
        let mut soup = TriangleSoup::default();
        for key in keys {
            self.meshes[&key]
                .mesh
                .append_to(self.block_world_origin(key), &mut soup);
        }
        soup
    }

    /// Solidity from level-0 data, or `None` when not loaded there.
    pub fn is_solid(&self, world: Vec3) -> Option<bool> {
        let v = world * (1.0 / self.settings.voxel_size);
        match self.settings.mesher {
            MesherKind::Blocky => {
                let pos = [v.x.floor() as i32, v.y.floor() as i32, v.z.floor() as i32];
                Some(self.library.is_solid(self.maps[0].voxel_type(pos)?))
            }
            MesherKind::Smooth => Some(sample_sdf(&self.maps[0], v)? < 0.0),
        }
    }

    /// Ray query against level-0 data, in world units.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        let scale = self.settings.voxel_size;
        let o = origin * (1.0 / scale);
        let range = max_distance / scale;
        let mut hit = match self.settings.mesher {
            MesherKind::Blocky => raycast_blocky(&self.maps[0], o, direction, range, |t| {
                self.library.is_solid(t)
            }),
            MesherKind::Smooth => raycast_sdf(&self.maps[0], o, direction, range),
        }?;
        hit.distance *= scale;
        hit.point *= scale;
        Some(hit)
    }
}

fn needs_seams(mesher: MesherKind, signature: &NeighbourSignature) -> bool {
    mesher == MesherKind::Smooth && signature.iter().any(|&entry| entry != 0)
}

fn build_mesh(
    maps: &[VoxelMap],
    library: &BlockyLibrary,
    settings: &LodSettings,
    leaves: &BTreeSet<LodKey>,
    (lod, block): LodKey,
    signature: &NeighbourSignature,
) -> Result<VoxelMesh, VoxelError> {
    if needs_seams(settings.mesher, signature) {
        let context = SeamContext {
            maps,
            leaves,
            block_size_po2: settings.block_size_po2,
            voxel_size: settings.voxel_size,
        };
        return Ok(mesh_leaf_with_seams(&context, (lod, block)));
    }
    let map = &maps[usize::from(lod)];
    let padded = map.padded_block(block)?;
    let scale = settings.voxel_size * (1u32 << lod) as f32;
    Ok(match settings.mesher {
        MesherKind::Blocky => mesh_blocky(&padded, map.block_size(), library, scale),
        MesherKind::Smooth => mesh_smooth(&padded, map.block_size(), scale),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::FlatGenerator;
    use crate::stream::MemoryStream;

    fn settings() -> LodSettings {
        LodSettings {
            block_size_po2: 3,
            lod_count: 3,
            root_view_distance: 1,
            root_vertical_view_distance: 1,
            split_ratio: 1.0,
            max_loads_per_update: 100_000,
            max_meshes_per_update: 100_000,
            ..LodSettings::default()
        }
    }

    fn flat() -> FlatGenerator {
        FlatGenerator {
            height: 3.5,
            voxel_type: 1,
        }
    }

    #[test]
    fn rejects_bad_settings() {
        for change in [
            |s: &mut LodSettings| s.lod_count = 0,
            |s: &mut LodSettings| s.lod_count = 11,
            |s: &mut LodSettings| s.split_ratio = f32::NAN,
            |s: &mut LodSettings| s.root_view_distance = 17,
        ] {
            let mut s = settings();
            change(&mut s);
            assert!(VoxelLodTerrain::new(s, flat()).is_err());
        }
    }

    #[test]
    fn leaves_partition_the_root_region() {
        let terrain = VoxelLodTerrain::new(settings(), flat()).unwrap();
        let viewer = Vec3::new(3.0, 2.0, 5.0);
        let leaves = terrain.compute_leaves(viewer);
        let volume: i64 = leaves
            .iter()
            .map(|&key| {
                let (min, max) = terrain.block_bounds(key);
                (0..3).map(|a| max[a] - min[a]).product::<i64>()
            })
            .sum();
        let root_side = terrain.block_side(2);
        assert_eq!(volume, 27 * root_side * root_side * root_side);
        // Finest level at the viewer, coarsest at the far corner.
        let level_at = |p: [i64; 3]| {
            let containing: Vec<_> = leaves
                .iter()
                .filter(|&&key| {
                    let (min, max) = terrain.block_bounds(key);
                    (0..3).all(|a| min[a] <= p[a] && p[a] < max[a])
                })
                .collect();
            assert_eq!(
                containing.len(),
                1,
                "point {p:?} covered {} times",
                containing.len()
            );
            containing[0].0
        };
        assert_eq!(level_at([3, 2, 5]), 0);
        assert!(leaves.iter().any(|key| key.0 == 2));
        assert!(level_at([-root_side + 1, -root_side + 1, 2 * root_side - 1]) > 0);
        for i in 0..200 {
            let p = [(i * 37) % 96 - 32, (i * 53) % 96 - 32, (i * 71) % 96 - 32];
            level_at(p);
        }
    }

    #[test]
    fn meshes_every_level_with_seams_at_level_changes() {
        let mut terrain = VoxelLodTerrain::new(settings(), flat()).unwrap();
        let report = terrain.update(Vec3::new(3.0, 2.0, 5.0));
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let levels: BTreeSet<u8> = terrain.visible_meshes().map(|(key, _)| key.0).collect();
        assert_eq!(levels, BTreeSet::from([0, 1, 2]));
        for (key, mesh) in terrain.visible_meshes() {
            let origin = terrain.block_world_origin(key);
            for surface in mesh.surfaces.values() {
                for p in &surface.positions {
                    // Flat ground: every level lands within one of its voxels of y = 3.5.
                    let tolerance = (1u32 << key.0) as f32;
                    assert!((p[1] + origin[1] - 3.5).abs() <= tolerance, "{key:?} {p:?}");
                }
            }
        }
        assert!(
            terrain
                .visible_meshes()
                .any(|(key, _)| terrain.has_seam(key) == Some(true))
        );
        assert!(
            terrain
                .collect_triangles(Vec3::new(-8.0, -8.0, -8.0), Vec3::new(16.0, 16.0, 16.0), 0)
                .triangle_count()
                > 0
        );
    }

    /// Undirected edges used by exactly one triangle, and edges used by more than two.
    fn open_and_overused_edges<G: VoxelGenerator>(
        terrain: &VoxelLodTerrain<G>,
    ) -> (Vec<[[i64; 3]; 2]>, usize) {
        let mut edges: HashMap<[[i64; 3]; 2], usize> = HashMap::new();
        for (key, mesh) in terrain.visible_meshes() {
            let origin = terrain.block_world_origin(key);
            for surface in mesh.surfaces.values() {
                let world = |i: u32| {
                    let p = surface.positions[i as usize];
                    [0, 1, 2].map(|a| ((p[a] + origin[a]) * 1000.0).round() as i64)
                };
                for tri in surface.indices.chunks_exact(3) {
                    for e in 0..3 {
                        let (a, b) = (world(tri[e]), world(tri[(e + 1) % 3]));
                        if a != b {
                            *edges
                                .entry(if a < b { [a, b] } else { [b, a] })
                                .or_default() += 1;
                        }
                    }
                }
            }
        }
        let open = edges
            .iter()
            .filter(|(_, n)| **n == 1)
            .map(|(e, _)| *e)
            .collect();
        let overused = edges.values().filter(|n| **n > 2).count();
        (open, overused)
    }

    #[test]
    fn level_changes_are_watertight() {
        for viewer in [Vec3::new(3.0, 2.0, 5.0), Vec3::new(-11.0, 3.0, 20.0)] {
            let mut terrain = VoxelLodTerrain::new(settings(), flat()).unwrap();
            terrain.update(viewer);
            let levels: BTreeSet<u8> = terrain.visible_meshes().map(|(key, _)| key.0).collect();
            assert!(levels.len() >= 2);
            let (open, overused) = open_and_overused_edges(&terrain);
            assert_eq!(overused, 0);
            // Only the outer rim of the loaded region may be open.
            let side = terrain.block_side(2);
            let center = [viewer.x, viewer.z].map(|c| (c / side as f32).floor() as i64);
            let lo = center.map(|c| (c - 1) * side * 1000);
            let hi = center.map(|c| (c + 2) * side * 1000);
            let margin = 6_000;
            for edge in &open {
                let near_rim = edge.iter().any(|p| {
                    (p[0] - lo[0]).abs() < margin
                        || (p[0] - hi[0]).abs() < margin
                        || (p[2] - lo[1]).abs() < margin
                        || (p[2] - hi[1]).abs() < margin
                });
                assert!(near_rim, "crack inside the terrain at {edge:?}");
            }
        }
    }

    #[test]
    fn rolling_terrain_is_watertight_across_levels() {
        let generator = crate::generator::NoiseHeightmapGenerator {
            noise: crate::noise::Fractal {
                seed: 3,
                frequency: 1.0 / 24.0,
                ..crate::noise::Fractal::default()
            },
            base_height: 2.0,
            amplitude: 6.0,
            strata: crate::generator::Strata::single(1),
        };
        let mut terrain = VoxelLodTerrain::new(settings(), generator).unwrap();
        let viewer = Vec3::new(5.0, 2.0, 7.0);
        terrain.update(viewer);
        // Surfaces passing exactly through samples can share an edge between more than
        // two triangles in uniform meshing too; only open edges reveal cracks here.
        let (open, _) = open_and_overused_edges(&terrain);
        let side = terrain.block_side(2);
        let lo = -side * 1000;
        let hi = 2 * side * 1000;
        let interior_edges: Vec<_> = open
            .iter()
            .filter(|edge| {
                edge.iter().all(|p| {
                    (p[0] - lo).abs() > 6_000
                        && (p[0] - hi).abs() > 6_000
                        && (p[2] - lo).abs() > 6_000
                        && (p[2] - hi).abs() > 6_000
                })
            })
            .collect();
        assert!(
            interior_edges.is_empty(),
            "open edges inside the terrain: {interior_edges:?}"
        );
    }

    #[test]
    fn moving_keeps_old_meshes_until_replacements_are_ready() {
        let mut s = settings();
        s.max_meshes_per_update = 1;
        let mut terrain = VoxelLodTerrain::new(s, flat()).unwrap();
        while terrain.update(Vec3::new(3.0, 2.0, 5.0)).pending > 0 {}
        let before = terrain.visible_meshes().count();
        assert!(before > 0);
        // Moving far: the new leaves are not meshed yet, the old view stays.
        let report = terrain.update(Vec3::new(3.0 + 64.0, 2.0, 5.0));
        assert!(report.pending > 0);
        assert!(terrain.visible_meshes().count() > 0);
        let mut guard = 0;
        while terrain.update(Vec3::new(3.0 + 64.0, 2.0, 5.0)).pending > 0 {
            guard += 1;
            assert!(guard < 10_000);
        }
        for (key, _) in terrain.visible_meshes() {
            assert!(terrain.leaves.contains(&key), "stale mesh {key:?} kept");
        }
    }

    #[test]
    fn edits_reach_coarse_levels_and_persist() {
        let mut terrain = VoxelLodTerrain::new(settings(), flat())
            .unwrap()
            .with_stream(Box::new(MemoryStream::new()));
        let viewer = Vec3::new(3.0, 2.0, 5.0);
        terrain.update(viewer);
        let report = terrain.edit_sphere(Vec3::new(4.0, 3.0, 4.0), 4.0, EditMode::Remove);
        assert!(report.changed > 0);
        assert!(terrain.map(0).unwrap().sdf([4, 2, 4]).unwrap() > 0.0);
        assert!(terrain.map(1).unwrap().sdf([2, 1, 2]).unwrap() > 0.0);
        assert!(terrain.map(2).unwrap().voxel_type([1, 0, 1]) == Some(crate::AIR));
        let remesh = terrain.update(viewer);
        assert!(!remesh.meshed.is_empty());
        assert_eq!(terrain.is_solid(Vec3::new(4.0, 2.0, 4.0)), Some(false));
        assert_eq!(terrain.is_solid(Vec3::new(10.0, 1.0, 10.0)), Some(true));

        terrain.update(Vec3::new(5000.0, 2.0, 5.0));
        assert!(!terrain.map(0).unwrap().has_block([0, 0, 0]));
        terrain.update(viewer);
        assert!(terrain.map(0).unwrap().sdf([4, 2, 4]).unwrap() > 0.0);
        assert!(terrain.map(1).unwrap().sdf([2, 1, 2]).unwrap() > 0.0);
        let hit = terrain
            .raycast(Vec3::new(4.0, 12.0, 4.0), Vec3::new(0.0, -1.0, 0.0), 30.0)
            .unwrap();
        assert!(hit.point.y < 1.0);
    }
}
