use super::collide::{collide, distance, penetration};
use super::shape::Placed;
use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn ground(world: &mut RigidWorld) -> BodyId {
    world
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(50.0, 0.5, 50.0)).unwrap())
                .with_position(Vec3::new(0.0, -0.5, 0.0)),
        )
        .unwrap()
}

fn run(world: &mut RigidWorld, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        world.step(DT).unwrap();
    }
}

fn cube_points(h: f32) -> Vec<Vec3> {
    let mut pts = Vec::new();
    for x in [-h, h] {
        for y in [-h, h] {
            for z in [-h, h] {
                pts.push(Vec3::new(x, y, z));
            }
        }
    }
    pts
}

#[test]
fn distance_between_separated_spheres() {
    let a = Shape::sphere(1.0).unwrap();
    let b = Shape::sphere(0.5).unwrap();
    let pa = Placed::new(&a, Vec3::ZERO, Quat::IDENTITY);
    let pb = Placed::new(&b, Vec3::new(3.0, 0.0, 0.0), Quat::IDENTITY);
    let d = distance(&pa, &pb, false);
    assert!(!d.overlap);
    assert!((d.distance - 1.5).abs() < 1.0e-3, "{}", d.distance);
}

#[test]
fn penetration_depth_of_overlapping_boxes() {
    let s = Shape::Box {
        half_extents: Vec3::new(1.0, 1.0, 1.0),
        convex_radius: 0.0,
    };
    let pa = Placed::new(&s, Vec3::ZERO, Quat::IDENTITY);
    let pb = Placed::new(&s, Vec3::new(0.0, 1.8, 0.1), Quat::IDENTITY);
    let d = distance(&pa, &pb, false);
    assert!(d.overlap);
    let p = penetration(&pa, &pb, &d).unwrap();
    assert!((p.depth - 0.2).abs() < 1.0e-3, "{}", p.depth);
    assert!(p.normal.dot(Vec3::Y) > 0.999, "{:?}", p.normal);
}

#[test]
fn box_on_box_manifold_has_four_points() {
    let a = Shape::cuboid(Vec3::new(2.0, 0.5, 2.0)).unwrap();
    let b = Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap();
    let pa = Placed::new(&a, Vec3::ZERO, Quat::IDENTITY);
    let pb = Placed::new(
        &b,
        Vec3::new(0.3, 0.99, -0.2),
        Quat::from_axis_angle(Vec3::Y, 0.4),
    );
    let m = collide(&pa, &pb, 0.02).unwrap();
    assert_eq!(m.points.len(), 4);
    assert!(m.normal.dot(Vec3::Y) > 0.999);
    for p in &m.points {
        assert!((p.depth - 0.01).abs() < 2.0e-3, "{}", p.depth);
    }
}

#[test]
fn hull_mass_matches_analytic_box() {
    let hull = Shape::convex_hull(&cube_points(0.5)).unwrap();
    let cube = Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap();
    let mh = hull.mass_properties(1000.0);
    let mc = cube.mass_properties(1000.0);
    assert!((mh.mass - mc.mass).abs() < 1.0e-2);
    assert!(mh.center_of_mass.length() < 1.0e-5);
    for i in 0..3 {
        let a = mh.inertia.cols[i];
        let b = mc.inertia.cols[i];
        assert!((a - b).length() < 1.0e-2, "{a:?} vs {b:?}");
    }
    if let Shape::ConvexHull(h) = &hull {
        assert_eq!(h.faces().len(), 6);
        assert_eq!(h.points().len(), 8);
    }
}

