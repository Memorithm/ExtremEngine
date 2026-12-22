//! Connects authored PNJ roles to the same fixed-step play world as the camera.
use super::*;
use extrem_engine::nav::{AgentParams, NavMeshConfig, NavMeshQuery, QueryFilter, WALKABLE_AREA};
use extrem_engine::navigation::{NavGeometry, NpcMovers};
use extrem_engine::npc::routine::{Activity, Book, Character, Order, Routine};
use extrem_engine::npc::{Condition, Facts};

const ARRIVED: u64 = 1;
const ACTIVITY: u16 = 1;
const PATROL_RETURN: u16 = 2;
const MAX_ACTORS: usize = 32;

#[derive(Clone)]
struct Actor {
    object: Entity,
    half_height: f32,
    mode: Movement,
    completed: u32,
    visual: Option<Visual>,
}

#[derive(Clone)]
struct Visual {
    skin: Arc<rig_preview::PlaySkin>,
    phase: f32,
    stationary_ticks: u8,
    previous: Option<Vec3>,
}

#[derive(Clone)]
enum Movement {
    Routine(Routine),
    Patrol { target: u16 },
}

#[derive(Clone)]
pub(super) struct Preview {
    movers: NpcMovers<'static, Entity>,
    actors: Vec<Actor>,
    routes: Arc<[Vec<[f32; 3]>]>,
}

