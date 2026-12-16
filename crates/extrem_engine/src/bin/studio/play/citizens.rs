//! Connects authored PNJ roles to the same fixed-step play world as the camera.
use super::*;
use extrem_engine::nav::{AgentParams, NavMeshConfig, NavMeshQuery, QueryFilter, WALKABLE_AREA};
use extrem_engine::navigation::{NavGeometry, NpcMovers};
use extrem_engine::npc::routine::{Activity, Book, Character, Routine};
use extrem_engine::npc::{Condition, Facts};

const ARRIVED: u64 = 1;
const ACTIVITY: u16 = 1;
const MAX_ACTORS: usize = 32;

#[derive(Clone)]
struct Actor {
    object: Entity,
    half_height: f32,
    routine: Routine,
    completed: u32,
}

#[derive(Clone)]
pub(super) struct Preview {
    movers: NpcMovers<'static, Entity>,
    actors: Vec<Actor>,
}

impl Preview {
    pub(super) fn start(
        blocks: &[Bounds],
        spawns: &[(Entity, Vec3, f32)],
        goal: Option<Vec3>,
    ) -> Result<Option<Self>> {
        if spawns.is_empty() {
            return Ok(None);
        }
        if spawns.len() > MAX_ACTORS {
            return Err("La scène dépasse 32 PNJ actifs".into());
        }
        let goal = goal.ok_or("Placez un but pour les PNJ avant de jouer")?;
        let mut geometry = NavGeometry::new();
        for b in blocks {
            let lo = b.center - b.half;
            let hi = b.center + b.half;
            let p = [
                [lo.x, lo.y, lo.z],
                [lo.x, lo.y, hi.z],
                [hi.x, lo.y, hi.z],
                [hi.x, lo.y, lo.z],
                [lo.x, hi.y, lo.z],
                [lo.x, hi.y, hi.z],
                [hi.x, hi.y, hi.z],
                [hi.x, hi.y, lo.z],
            ];
            geometry.add_triangles(
                &p,
                &[
                    [4, 5, 6],
                    [4, 6, 7],
                    [0, 3, 2],
                    [0, 2, 1],
                    [0, 1, 5],
                    [0, 5, 4],
                    [3, 7, 6],
                    [3, 6, 2],
                    [0, 4, 7],
                    [0, 7, 3],
                    [1, 2, 6],
                    [1, 6, 5],
                ],
                WALKABLE_AREA,
            );
        }
        let mesh = geometry.build(
            &NavMeshConfig {
                cell_size: 0.25,
                agent_radius: 0.3,
                ..NavMeshConfig::default()
            },
            &[],
        )?;
        let mut movers =
            NpcMovers::with_query(NavMeshQuery::shared(Arc::new(mesh), 4096), spawns.len());
        // Reject an invalid authored goal rather than starting an actor with an
        // unreachable fallback. The registered coordinate is the point on the mesh.
        let query = movers.crowd().query();
        let filter = QueryFilter::default();
        let extents = [0.6, 0.65, 0.6];
        let (target_poly, target) = query
            .find_nearest_polygon(xyz(goal), extents, &filter)
            .ok_or("Le but du PNJ doit être placé sur un sol accessible")?;
        let mut starts = Vec::with_capacity(spawns.len());
        for &(_, spawn, _) in spawns {
            let (poly, start) = query
                .find_nearest_polygon(xyz(spawn), extents, &filter)
                .ok_or("Chaque PNJ doit être placé sur un sol accessible")?;
            if !query
                .find_path(poly, target_poly, start, target, &filter)
                .is_some_and(|path| path.complete)
            {
                return Err("Un PNJ ne peut pas rejoindre son but".into());
            }
            starts.push(start);
        }
        movers.set_place(ACTIVITY, target);

        let book = Book::new(vec![Activity {
            id: ACTIVITY,
            priority: 0,
            available: Condition::new(0, 0)?,
            arrived: Condition::new(ARRIVED, 0)?,
            travel_limit: 1800,
            work_ticks: 90,
            relief: [900, 0, 0, 0],
        }])?;
        let mut actors = Vec::with_capacity(spawns.len());
        for (&(object, _, half_height), start) in spawns.iter().zip(starts) {
            movers.add(object, start, AgentParams::default())?;
            actors.push(Actor {
                object,
                half_height,
                routine: book.spawn(
                    Character {
                        accrual: [1, 0, 0, 0],
                        weight: [1000, 0, 0, 0],
                        variety: 0,
                    },
                    [700, 0, 0, 0],
                )?,
                completed: 0,
            });
        }
        Ok(Some(Self { movers, actors }))
    }

    pub(super) fn step(&mut self, world: &mut World) -> Result<()> {
        for a in &mut self.actors {
            let arrived = self.movers.arrived(a.object, ACTIVITY);
            let observations = Facts::from_masks(ARRIVED, if arrived { ARRIVED } else { 0 })?;
            let turn = a.routine.advance(observations);
            self.movers.follow(a.object, turn.order)?;
            if turn.completed.is_some() {
                a.completed = a.completed.saturating_add(1);
            }
        }
        self.movers.update(STEP)?;
        for a in &self.actors {
            let p = self.movers.position(a.object).ok_or("PNJ non suivi")?;
            world
                .get_mut::<Transform>(a.object)
                .ok_or("Objet du PNJ absent")?
                .translation = vec(p) + Vec3::Y * a.half_height;
        }
        Ok(())
    }

    pub(super) fn poses(&self, world: &World) -> Vec<Vec3> {
        self.actors
            .iter()
            .map(|a| world.get::<Transform>(a.object).unwrap().translation)
            .collect()
    }

    pub(super) fn completed(&self) -> u32 {
        self.actors.iter().map(|a| a.completed).sum()
    }
}
