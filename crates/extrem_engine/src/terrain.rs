//! Terrain drawing through the existing world-mesh path.
//!
//! [`TerrainRenderer`] selects level-of-detail patches around the camera,
//! builds one [`MeshData`] per patch and keeps one [`MeshInstance`] entity
//! per visible patch in the [`World`]. The regular [`crate::MeshExtractor`]
//! then draws them like any other mesh, so terrain shares lighting,
//! materials, shadows and the GPU budget with the rest of the scene.
//!
//! [`InstanceRenderer`] does the same for painted instances (vegetation,
//! rocks, props), streaming the cells near the camera under an entity
//! budget.
//!
//! Patch meshes are cached and rebuilt only when the camera changes the
//! selection or when an edit reaches the vertices they read (their own,
//! their far edge and the one-stride margin used for normals). Region
//! revisions are the first, cheap check; the terrain's change log then
//! narrows a changed region down to the rectangles a brush touched.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use extrem_ecs::{Entity, World, WorldError};
use extrem_gpu::{MeshData, MeshError, MeshVertex};
use extrem_math::{Quat, Transform, Vec3};
use extrem_terrain::{
    InstanceCell, InstanceLayer, Instancer, LodSettings, RegionCoord, Terrain, TerrainError,
    TerrainPalette, TerrainPatch, VertexRect,
};

use crate::MeshInstance;

/// Marks entities owned by a [`TerrainRenderer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainPatchTag(pub TerrainPatch);

/// Failure while updating terrain draw entities.
#[derive(Debug)]
pub enum TerrainRenderError {
    Terrain(TerrainError),
    Mesh(MeshError),
    World(WorldError),
}

impl fmt::Display for TerrainRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Terrain(error) => write!(f, "terrain: {error}"),
            Self::Mesh(error) => write!(f, "terrain mesh: {error:?}"),
            Self::World(error) => write!(f, "terrain entities: {error:?}"),
        }
    }
}

impl std::error::Error for TerrainRenderError {}

impl From<TerrainError> for TerrainRenderError {
    fn from(error: TerrainError) -> Self {
        Self::Terrain(error)
    }
}

impl From<MeshError> for TerrainRenderError {
    fn from(error: MeshError) -> Self {
        Self::Mesh(error)
    }
}

impl From<WorldError> for TerrainRenderError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

/// What one [`TerrainRenderer::sync`] call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainRenderStats {
    /// Patches selected for the camera.
    pub patches: usize,
    /// Selected patches that produced triangles and have an entity.
    pub drawn: usize,
    /// Patch meshes built this call (cache misses).
    pub rebuilt: usize,
    /// Patch entities removed because they left the selection.
    pub despawned: usize,
}

type Dependencies = Vec<(RegionCoord, Option<u64>)>;

struct CachedPatch {
    dependencies: Dependencies,
    mesh: Option<Arc<MeshData>>,
    entity: Option<Entity>,
}

/// Keeps terrain patch entities in sync with a camera and a [`Terrain`].
pub struct TerrainRenderer {
    pub settings: LodSettings,
    pub palette: TerrainPalette,
    /// Depth of the crack-hiding skirts, in world units.
    pub skirt_depth: f32,
    /// Shininess given to terrain instances.
    pub shininess: f32,
    cache: HashMap<TerrainPatch, CachedPatch>,
    /// Terrain revision at the end of the last successful sync; `None`
    /// forces a full dependency check.
    synced_revision: Option<u64>,
}

impl Default for TerrainRenderer {
    fn default() -> Self {
        Self::new(LodSettings::default(), TerrainPalette::default())
    }
}

impl TerrainRenderer {
    pub fn new(settings: LodSettings, palette: TerrainPalette) -> Self {
        Self {
            settings,
            palette,
            skirt_depth: 2.0,
            shininess: 0.0,
            cache: HashMap::new(),
            synced_revision: None,
        }
    }

