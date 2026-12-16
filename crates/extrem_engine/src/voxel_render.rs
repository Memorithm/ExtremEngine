//! Shows voxel terrain blocks through the engine's lit mesh path.
//!
//! [`voxel_mesh_data`] turns a block mesh into validated GPU geometry: vertex colours
//! are the baked ambient occlusion multiplied by a per-voxel-type palette, normals are
//! kept as produced by the mesher. [`VoxelRenderSync`] keeps one entity per visible
//! block (a [`Transform`] at the block origin plus a [`MeshInstance`]) in step with
//! terrain updates.

use std::collections::HashMap;
use std::sync::Arc;

use extrem_ecs::{Entity, World, WorldError};
use extrem_math::{Quat, Transform, Vec3};
use extrem_voxel::lod::{LodKey, LodUpdate, VoxelLodTerrain};
use extrem_voxel::{TerrainUpdate, VoxelGenerator, VoxelMesh, VoxelTerrain};

use crate::{MeshData, MeshError, MeshInstance, MeshVertex};

/// Merges every surface of a block mesh into one geometry. Returns `Ok(None)` for an
/// empty mesh.
pub fn voxel_mesh_data(
    mesh: &VoxelMesh,
    palette: impl Fn(u16) -> [f32; 3],
) -> Result<Option<Arc<MeshData>>, MeshError> {
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for surface in mesh.surfaces.values() {
        let base = vertices.len() as u32;
        for (k, position) in surface.positions.iter().enumerate() {
            let tint = palette(surface.voxel_types[k]);
            let shade = surface.colors[k];
            vertices.push(MeshVertex {
                position: *position,
                color: [tint[0] * shade[0], tint[1] * shade[1], tint[2] * shade[2]],
            });
            normals.push(surface.normals[k]);
        }
        indices.extend(surface.indices.iter().map(|i| i + base));
    }
    if indices.is_empty() {
        return Ok(None);
    }
    MeshData::new_with_normals(vertices, normals, indices).map(Some)
}

/// Entities mirroring the visible blocks of a voxel terrain.
pub struct VoxelRenderSync<P> {
    entities: HashMap<LodKey, Entity>,
    palette: P,
    /// Colour multiplier of every block instance.
    pub color: [f32; 4],
    pub shininess: f32,
}

/// Failures of one synchronisation pass.
#[derive(Debug)]
pub enum VoxelRenderError {
    Mesh(LodKey, MeshError),
    World(LodKey, WorldError),
}

impl<P: Fn(u16) -> [f32; 3]> VoxelRenderSync<P> {
    pub fn new(palette: P) -> Self {
        Self {
            entities: HashMap::new(),
            palette,
            color: [1.0; 4],
            shininess: 0.0,
        }
    }

    /// Entity showing a block, if any.
    pub fn entity(&self, key: LodKey) -> Option<Entity> {
        self.entities.get(&key).copied()
    }

    /// Number of block entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// True when no block is shown.
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// Applies a single-level terrain update.
    pub fn sync<G: VoxelGenerator>(
        &mut self,
        world: &mut World,
        terrain: &VoxelTerrain<G>,
        update: &TerrainUpdate,
    ) -> Vec<VoxelRenderError> {
        let removed: Vec<LodKey> = update
            .mesh_removed
            .iter()
            .chain(&update.unloaded)
            .map(|&b| (0, b))
            .collect();
        let changed: Vec<(LodKey, Option<&VoxelMesh>, [f32; 3])> = update
            .meshed
            .iter()
            .map(|&b| ((0, b), terrain.mesh(b), terrain.block_world_origin(b)))
            .collect();
        self.apply(world, &removed, changed)
    }