#[test]
fn invalid_inputs_are_rejected() {
    assert_eq!(Shape::sphere(-1.0), Err(RigidError::InvalidShape));
    assert_eq!(Shape::capsule(f32::NAN, 1.0), Err(RigidError::InvalidShape));
    assert!(Shape::convex_hull(&[Vec3::ZERO; 4]).is_err());
    let flat = [Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::new(1.0, 0.0, 1.0)];
    assert!(Shape::convex_hull(&flat).is_err());
    let mut world = RigidWorld::default();
    let sphere = Shape::sphere(1.0).unwrap();
    assert_eq!(
        world.add_body(BodySettings::dynamic(sphere.clone()).with_mass(0.0)),
        Err(RigidError::InvalidMass)
    );
    assert_eq!(
        world.add_body(BodySettings::dynamic(sphere).with_position(Vec3::new(
            f32::INFINITY,
            0.0,
            0.0
        ))),
        Err(RigidError::InvalidTransform)
    );
    assert_eq!(world.step(0.0), Err(RigidError::InvalidTimeStep));
    assert_eq!(world.body_count(), 0);
}

#[test]
fn sphere_comes_to_rest_on_ground() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let ball = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.5).unwrap())
                .with_position(Vec3::new(0.0, 3.0, 0.0)),
        )
        .unwrap();
    run(&mut world, 3.0);
    let b = world.body(ball).unwrap();
    assert!((b.position().y - 0.5).abs() < 0.03, "{:?}", b.position());
    assert!(b.linear_velocity().length() < 0.05);
}

#[test]
fn box_stack_is_stable_and_sleeps() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let mut ids = Vec::new();
    for i in 0..6 {
        ids.push(
            world
                .add_body(
                    BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap())
                        .with_position(Vec3::new(0.0, 0.5 + i as f32 * 1.0, 0.0))
                        .with_friction(0.6),
                )
                .unwrap(),
        );
    }
    run(&mut world, 6.0);
    for (i, id) in ids.iter().enumerate() {
        let b = world.body(*id).unwrap();
        let p = b.position();
        assert!((p.x.abs() + p.z.abs()) < 0.05, "box {i} drifted to {p:?}");
        assert!((p.y - (0.5 + i as f32)).abs() < 0.06, "box {i} at {p:?}");
        assert!(b.is_sleeping(), "box {i} still awake");
    }
}

#[test]
fn restitution_makes_a_ball_bounce() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let ball = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.25).unwrap())
                .with_position(Vec3::new(0.0, 2.0, 0.0))
                .with_restitution(0.8),
        )
        .unwrap();
    let mut max_up = 0.0_f32;
    for _ in 0..90 {
        world.step(DT).unwrap();
        max_up = max_up.max(world.body(ball).unwrap().linear_velocity().y);
    }
    // Impact speed is about 5.9 m/s.
    assert!(max_up > 3.5, "rebound speed {max_up}");
}

#[test]
fn friction_holds_or_releases_a_box_on_a_slope() {
    let slope = Quat::from_axis_angle(Vec3::Z, 0.35); // about 20 degrees
    let normal = slope.rotate_vec3(Vec3::Y);
    let make = |friction: f32| {
        let mut world = RigidWorld::default();
        world
            .add_body(
                BodySettings::fixed(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap())
                    .with_rotation(slope)
                    .with_position(normal * -0.5)
                    .with_friction(friction),
            )
            .unwrap();
        let id = world
            .add_body(
                BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap())
                    .with_rotation(slope)
                    .with_position(normal * 0.5)
                    .with_friction(friction),
            )
            .unwrap();
        run(&mut world, 2.0);
        world.body(id).unwrap().position() - normal * 0.5
    };
    let held = make(1.0);
    let slid = make(0.05);
    assert!(held.length() < 0.1, "high friction moved to {held:?}");
    assert!(slid.x < -2.0, "low friction stayed at {slid:?}");
}

