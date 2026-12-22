use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

/// Many separate piles, a rotating platform, motorised and breakable constraints, ragdolls.
fn busy_world() -> RigidWorld {
    let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
    w.add_body(
        BodySettings::fixed(Shape::cuboid(Vec3::new(100.0, 0.5, 100.0)).unwrap())
            .with_position(Vec3::new(0.0, -0.5, 0.0)),
    )
    .unwrap();
    let platform = w
        .add_body(
            BodySettings::kinematic(Shape::cuboid(Vec3::new(30.0, 0.2, 2.0)).unwrap())
                .with_position(Vec3::new(0.0, 0.2, -6.0))
                .with_angular_velocity(Vec3::new(0.0, 0.05, 0.0)),
        )
        .unwrap();
    assert!(w.body(platform).is_some());
    for pile in 0..60 {
        let x = (pile % 10) as f32 * 3.0 - 13.5;
        let z = (pile / 10) as f32 * 3.0 - 6.0;
        for level in 0..5 {
            let shape = match (pile + level) % 3 {
                0 => Shape::cuboid(Vec3::new(0.4, 0.3, 0.4)).unwrap(),
                1 => Shape::sphere(0.35).unwrap(),
                _ => Shape::capsule(0.2, 0.25).unwrap(),
            };
            w.add_body(BodySettings::dynamic(shape).with_position(Vec3::new(
                x + 0.03 * level as f32,
                0.9 + level as f32 * 0.9,
                z,
            )))
            .unwrap();
        }
    }
    let arm = w
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(1.0, 0.1, 0.1)).unwrap())
                .with_position(Vec3::new(20.0, 3.0, 0.0)),
        )
        .unwrap();
    w.add_constraint(ConstraintSettings::new(
        arm,
        None,
        ConstraintKind::Hinge {
            point: Vec3::new(19.0, 3.0, 0.0),
            axis: Vec3::Z,
            normal: Vec3::X,
            limits: None,
            motor: Motor::velocity(2.0, 500.0),
        },
    ))
    .unwrap();
    let ragdoll = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    for i in 0..3 {
        Ragdoll::spawn(
            &mut w,
            &ragdoll,
            Vec3::new(i as f32 * 2.0, 1.0, 14.0),
            Quat::from_axis_angle(Vec3::X, 0.3),
        )
        .unwrap();
    }
    w
}

fn advance(w: &mut RigidWorld, steps: usize) {
    for _ in 0..steps {
        w.step(DT).unwrap();
    }
}

#[test]
fn thread_count_never_changes_the_result() {
    let mut reference = busy_world();
    assert_eq!(reference.threads(), 1);
    let mut others: Vec<RigidWorld> = [2, 3, 8]
        .into_iter()
        .map(|n| {
            let mut w = busy_world();
            w.set_threads(n);
            w
        })
        .collect();
    let mut points = 0;
    for step in 0..120 {
        let stats = reference.step(DT).unwrap();
        points = points.max(stats.contact_points);
        for w in &mut others {
            assert_eq!(w.step(DT).unwrap(), stats, "step {step}");
            assert!(w.save_state() == reference.save_state(), "step {step}");
            assert_eq!(w.contacts(), reference.contacts());
            assert_eq!(w.contact_events(), reference.contact_events());
        }
    }
    assert!(points > 512, "enough work to use threads: {points}");
    others[0].set_threads(0);
    assert!(others[0].threads() >= 1);
}

#[test]
fn a_restored_world_replays_the_same_future() {
    let mut w = busy_world();
    advance(&mut w, 45);
    let saved = w.save_state();
    advance(&mut w, 60);
    let future = w.save_state();
    assert!(saved != future);

    // Rewinding the same world.
    w.restore_state(&saved).unwrap();
    assert!(w.save_state() == saved);
    assert!(w.contacts().is_empty() && w.contact_events().is_empty());
    advance(&mut w, 60);
    assert!(w.save_state() == future);

    // Loading into a world rebuilt from scratch.
    let mut rebuilt = busy_world();
    rebuilt.restore_state(&saved).unwrap();
    advance(&mut rebuilt, 60);
    assert!(rebuilt.save_state() == future);
}

