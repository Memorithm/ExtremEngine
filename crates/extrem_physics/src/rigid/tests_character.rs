use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn world() -> RigidWorld {
    RigidWorld::new(WorldSettings::default()).unwrap()
}

fn fixed_box(world: &mut RigidWorld, at: Vec3, half: Vec3) -> BodyId {
    world
        .add_body(BodySettings::fixed(Shape::cuboid(half).unwrap()).with_position(at))
        .unwrap()
}

/// Floor whose top face is at y = 0.
fn floor(world: &mut RigidWorld) -> BodyId {
    fixed_box(world, Vec3::new(0.0, -0.5, 0.0), Vec3::new(50.0, 0.5, 50.0))
}

/// Capsule 1.6 m tall: its bottom is 0.8 below its position.
fn character(at: Vec3) -> Character {
    Character::new(
        CharacterSettings::new(Shape::capsule(0.5, 0.3).unwrap()),
        at,
    )
    .unwrap()
}

fn run(world: &mut RigidWorld, c: &mut Character, velocity: Option<Vec3>, seconds: f32) {
    let frames = (seconds / DT).round() as usize;
    for _ in 0..frames {
        if let Some(v) = velocity {
            let vertical = c.velocity().y;
            c.set_velocity(Vec3::new(v.x, vertical + v.y, v.z)).unwrap();
        }
        c.update(world, DT).unwrap();
        world.step(DT).unwrap();
    }
}

#[test]
fn falls_and_lands_on_the_floor() {
    let mut w = world();
    floor(&mut w);
    let mut c = character(Vec3::new(0.0, 3.0, 0.0));
    run(&mut w, &mut c, None, 2.0);
    assert!(c.is_on_ground());
    assert!((c.position().y - 0.8).abs() < 0.05, "{:?}", c.position());
    assert!(c.velocity().y.abs() < 1.0e-4);
}

#[test]
fn walks_on_flat_ground() {
    let mut w = world();
    floor(&mut w);
    let mut c = character(Vec3::new(0.0, 0.85, 0.0));
    run(&mut w, &mut c, None, 0.5);
    run(&mut w, &mut c, Some(Vec3::new(2.0, 0.0, 0.0)), 1.0);
    assert!(c.is_on_ground());
    assert!((c.position().x - 2.0).abs() < 0.1, "{:?}", c.position());
    assert!((c.position().y - 0.8).abs() < 0.05);
}

#[test]
fn walls_block_and_slide() {
    let mut w = world();
    floor(&mut w);
    fixed_box(&mut w, Vec3::new(3.0, 2.0, 0.0), Vec3::new(0.5, 2.0, 20.0));
    let mut c = character(Vec3::new(0.0, 0.85, 0.0));
    run(&mut w, &mut c, Some(Vec3::new(2.0, 0.0, 1.0)), 3.0);
    let p = c.position();
    assert!(p.x < 2.5 - 0.29 && p.x > 2.0, "{p:?}");
    assert!(p.z > 2.5, "slides along the wall: {p:?}");
    assert!(c.is_on_ground());
}

fn ramp(world: &mut RigidWorld, degrees: f32) {
    let angle = degrees.to_radians();
    // A long thin box tilted about Z, rising towards +X from x = 1.
    let half = Vec3::new(5.0, 0.1, 5.0);
    let centre = Vec3::new(1.0 + 5.0 * angle.cos(), 5.0 * angle.sin() - 0.1, 0.0);
    world
        .add_body(
            BodySettings::fixed(Shape::cuboid(half).unwrap())
                .with_position(centre)
                .with_rotation(Quat::from_axis_angle(Vec3::Z, angle)),
        )
        .unwrap();
}

#[test]
fn climbs_walkable_slopes_only() {
    for (degrees, climbs) in [(30.0, true), (65.0, false)] {
        let mut w = world();
        floor(&mut w);
        ramp(&mut w, degrees);
        let mut c = character(Vec3::new(0.0, 0.85, 0.0));
        run(&mut w, &mut c, Some(Vec3::new(2.0, 0.0, 0.0)), 2.0);
        let height = c.position().y - 0.8;
        if climbs {
            assert!(height > 1.0, "{degrees}: {:?}", c.position());
        } else {
            assert!(height < 0.3, "{degrees}: {:?}", c.position());
        }
    }
}

#[test]
fn climbs_low_steps_but_not_high_ones() {
    for (step, climbs) in [(0.2, true), (0.5, false)] {
        let mut w = world();
        floor(&mut w);
        fixed_box(
            &mut w,
            Vec3::new(6.0, step * 0.5, 0.0),
            Vec3::new(5.0, step * 0.5, 5.0),
        );
        let mut c = character(Vec3::new(0.0, 0.85, 0.0));
        run(&mut w, &mut c, Some(Vec3::new(2.0, 0.0, 0.0)), 2.0);
        let p = c.position();
        if climbs {
            assert!(
                p.x > 2.5 && (p.y - 0.8 - step).abs() < 0.06,
                "{step}: {p:?}"
            );
            assert!(c.is_on_ground());
        } else {
            assert!(p.x < 1.0 && (p.y - 0.8).abs() < 0.06, "{step}: {p:?}");
        }
    }
}