#[test]
fn capsule_and_hull_rest_on_ground() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let capsule = world
        .add_body(
            BodySettings::dynamic(Shape::capsule(0.5, 0.3).unwrap())
                .with_position(Vec3::new(-2.0, 2.0, 0.0))
                .with_rotation(Quat::from_axis_angle(Vec3::Z, 1.5707964)),
        )
        .unwrap();
    let pyramid = Shape::convex_hull(&[
        Vec3::new(-0.5, 0.0, -0.5),
        Vec3::new(0.5, 0.0, -0.5),
        Vec3::new(0.5, 0.0, 0.5),
        Vec3::new(-0.5, 0.0, 0.5),
        Vec3::new(0.0, 0.8, 0.0),
    ])
    .unwrap();
    let hull = world
        .add_body(BodySettings::dynamic(pyramid).with_position(Vec3::new(2.0, 1.0, 0.0)))
        .unwrap();
    run(&mut world, 4.0);
    let c = world.body(capsule).unwrap();
    assert!(
        (c.position().y - 0.3).abs() < 0.04,
        "capsule at {:?}",
        c.position()
    );
    let h = world.body(hull).unwrap();
    assert!(h.position().y.abs() < 0.04, "pyramid at {:?}", h.position());
    assert!(h.rotation().rotate_vec3(Vec3::Y).y > 0.99);
}

#[test]
fn layers_filter_collisions() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let ghost_layer = CollisionLayer(3);
    world
        .layers_mut()
        .set_collides(CollisionLayer::default(), ghost_layer, false);
    let ghost = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.5).unwrap())
                .with_position(Vec3::new(0.0, 2.0, 0.0))
                .with_layer(ghost_layer),
        )
        .unwrap();
    run(&mut world, 1.5);
    assert!(world.body(ghost).unwrap().position().y < -1.0);
}

#[test]
fn ray_cast_returns_closest_hit() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let near = world
        .add_body(
            BodySettings::fixed(Shape::sphere(1.0).unwrap())
                .with_position(Vec3::new(5.0, 1.0, 0.0))
                .with_user_data(7),
        )
        .unwrap();
    world
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(1.0, 1.0, 1.0)).unwrap())
                .with_position(Vec3::new(10.0, 1.0, 0.0)),
        )
        .unwrap();
    let hit = world
        .cast_ray(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 100.0, u32::MAX)
        .unwrap();
    assert_eq!(hit.body, near);
    assert_eq!(hit.user_data, 7);
    assert!((hit.distance - 4.0).abs() < 1.0e-4);
    assert!(hit.normal.dot(neg_x()) > 0.999);
    let down = world
        .cast_ray(
            Vec3::new(-3.0, 5.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            100.0,
            u32::MAX,
        )
        .unwrap();
    assert!((down.distance - 5.0).abs() < 1.0e-4);
    assert!(
        world
            .cast_ray(Vec3::new(0.0, 5.0, 0.0), Vec3::Y, 100.0, u32::MAX)
            .is_none()
    );
    assert!(
        world
            .cast_ray(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 100.0, 0)
            .is_none()
    );
}

fn neg_x() -> Vec3 {
    Vec3::new(-1.0, 0.0, 0.0)
}

#[test]
fn kinematic_platform_carries_a_box() {
    let mut world = RigidWorld::default();
    let platform = world
        .add_body(BodySettings::kinematic(
            Shape::cuboid(Vec3::new(2.0, 0.25, 2.0)).unwrap(),
        ))
        .unwrap();
    let crate_id = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.3, 0.3, 0.3)).unwrap())
                .with_position(Vec3::new(0.0, 0.55, 0.0))
                .with_friction(1.0),
        )
        .unwrap();
    for i in 0..120 {
        let target = Vec3::new(0.0, (i + 1) as f32 * DT * 0.5, 0.0);
        world
            .move_kinematic(platform, target, Quat::IDENTITY, DT)
            .unwrap();
        world.step(DT).unwrap();
    }
    let p = world.body(platform).unwrap().position();
    let c = world.body(crate_id).unwrap().position();
    assert!((p.y - 1.0).abs() < 1.0e-3, "{p:?}");
    assert!(
        (c.y - (p.y + 0.55)).abs() < 0.05,
        "crate {c:?} platform {p:?}"
    );
}