#[test]
fn motors_and_pending_forces_are_part_of_the_state() {
    let mut w = busy_world();
    let hinge = w
        .constraints()
        .find(|c| matches!(c.settings().kind, ConstraintKind::Hinge { .. }))
        .unwrap()
        .id();
    let body = w.constraint(hinge).unwrap().settings().body_a;
    w.set_motor(
        hinge,
        Motor::position(0.5, f32::INFINITY, Spring::new(3.0, 1.0)),
    )
    .unwrap();
    w.add_force(body, Vec3::new(0.0, 0.0, 50.0)).unwrap();
    let saved = w.save_state();
    let mut other = busy_world();
    other.restore_state(&saved).unwrap();
    advance(&mut w, 10);
    advance(&mut other, 10);
    assert!(w.save_state() == other.save_state());
}

#[test]
fn settings_layers_and_terrain_edits_are_accounted_for() {
    let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
    let field = HeightField::new(4, 4, 1.0, vec![0.0; 16], None).unwrap();
    let ground = w
        .add_body(BodySettings::fixed(Shape::height_field(field)))
        .unwrap();
    let saved = w.save_state();
    // Settings and layers come back with the state.
    let mut moon = *w.settings();
    moon.gravity = Vec3::new(0.0, -1.6, 0.0);
    w.set_settings(moon).unwrap();
    w.layers_mut()
        .set_collides(CollisionLayer(1), CollisionLayer(2), false);
    w.restore_state(&saved).unwrap();
    assert_eq!(*w.settings(), WorldSettings::default());
    assert_eq!(*w.layers(), CollisionLayers::default());
    // Terrain is not saved: an edited ground no longer matches until it is put back.
    w.update_height_field(ground, 1, 1, 1, 1, &[0.5], None)
        .unwrap();
    assert!(w.restore_state(&saved).is_err());
    w.update_height_field(ground, 1, 1, 1, 1, &[0.0], None)
        .unwrap();
    assert!(w.restore_state(&saved).is_ok());
}

#[test]
fn damaged_or_foreign_states_are_refused_without_side_effects() {
    let mut w = busy_world();
    advance(&mut w, 30);
    let saved = w.save_state();
    advance(&mut w, 5);
    let before = w.save_state();
    let refused = |w: &mut RigidWorld, state: &[u8]| {
        assert_eq!(w.restore_state(state), Err(RigidError::InvalidState));
        assert!(w.save_state() == before);
    };
    refused(&mut w, &[]);
    refused(&mut w, &saved[..saved.len() - 1]);
    for at in [0, 5, 40, saved.len() / 2, saved.len() - 1] {
        let mut damaged = saved.clone();
        damaged[at] ^= 0x40;
        refused(&mut w, &damaged);
    }

    // Same number of bodies, but another mass.
    let single = |mass: f32| {
        let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
        w.add_body(BodySettings::dynamic(Shape::sphere(0.5).unwrap()).with_mass(mass))
            .unwrap();
        w
    };
    let light = single(1.0).save_state();
    assert!(single(2.0).restore_state(&light).is_err());
    assert!(single(1.0).restore_state(&light).is_ok());
    // Same explicit mass, but another shape, another material.
    let custom = |radius: f32, friction: f32| {
        let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
        w.add_body(
            BodySettings::dynamic(Shape::sphere(radius).unwrap())
                .with_mass(1.0)
                .with_friction(friction),
        )
        .unwrap();
        w
    };
    let state = custom(0.5, 0.4).save_state();
    assert!(custom(0.6, 0.4).restore_state(&state).is_err());
    assert!(custom(0.5, 0.5).restore_state(&state).is_err());
    assert!(custom(0.5, 0.4).restore_state(&state).is_ok());
    // Same bodies, but a constraint anchored elsewhere or another limit.
    let hung = |x: f32, half_angle: f32| {
        let mut w = custom(0.5, 0.4);
        let id = w.bodies().next().unwrap().id();
        w.add_constraint(ConstraintSettings::new(
            id,
            None,
            ConstraintKind::Cone {
                point: Vec3::new(x, 1.0, 0.0),
                axis: Vec3::Y,
                half_angle,
            },
        ))
        .unwrap();
        w
    };
    let state = hung(0.0, 0.5).save_state();
    assert!(hung(0.1, 0.5).restore_state(&state).is_err());
    assert!(hung(0.0, 0.6).restore_state(&state).is_err());
    assert!(hung(0.0, 0.5).restore_state(&state).is_ok());
    // A body removed since the save.
    let mut emptied = single(1.0);
    let id = emptied.bodies().next().unwrap().id();
    emptied.remove_body(id);
    assert!(emptied.restore_state(&light).is_err());
}
