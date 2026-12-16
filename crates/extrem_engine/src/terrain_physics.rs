//! Keeps rigid-body height-field colliders in step with a [`Terrain`].
//!
//! Each allocated region becomes one static height-field body built from
//! [`Terrain::region_heightfield`]. A region's collider is rewritten in place
//! when the region or a neighbour it borrows border samples from changes
//! revision, which also wakes bodies resting on it. Removed regions lose
//! their body.

use std::collections::HashMap;
use std::fmt;

use extrem_math::Vec3;
use extrem_physics::rigid::{BodyId, BodySettings, HeightField, RigidError, RigidWorld, Shape};
use extrem_terrain::{RegionCoord, Terrain, TerrainError};

/// Failure while updating terrain colliders.
#[derive(Debug, PartialEq)]
pub enum TerrainColliderError {
    Terrain(TerrainError),
    Rigid(RigidError),
}

impl fmt::Display for TerrainColliderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Terrain(error) => write!(f, "terrain: {error}"),
            Self::Rigid(error) => write!(f, "terrain collider: {error}"),
        }
    }
}

impl std::error::Error for TerrainColliderError {}

impl From<TerrainError> for TerrainColliderError {
    fn from(error: TerrainError) -> Self {
        Self::Terrain(error)
    }
}

impl From<RigidError> for TerrainColliderError {
    fn from(error: RigidError) -> Self {
        Self::Rigid(error)
    }
}

/// What one [`TerrainColliders::sync`] call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainColliderStats {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

/// Revisions a region collider depends on: itself and the neighbours whose
/// first row or column it copies.
type Dependencies = [Option<u64>; 4];

/// Region-to-body bookkeeping for terrain colliders.
#[derive(Debug)]
pub struct TerrainColliders {
    /// Friction given to new terrain bodies.
    pub friction: f32,
    /// Value stored in each body's `user_data`, so ray and contact queries
    /// can recognise terrain.
    pub user_data: u64,
    bodies: HashMap<RegionCoord, (BodyId, Dependencies)>,
}

impl Default for TerrainColliders {
    fn default() -> Self {
        Self {
            friction: 0.6,
            user_data: 0,
            bodies: HashMap::new(),
        }
    }
}