#[test]
fn stays_on_ground_walking_down_steps() {
    let mut w = world();
    floor(&mut w);
    fixed_box(&mut w, Vec3::new(-4.0, 0.1, 0.0), Vec3::new(5.0, 0.1, 5.0));
    let mut c = character(Vec3::new(0.0, 1.05, 0.0));
    run(&mut w, &mut c, None, 0.5);
    assert!(c.is_on_ground());
    let mut always_grounded = true;
    for _ in 0..60 {
        c.set_velocity(Vec3::new(2.0, c.velocity().y, 0.0)).unwrap();
        c.update(&mut w, DT).unwrap();
        w.step(DT).unwrap();
        always_grounded &= c.is_on_ground();
    }
    assert!(always_grounded, "snaps down the 0.2 m step");
    assert!((c.position().y - 0.8).abs() < 0.05, "{:?}", c.position());
}

#[test]
fn rides_moving_platforms() {
    let mut w = world();
    let platform = w
        .add_body(
            BodySettings::kinematic(Shape::cuboid(Vec3::new(2.0, 0.25, 2.0)).unwrap())
                .with_position(Vec3::new(0.0, -0.25, 0.0)),
        )
        .unwrap();
    let mut c = character(Vec3::new(0.0, 0.85, 0.0));
    run(&mut w, &mut c, None, 0.25);
    assert_eq!(c.ground().body, Some(platform));
    let start = c.position();
    let mut target = w.body(platform).unwrap().position();
    for _ in 0..60 {
        target += Vec3::new(1.0, 0.0, 0.0) * DT;
        w.move_kinematic(platform, target, Quat::IDENTITY, DT)
            .unwrap();
        c.update(&mut w, DT).unwrap();
        w.step(DT).unwrap();
    }
    let moved = c.position() - start;
    assert!((moved.x - 1.0).abs() < 0.05, "{moved:?}");
    assert!(c.is_on_ground());
}

#[test]
fn pushes_dynamic_bodies() {
    let mut w = world();
    floor(&mut w);
    let crate_box = w
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.4, 0.4, 0.4)).unwrap())
                .with_position(Vec3::new(1.5, 0.4, 0.0))
                .with_mass(20.0),
        )
        .unwrap();
    let mut c = character(Vec3::new(0.0, 0.85, 0.0));
    run(&mut w, &mut c, Some(Vec3::new(1.5, 0.0, 0.0)), 2.0);
    let x = w.body(crate_box).unwrap().position().x;
    assert!(x > 2.0, "the crate was pushed: {x}");
    assert!(c.position().x < x - 0.6, "the character stays behind it");
}

#[test]
fn ignores_sensors_and_filtered_layers() {
    let mut w = world();
    floor(&mut w);
    w.add_body(
        BodySettings::fixed(Shape::cuboid(Vec3::new(0.5, 2.0, 5.0)).unwrap())
            .with_position(Vec3::new(2.0, 2.0, 0.0))
            .with_sensor(true),
    )
    .unwrap();
    w.add_body(
        BodySettings::fixed(Shape::cuboid(Vec3::new(0.5, 2.0, 5.0)).unwrap())
            .with_position(Vec3::new(4.0, 2.0, 0.0))
            .with_layer(CollisionLayer(3)),
    )
    .unwrap();
    let mut settings = CharacterSettings::new(Shape::capsule(0.5, 0.3).unwrap());
    settings.layer_mask = !CollisionLayer(3).bit();
    let mut c = Character::new(settings, Vec3::new(0.0, 0.85, 0.0)).unwrap();
    run(&mut w, &mut c, Some(Vec3::new(2.0, 0.0, 0.0)), 3.0);
    assert!(c.position().x > 5.5, "{:?}", c.position());
}

#[test]
fn recovers_from_penetration() {
    let mut w = world();
    floor(&mut w);
    let mut c = character(Vec3::new(0.0, 0.6, 0.0));
    c.update(&mut w, DT).unwrap();
    assert!(c.position().y >= 0.8 - 1.0e-3, "{:?}", c.position());
}

#[test]
fn slides_down_steep_slopes() {
    let mut w = world();
    floor(&mut w);
    ramp(&mut w, 65.0);
    // Drop onto the ramp, well above the floor.
    let mut c = character(Vec3::new(3.0, 6.5, 0.0));
    run(&mut w, &mut c, None, 3.0);
    assert!(c.position().x < 2.0, "slid back down: {:?}", c.position());
}

#[test]
fn rejects_invalid_settings() {
    let shape = Shape::capsule(0.5, 0.3).unwrap();
    let mut s = CharacterSettings::new(shape.clone());
    s.max_slope = 2.0;
    assert!(Character::new(s, Vec3::ZERO).is_err());
    let mut s = CharacterSettings::new(shape.clone());
    s.skin = 0.0;
    assert!(Character::new(s, Vec3::ZERO).is_err());
    let s =
        CharacterSettings::new(Shape::mesh(&[Vec3::ZERO, Vec3::X, Vec3::Z], &[[0, 1, 2]]).unwrap());
    assert!(Character::new(s, Vec3::ZERO).is_err());
    let mut c = character(Vec3::ZERO);
    assert!(c.update(&mut world(), 0.0).is_err());
}

#[test]
fn locked_rotation_bodies_stay_upright() {
    let mut w = world();
    ramp(&mut w, 30.0);
    floor(&mut w);
    let body = w
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.3, 0.9, 0.3)).unwrap())
                .with_position(Vec3::new(4.0, 4.0, 0.0))
                .with_rotation_locked(true),
        )
        .unwrap();
    for _ in 0..180 {
        w.step(DT).unwrap();
    }
    let b = w.body(body).unwrap();
    assert!(b.rotation().w.abs() > 0.9999, "{:?}", b.rotation());
    assert!(b.angular_velocity().length() < 1.0e-5);
}
