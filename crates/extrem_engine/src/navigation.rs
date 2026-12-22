//! Navigation for the engine's worlds and characters.
//!
//! [`NavGeometry`] gathers walkable geometry from height-map terrain, voxel
//! terrain and plain triangle lists, then builds an [`extrem_nav::NavMesh`].
//! Height-map triangles not flagged navigable keep their volume but get
//! [`NULL_AREA`], so they block characters instead of carrying them.
//!
//! [`NpcMovers`] turns the orders of [`crate::npc::routine::Routine`] into
//! crowd movement: [`Order::Approach`] sends the character to the place
//! registered for that activity, any other order stops it. The scene reports
//! [`NpcMovers::arrived`] back to the routine through its own facts.

use std::collections::BTreeMap;
use std::fmt;

use extrem_nav::{
    AgentId, AgentParams, AreaVolume, Crowd, CrowdError, NULL_AREA, NavMesh, NavMeshConfig,
    NavMeshError, NavMeshQuery, OffMeshLink, TriangleMesh, WALKABLE_AREA,
};
use extrem_terrain::{GeometryRequest, Terrain, TerrainError};
use extrem_voxel::{MesherKind, VoxelGenerator, VoxelMesh, VoxelTerrain};

use crate::npc::routine::Order;

/// Triangle soup with one area id per triangle, ready for
/// [`extrem_nav::build_nav_mesh`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavGeometry {
    vertices: Vec<[f32; 3]>,
    indices: Vec<u32>,
    areas: Vec<u8>,
    links: Vec<OffMeshLink>,
}

impl NavGeometry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn vertices(&self) -> &[[f32; 3]] {
        &self.vertices
    }

    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// One area id per triangle.
    pub fn areas(&self) -> &[u8] {
        &self.areas
    }

    /// Off-mesh links (jumps, ladders) added so far.
    pub fn links(&self) -> &[OffMeshLink] {
        &self.links
    }

    /// Adds a jump, gap or ladder between two floors.
    pub fn add_link(&mut self, link: OffMeshLink) {
        self.links.push(link);
    }

    pub fn triangle_count(&self) -> usize {
        self.areas.len()
    }

    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    /// Appends triangles given in world space, counter-clockwise seen from
    /// above for walkable faces. Triangles with an index outside `positions`
    /// are skipped. Returns the number of triangles added.
    pub fn add_triangles(
        &mut self,
        positions: &[[f32; 3]],
        triangles: &[[u32; 3]],
        area: u8,
    ) -> usize {
        self.add_with(positions, triangles.iter().map(|t| (*t, area)))
    }

    /// Appends height-map terrain triangles. Navigable triangles get
    /// [`WALKABLE_AREA`], the others [`NULL_AREA`]. Holes produce nothing.
    pub fn add_terrain(
        &mut self,
        terrain: &Terrain,
        request: &GeometryRequest,
    ) -> Result<usize, TerrainError> {
        let geometry = terrain.extract_geometry(request)?;
        let positions: Vec<[f32; 3]> = geometry.positions.iter().map(|p| [p.x, p.y, p.z]).collect();
        let triangles = geometry
            .indices
            .chunks_exact(3)
            .zip(&geometry.triangle_flags)
            .map(|(t, flags)| {
                let area = if flags.navigable {
                    WALKABLE_AREA
                } else {
                    NULL_AREA
                };
                ([t[0], t[1], t[2]], area)
            });
        Ok(self.add_with(&positions, triangles))
    }

    /// Appends every meshed block of a voxel terrain, in world space. With
    /// the blocky mesher only solid block models count, as for colliders.
    pub fn add_voxel_terrain<G: VoxelGenerator>(&mut self, terrain: &VoxelTerrain<G>) -> usize {
        let blocky = terrain.settings().mesher == MesherKind::Blocky;
        let library = terrain.library();
        terrain
            .meshed_blocks()
            .map(|(block, mesh)| {
                self.add_voxel_mesh(mesh, terrain.block_world_origin(block), |t| {
                    !blocky || library.is_solid(t)
                })
            })
            .sum()
    }

    /// Appends one block-local voxel mesh moved to `origin`, keeping the
    /// triangles whose voxel types pass `keep`.
    pub fn add_voxel_mesh(
        &mut self,
        mesh: &VoxelMesh,
        origin: [f32; 3],
        keep: impl Fn(u16) -> bool,
    ) -> usize {
        let (positions, triangles) = mesh.collision_triangles(keep);
        let positions: Vec<[f32; 3]> = positions
            .iter()
            .map(|p| [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]])
            .collect();
        self.add_triangles(&positions, &triangles, WALKABLE_AREA)
    }

    fn add_with(
        &mut self,
        positions: &[[f32; 3]],
        triangles: impl Iterator<Item = ([u32; 3], u8)>,
    ) -> usize {
        let count = positions.len();
        let mut used = vec![u32::MAX; count];
        let mut added = 0;
        for (tri, area) in triangles {
            if tri.iter().any(|&i| i as usize >= count) {
                continue;
            }
            for i in tri {
                let slot = &mut used[i as usize];
                if *slot == u32::MAX {
                    *slot = self.vertices.len() as u32;
                    self.vertices.push(positions[i as usize]);
                }
                self.indices.push(*slot);
            }
            self.areas.push(area);
            added += 1;
        }
        added
    }

    /// Builds the navigation mesh, with optional area volumes.
    pub fn build(
        &self,
        config: &NavMeshConfig,
        volumes: &[AreaVolume],
    ) -> Result<NavMesh, NavMeshError> {
        let input = TriangleMesh {
            areas: Some(&self.areas),
            volumes,
            links: &self.links,
            ..TriangleMesh::new(&self.vertices, &self.indices)
        };
        extrem_nav::build_nav_mesh(&input, config)
    }
}

