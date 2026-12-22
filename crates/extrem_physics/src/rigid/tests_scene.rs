use super::*;
use crate::Gravity;
use extrem_app::App;
use extrem_ecs::Entity;
use extrem_math::{Quat, Transform, Vec3};
use extrem_scene::{Parent, Velocity};

const DT: f32 = 1.0 / 60.0;

fn app() -> App {
    let mut app = App::new();
    app.set_fixed_timestep(DT);
    app.add_plugin(RigidScenePlugin::default());
    actor(
        &mut app,
        BodySettings::fixed(cube(20.0, 0.5)),
        Vec3::new(0.0, -0.5, 0.0),
    );
    app
}

fn cube(half: f32, height: f32) -> Shape {
    Shape::cuboid(Vec3::new(half, height, half)).unwrap()
}

fn actor(app: &mut App, settings: BodySettings, at: Vec3) -> Entity {
    let e = app.world_mut().spawn(Transform::from_translation(at));
    app.world_mut()
        .insert(e, RigidActor::new(settings))
        .unwrap();
    e
}

fn crate_at(app: &mut App, at: Vec3) -> Entity {
    let e = actor(app, BodySettings::dynamic(cube(0.5, 0.5)), at);
    app.world_mut().insert(e, Velocity::default()).unwrap();
    e
}

/// Exactly `steps` fixed steps, whatever the rounding of the accumulator.
fn run(app: &mut App, steps: usize) {
    let time = extrem_app::Time {
        fixed_delta_seconds: DT,
        ..Default::default()
    };
    for _ in 0..steps {
        step_rigid_scene(app.world_mut(), time);
    }
}

fn scene(app: &App) -> &RigidScene {
    app.world().get_resource::<RigidScene>().unwrap()
}

fn position(app: &App, e: Entity) -> Vec3 {
    app.world().get::<Transform>(e).unwrap().translation
}

#[test]
fn the_plugin_drops_a_crate_on_the_floor_and_keeps_its_scale() {
    let mut app = app();
    let e = crate_at(&mut app, Vec3::new(0.0, 3.0, 0.0));
    app.world_mut().get_mut::<Transform>(e).unwrap().scale = Vec3::new(2.0, 3.0, 4.0);
    for _ in 0..180 {
        app.update(DT);
    }
    let t = *app.world().get::<Transform>(e).unwrap();
    assert!((t.translation.y - 0.5).abs() < 0.03, "{t:?}");
    assert_eq!(t.scale, Vec3::new(2.0, 3.0, 4.0));
    let stats = scene(&app).stats();
    assert_eq!((stats.bodies, stats.rejected, stats.fault), (2, 0, None));
    let body = scene(&app).body_of(e).unwrap();
    assert_eq!(scene(&app).entity_of(body), Some(e));
}

#[test]
fn moving_an_entity_or_its_velocity_moves_the_body() {
    let mut app = app();
    let e = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
    run(&mut app, 60);
    app.world_mut().get_mut::<Transform>(e).unwrap().translation = Vec3::new(5.0, 4.0, 0.0);
    run(&mut app, 1);
    let p = position(&app, e);
    assert!((p.x - 5.0).abs() < 1.0e-3 && p.y > 3.9, "{p:?}");
    *app.world_mut().get_mut::<Velocity>(e).unwrap() = Velocity(Vec3::new(3.0, 0.0, 0.0));
    run(&mut app, 10);
    assert!(position(&app, e).x > 5.4, "{:?}", position(&app, e));
}

