//! Two characters live in the same scene without player commands.

use extrem_ecs::World;
use extrem_engine::npc::routine::{Activity, Book, Character, Drives, Order, Routine, Turn};
use extrem_engine::npc::{Condition, Facts};
use extrem_engine::{Engine, Entity, Stage};

const EAT: u16 = 1;
const REST: u16 = 2;
const WORK: u16 = 3;
const SOCIAL: u16 = 4;
const SHELTER: u16 = 5;
const CALM: u64 = 1 << 8;
const SHOP: u64 = 1 << 9;
const BOTH: Drives = [370, 125, 480, 480];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Resident {
    x: i16,
    order: Order,
}

#[derive(Clone, Debug, Default)]
struct Village {
    tick: u32,
    /// Time interval when the cafe is closed, no player input needed.
    closure: Option<(u32, u32)>,
    incident: Option<(u32, u32)>,
    log: Vec<Row>,
}

type Row = (u32, Entity, i16, Drives, Turn);

fn location(id: u16) -> i16 {
    [0, -2, 0, 3, -4, 1][usize::from(id)]
}

fn day() -> (Engine, [Entity; 2]) {
    let mut engine = Engine::new();
    let book = Book::new(
        [
            (EAT, 0, SHOP | CALM, 0, 0),
            (REST, 0, CALM, 0, 1),
            (WORK, 0, CALM, 0, 2),
            (SOCIAL, 0, CALM, 0, 3),
            (SHELTER, 5, 0, CALM, 1),
        ]
        .map(|(id, priority, yes, no, drive)| {
            let mut relief = [0; 4];
            relief[drive] = 540;
            Activity {
                id,
                priority,
                available: Condition::new(yes, no).unwrap(),
                arrived: Condition::new(1 << (id - 1), 0).unwrap(),
                travel_limit: 12,
                work_ticks: 2,
                relief,
            }
        })
        .to_vec(),
    )
    .unwrap();
    let inhabitants = [[650, 400, 960, 120], [650, 400, 120, 960]].map(|weight| {
        let actor = engine.world_mut().spawn(
            book.spawn(
                Character {
                    accrual: [32, 19, 28, 28],
                    weight,
                    variety: 140,
                },
                BOTH,
            )
            .unwrap(),
        );
        engine
            .world_mut()
            .insert(
                actor,
                Resident {
                    x: 0,
                    order: Order::Idle,
                },
            )
            .unwrap();
        actor
    });
    engine.world_mut().insert_resource(Village {
        closure: Some((9, 15)),
        incident: Some((5, 8)),
        ..Village::default()
    });
    engine
        .app_mut()
        .add_systems(Stage::FixedUpdate, |world, _| village_step(world));
    (engine, inhabitants)
}

fn village_step(world: &mut World) {
    let village = world.get_resource_mut::<Village>().unwrap();
    village.tick += 1;
    let tick = village.tick;
    let active =
        |window: Option<(u32, u32)>| window.is_some_and(|(lo, hi)| (lo..hi).contains(&tick));
    let calm = !active(village.incident);
    let shop = !active(village.closure);
    let mut actors: Vec<_> = world.iter::<Resident>().map(|(e, _)| e).collect();
    actors.sort_unstable();
    for actor in actors {
        let mut resident = *world.get::<Resident>(actor).unwrap();
        if let Order::Approach(id) = resident.order {
            // Validate the previous order before applying movement this step.
            if ((id == SHELTER) != calm) && (id != EAT || shop) {
                resident.x += (location(id) - resident.x).signum();
            }
        }
        let mut values = (if calm { CALM } else { 0 }) | (if shop { SHOP } else { 0 });
        for id in EAT..=SHELTER {
            if resident.x == location(id) {
                values |= 1 << (id - 1);
            }
        }
        let brain = world.get_mut::<Routine>(actor).unwrap();
        let turn = brain.advance(Facts::from_masks(CALM | SHOP | 31, values).unwrap());
        let needs = brain.needs();
        resident.order = turn.order;
        *world.get_mut::<Resident>(actor).unwrap() = resident;
        world
            .get_resource_mut::<Village>()
            .unwrap()
            .log
            .push((tick, actor, resident.x, needs, turn));
    }
}