impl TerrainColliders {
    /// Body of a region's collider, if it has one.
    pub fn body(&self, coord: RegionCoord) -> Option<BodyId> {
        self.bodies.get(&coord).map(|(id, _)| *id)
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Adds, rewrites or removes region colliders to match the terrain.
    pub fn sync(
        &mut self,
        rigid: &mut RigidWorld,
        terrain: &Terrain,
    ) -> Result<TerrainColliderStats, TerrainColliderError> {
        let mut stats = TerrainColliderStats::default();

        let stale: Vec<RegionCoord> = self
            .bodies
            .keys()
            .filter(|coord| !terrain.has_region(**coord))
            .copied()
            .collect();
        for coord in stale {
            if let Some((id, _)) = self.bodies.remove(&coord) {
                rigid.remove_body(id);
                stats.removed += 1;
            }
        }

        let regions: Vec<RegionCoord> = terrain.regions().map(|region| region.coord()).collect();
        for coord in regions {
            let dependencies = dependencies(terrain, coord);
            match self.bodies.get(&coord).copied() {
                Some((_, known)) if known == dependencies => {}
                Some((id, _)) if rigid.body(id).is_some() => {
                    let tile = terrain.region_heightfield(coord)?;
                    rigid.update_height_field(
                        id,
                        0,
                        0,
                        tile.columns,
                        tile.rows,
                        &tile.heights,
                        Some(&tile.holes),
                    )?;
                    self.bodies.insert(coord, (id, dependencies));
                    stats.updated += 1;
                }
                _ => {
                    let tile = terrain.region_heightfield(coord)?;
                    let field = HeightField::new(
                        tile.columns,
                        tile.rows,
                        tile.spacing,
                        tile.heights,
                        Some(tile.holes),
                    )?;
                    let mut settings = BodySettings::fixed(Shape::height_field(field))
                        .with_position(Vec3::new(tile.origin[0], 0.0, tile.origin[1]));
                    settings.friction = self.friction;
                    settings.user_data = self.user_data;
                    let id = rigid.add_body(settings)?;
                    self.bodies.insert(coord, (id, dependencies));
                    stats.added += 1;
                }
            }
        }
        Ok(stats)
    }

    /// Removes every terrain body.
    pub fn clear(&mut self, rigid: &mut RigidWorld) {
        for (_, (id, _)) in self.bodies.drain() {
            rigid.remove_body(id);
        }
    }
}

fn dependencies(terrain: &Terrain, coord: RegionCoord) -> Dependencies {
    [(0, 0), (1, 0), (0, 1), (1, 1)]
        .map(|(dx, dz)| terrain.region_revision(RegionCoord::new(coord.x + dx, coord.z + dz)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_physics::rigid::WorldSettings;
    use extrem_terrain::{Brush, BrushOp, ControlWord, TerrainConfig};

    fn terrain() -> Terrain {
        let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
        terrain.add_region(RegionCoord::new(0, 0)).unwrap();
        terrain.add_region(RegionCoord::new(1, 0)).unwrap();
        for gx in 0..128 {
            for gz in 0..64 {
                terrain
                    .set_vertex_height(gx, gz, 2.0 + gx as f32 * 0.05)
                    .unwrap();
            }
        }
        terrain
    }

    fn down(rigid: &RigidWorld, x: f32, z: f32) -> Option<f32> {
        rigid
            .cast_ray(
                Vec3::new(x, 100.0, z),
                Vec3::new(0.0, -1.0, 0.0),
                200.0,
                u32::MAX,
            )
            .map(|hit| hit.point.y)
    }

    #[test]
    fn colliders_match_the_terrain_surface_and_follow_edits() {
        let mut terrain = terrain();
        let mut rigid = RigidWorld::new(WorldSettings::default()).unwrap();
        let mut colliders = TerrainColliders::default();

        let stats = colliders.sync(&mut rigid, &terrain).unwrap();
        assert_eq!(stats.added, 2);
        for (x, z) in [(10.3, 20.7), (63.6, 5.2), (100.1, 40.9)] {
            let expected = terrain.height_at(x, z).unwrap();
            let hit = down(&rigid, x, z).unwrap();
            assert!((hit - expected).abs() < 1e-3, "{hit} vs {expected}");
        }

        assert_eq!(
            colliders.sync(&mut rigid, &terrain).unwrap(),
            TerrainColliderStats::default()
        );

        let brush = Brush {
            radius: 4.0,
            strength: 3.0,
            ..Brush::default()
        };
        terrain
            .apply_brush([100.0, 30.0], &brush, BrushOp::Raise)
            .unwrap();
        terrain
            .set_vertex_control(20, 20, ControlWord::default().with_hole(true))
            .unwrap();
        let stats = colliders.sync(&mut rigid, &terrain).unwrap();
        // Region (1, 0) changed, and region (0, 0) both changed and borrows
        // its last column from (1, 0).
        assert_eq!(stats.updated, 2);
        let expected = terrain.height_at(100.0, 30.0).unwrap();
        assert!((down(&rigid, 100.0, 30.0).unwrap() - expected).abs() < 1e-3);
        assert_eq!(down(&rigid, 20.5, 20.5), None);

        terrain.remove_region(RegionCoord::new(1, 0));
        let stats = colliders.sync(&mut rigid, &terrain).unwrap();
        assert_eq!(stats.removed, 1);
        assert_eq!(down(&rigid, 100.0, 30.0), None);
        assert_eq!(colliders.len(), 1);

        colliders.clear(&mut rigid);
        assert_eq!(down(&rigid, 10.0, 10.0), None);
    }
}