    /// Drops every cached mesh so the next sync rebuilds all patches, for
    /// example after changing the palette.
    pub fn invalidate(&mut self) {
        for cached in self.cache.values_mut() {
            cached.dependencies.clear();
        }
        self.synced_revision = None;
    }

    /// Updates patch entities for a camera at `camera`.
    ///
    /// On error, entities already updated stay valid and the next call
    /// retries the rest.
    pub fn sync(
        &mut self,
        world: &mut World,
        terrain: &Terrain,
        camera: Vec3,
    ) -> Result<TerrainRenderStats, TerrainRenderError> {
        let patches = terrain.select_patches(camera, &self.settings)?;
        let mut stats = TerrainRenderStats {
            patches: patches.len(),
            ..TerrainRenderStats::default()
        };

        // Retire patches that left the selection.
        let keep: HashSet<TerrainPatch> = patches.iter().copied().collect();
        let stale: Vec<TerrainPatch> = self
            .cache
            .keys()
            .filter(|patch| !keep.contains(patch))
            .copied()
            .collect();
        for patch in stale {
            if let Some(cached) = self.cache.remove(&patch) {
                if let Some(entity) = cached.entity {
                    if world.contains(entity) {
                        world.despawn(entity)?;
                    }
                    stats.despawned += 1;
                }
            }
        }

        // Vertex rectangles edited since the last sync. A patch whose
        // regions changed is still fresh when none of them reaches the
        // vertices its mesh reads.
        let changes = self
            .synced_revision
            .and_then(|revision| terrain.changes_since(revision));

        for patch in patches {
            let dependencies = dependencies(terrain, &patch);
            let fresh = match self.cache.get_mut(&patch) {
                Some(cached) if cached.dependencies == dependencies => true,
                Some(cached) if !cached.dependencies.is_empty() => {
                    let untouched = changes.as_ref().is_some_and(|changes| {
                        let read = read_rect(&patch);
                        !changes.iter().any(|rect| rect.intersects(&read))
                    });
                    if untouched {
                        cached.dependencies = dependencies.clone();
                    }
                    untouched
                }
                _ => false,
            };
            if !fresh {
                let mesh = self.build_mesh(terrain, &patch)?;
                stats.rebuilt += 1;
                let entity = self.cache.get(&patch).and_then(|cached| cached.entity);
                let entity = self.place(world, entity, patch, mesh.as_ref())?;
                self.cache.insert(
                    patch,
                    CachedPatch {
                        dependencies,
                        mesh,
                        entity,
                    },
                );
            } else if let Some(cached) = self.cache.get_mut(&patch) {
                // Entities removed by someone else are recreated.
                if cached.entity.is_some_and(|entity| !world.contains(entity)) {
                    let mesh = cached.mesh.clone();
                    cached.entity = None;
                    let entity = Self::spawn_patch(world, patch, mesh.as_ref(), self.shininess)?;
                    if let Some(cached) = self.cache.get_mut(&patch) {
                        cached.entity = entity;
                    }
                }
            }
            if self
                .cache
                .get(&patch)
                .is_some_and(|cached| cached.entity.is_some())
            {
                stats.drawn += 1;
            }
        }
        self.synced_revision = Some(terrain.revision());
        Ok(stats)
    }

    /// Removes every patch entity and empties the cache.
    pub fn clear(&mut self, world: &mut World) -> Result<(), TerrainRenderError> {
        for (_, cached) in self.cache.drain() {
            if let Some(entity) = cached.entity {
                if world.contains(entity) {
                    world.despawn(entity)?;
                }
            }
        }
        Ok(())
    }

    fn build_mesh(
        &self,
        terrain: &Terrain,
        patch: &TerrainPatch,
    ) -> Result<Option<Arc<MeshData>>, TerrainRenderError> {
        let mesh = terrain.build_patch_mesh(patch, &self.palette, self.skirt_depth)?;
        if mesh.is_empty() {
            return Ok(None);
        }
        let vertices = mesh
            .positions
            .iter()
            .zip(&mesh.colors)
            .map(|(&position, &color)| MeshVertex { position, color })
            .collect();
        Ok(Some(MeshData::new_with_normals(
            vertices,
            mesh.normals,
            mesh.indices,
        )?))
    }