    /// Applies a level-of-detail update: every visible level is shown.
    pub fn sync_lod<G: VoxelGenerator>(
        &mut self,
        world: &mut World,
        terrain: &VoxelLodTerrain<G>,
        update: &LodUpdate,
    ) -> Vec<VoxelRenderError> {
        let meshes: HashMap<LodKey, &VoxelMesh> = terrain.visible_meshes().collect();
        let changed: Vec<(LodKey, Option<&VoxelMesh>, [f32; 3])> = update
            .meshed
            .iter()
            .map(|&key| {
                (
                    key,
                    meshes.get(&key).copied(),
                    terrain.block_world_origin(key),
                )
            })
            .collect();
        let removed: Vec<LodKey> = update
            .mesh_removed
            .iter()
            .copied()
            .filter(|key| !meshes.contains_key(key))
            .collect();
        self.apply(world, &removed, changed)
    }

    fn apply(
        &mut self,
        world: &mut World,
        removed: &[LodKey],
        changed: Vec<(LodKey, Option<&VoxelMesh>, [f32; 3])>,
    ) -> Vec<VoxelRenderError> {
        let mut errors = Vec::new();
        for key in removed {
            if let Some(entity) = self.entities.remove(key) {
                let _ = world.despawn(entity);
            }
        }
        for (key, mesh, origin) in changed {
            let geometry = match mesh.map(|mesh| voxel_mesh_data(mesh, &self.palette)) {
                Some(Ok(geometry)) => geometry,
                Some(Err(error)) => {
                    errors.push(VoxelRenderError::Mesh(key, error));
                    continue;
                }
                None => None,
            };
            let Some(geometry) = geometry else {
                if let Some(entity) = self.entities.remove(&key) {
                    let _ = world.despawn(entity);
                }
                continue;
            };
            let instance = MeshInstance {
                geometry,
                color: self.color,
                shininess: self.shininess,
            };
            let entity = match self.entities.get(&key) {
                Some(&entity) => entity,
                None => {
                    let transform = Transform {
                        translation: Vec3::new(origin[0], origin[1], origin[2]),
                        rotation: Quat::IDENTITY,
                        scale: Vec3::ONE,
                    };
                    match world.try_spawn(transform) {
                        Ok(entity) => {
                            self.entities.insert(key, entity);
                            entity
                        }
                        Err(error) => {
                            errors.push(VoxelRenderError::World(key, error));
                            continue;
                        }
                    }
                }
            };
            if let Err(error) = world.insert(entity, instance) {
                errors.push(VoxelRenderError::World(key, error));
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_voxel::generator::FlatGenerator;
    use extrem_voxel::{BlockyLibrary, BlockyModel, EditMode, MesherKind, TerrainSettings};

    #[test]
    fn blocky_terrain_becomes_lit_entities() {
        let mut library = BlockyLibrary::new();
        let grass = library
            .add(BlockyModel::cube("grass", 0, [1.0; 4]))
            .unwrap();
        let settings = TerrainSettings {
            block_size_po2: 3,
            view_distance: 2,
            vertical_view_distance: 1,
            max_loads_per_update: 1000,
            max_meshes_per_update: 1000,
            mesher: MesherKind::Blocky,
            worker_threads: 1,
            ..TerrainSettings::default()
        };
        let mut terrain = VoxelTerrain::new(
            settings,
            FlatGenerator {
                height: 4.0,
                voxel_type: grass,
            },
        )
        .unwrap()
        .with_library(library);
        let mut world = World::new();
        let mut sync = VoxelRenderSync::new(|t| {
            if t == grass {
                [0.2, 0.7, 0.2]
            } else {
                [1.0; 3]
            }
        });

        let update = terrain.update(Vec3::ZERO);
        assert!(sync.sync(&mut world, &terrain, &update).is_empty());
        assert_eq!(sync.len(), terrain.meshed_blocks().count());
        let entity = sync.entity((0, [0, 0, 0])).unwrap();
        let instance = world.get::<MeshInstance>(entity).unwrap();
        assert!(
            instance
                .geometry
                .vertices()
                .iter()
                .all(|v| v.color[1] > v.color[0])
        );

        terrain.tool().aabb([0, 0, 0], [7, 7, 7], EditMode::Remove);
        let update = terrain.update(Vec3::ZERO);
        sync.sync(&mut world, &terrain, &update);
        assert_eq!(sync.entity((0, [0, 0, 0])), None);
        assert!(!world.contains(entity));
    }
}
