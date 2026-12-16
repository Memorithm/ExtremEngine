//! Keeps static rigid bodies in step with voxel terrain blocks.
//!
//! One static mesh body per meshed block, placed at the block's world origin with the
//! block-local triangles. After each terrain update, [`VoxelColliders::sync`] replaces
//! the shapes of remeshed blocks (keeping body handles, which wakes bodies resting on
//! them) and removes the bodies of blocks that lost their mesh or were unloaded. With
//! levels of detail, only level-0 blocks get colliders.

use std::collections::HashMap;

use extrem_math::Vec3;
use extrem_physics::rigid::{BodyId, BodySettings, RigidError, RigidWorld, Shape};
use extrem_voxel::lod::{LodUpdate, VoxelLodTerrain};
use extrem_voxel::{
    BlockPos, BlockyLibrary, MesherKind, TerrainUpdate, VoxelGenerator, VoxelMesh, VoxelTerrain,
};

/// Rigid bodies mirroring voxel terrain blocks.
#[derive(Debug, Default)]
pub struct VoxelColliders {
    bodies: HashMap<BlockPos, BodyId>,
    /// Friction given to new terrain bodies.
    pub friction: f32,
    /// Value stored in each body's `user_data`, to recognise terrain in queries.
    pub user_data: u64,
}

impl VoxelColliders {
    pub fn new() -> Self {
        Self {
            bodies: HashMap::new(),
            friction: 0.6,
            user_data: 0,
        }
    }

    /// Body of a block, if it has one.
    pub fn body(&self, block: BlockPos) -> Option<BodyId> {
        self.bodies.get(&block).copied()
    }

    /// Number of terrain bodies.
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// True when no block has a body.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Applies a single-level terrain update. Returns the blocks whose shape was rejected.
    pub fn sync<G: VoxelGenerator>(
        &mut self,
        world: &mut RigidWorld,
        terrain: &VoxelTerrain<G>,
        update: &TerrainUpdate,
    ) -> Vec<(BlockPos, RigidError)> {
        let removed = update.mesh_removed.iter().chain(&update.unloaded).copied();
        let changed = update.meshed.iter().map(|&block| {
            let origin = terrain.block_world_origin(block);
            (block, terrain.mesh(block), origin)
        });
        let blocky = terrain.settings().mesher == MesherKind::Blocky;
        self.apply(world, removed, changed, terrain.library(), blocky)
    }

    /// Applies a level-of-detail update, keeping colliders for level-0 blocks only.
    pub fn sync_lod<G: VoxelGenerator>(
        &mut self,
        world: &mut RigidWorld,
        terrain: &VoxelLodTerrain<G>,
        update: &LodUpdate,
    ) -> Vec<(BlockPos, RigidError)> {
        let level0 = |keys: &[(u8, BlockPos)]| {
            keys.iter()
                .filter(|key| key.0 == 0)
                .map(|key| key.1)
                .collect::<Vec<_>>()
        };
        let removed = level0(&update.mesh_removed)
            .into_iter()
            .chain(level0(&update.unloaded));
        let meshes: HashMap<BlockPos, &VoxelMesh> = terrain
            .visible_meshes()
            .filter(|(key, _)| key.0 == 0)
            .map(|(key, mesh)| (key.1, mesh))
            .collect();
        let changed = level0(&update.meshed)
            .into_iter()
            .map(|block| {
                (
                    block,
                    meshes.get(&block).copied(),
                    terrain.block_world_origin((0, block)),
                )
            })
            .collect::<Vec<_>>();
        let blocky = terrain.settings().mesher == MesherKind::Blocky;
        self.apply(world, removed, changed, terrain.library(), blocky)
    }

    fn apply<'a>(
        &mut self,
        world: &mut RigidWorld,
        removed: impl Iterator<Item = BlockPos>,
        changed: impl IntoIterator<Item = (BlockPos, Option<&'a VoxelMesh>, [f32; 3])>,
        library: &BlockyLibrary,
        blocky: bool,
    ) -> Vec<(BlockPos, RigidError)> {
        let mut errors = Vec::new();
        for block in removed {
            if let Some(id) = self.bodies.remove(&block) {
                world.remove_body(id);
            }
        }
        for (block, mesh, origin) in changed {
            let shape = mesh.and_then(|mesh| {
                let (positions, triangles) =
                    mesh.collision_triangles(|t| !blocky || library.is_solid(t));
                if triangles.is_empty() {
                    return None;
                }
                let positions: Vec<Vec3> = positions
                    .iter()
                    .map(|p| Vec3::new(p[0], p[1], p[2]))
                    .collect();
                Some(Shape::mesh(&positions, &triangles))
            });
            match (shape, self.bodies.get(&block).copied()) {
                (None, Some(id)) => {
                    world.remove_body(id);
                    self.bodies.remove(&block);
                }
                (None, None) => {}
                (Some(Err(error)), _) => errors.push((block, error)),
                (Some(Ok(shape)), Some(id)) => {
                    if let Err(error) = world.set_shape(id, shape) {
                        errors.push((block, error));
                    }
                }
                (Some(Ok(shape)), None) => {
                    let mut settings = BodySettings::fixed(shape)
                        .with_position(Vec3::new(origin[0], origin[1], origin[2]));
                    settings.friction = self.friction;
                    settings.user_data = self.user_data;
                    match world.add_body(settings) {
                        Ok(id) => {
                            self.bodies.insert(block, id);
                        }
                        Err(error) => errors.push((block, error)),
                    }
                }
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_physics::rigid::WorldSettings;
    use extrem_voxel::generator::FlatGenerator;
    use extrem_voxel::{EditMode, TerrainSettings};

    fn terrain() -> VoxelTerrain<FlatGenerator> {
        let settings = TerrainSettings {
            block_size_po2: 3,
            view_distance: 2,
            vertical_view_distance: 1,
            max_loads_per_update: 1000,
            max_meshes_per_update: 1000,
            worker_threads: 1,
            ..TerrainSettings::default()
        };
        VoxelTerrain::new(
            settings,
            FlatGenerator {
                height: 3.5,
                voxel_type: 1,
            },
        )
        .unwrap()
    }

    #[test]
    fn mirrors_meshed_blocks_and_follows_edits_and_unloads() {
        let mut world = RigidWorld::new(WorldSettings::default()).unwrap();
        let mut terrain = terrain();
        let mut colliders = VoxelColliders::new();
        let update = terrain.update(Vec3::ZERO);
        assert!(colliders.sync(&mut world, &terrain, &update).is_empty());
        assert_eq!(colliders.len(), terrain.meshed_blocks().count());
        let id = colliders.body([0, 0, 0]).expect("ground block has a body");
        assert_eq!(world.body(id).unwrap().position(), Vec3::ZERO);

        terrain
            .tool()
            .sphere(Vec3::new(3.0, 3.0, 3.0), 2.0, EditMode::Remove);
        let update = terrain.update(Vec3::ZERO);
        assert!(update.meshed.contains(&[0, 0, 0]));
        assert!(colliders.sync(&mut world, &terrain, &update).is_empty());
        assert_eq!(
            colliders.body([0, 0, 0]),
            Some(id),
            "handle kept across remesh"
        );

        let update = terrain.update(Vec3::new(1000.0, 0.0, 0.0));
        colliders.sync(&mut world, &terrain, &update);
        assert!(colliders.body([0, 0, 0]).is_none());
        assert!(world.body(id).is_none());
    }
}