#[test]
fn a_kinematic_entity_carries_what_it_holds_and_stops_with_it() {
    let mut app = app();
    let lift = actor(
        &mut app,
        BodySettings::kinematic(cube(1.0, 0.1)),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let load = crate_at(&mut app, Vec3::new(0.0, 1.6, 0.0));
    run(&mut app, 30);
    for _ in 0..60 {
        app.world_mut()
            .get_mut::<Transform>(lift)
            .unwrap()
            .translation
            .y += DT;
        run(&mut app, 1);
    }
    run(&mut app, 60);
    let (l, p) = (position(&app, lift), position(&app, load));
    assert!((l.y - 2.0).abs() < 1.0e-3, "stops where it was put: {l:?}");
    assert!((p.y - 2.6).abs() < 0.04, "{p:?}");
}

#[test]
fn contacts_name_entities_even_when_one_disappears() {
    let mut app = app();
    let zone = actor(
        &mut app,
        BodySettings::fixed(cube(1.0, 1.0)).with_sensor(true),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let e = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
    run(&mut app, 1);
    let of = |app: &App, kind| {
        scene(app).contacts().iter().any(|c| {
            c.kind == kind && c.is_sensor && [c.a, c.b].contains(&zone) && [c.a, c.b].contains(&e)
        })
    };
    assert!(of(&app, ContactEventKind::Added));
    app.world_mut().despawn(e).unwrap();
    run(&mut app, 1);
    assert!(of(&app, ContactEventKind::Removed));
    assert_eq!(scene(&app).body_of(e), None);
    run(&mut app, 1);
    assert!(scene(&app).contacts().is_empty());
    assert_eq!(scene(&app).stats().bodies, 2);
}

#[test]
fn replacing_or_removing_an_actor_updates_the_body() {
    let mut app = app();
    let e = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
    run(&mut app, 1);
    let first = scene(&app).body_of(e).unwrap();
    let ball = BodySettings::dynamic(Shape::sphere(0.5).unwrap());
    app.world_mut().insert(e, RigidActor::new(ball)).unwrap();
    run(&mut app, 1);
    let second = scene(&app).body_of(e).unwrap();
    assert_ne!(first, second);
    assert!(scene(&app).world().body(first).is_none());
    // A body removed behind the scene's back is declared again by its actor.
    let rigid = app.world_mut().get_resource_mut::<RigidScene>().unwrap();
    rigid.world_mut().remove_body(second);
    run(&mut app, 1);
    assert!(scene(&app).body_of(e).is_some_and(|b| b != second));
    app.world_mut().remove::<RigidActor>(e).unwrap();
    run(&mut app, 1);
    assert_eq!(scene(&app).body_of(e), None);
    assert_eq!(scene(&app).world().body_count(), 1);
}

#[test]
fn unusable_actors_are_counted_and_do_not_stop_the_others() {
    let mut app = app();
    let good = crate_at(&mut app, Vec3::new(5.0, 2.0, 0.0));
    let child = crate_at(&mut app, Vec3::new(1.0, 2.0, 0.0));
    app.world_mut().insert(child, Parent(good)).unwrap();
    let double = crate_at(&mut app, Vec3::new(2.0, 2.0, 0.0));
    app.world_mut()
        .insert(double, crate::RigidBody::default())
        .unwrap();
    let massless = actor(
        &mut app,
        BodySettings::dynamic(cube(0.5, 0.5)).with_mass(-1.0),
        Vec3::ZERO,
    );
    let broken = crate_at(&mut app, Vec3::new(f32::NAN, 2.0, 0.0));
    run(&mut app, 10);
    let stats = scene(&app).stats();
    assert_eq!((stats.bodies, stats.rejected), (2, 4));
    assert!(position(&app, good).y < 2.0);
    for e in [child, double, massless, broken] {
        assert_eq!(scene(&app).body_of(e), None);
    }
    // Repairing the entity is enough.
    *app.world_mut().get_mut::<Transform>(broken).unwrap() =
        Transform::from_translation(Vec3::new(-3.0, 2.0, 0.0));
    run(&mut app, 1);
    assert!(scene(&app).body_of(broken).is_some());
}

#[test]
fn an_actor_that_becomes_invalid_leaves_the_simulation_until_repaired() {
    let mut app = app();
    let lost = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
    let on_top = crate_at(&mut app, Vec3::new(0.0, 1.5, 0.0));
    run(&mut app, 10);
    assert!(position(&app, on_top).y > 1.4);
    let bad = Velocity(Vec3::new(f32::NAN, 0.0, 0.0));
    app.world_mut().insert(lost, bad).unwrap();
    run(&mut app, 60);
    // No body, the bad value is still there to see, and nothing holds the other crate.
    assert_eq!(scene(&app).body_of(lost), None);
    assert_eq!(scene(&app).stats().rejected, 1);
    assert!(app.world().get::<Velocity>(lost).unwrap().0.x.is_nan());
    assert!((position(&app, on_top).y - 0.5).abs() < 0.03);
    app.world_mut()
        .get_mut::<Transform>(lost)
        .unwrap()
        .translation = Vec3::new(5.0, 2.0, 0.0);
    app.world_mut().insert(lost, Velocity::default()).unwrap();
    run(&mut app, 10);
    assert!(scene(&app).body_of(lost).is_some());
    assert!(position(&app, lost).y < 2.0);
}

#[test]
fn gravity_comes_from_the_shared_resource() {
    let mut app = app();
    app.world_mut().insert_resource(Gravity(Vec3::ZERO));
    let e = crate_at(&mut app, Vec3::new(0.0, 3.0, 0.0));
    run(&mut app, 30);
    assert_eq!(position(&app, e).y, 3.0);
    app.world_mut()
        .insert_resource(Gravity(Vec3::new(f32::NAN, 0.0, 0.0)));
    run(&mut app, 1);
    assert_eq!(scene(&app).stats().fault, Some(RigidError::InvalidSettings));
}

#[test]
fn a_world_snapshot_replays_identically() {
    let build = || {
        let mut app = app();
        for i in 0..12 {
            let e = crate_at(
                &mut app,
                Vec3::new(0.3 * (i % 3) as f32, 1.0 + i as f32, 0.0),
            );
            app.world_mut().get_mut::<Transform>(e).unwrap().rotation =
                Quat::from_axis_angle(Vec3::Z, 0.1 * i as f32);
        }
        run(&mut app, 40);
        app
    };
    let mut app = build();
    let mut copy = app
        .world()
        .snapshot()
        .component::<Transform>()
        .component::<Velocity>()
        .component::<RigidActor>()
        .resource::<RigidScene>()
        .finish()
        .unwrap();
    run(&mut app, 60);
    let time = extrem_app::Time {
        fixed_delta_seconds: DT,
        ..Default::default()
    };
    for _ in 0..60 {
        step_rigid_scene(&mut copy, time);
    }
    let expected = scene(&app).world().save_state();
    let copied = copy.get_resource::<RigidScene>().unwrap();
    assert!(copied.world().save_state() == expected);
    let mut again = build();
    run(&mut again, 60);
    assert!(scene(&again).world().save_state() == expected);
}