impl Preview {
    pub(super) fn start(
        blocks: &[Bounds],
        spawns: &[(Entity, Vec3, f32)],
        goal: Option<Vec3>,
        patrol: Option<Vec3>,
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
        let mut routes = Vec::with_capacity(spawns.len());
        for &(_, spawn, _) in spawns {
            let (poly, start) = query
                .find_nearest_polygon(xyz(spawn), extents, &filter)
                .ok_or("Chaque PNJ doit être placé sur un sol accessible")?;
            let path = query
                .find_path(poly, target_poly, start, target, &filter)
                .filter(|path| path.complete)
                .ok_or("Un PNJ ne peut pas rejoindre son but")?;
            if let Some(corners) = query.find_straight_path(start, target, &path.polygons) {
                routes.push(corners.into_iter().map(|corner| corner.position).collect());
            }
            starts.push(start);
        }
        let patrol = if let Some(patrol) = patrol {
            let (return_poly, return_point) = query
                .find_nearest_polygon(xyz(patrol), extents, &filter)
                .ok_or("Le retour de patrouille doit être placé sur un sol accessible")?;
            if (vec(return_point) - vec(target)).length() < 1.0 {
                return Err("Écartez les deux points de patrouille d’au moins un mètre".into());
            }
            for (p0, p1, start, end) in [
                (target_poly, return_poly, target, return_point),
                (return_poly, target_poly, return_point, target),
            ] {
                let path = query
                    .find_path(p0, p1, start, end, &filter)
                    .filter(|path| path.complete)
                    .ok_or(
                        "Les deux points de patrouille doivent être reliés dans les deux sens",
                    )?;
                if let Some(corners) = query.find_straight_path(start, end, &path.polygons) {
                    routes.push(corners.into_iter().map(|corner| corner.position).collect());
                }
            }
            Some(return_point)
        } else {
            None
        };
        movers.set_place(ACTIVITY, target);
        if let Some(point) = patrol {
            movers.set_place(PATROL_RETURN, point);
        }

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
                mode: if patrol.is_some() {
                    Movement::Patrol { target: ACTIVITY }
                } else {
                    Movement::Routine(book.spawn(
                        Character {
                            accrual: [1, 0, 0, 0],
                            weight: [1000, 0, 0, 0],
                            variety: 0,
                        },
                        [700, 0, 0, 0],
                    )?)
                },
                completed: 0,
                visual: None,
            });
        }
        Ok(Some(Self {
            movers,
            actors,
            routes: routes.into(),
        }))
    }

    pub(super) fn attach_skin(
        &mut self,
        id: Entity,
        skin: Arc<rig_preview::PlaySkin>,
    ) -> Result<()> {
        let actor = self
            .actors
            .iter_mut()
            .find(|actor| actor.object == id)
            .ok_or("PNJ non suivi")?;
        actor.visual = Some(Visual {
            skin,
            phase: 0.,
            stationary_ticks: 2,
            previous: None,
        });
        Ok(())
    }

    pub(super) fn for_debug_line(&self, mut emit: impl FnMut(Vec3, Vec3, u32)) {
        let mesh = self.movers.crowd().query().mesh();
        let lift = Vec3::Y * 0.045;
        for poly in mesh.polygons().iter().take(1024) {
            for (i, &from) in poly.vertices.iter().enumerate() {
                let to = poly.vertices[(i + 1) % poly.vertices.len()];
                let color = if poly.neighbors[i].is_some() {
                    0x42c6a0
                } else {
                    0xffae5a
                };
                emit(
                    vec(mesh.vertices()[from as usize]) + lift,
                    vec(mesh.vertices()[to as usize]) + lift,
                    color,
                );
            }
        }
        for route in self.routes.iter() {
            for pair in route.windows(2).take(128) {
                emit(vec(pair[0]) + lift * 2., vec(pair[1]) + lift * 2., 0x72bcff);
            }
        }
    }

    pub(super) fn step(&mut self, world: &mut World) -> Result<()> {
        for a in &mut self.actors {
            let (order, completed) = match &mut a.mode {
                Movement::Routine(routine) => {
                    let arrived = self.movers.arrived(a.object, ACTIVITY);
                    let observations =
                        Facts::from_masks(ARRIVED, if arrived { ARRIVED } else { 0 })?;
                    let turn = routine.advance(observations);
                    (turn.order, turn.completed.is_some())
                }
                Movement::Patrol { target } => {
                    let reached = self.movers.arrived(a.object, *target);
                    if reached {
                        *target = if *target == ACTIVITY {
                            PATROL_RETURN
                        } else {
                            ACTIVITY
                        };
                    }
                    (Order::Approach(*target), reached)
                }
            };
            self.movers.follow(a.object, order)?;
            if completed {
                a.completed = a.completed.saturating_add(1);
            }
        }
        self.movers.update(STEP)?;
        for a in &mut self.actors {
            let at = vec(self.movers.position(a.object).ok_or("PNJ non suivi")?);
            let transform = world
                .get_mut::<Transform>(a.object)
                .ok_or("Objet du PNJ absent")?;
            transform.translation = at + Vec3::Y * a.half_height;
            let Some(v) = &mut a.visual else { continue };
            let delta = v
                .previous
                .replace(at)
                .map_or(Vec3::ZERO, |previous| at - previous);
            let distance = Vec3::new(delta.x, 0., delta.z).length();
            if distance > 0.001 {
                v.stationary_ticks = 0;
                v.phase = (v.phase + distance / 1.3).rem_euclid(1.);
                transform.rotation = Quat::from_axis_angle(Vec3::Y, delta.x.atan2(delta.z));
            } else {
                v.stationary_ticks = v.stationary_ticks.saturating_add(1);
            }
            let frame = if v.stationary_ticks >= 2 {
                &v.skin.rest
            } else {
                &v.skin.walk[(v.phase * 8.) as usize % 8]
            };
            let mesh = world
                .get_mut::<MeshInstance>(a.object)
                .ok_or("Maillage de PNJ absent")?;
            if !Arc::ptr_eq(&mesh.geometry, frame) {
                mesh.geometry = Arc::clone(frame);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_diagnostic_routes_around_a_fixed_wall() -> Result<()> {
        let floor = bounds(Transform {
            translation: Vec3::new(0., -0.25, 0.),
            scale: Vec3::new(16., 0.5, 16.),
            ..Transform::IDENTITY
        })?;
        let wall = bounds(Transform {
            translation: Vec3::Y,
            scale: Vec3::new(1., 2., 4.),
            ..Transform::IDENTITY
        })?;
        let mut world = World::new();
        let id = world.try_spawn(Transform::IDENTITY)?;
        let preview = Preview::start(
            &[floor, wall],
            &[(id, Vec3::new(-4., 0., 0.), 0.6)],
            Some(Vec3::new(4., 0., 0.)),
            None,
        )?
        .ok_or("PNJ de diagnostic absent")?;
        assert_eq!(preview.routes.len(), 1);
        assert!(preview.routes[0].iter().any(|point| point[2].abs() >= 2.0));
        let mut edges = 0;
        let mut route = 0;
        preview.for_debug_line(|_, _, color| {
            edges += usize::from(color == 0xffae5a);
            route += usize::from(color == 0x72bcff);
        });
        assert!(edges > 0 && route > 1);
        Ok(())
    }
}
