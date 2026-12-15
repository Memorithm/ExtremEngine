//! Viewer-driven voxel terrain.
//!
//! [`VoxelTerrain::update`] loads blocks around a viewer (from the stream when they were
//! saved, from the generator otherwise), unloads distant ones (saving edited blocks
//! first), and remeshes dirty blocks whose neighbours are all loaded. Each update does
//! a bounded amount of work, nearest blocks first, so a frame never stalls on a large
//! move.
//!
//! Conventions: voxel `v` spans world `[v, v + 1) * voxel_size` for blocky meshes and
//! distances are sampled at world `v * voxel_size` for smooth meshes.

use std::collections::HashMap;

use crate::blocky::{BlockyLibrary, mesh_blocky};
use crate::buffer::VoxelBuffer;
use crate::edit::VoxelTool;
use crate::generator::VoxelGenerator;
use crate::map::VoxelMap;
use crate::mesh::{TriangleSoup, VoxelMesh};
use crate::parallel::parallel_map;
use crate::raycast::{RayHit, raycast_blocky, raycast_sdf, sample_sdf};
use crate::smooth::mesh_smooth;
use crate::stream::VoxelStream;
use crate::{BlockPos, VoxelError, VoxelPos};
use extrem_math::Vec3;

/// Which surface extraction the terrain uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MesherKind {
    /// Cubes from the type channel and a [`BlockyLibrary`].
    Blocky,
    /// Smooth surface from the distance channel.
    Smooth,
}

/// Terrain configuration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainSettings {
    /// Block side as a power of two (2..=6).
    pub block_size_po2: u32,
    /// World units per voxel.
    pub voxel_size: f32,
    /// Horizontal load radius in blocks (Chebyshev distance).
    pub view_distance: u32,
    /// Vertical load radius in blocks.
    pub vertical_view_distance: u32,
    /// Blocks loaded or generated per update at most.
    pub max_loads_per_update: usize,
    /// Blocks meshed per update at most.
    pub max_meshes_per_update: usize,
    pub mesher: MesherKind,
    /// Threads used for generation and meshing: `0` uses every core, `1` stays on
    /// the calling thread. Results do not depend on this value.
    pub worker_threads: usize,
}

impl Default for TerrainSettings {
    fn default() -> Self {
        Self {
            block_size_po2: 4,
            voxel_size: 1.0,
            view_distance: 6,
            vertical_view_distance: 3,
            max_loads_per_update: 64,
            max_meshes_per_update: 32,
            mesher: MesherKind::Smooth,
            worker_threads: 0,
        }
    }
}

impl TerrainSettings {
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
        if self.view_distance > 64 || self.vertical_view_distance > 64 {
            return Err(VoxelError::InvalidSettings("view distance above 64 blocks"));
        }
        if self.max_loads_per_update == 0 || self.max_meshes_per_update == 0 {
            return Err(VoxelError::InvalidSettings(
                "per-update budgets must be positive",
            ));
        }
        Ok(())
    }
}

/// What changed during one update, so renderers and physics can follow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainUpdate {
    pub loaded: Vec<BlockPos>,
    pub unloaded: Vec<BlockPos>,
    /// Blocks whose mesh was replaced (possibly by an empty one, see `mesh_removed`).
    pub meshed: Vec<BlockPos>,
    /// Blocks that no longer have a mesh.
    pub mesh_removed: Vec<BlockPos>,
    /// Blocks still waiting for loading or meshing after the budget ran out.
    pub pending: usize,
    /// Stream failures. Blocks that failed to save stay loaded so no edit is lost.
    pub errors: Vec<(BlockPos, VoxelError)>,
}

/// Streamed, editable voxel terrain.
pub struct VoxelTerrain<G> {
    settings: TerrainSettings,
    map: VoxelMap,
    generator: G,
    library: BlockyLibrary,
    stream: Option<Box<dyn VoxelStream>>,
    meshes: HashMap<BlockPos, VoxelMesh>,
}

impl<G: VoxelGenerator> VoxelTerrain<G> {
    pub fn new(settings: TerrainSettings, generator: G) -> Result<Self, VoxelError> {
        settings.validate()?;
        Ok(Self {
            map: VoxelMap::new(settings.block_size_po2)?,
            settings,
            generator,
            library: BlockyLibrary::new(),
            stream: None,
            meshes: HashMap::new(),
        })
    }

    /// Uses a block library for blocky meshing and solidity queries.
    pub fn with_library(mut self, library: BlockyLibrary) -> Self {
        self.library = library;
        self
    }