fn run(engine: &mut Engine, steps: usize) {
    let dt = engine.config().fixed_delta_seconds;
    for _ in 0..steps {
        engine.tick(dt).unwrap();
    }
}

fn report(engine: &Engine) -> &[Row] {
    &engine.world().get_resource::<Village>().unwrap().log
}

fn main() {
    let (mut engine, _) = day();
    run(&mut engine, 40);
    for &(tick, actor, x, needs, turn) in report(&engine) {
        if turn.completed.is_some() || turn.interrupted.is_some() || tick == 1 {
            println!("step={tick} actor={actor:?} x={x} needs={needs:?} {turn:?}");
        }
    }
}

#[test]
fn same_needs_and_place_but_personality_changes_the_days() {
    let (mut engine, [methodical, outgoing]) = day();
    run(&mut engine, 40);
    let rows = report(&engine);
    assert_eq!(rows.len(), 80);
    assert_eq!(rows[0].3, rows[1].3);
    assert_eq!(rows[0].1, methodical);
    assert_eq!(rows[0].4.order, Order::Approach(WORK));
    assert_eq!(rows[1].1, outgoing);
    assert_eq!(rows[1].4.order, Order::Approach(SOCIAL));
    for (actor, favorite) in [(methodical, WORK), (outgoing, SOCIAL)] {
        assert!(
            rows.iter()
                .any(|r| r.1 == actor && r.0 < 8 && r.4.interrupted.is_some())
        );
        assert!(
            rows.iter()
                .any(|r| r.1 == actor && r.4.completed == Some(favorite))
        );
        assert!(
            rows.iter()
                .any(|r| r.1 == actor && r.4.completed == Some(EAT))
        );
    }
    assert!(
        rows.iter()
            .filter(|r| (9..15).contains(&r.0))
            .all(|r| { !matches!(r.4.order, Order::Approach(EAT) | Order::Perform(EAT)) })
    );
}

#[cfg(test)]
fn checkpoint_base(world: &World) -> extrem_ecs::SnapshotBuilder<'_> {
    use extrem_engine::{Gravity, Input, PhysicsStats, Time, TransformPropagationStats};
    use extrem_physics::PhysicsFault;

    world
        .snapshot()
        .component::<Resident>()
        .resource::<Village>()
        .resource::<Gravity>()
        .resource::<PhysicsStats>()
        .resource::<PhysicsFault>()
        .resource::<TransformPropagationStats>()
        .resource::<Time>()
        .resource::<Input>()
}

#[cfg(test)]
fn checkpoint(world: &World) -> World {
    checkpoint_base(world)
        .component::<Routine>()
        .finish()
        .unwrap()
}

#[test]
fn restore_mid_plan_replays_and_a_changed_scene_diverges() {
    let (mut engine, _) = day();
    run(&mut engine, 2);
    assert_eq!(
        checkpoint_base(engine.world()).finish().err(),
        Some(extrem_ecs::IncompleteSnapshot {
            component_types: 1,
            resource_types: 0
        })
    );
    let saved = checkpoint(engine.world());
    run(&mut engine, 38);
    let expected = report(&engine).to_vec();
    for _ in 0..2 {
        *engine.world_mut() = checkpoint(&saved);
        run(&mut engine, 38);
        assert_eq!(report(&engine), expected);
    }
    *engine.world_mut() = saved;
    engine
        .world_mut()
        .get_resource_mut::<Village>()
        .unwrap()
        .incident = None;
    run(&mut engine, 38);
    assert_ne!(report(&engine), expected);
    assert!(!report(&engine).iter().any(|r| r.0 == 5
        && r.4.interrupted == Some((SOCIAL, extrem_engine::npc::routine::Stop::Unavailable))));
}