#[test]
fn sleeping_body_wakes_when_hit() {
    let mut world = RigidWorld::default();
    ground(&mut world);
    let resting = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap())
                .with_position(Vec3::new(0.0, 0.5, 0.0)),
        )
        .unwrap();
    run(&mut world, 2.0);
    assert!(world.body(resting).unwrap().is_sleeping());
    world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.3).unwrap())
                .with_position(Vec3::new(-3.0, 0.5, 0.0))
                .with_linear_velocity(Vec3::new(8.0, 0.0, 0.0)),
        )
        .unwrap();
    run(&mut world, 0.5);
    let b = world.body(resting).unwrap();
    assert!(
        b.position().x > 0.05,
        "box was not pushed: {:?}",
        b.position()
    );
}

#[test]
fn removed_handles_do_not_alias() {
    let mut world = RigidWorld::default();
    let a = world
        .add_body(BodySettings::dynamic(Shape::sphere(1.0).unwrap()))
        .unwrap();
    assert!(world.remove_body(a).is_some());
    let b = world
        .add_body(BodySettings::dynamic(Shape::sphere(1.0).unwrap()))
        .unwrap();
    assert_eq!(a.index(), b.index());
    assert!(world.body(a).is_none());
    assert!(world.body(b).is_some());
    assert_eq!(
        world.set_linear_velocity(a, Vec3::X),
        Err(RigidError::UnknownBody)
    );
}

fn scene() -> RigidWorld {
    let mut world = RigidWorld::default();
    ground(&mut world);
    for i in 0..20 {
        let f = i as f32;
        let shape = match i % 4 {
            0 => Shape::sphere(0.3 + 0.01 * f).unwrap(),
            1 => Shape::cuboid(Vec3::new(0.4, 0.3, 0.2)).unwrap(),
            2 => Shape::capsule(0.3, 0.2).unwrap(),
            _ => Shape::convex_hull(&cube_points(0.35)).unwrap(),
        };
        world
            .add_body(
                BodySettings::dynamic(shape)
                    .with_position(Vec3::new((f * 0.37).sin(), 1.0 + f * 0.7, (f * 0.53).cos()))
                    .with_rotation(Quat::from_euler(f * 0.1, f * 0.2, f * 0.3))
                    .with_angular_velocity(Vec3::new(0.1 * f, 0.0, -0.05 * f)),
            )
            .unwrap();
    }
    world
}

#[test]
fn replays_are_bit_identical() {
    let mut a = scene();
    let mut b = scene();
    for _ in 0..240 {
        a.step(DT).unwrap();
        b.step(DT).unwrap();
    }
    let bits = |w: &RigidWorld| {
        w.bodies()
            .flat_map(|body| {
                let p = body.position();
                let q = body.rotation();
                [p.x, p.y, p.z, q.x, q.y, q.z, q.w].map(f32::to_bits)
            })
            .collect::<Vec<u32>>()
    };
    assert_eq!(bits(&a), bits(&b));
    // The pile settles above the ground without tunnelling.
    for body in a
        .bodies()
        .filter(|b| b.motion_type() == MotionType::Dynamic)
    {
        assert!(body.position().y > -0.05, "{:?}", body.position());
    }
}

#[test]
fn impulses_and_forces_move_bodies() {
    let mut world = RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap();
    let id = world
        .add_body(BodySettings::dynamic(Shape::sphere(0.5).unwrap()).with_mass(2.0))
        .unwrap();
    world
        .add_impulse_at(id, Vec3::new(4.0, 0.0, 0.0), Vec3::ZERO)
        .unwrap();
    assert!((world.body(id).unwrap().linear_velocity().x - 2.0).abs() < 1.0e-6);
    world
        .add_impulse_at(id, Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.5, 0.0, 0.0))
        .unwrap();
    assert!(world.body(id).unwrap().angular_velocity().y < 0.0);
    world.add_force(id, Vec3::new(0.0, 120.0, 0.0)).unwrap();
    world.step(DT).unwrap();
    assert!(world.body(id).unwrap().linear_velocity().y > 0.9);
}