    /// Persists edited blocks to a stream and reloads them from it.
    pub fn with_stream(mut self, stream: Box<dyn VoxelStream>) -> Self {
        self.stream = Some(stream);
        self
    }

    pub fn settings(&self) -> &TerrainSettings {
        &self.settings
    }

    pub fn library(&self) -> &BlockyLibrary {
        &self.library
    }

    pub fn map(&self) -> &VoxelMap {
        &self.map
    }

    /// Direct map access. Writes mark blocks dirty for the next update.
    pub fn map_mut(&mut self) -> &mut VoxelMap {
        &mut self.map
    }

    /// Editing tool working in voxel coordinates (see [`Self::world_to_voxel`]).
    pub fn tool(&mut self) -> VoxelTool<'_> {
        VoxelTool::new(&mut self.map)
    }

    /// Current mesh of a block, in block-local world units.
    pub fn mesh(&self, block: BlockPos) -> Option<&VoxelMesh> {
        self.meshes.get(&block)
    }

    /// Blocks that currently have a mesh.
    pub fn meshed_blocks(&self) -> impl Iterator<Item = (BlockPos, &VoxelMesh)> {
        self.meshes.iter().map(|(pos, mesh)| (*pos, mesh))
    }

    /// World position of a block's minimum corner; add it to mesh positions.
    pub fn block_world_origin(&self, block: BlockPos) -> [f32; 3] {
        self.map
            .block_origin(block)
            .map(|v| v as f32 * self.settings.voxel_size)
    }

    /// Converts a world position to continuous voxel space.
    pub fn world_to_voxel(&self, world: Vec3) -> Vec3 {
        world * (1.0 / self.settings.voxel_size)
    }

    /// Voxel containing a world position.
    pub fn voxel_at(&self, world: Vec3) -> VoxelPos {
        let v = self.world_to_voxel(world);
        [v.x.floor() as i32, v.y.floor() as i32, v.z.floor() as i32]
    }

    fn viewer_block(&self, viewer: Vec3) -> BlockPos {
        self.map.voxel_to_block(self.voxel_at(viewer))
    }

    fn in_range(&self, center: BlockPos, block: BlockPos, margin: i32) -> bool {
        let h = self.settings.view_distance as i32 + margin;
        let v = self.settings.vertical_view_distance as i32 + margin;
        (block[0] - center[0]).abs() <= h
            && (block[2] - center[2]).abs() <= h
            && (block[1] - center[1]).abs() <= v
    }

    /// Loads, unloads and remeshes around `viewer` (world units) within the budgets.
    pub fn update(&mut self, viewer: Vec3) -> TerrainUpdate {
        let mut report = TerrainUpdate::default();
        if !viewer.is_finite() {
            report.errors.push(([0; 3], VoxelError::NonFinite));
            return report;
        }
        let center = self.viewer_block(viewer);

        // Unload with one block of hysteresis so a viewer on a border does not thrash.
        let mut leaving: Vec<BlockPos> = self
            .map
            .block_positions()
            .filter(|&b| !self.in_range(center, b, 1))
            .collect();
        leaving.sort_unstable();
        for block in leaving {
            if self.map.is_modified(block) {
                let saved = match (self.stream.as_mut(), self.map.block(block)) {
                    (Some(stream), Some(voxels)) => stream.save_block(0, block, voxels),
                    _ => Ok(()),
                };
                if let Err(error) = saved {
                    report.errors.push((block, error));
                    continue;
                }
            }
            self.map.remove_block(block);
            report.unloaded.push(block);
            if self.meshes.remove(&block).is_some() {
                report.mesh_removed.push(block);
            }
        }

        // Load nearest missing blocks first.
        let h = self.settings.view_distance as i32;
        let v = self.settings.vertical_view_distance as i32;
        let mut wanted = Vec::new();
        for dz in -h..=h {
            for dy in -v..=v {
                for dx in -h..=h {
                    let block = [center[0] + dx, center[1] + dy, center[2] + dz];
                    if !self.map.has_block(block) {
                        wanted.push((dx * dx + dy * dy + dz * dz, block));
                    }
                }
            }
        }
        wanted.sort_unstable();
        report.pending += wanted
            .len()
            .saturating_sub(self.settings.max_loads_per_update);
        let batch: Vec<BlockPos> = wanted
            .into_iter()
            .take(self.settings.max_loads_per_update)
            .map(|(_, block)| block)
            .collect();
        self.load_blocks(&batch, &mut report);

        // Mesh dirty blocks whose whole neighbourhood is available.
        let mut ready: Vec<(i32, BlockPos)> = self
            .map
            .dirty_blocks()
            .filter(|&b| self.neighbourhood_loaded(b))
            .map(|b| {
                let d = [b[0] - center[0], b[1] - center[1], b[2] - center[2]];
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], b)
            })
            .collect();
        ready.sort_unstable();
        report.pending += ready
            .len()
            .saturating_sub(self.settings.max_meshes_per_update);
        let batch: Vec<BlockPos> = ready
            .into_iter()
            .take(self.settings.max_meshes_per_update)
            .map(|(_, block)| block)
            .collect();
        let (map, library, settings) = (&self.map, &self.library, &self.settings);
        let built = parallel_map(&batch, settings.worker_threads, |&block| {
            build_mesh(map, library, settings, block)
        });
        for (block, mesh) in batch.into_iter().zip(built) {
            self.map.clear_dirty(block);
            let mesh = match mesh {
                Ok(mesh) => mesh,
                Err(error) => {
                    report.errors.push((block, error));
                    continue;
                }
            };
            report.meshed.push(block);
            if mesh.is_empty() {
                if self.meshes.remove(&block).is_some() {
                    report.mesh_removed.push(block);
                }
            } else {
                self.meshes.insert(block, mesh);
            }
        }
        report
    }

    /// Reads saved blocks first, then generates the rest in parallel.
    fn load_blocks(&mut self, batch: &[BlockPos], report: &mut TerrainUpdate) {
        let side = self.map.block_size() as u32;
        let mut to_generate = Vec::new();
        for &block in batch {
            let saved = match self.stream.as_mut() {
                Some(stream) => stream.load_block(0, block),
                None => Ok(None),
            };
            match saved {
                Ok(Some(voxels)) if voxels.size() == [side; 3] => {
                    match self.map.insert_block(block, voxels) {
                        Ok(()) => report.loaded.push(block),
                        Err(error) => report.errors.push((block, error)),
                    }
                }
                Ok(Some(_)) => report.errors.push((block, VoxelError::SizeMismatch)),
                Ok(None) => to_generate.push(block),
                Err(error) => report.errors.push((block, error)),
            }
        }
        let (map, generator) = (&self.map, &self.generator);
        let generated = parallel_map(&to_generate, self.settings.worker_threads, |&block| {
            let mut voxels = VoxelBuffer::new([side; 3])?;
            generator.generate(map.block_origin(block), 0, &mut voxels);
            Ok::<_, VoxelError>(voxels)
        });
        for (block, voxels) in to_generate.into_iter().zip(generated) {
            match voxels.and_then(|voxels| self.map.insert_block(block, voxels)) {
                Ok(()) => report.loaded.push(block),
                Err(error) => report.errors.push((block, error)),
            }
        }
    }

    fn neighbourhood_loaded(&self, block: BlockPos) -> bool {
        (-1..=1).all(|dz| {
            (-1..=1).all(|dy| {
                (-1..=1).all(|dx| {
                    self.map
                        .has_block([block[0] + dx, block[1] + dy, block[2] + dz])
                })
            })
        })
    }

    /// Saves every edited block that is still loaded.
    pub fn save_modified(&mut self) -> Result<usize, VoxelError> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(0);
        };
        let mut blocks: Vec<BlockPos> = self
            .map
            .block_positions()
            .filter(|&b| self.map.is_modified(b))
            .collect();
        blocks.sort_unstable();
        for &block in &blocks {
            if let Some(voxels) = self.map.block(block) {
                stream.save_block(0, block, voxels)?;
            }
        }
        Ok(blocks.len())
    }

    /// Mesh triangles of every meshed block overlapping the world box, in world units.
    /// Navigation and collision builders consume this without knowing about voxels.
    pub fn collect_triangles(&self, min: Vec3, max: Vec3) -> TriangleSoup {
        let mut soup = TriangleSoup::default();
        let block_world = self.map.block_size() as f32 * self.settings.voxel_size;
        let mut blocks: Vec<&BlockPos> = self
            .meshes
            .keys()
            .filter(|b| {
                let o = self.block_world_origin(**b);
                o[0] <= max.x
                    && o[1] <= max.y
                    && o[2] <= max.z
                    && o[0] + block_world >= min.x
                    && o[1] + block_world >= min.y
                    && o[2] + block_world >= min.z
            })
            .collect();
        blocks.sort_unstable();
        for block in blocks {
            self.meshes[block].append_to(self.block_world_origin(*block), &mut soup);
        }
        soup
    }

    /// Whether matter occupies a world position, or `None` when it is not loaded.
    pub fn is_solid(&self, world: Vec3) -> Option<bool> {
        match self.settings.mesher {
            MesherKind::Blocky => Some(
                self.library
                    .is_solid(self.map.voxel_type(self.voxel_at(world))?),
            ),
            MesherKind::Smooth => Some(sample_sdf(&self.map, self.world_to_voxel(world))? < 0.0),
        }
    }

    /// Casts a ray in world units. The hit's `distance` and `point` are in world units.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        let scale = self.settings.voxel_size;
        let o = self.world_to_voxel(origin);
        let range = max_distance / scale;
        let mut hit = match self.settings.mesher {
            MesherKind::Blocky => {
                raycast_blocky(&self.map, o, direction, range, |t| self.library.is_solid(t))
            }
            MesherKind::Smooth => raycast_sdf(&self.map, o, direction, range),
        }?;
        hit.distance *= scale;
        hit.point *= scale;
        Some(hit)
    }
}