    fn place(
        &self,
        world: &mut World,
        entity: Option<Entity>,
        patch: TerrainPatch,
        mesh: Option<&Arc<MeshData>>,
    ) -> Result<Option<Entity>, TerrainRenderError> {
        match (entity, mesh) {
            (Some(entity), Some(mesh)) if world.contains(entity) => {
                if let Some(instance) = world.get_mut::<MeshInstance>(entity) {
                    instance.geometry = Arc::clone(mesh);
                    return Ok(Some(entity));
                }
                world.despawn(entity)?;
                Self::spawn_patch(world, patch, Some(mesh), self.shininess)
            }
            (Some(entity), _) => {
                if world.contains(entity) {
                    world.despawn(entity)?;
                }
                Self::spawn_patch(world, patch, mesh, self.shininess)
            }
            (None, _) => Self::spawn_patch(world, patch, mesh, self.shininess),
        }
    }

    fn spawn_patch(
        world: &mut World,
        patch: TerrainPatch,
        mesh: Option<&Arc<MeshData>>,
        shininess: f32,
    ) -> Result<Option<Entity>, TerrainRenderError> {
        let Some(mesh) = mesh else {
            return Ok(None);
        };
        let entity = world.try_spawn(TerrainPatchTag(patch))?;
        world.insert(
            entity,
            MeshInstance {
                geometry: Arc::clone(mesh),
                color: [1.0; 4],
                shininess,
            },
        )?;
        world.insert(entity, Transform::IDENTITY)?;
        Ok(Some(entity))
    }
}

/// Vertices the patch mesh reads: the patch itself, its far edge and the
/// one-stride margin used for normals.
fn read_rect(patch: &TerrainPatch) -> VertexRect {
    let stride = i64::from(patch.stride);
    VertexRect::new(
        (patch.origin.0 - stride, patch.origin.1 - stride),
        (
            patch.origin.0 + patch.span() + stride,
            patch.origin.1 + patch.span() + stride,
        ),
    )
}

/// Revisions of every region overlapped by [`read_rect`].
fn dependencies(terrain: &Terrain, patch: &TerrainPatch) -> Dependencies {
    let size = i64::from(terrain.config().region_size());
    let read = read_rect(patch);
    let ((x0, z0), (x1, z1)) = (read.min, read.max);
    let mut out = Vec::with_capacity(4);
    for rz in z0.div_euclid(size)..=z1.div_euclid(size) {
        for rx in x0.div_euclid(size)..=x1.div_euclid(size) {
            if let (Ok(x), Ok(z)) = (i32::try_from(rx), i32::try_from(rz)) {
                let coord = RegionCoord::new(x, z);
                out.push((coord, terrain.region_revision(coord)));
            }
        }
    }
    out
}

/// Marks entities owned by an [`InstanceRenderer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainInstanceTag {
    pub cell: InstanceCell,
    pub index: usize,
}

/// What one [`InstanceRenderer::sync`] call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceRenderStats {
    /// Instance entities alive after the call.
    pub drawn: usize,
    /// Cells whose entities were rebuilt.
    pub rebuilt_cells: usize,
    /// Instances skipped because the budget was reached.
    pub over_budget: usize,
}

struct CachedCell {
    revision: Option<u64>,
    entities: Vec<Entity>,
}

/// Keeps one [`MeshInstance`] entity per painted instance near the camera.
///
/// Each instance layer maps to a mesh in `meshes`; layers without a mesh
/// are not drawn. Cells farther than `view_distance` (measured on the X/Z
/// plane to the cell rectangle) are released, and the total number of
/// instance entities never exceeds `max_instances`.
pub struct InstanceRenderer {
    pub meshes: HashMap<InstanceLayer, Arc<MeshData>>,
    pub view_distance: f32,
    pub max_instances: usize,
    pub shininess: f32,
    cache: HashMap<InstanceCell, CachedCell>,
}

