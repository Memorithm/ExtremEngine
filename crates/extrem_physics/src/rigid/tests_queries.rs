use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn zero_g() -> RigidWorld {
    RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap()
}

fn fixed_box(world: &mut RigidWorld, at: Vec3, half: Vec3) -> BodyId {
    world
        .add_body(BodySettings::fixed(Shape::cuboid(half).unwrap()).with_position(at))
        .unwrap()
}

#[test]
fn shape_cast_finds_the_first_impact() {
    let mut world = zero_g();
    let near = fixed_box(
        &mut world,
        Vec3::new(5.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 1.0),
    );
    let far = fixed_box(
        &mut world,
        Vec3::new(9.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 1.0),
    );
    let sphere = Shape::sphere(0.5).unwrap();
    let hit = world
        .cast_shape(
            &sphere,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::new(10.0, 0.0, 0.0),
            u32::MAX,
            None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(hit.body, near);
    assert!((hit.fraction - 0.35).abs() < 2.0e-3, "{hit:?}");
    assert!(hit.normal.x < -0.99);
    assert!((hit.point.x - 4.0).abs() < 1.0e-2);
    let skip = world
        .cast_shape(
            &sphere,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::new(10.0, 0.0, 0.0),
            u32::MAX,
            Some(near),
        )
        .unwrap()
        .unwrap();
    assert_eq!(skip.body, far);
    assert!(
        world
            .cast_shape(
                &sphere,
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::new(0.0, 10.0, 0.0),
                u32::MAX,
                None
            )
            .unwrap()
            .is_none()
    );
    let inside = world
        .cast_shape(
            &sphere,
            Vec3::new(5.0, 0.0, 0.0),
            Quat::IDENTITY,
            Vec3::X,
            u32::MAX,
            None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(inside.fraction, 0.0);
    assert!(
        world
            .cast_shape(
                &Shape::sphere(0.5).unwrap(),
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::new(f32::NAN, 0.0, 0.0),
                u32::MAX,
                None
            )
            .is_err()
    );
}

#[test]
fn shape_cast_lands_on_a_height_field() {
    let mut world = zero_g();
    let heights = vec![1.0; 11 * 11];
    let terrain = world
        .add_body(
            BodySettings::fixed(Shape::height_field(
                HeightField::new(11, 11, 1.0, heights, None).unwrap(),
            ))
            .with_position(Vec3::new(-5.0, 0.0, -5.0)),
        )
        .unwrap();
    let capsule = Shape::capsule(0.5, 0.25).unwrap();
    let hit = world
        .cast_shape(
            &capsule,
            Vec3::new(0.3, 5.0, 0.2),
            Quat::IDENTITY,
            Vec3::new(0.0, -10.0, 0.0),
            u32::MAX,
            None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(hit.body, terrain);
    // The capsule bottom (y - 0.75) meets the ground at y = 1 after 3.25 m.
    assert!((hit.fraction - 0.325).abs() < 2.0e-3, "{hit:?}");
    assert!(hit.normal.y > 0.99);
    // From below, the one-sided surface is not hit.
    assert!(
        world
            .cast_shape(
                &capsule,
                Vec3::new(0.3, -3.0, 0.2),
                Quat::IDENTITY,
                Vec3::new(0.0, 10.0, 0.0),
                u32::MAX,
                None
            )
            .unwrap()
            .is_none()
    );
}

#[test]
fn overlap_and_point_queries() {
    let mut world = zero_g();
    let a = fixed_box(&mut world, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0));
    let hull = world
        .add_body(
            BodySettings::fixed(
                Shape::convex_hull(&[
                    Vec3::new(0.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    Vec3::new(0.0, 0.0, 1.0),
                ])
                .unwrap(),
            )
            .with_position(Vec3::new(4.0, 0.0, 0.0)),
        )
        .unwrap();
    let floor = world
        .add_body(BodySettings::fixed(
            Shape::mesh(
                &[
                    Vec3::new(-10.0, -3.0, -10.0),
                    Vec3::new(10.0, -3.0, -10.0),
                    Vec3::new(0.0, -3.0, 10.0),
                ],
                &[[0, 2, 1]],
            )
            .unwrap(),
        ))
        .unwrap();
    let probe = Shape::sphere(0.5).unwrap();
    assert_eq!(
        world
            .overlap_shape(&probe, Vec3::new(1.4, 0.0, 0.0), Quat::IDENTITY, u32::MAX)
            .unwrap(),
        vec![a]
    );
    assert!(
        world
            .overlap_shape(&probe, Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY, u32::MAX)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        world
            .overlap_shape(&probe, Vec3::new(0.0, -3.2, 0.0), Quat::IDENTITY, u32::MAX)
            .unwrap(),
        vec![floor]
    );
    let bar = Shape::compound(vec![
        CompoundChild {
            shape: Shape::sphere(0.2).unwrap(),
            position: Vec3::new(-1.5, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
        CompoundChild {
            shape: Shape::sphere(0.2).unwrap(),
            position: Vec3::new(1.5, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
    ])
    .unwrap();
    assert_eq!(
        world
            .overlap_shape(&bar, Vec3::new(2.6, 0.2, 0.2), Quat::IDENTITY, u32::MAX)
            .unwrap(),
        vec![a, hull]
    );
    assert_eq!(
        world.bodies_at_point(Vec3::new(0.5, 0.5, 0.5), u32::MAX),
        vec![a]
    );
    assert_eq!(
        world.bodies_at_point(Vec3::new(4.2, 0.2, 0.2), u32::MAX),
        vec![hull]
    );
    assert!(
        world
            .bodies_at_point(Vec3::new(4.6, 0.6, 0.6), u32::MAX)
            .is_empty()
    );
    assert!(
        world
            .bodies_at_point(Vec3::new(0.0, -3.0, 0.0), u32::MAX)
            .is_empty()
    );
}

#[test]
fn ray_cast_all_is_sorted() {
    let mut world = zero_g();
    let c = fixed_box(
        &mut world,
        Vec3::new(9.0, 0.0, 0.0),
        Vec3::new(0.5, 0.5, 0.5),
    );
    let a = fixed_box(
        &mut world,
        Vec3::new(3.0, 0.0, 0.0),
        Vec3::new(0.5, 0.5, 0.5),
    );
    let b = fixed_box(
        &mut world,
        Vec3::new(6.0, 0.0, 0.0),
        Vec3::new(0.5, 0.5, 0.5),
    );
    let hits = world.cast_ray_all(Vec3::ZERO, Vec3::X, 20.0, u32::MAX);
    let order: Vec<BodyId> = hits.iter().map(|h| h.body).collect();
    assert_eq!(order, vec![a, b, c]);
    assert!((hits[1].distance - 5.5).abs() < 1.0e-4);
    assert_eq!(
        world.cast_ray_all(Vec3::ZERO, Vec3::X, 4.0, u32::MAX).len(),
        1
    );
}

#[test]
fn linear_cast_stops_fast_bodies_at_thin_walls() {
    let shoot = |quality: MotionQuality| {
        let mut world = zero_g();
        fixed_box(
            &mut world,
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(0.05, 2.0, 2.0),
        );
        let bullet = world
            .add_body(
                BodySettings::dynamic(Shape::sphere(0.1).unwrap())
                    .with_position(Vec3::new(2.3, 0.0, 0.0))
                    .with_linear_velocity(Vec3::new(300.0, 0.0, 0.0))
                    .with_motion_quality(quality),
            )
            .unwrap();
        for _ in 0..30 {
            world.step(DT).unwrap();
        }
        world.body(bullet).unwrap().position().x
    };
    assert!(
        shoot(MotionQuality::Discrete) > 10.0,
        "discrete bullet should tunnel"
    );
    let x = shoot(MotionQuality::LinearCast);
    assert!(x < 4.95 && x > 4.7, "swept bullet at {x}");
}

#[test]
fn sensors_report_without_pushing() {
    let mut world = RigidWorld::default();
    let zone = world
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(2.0, 0.5, 2.0)).unwrap())
                .with_position(Vec3::new(0.0, 5.0, 0.0))
                .with_sensor(true),
        )
        .unwrap();
    let ball = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.2).unwrap())
                .with_position(Vec3::new(0.0, 7.0, 0.0)),
        )
        .unwrap();
    let mut added = 0;
    let mut removed = 0;
    for _ in 0..90 {
        world.step(DT).unwrap();
        for e in world.contact_events() {
            assert_eq!((e.body_a, e.body_b), (zone, ball));
            assert!(e.is_sensor);
            match e.kind {
                ContactEventKind::Added => added += 1,
                ContactEventKind::Removed => removed += 1,
                ContactEventKind::Persisted => {}
            }
        }
    }
    assert_eq!((added, removed), (1, 1));
    // Free fall for 1.5 s from rest, minus the light default damping.
    let v = world.body(ball).unwrap().linear_velocity().y;
    assert!(v < -14.0, "ball was slowed by the sensor: {v}");
}

#[test]
fn contact_events_follow_touching_pairs() {
    let mut world = RigidWorld::default();
    let ground = fixed_box(
        &mut world,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(10.0, 0.5, 10.0),
    );
    let ball = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.5).unwrap())
                .with_position(Vec3::new(0.0, 1.0, 0.0)),
        )
        .unwrap();
    let mut kinds = Vec::new();
    for _ in 0..180 {
        world.step(DT).unwrap();
        for e in world.contact_events() {
            assert_eq!((e.body_a, e.body_b), (ground, ball));
            assert!(!e.is_sensor);
            if kinds.last() != Some(&e.kind) {
                kinds.push(e.kind);
            }
        }
    }
    // Lands once, then rests and falls asleep without a removal.
    assert_eq!(
        kinds,
        vec![ContactEventKind::Added, ContactEventKind::Persisted]
    );
    assert!(world.body(ball).unwrap().is_sleeping());
    // Lifting it away ends the contact.
    world
        .set_transform(ball, Vec3::new(0.0, 5.0, 0.0), Quat::IDENTITY)
        .unwrap();
    world.step(DT).unwrap();
    assert_eq!(world.contact_events().len(), 1);
    assert_eq!(world.contact_events()[0].kind, ContactEventKind::Removed);
}