fn build_mesh(
    map: &VoxelMap,
    library: &BlockyLibrary,
    settings: &TerrainSettings,
    block: BlockPos,
) -> Result<VoxelMesh, VoxelError> {
    let padded = map.padded_block(block)?;
    let size = map.block_size();
    Ok(match settings.mesher {
        MesherKind::Blocky => mesh_blocky(&padded, size, library, settings.voxel_size),
        MesherKind::Smooth => mesh_smooth(&padded, size, settings.voxel_size),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocky::BlockyModel;
    use crate::edit::EditMode;
    use crate::generator::{FlatGenerator, NoiseHeightmapGenerator, Strata};
    use crate::noise::Fractal;
    use crate::stream::MemoryStream;

    fn settings(mesher: MesherKind) -> TerrainSettings {
        TerrainSettings {
            block_size_po2: 3,
            view_distance: 2,
            vertical_view_distance: 1,
            max_loads_per_update: 1000,
            max_meshes_per_update: 1000,
            mesher,
            ..TerrainSettings::default()
        }
    }

    #[test]
    fn rejects_bad_settings() {
        let flat = FlatGenerator {
            height: 0.0,
            voxel_type: 1,
        };
        let mut bad = settings(MesherKind::Smooth);
        bad.voxel_size = 0.0;
        assert!(VoxelTerrain::new(bad, flat).is_err());
        bad = settings(MesherKind::Smooth);
        bad.max_meshes_per_update = 0;
        assert!(VoxelTerrain::new(bad, flat).is_err());
    }

    #[test]
    fn loads_meshes_and_unloads_around_the_viewer() {
        let generator = FlatGenerator {
            height: 3.5,
            voxel_type: 1,
        };
        let mut terrain = VoxelTerrain::new(settings(MesherKind::Smooth), generator).unwrap();
        let first = terrain.update(Vec3::new(1.0, 2.0, 1.0));
        assert_eq!(first.loaded.len(), 5 * 3 * 5);
        assert!(first.errors.is_empty());
        // Only the inner 3x1x3 blocks have a full neighbourhood; the ground crosses y=0.
        assert_eq!(terrain.meshed_blocks().count(), 9);
        let soup = terrain.collect_triangles(
            Vec3::new(-100.0, -100.0, -100.0),
            Vec3::new(100.0, 100.0, 100.0),
        );
        assert_eq!(soup.triangle_count(), 9 * 8 * 8 * 2);
        assert!(soup.positions.iter().all(|p| (p[1] - 3.5).abs() < 1e-4));
        assert_eq!(terrain.is_solid(Vec3::new(0.5, 1.0, 0.5)), Some(true));
        assert_eq!(terrain.is_solid(Vec3::new(0.5, 6.0, 0.5)), Some(false));

        // Moving far away unloads everything and drops the old meshes.
        let moved = terrain.update(Vec3::new(400.0, 2.0, 0.0));
        assert_eq!(moved.unloaded.len(), 75);
        assert_eq!(moved.mesh_removed.len(), 9);
        assert!(terrain.mesh([0, 0, 0]).is_none());
    }

    #[test]
    fn worker_count_does_not_change_results() {
        let generator = NoiseHeightmapGenerator {
            noise: Fractal {
                seed: 11,
                ..Fractal::default()
            },
            base_height: 4.0,
            amplitude: 3.0,
            strata: Strata::single(1),
        };
        let run = |workers: usize| {
            let mut s = settings(MesherKind::Smooth);
            s.worker_threads = workers;
            let mut terrain = VoxelTerrain::new(s, generator).unwrap();
            let report = terrain.update(Vec3::ZERO);
            let soup = terrain
                .collect_triangles(Vec3::new(-99.0, -99.0, -99.0), Vec3::new(99.0, 99.0, 99.0));
            (report, soup)
        };
        assert_eq!(run(1), run(4));
    }

    #[test]
    fn file_stream_keeps_edits_between_sessions() {
        let root =
            std::env::temp_dir().join(format!("extrem_voxel_terrain_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let flat = FlatGenerator {
            height: 3.5,
            voxel_type: 1,
        };
        {
            let stream = crate::stream::FileStream::new(&root).unwrap();
            let mut terrain = VoxelTerrain::new(settings(MesherKind::Smooth), flat)
                .unwrap()
                .with_stream(Box::new(stream));
            terrain.update(Vec3::ZERO);
            terrain
                .tool()
                .sphere(Vec3::new(1.0, 3.0, 1.0), 2.0, EditMode::Remove);
            assert!(terrain.save_modified().unwrap() > 0);
        }
        let stream = crate::stream::FileStream::new(&root).unwrap();
        let mut terrain = VoxelTerrain::new(settings(MesherKind::Smooth), flat)
            .unwrap()
            .with_stream(Box::new(stream));
        terrain.update(Vec3::ZERO);
        assert!(terrain.map().sdf([1, 2, 1]).unwrap() > 0.0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn budgets_spread_work_over_updates() {
        let generator = FlatGenerator {
            height: 3.5,
            voxel_type: 1,
        };
        let mut limited = settings(MesherKind::Smooth);
        limited.max_loads_per_update = 10;
        let mut terrain = VoxelTerrain::new(limited, generator).unwrap();
        let first = terrain.update(Vec3::ZERO);
        assert_eq!(first.loaded.len(), 10);
        assert!(first.pending >= 65);
        assert_eq!(first.loaded[0], [0, 0, 0]);
        let mut updates = 1;
        while !terrain.update(Vec3::ZERO).loaded.is_empty() {
            updates += 1;
        }
        assert_eq!(updates, 8);
        assert_eq!(terrain.meshed_blocks().count(), 9);
    }

    #[test]
    fn edits_survive_unloading_through_the_stream() {
        let generator = NoiseHeightmapGenerator {
            noise: Fractal {
                seed: 7,
                ..Fractal::default()
            },
            base_height: 4.0,
            amplitude: 2.0,
            strata: Strata::single(1),
        };
        let mut terrain = VoxelTerrain::new(settings(MesherKind::Smooth), generator)
            .unwrap()
            .with_stream(Box::new(MemoryStream::new()));
        terrain.update(Vec3::ZERO);
        let report = terrain
            .tool()
            .sphere(Vec3::new(2.0, 3.0, 2.0), 2.5, EditMode::Remove);
        assert!(report.changed > 0);
        let edited = terrain.map().sdf([2, 3, 2]).unwrap();
        assert!(edited > 0.0);
        let remesh = terrain.update(Vec3::ZERO);
        assert!(remesh.meshed.contains(&[0, 0, 0]));

        terrain.update(Vec3::new(1000.0, 0.0, 0.0));
        assert!(!terrain.map().has_block([0, 0, 0]));
        terrain.update(Vec3::ZERO);
        assert_eq!(terrain.map().sdf([2, 3, 2]), Some(edited));
    }

    #[test]
    fn blocky_terrain_raycasts_and_reports_solidity() {
        let mut library = BlockyLibrary::new();
        let dirt = library
            .add(BlockyModel::cube("dirt", 0, [0.5, 0.4, 0.3, 1.0]))
            .unwrap();
        let generator = FlatGenerator {
            height: 4.0,
            voxel_type: dirt,
        };
        let mut s = settings(MesherKind::Blocky);
        s.voxel_size = 0.5;
        let mut terrain = VoxelTerrain::new(s, generator)
            .unwrap()
            .with_library(library);
        terrain.update(Vec3::ZERO);
        // Voxels 0..=3 are dirt: the top lies at voxel 4, world 2.0.
        assert_eq!(terrain.is_solid(Vec3::new(0.1, 1.9, 0.1)), Some(true));
        assert_eq!(terrain.is_solid(Vec3::new(0.1, 2.1, 0.1)), Some(false));
        let hit = terrain
            .raycast(Vec3::new(0.3, 6.0, 0.3), Vec3::new(0.0, -1.0, 0.0), 20.0)
            .expect("hit");
        assert!((hit.point.y - 2.0).abs() < 1e-4);
        assert_eq!(hit.voxel[1], 3);
        let soup = terrain.collect_triangles(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 3.0, 1.0));
        assert!(soup.triangle_count() > 0);
        assert!(
            soup.triangles()
                .all(|tri| tri.iter().all(|p| p[1] <= 2.0 + 1e-4))
        );
    }
}