impl Default for InstanceRenderer {
    fn default() -> Self {
        Self {
            meshes: HashMap::new(),
            view_distance: 96.0,
            max_instances: 2048,
            shininess: 0.0,
            cache: HashMap::new(),
        }
    }
}

impl InstanceRenderer {
    pub fn sync(
        &mut self,
        world: &mut World,
        instancer: &Instancer,
        camera: Vec3,
    ) -> Result<InstanceRenderStats, TerrainRenderError> {
        if !camera.is_finite() || !self.view_distance.is_finite() {
            return Err(TerrainRenderError::Terrain(TerrainError::NonFiniteValue));
        }
        let size = instancer.cell_size();
        let reach = self.view_distance.max(0.0);
        let mut wanted: Vec<(f32, InstanceCell)> = instancer
            .cells_in(
                [camera.x - reach, camera.z - reach],
                [camera.x + reach, camera.z + reach],
            )
            .filter(|(cell, _)| self.meshes.contains_key(&cell.layer))
            .filter_map(|(cell, _)| {
                let min_x = cell.x as f32 * size;
                let min_z = cell.z as f32 * size;
                let dx = (min_x - camera.x).max(camera.x - (min_x + size)).max(0.0);
                let dz = (min_z - camera.z).max(camera.z - (min_z + size)).max(0.0);
                let distance = (dx * dx + dz * dz).sqrt();
                (distance <= reach).then_some((distance, cell))
            })
            .collect();
        // Nearest cells first so the budget favours what the camera sees.
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

        let mut stats = InstanceRenderStats::default();
        let mut budget = self.max_instances;
        let mut keep = HashSet::new();
        for (_, cell) in wanted {
            let items = instancer.cell(cell);
            if items.len() > budget {
                stats.over_budget += items.len();
                continue;
            }
            budget -= items.len();
            keep.insert(cell);
            let revision = instancer.cell_revision(cell);
            let fresh = self.cache.get(&cell).is_some_and(|cached| {
                cached.revision == revision
                    && cached.entities.iter().all(|entity| world.contains(*entity))
            });
            if fresh {
                continue;
            }
            if let Some(old) = self.cache.remove(&cell) {
                despawn_all(world, &old.entities)?;
            }
            let Some(mesh) = self.meshes.get(&cell.layer) else {
                continue;
            };
            let mut entities = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let entity = world.try_spawn(TerrainInstanceTag { cell, index })?;
                entities.push(entity);
                world.insert(
                    entity,
                    MeshInstance {
                        geometry: Arc::clone(mesh),
                        color: [
                            f32::from(item.tint[0]) / 255.0,
                            f32::from(item.tint[1]) / 255.0,
                            f32::from(item.tint[2]) / 255.0,
                            1.0,
                        ],
                        shininess: self.shininess,
                    },
                )?;
                world.insert(
                    entity,
                    Transform {
                        translation: item.position,
                        rotation: Quat::from_axis_angle(Vec3::Y, item.yaw),
                        scale: Vec3::ONE * item.scale,
                    },
                )?;
            }
            stats.rebuilt_cells += 1;
            self.cache.insert(cell, CachedCell { revision, entities });
        }

        let stale: Vec<InstanceCell> = self
            .cache
            .keys()
            .filter(|cell| !keep.contains(*cell))
            .copied()
            .collect();
        for cell in stale {
            if let Some(old) = self.cache.remove(&cell) {
                despawn_all(world, &old.entities)?;
            }
        }
        stats.drawn = self
            .cache
            .values()
            .map(|cached| cached.entities.len())
            .sum();
        Ok(stats)
    }

    /// Removes every instance entity.
    pub fn clear(&mut self, world: &mut World) -> Result<(), TerrainRenderError> {
        for (_, cached) in self.cache.drain() {
            despawn_all(world, &cached.entities)?;
        }
        Ok(())
    }
}