/// Failure while moving characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcMoveError {
    /// The actor was never added, or was removed.
    UnknownActor,
    /// No place is registered for this activity.
    UnknownPlace(u16),
    /// The actor is already in the crowd.
    DuplicateActor,
    Crowd(CrowdError),
}

impl fmt::Display for NpcMoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownActor => f.write_str("unknown actor"),
            Self::UnknownPlace(id) => write!(f, "no place registered for activity {id}"),
            Self::DuplicateActor => f.write_str("actor already moving in this crowd"),
            Self::Crowd(error) => write!(f, "crowd: {error}"),
        }
    }
}

impl std::error::Error for NpcMoveError {}

impl From<CrowdError> for NpcMoveError {
    fn from(error: CrowdError) -> Self {
        Self::Crowd(error)
    }
}

#[derive(Clone, Copy, Debug)]
struct Mover {
    agent: AgentId,
    /// Activity and exact registered position submitted to the crowd.
    heading: Option<(u16, [f32; 3])>,
}

/// Moves routine-driven characters through a crowd on one navigation mesh.
#[derive(Clone)]
pub struct NpcMovers<'a, Actor> {
    crowd: Crowd<'a>,
    places: BTreeMap<u16, [f32; 3]>,
    movers: BTreeMap<Actor, Mover>,
    /// Maximum horizontal distance from the registered place for arrival.
    pub arrival_radius: f32,
    /// Maximum height difference from the registered place for arrival.
    pub arrival_height_tolerance: f32,
}

impl<'a, Actor: Copy + Ord> NpcMovers<'a, Actor> {
    pub fn new(mesh: &'a NavMesh, max_actors: usize) -> Self {
        Self::with_query(NavMeshQuery::new(mesh, 4096), max_actors)
    }

    /// Builds a crowd from an already indexed borrowed or shared mesh.
    pub fn with_query(query: NavMeshQuery<'a>, max_actors: usize) -> Self {
        Self {
            crowd: Crowd::new(query, max_actors),
            places: BTreeMap::new(),
            movers: BTreeMap::new(),
            arrival_radius: 0.5,
            arrival_height_tolerance: 0.5,
        }
    }

    pub fn crowd(&self) -> &Crowd<'a> {
        &self.crowd
    }

    /// Mutable crowd access, for filters or direct targets.
    pub fn crowd_mut(&mut self) -> &mut Crowd<'a> {
        &mut self.crowd
    }

    /// Where characters go to perform an activity.
    pub fn set_place(&mut self, activity: u16, position: [f32; 3]) {
        self.places.insert(activity, position);
    }

    pub fn place(&self, activity: u16) -> Option<[f32; 3]> {
        self.places.get(&activity).copied()
    }

    pub fn add(
        &mut self,
        actor: Actor,
        position: [f32; 3],
        params: AgentParams,
    ) -> Result<AgentId, NpcMoveError> {
        if self.movers.contains_key(&actor) {
            return Err(NpcMoveError::DuplicateActor);
        }
        let agent = self.crowd.add_agent(position, params)?;
        self.movers.insert(
            actor,
            Mover {
                agent,
                heading: None,
            },
        );
        Ok(agent)
    }

    pub fn remove(&mut self, actor: Actor) -> Result<(), NpcMoveError> {
        let mover = self
            .movers
            .remove(&actor)
            .ok_or(NpcMoveError::UnknownActor)?;
        self.crowd.remove_agent(mover.agent)?;
        Ok(())
    }

    pub fn agent(&self, actor: Actor) -> Option<AgentId> {
        self.movers.get(&actor).map(|m| m.agent)
    }

    pub fn position(&self, actor: Actor) -> Option<[f32; 3]> {
        let mover = self.movers.get(&actor)?;
        self.crowd.agent(mover.agent).map(|a| a.position())
    }

    /// Applies a routine order. The same order can be passed every step:
    /// only a change of activity or registered position replans the path.
    pub fn follow(&mut self, actor: Actor, order: Order) -> Result<(), NpcMoveError> {
        let mover = *self.movers.get(&actor).ok_or(NpcMoveError::UnknownActor)?;
        let heading = match order {
            Order::Approach(activity) => Some((
                activity,
                self.place(activity)
                    .ok_or(NpcMoveError::UnknownPlace(activity))?,
            )),
            Order::Idle | Order::Perform(_) => None,
        };
        if heading == mover.heading {
            return Ok(());
        }
        match heading {
            Some((_, target)) => {
                self.crowd.request_move_target(mover.agent, target)?;
            }
            None => self.crowd.reset_move_target(mover.agent)?,
        }
        self.movers.get_mut(&actor).expect("checked above").heading = heading;
        Ok(())
    }

    /// True within both the horizontal [`Self::arrival_radius`] and the
    /// vertical [`Self::arrival_height_tolerance`] of the registered place.
    pub fn arrived(&self, actor: Actor, activity: u16) -> bool {
        match (self.position(actor), self.place(activity)) {
            (Some(p), Some(q)) => {
                let (dx, dz) = (p[0] - q[0], p[2] - q[2]);
                (p[1] - q[1]).abs() <= self.arrival_height_tolerance
                    && dx * dx + dz * dz <= self.arrival_radius * self.arrival_radius
            }
            _ => false,
        }
    }

    /// Advances every character by `dt` seconds.
    pub fn update(&mut self, dt: f32) -> Result<(), NpcMoveError> {
        self.crowd.update(dt)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