fn despawn_all(world: &mut World, entities: &[Entity]) -> Result<(), TerrainRenderError> {
    for entity in entities {
        if world.contains(*entity) {
            world.despawn(*entity)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeshExtractor;
    use extrem_terrain::{Brush, BrushOp, TerrainConfig};

    fn terrain() -> Terrain {
        let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
        terrain.add_region(RegionCoord::new(0, 0)).unwrap();
        terrain.add_region(RegionCoord::new(1, 0)).unwrap();
        terrain
    }

    fn settings() -> LodSettings {
        LodSettings {
            patch_cells: 16,
            detail_distance: 1.5,
            max_patches: 64,
        }
    }

    #[test]
    fn sync_spawns_one_drawable_entity_per_patch() {
        let terrain = terrain();
        let mut world = World::new();
        let mut renderer = TerrainRenderer::new(settings(), TerrainPalette::default());
        let stats = renderer
            .sync(&mut world, &terrain, Vec3::new(32.0, 5.0, 32.0))
            .unwrap();
        assert!(stats.patches > 2, "near camera refines");
        assert_eq!(stats.drawn, stats.patches);
        assert_eq!(stats.rebuilt, stats.patches);
        assert_eq!(world.component_count::<TerrainPatchTag>(), stats.patches);

        let mut extractor = MeshExtractor::default();
        let extracted = extractor.extract(&world).unwrap();
        assert_eq!(extracted.visible, stats.patches);
    }

    #[test]
    fn unchanged_frames_reuse_meshes_and_edits_rebuild_affected_patches() {
        let mut terrain = terrain();
        let mut world = World::new();
        let mut renderer = TerrainRenderer::new(settings(), TerrainPalette::default());
        let camera = Vec3::new(32.0, 5.0, 32.0);
        let first = renderer.sync(&mut world, &terrain, camera).unwrap();

        let again = renderer.sync(&mut world, &terrain, camera).unwrap();
        assert_eq!(again.rebuilt, 0);
        assert_eq!(again.despawned, 0);
        assert_eq!(world.component_count::<TerrainPatchTag>(), first.patches);

        let brush = Brush {
            radius: 3.0,
            ..Brush::default()
        };
        terrain
            .apply_brush([10.0, 10.0], &brush, BrushOp::Raise)
            .unwrap();
        let edited = renderer.sync(&mut world, &terrain, camera).unwrap();
        // Region (0, 0) changed: its patches and the patches of region
        // (1, 0) whose margin reaches into it are rebuilt; the rest of
        // region (1, 0) is reused.
        assert!(edited.rebuilt > 0 && edited.rebuilt < edited.patches);
        assert_eq!(world.component_count::<TerrainPatchTag>(), edited.patches);
    }

    #[test]
    fn brush_edits_rebuild_only_patches_reading_the_touched_vertices() {
        let mut terrain = terrain();
        let mut world = World::new();
        let mut renderer = TerrainRenderer::new(settings(), TerrainPalette::default());
        let camera = Vec3::new(32.0, 5.0, 32.0);
        renderer.sync(&mut world, &terrain, camera).unwrap();

        let brush = Brush {
            radius: 2.0,
            ..Brush::default()
        };
        let before = terrain.revision();
        terrain
            .apply_brush([24.0, 24.0], &brush, BrushOp::Raise)
            .unwrap();
        let touched = terrain.changes_since(before).unwrap();
        let expected = renderer
            .cache
            .keys()
            .filter(|patch| {
                let read = read_rect(patch);
                touched.iter().any(|rect| rect.intersects(&read))
            })
            .count();
        let edited = renderer.sync(&mut world, &terrain, camera).unwrap();
        assert_eq!(edited.rebuilt, expected);
        // A small dab in the middle of region (0, 0) leaves most of its
        // patches alone.
        let region_patches = renderer
            .cache
            .keys()
            .filter(|patch| patch.region == RegionCoord::new(0, 0))
            .count();
        assert!(edited.rebuilt < region_patches, "{edited:?}");

        // Meshes match a renderer that rebuilt everything.
        let mut fresh = TerrainRenderer::new(settings(), TerrainPalette::default());
        let mut fresh_world = World::new();
        fresh.sync(&mut fresh_world, &terrain, camera).unwrap();
        for (patch, cached) in &renderer.cache {
            let other = &fresh.cache[patch];
            assert_eq!(
                cached
                    .mesh
                    .as_ref()
                    .map(|mesh| (mesh.vertices().to_vec(), mesh.normals().to_vec())),
                other
                    .mesh
                    .as_ref()
                    .map(|mesh| (mesh.vertices().to_vec(), mesh.normals().to_vec())),
                "{patch:?}"
            );
        }

        // Invalidation still rebuilds every patch.
        renderer.invalidate();
        let all = renderer.sync(&mut world, &terrain, camera).unwrap();
        assert_eq!(all.rebuilt, all.patches);
    }

    #[test]
    fn moving_the_camera_retires_old_patches() {
        let terrain = terrain();
        let mut world = World::new();
        let mut renderer = TerrainRenderer::new(settings(), TerrainPalette::default());
        let near = renderer
            .sync(&mut world, &terrain, Vec3::new(5.0, 2.0, 5.0))
            .unwrap();
        let far = renderer
            .sync(&mut world, &terrain, Vec3::new(5_000.0, 2.0, 5_000.0))
            .unwrap();
        assert_eq!(far.patches, 2);
        assert!(far.despawned > 0);
        assert_eq!(world.component_count::<TerrainPatchTag>(), 2);
        assert!(near.patches > far.patches);

        renderer.clear(&mut world).unwrap();
        assert_eq!(world.component_count::<TerrainPatchTag>(), 0);
    }

    #[test]
    fn instance_renderer_streams_cells_within_view_and_budget() {
        use extrem_terrain::{Instancer, ScatterSettings};

        let terrain = terrain();
        let mut instancer = Instancer::new(16.0).unwrap();
        let settings = ScatterSettings {
            density: 0.1,
            ..ScatterSettings::default()
        };
        instancer
            .scatter(&terrain, [64.0, 32.0], 60.0, 7, &settings)
            .unwrap();
        instancer
            .scatter(&terrain, [64.0, 32.0], 60.0, 8, &settings)
            .unwrap();

        let mut world = World::new();
        let mut renderer = InstanceRenderer {
            view_distance: 20.0,
            ..InstanceRenderer::default()
        };
        renderer.meshes.insert(7, MeshData::unit_cube().unwrap());
        let camera = Vec3::new(10.0, 3.0, 10.0);
        let stats = renderer.sync(&mut world, &instancer, camera).unwrap();
        assert!(stats.drawn > 0);
        assert_eq!(world.component_count::<TerrainInstanceTag>(), stats.drawn);
        // Only layer 7 has a mesh.
        assert!(
            world
                .iter::<TerrainInstanceTag>()
                .all(|(_, tag)| tag.cell.layer == 7)
        );

        let again = renderer.sync(&mut world, &instancer, camera).unwrap();
        assert_eq!(again.rebuilt_cells, 0);
        assert_eq!(again.drawn, stats.drawn);

        renderer.max_instances = 5;
        let capped = renderer.sync(&mut world, &instancer, camera).unwrap();
        assert!(capped.drawn <= 5);
        assert!(capped.over_budget > 0);

        renderer.max_instances = 4096;
        let far = renderer
            .sync(&mut world, &instancer, Vec3::new(9_000.0, 0.0, 9_000.0))
            .unwrap();
        assert_eq!(far.drawn, 0);
        assert_eq!(world.component_count::<TerrainInstanceTag>(), 0);

        let mut extractor = MeshExtractor::default();
        renderer.sync(&mut world, &instancer, camera).unwrap();
        assert_eq!(
            extractor.extract(&world).unwrap().visible,
            world.component_count::<TerrainInstanceTag>()
        );
        renderer.clear(&mut world).unwrap();
        assert_eq!(world.component_count::<TerrainInstanceTag>(), 0);
    }
}
