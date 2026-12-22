use super::*;
use extrem_math::Vec3;

const DT: f32 = 1.0 / 60.0;

fn world_with_floor() -> RigidWorld {
    let mut world = RigidWorld::new(WorldSettings::default()).unwrap();
    world
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(50.0, 0.5, 50.0)).unwrap())
                .with_position(Vec3::new(0.0, -0.5, 0.0)),
        )
        .unwrap();
    world
}

fn run(world: &mut RigidWorld, soft: &mut SoftBody, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        soft.step(world, DT).unwrap();
        world.step(DT).unwrap();
    }
}

fn max_stretch(soft: &SoftBody, columns: usize, spacing: f32) -> f32 {
    let p = soft.positions();
    let mut worst = 0.0_f32;
    for i in 0..p.len() {
        if (i + 1) % columns != 0 {
            worst = worst.max((p[i + 1] - p[i]).length() / spacing);
        }
    }
    worst
}

#[test]
fn pinned_cloth_hangs_without_tearing() {
    let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
    let mut cloth = SoftBody::cloth(
        Vec3::new(0.0, 3.0, 0.0),
        1.0,
        1.0,
        11,
        11,
        0.5,
        SoftBodySettings {
            damping: 1.5,
            ..SoftBodySettings::default()
        },
    )
    .unwrap();
    cloth.set_pinned(0, true).unwrap();
    cloth.set_pinned(10, true).unwrap();
    run(&mut w, &mut cloth, 4.0);
    let p = cloth.positions();
    assert_eq!(p[0], Vec3::new(0.0, 3.0, 0.0));
    assert!(cloth.is_pinned(10) && !cloth.is_pinned(5));
    let lowest = p.iter().map(|q| q.y).fold(f32::MAX, f32::min);
    assert!(lowest < 2.2, "the free edge hangs down: {lowest}");
    assert!(
        max_stretch(&cloth, 11, 0.1) < 1.1,
        "{}",
        max_stretch(&cloth, 11, 0.1)
    );
    let speed = cloth
        .velocities()
        .iter()
        .map(|v| v.length())
        .fold(0.0, f32::max);
    assert!(speed < 0.5, "settling: {speed}");
}

#[test]
fn cloth_drapes_over_a_box() {
    let mut w = world_with_floor();
    let table = w
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(0.3, 0.5, 0.3)).unwrap())
                .with_position(Vec3::new(0.0, 0.5, 0.0)),
        )
        .unwrap();
    let mut cloth = SoftBody::cloth(
        Vec3::new(-0.6, 1.3, -0.6),
        1.2,
        1.2,
        13,
        13,
        0.5,
        SoftBodySettings::default(),
    )
    .unwrap();
    run(&mut w, &mut cloth, 3.0);
    let p = cloth.positions();
    let centre = p[6 * 13 + 6];
    assert!(
        (centre.y - 1.0).abs() < 0.08,
        "rests on the top: {centre:?}"
    );
    assert!(p.iter().all(|q| q.y > -0.01), "never through the floor");
    let corner = p[0];
    assert!(corner.y < 0.9, "corners fall around the box: {corner:?}");
    assert!(cloth.contacts().contains(&Some(table)));
}

#[test]
fn pressurised_ball_keeps_its_volume_and_lands() {
    let mut w = world_with_floor();
    let settings = SoftBodySettings {
        pressure: Some(1.0),
        bend_compliance: 1.0e-2,
        ..SoftBodySettings::default()
    };
    let mut ball = SoftBody::sphere(Vec3::new(0.0, 2.0, 0.0), 0.5, 2, 2.0, settings).unwrap();
    assert_eq!(ball.particle_count(), 162);
    let rest = ball.rest_volume();
    let exact = 4.0 / 3.0 * std::f32::consts::PI * 0.125;
    assert!((rest - exact).abs() < 0.05 * exact, "{rest} vs {exact}");
    run(&mut w, &mut ball, 5.0);
    let ratio = ball.volume() / rest;
    assert!((ratio - 1.0).abs() < 0.15, "{ratio}");
    let centre = ball.center();
    assert!(centre.y > 0.3 && centre.y < 0.6, "{centre:?}");
    assert!(ball.positions().iter().all(|q| q.y > -0.01));
}

#[test]
fn soft_bodies_push_dynamic_bodies() {
    let mut w = world_with_floor();
    let crate_box = w
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.2, 0.2, 0.2)).unwrap())
                .with_position(Vec3::new(1.0, 0.2, 0.0))
                .with_mass(0.5)
                .with_friction(0.2),
        )
        .unwrap();
    let settings = SoftBodySettings {
        pressure: Some(1.0),
        ..SoftBodySettings::default()
    };
    let mut ball = SoftBody::sphere(Vec3::new(-0.5, 0.35, 0.0), 0.3, 1, 5.0, settings).unwrap();
    ball.add_velocity(Vec3::new(6.0, 0.0, 0.0)).unwrap();
    run(&mut w, &mut ball, 1.0);
    let x = w.body(crate_box).unwrap().position().x;
    assert!(x > 1.3, "the crate was pushed: {x}");
}

#[test]
fn soft_bodies_are_deterministic() {
    let make = || {
        let mut w = world_with_floor();
        let mut ball = SoftBody::sphere(
            Vec3::new(0.1, 1.0, 0.0),
            0.3,
            1,
            1.0,
            SoftBodySettings {
                pressure: Some(1.2),
                ..SoftBodySettings::default()
            },
        )
        .unwrap();
        run(&mut w, &mut ball, 1.0);
        ball.positions().to_vec()
    };
    assert_eq!(make(), make());
}

#[test]
fn soft_bodies_reject_bad_input() {
    let s = SoftBodySettings::default();
    let tri = [Vec3::ZERO, Vec3::X, Vec3::Z];
    assert!(SoftBody::from_mesh(&tri, &[[0, 1, 3]], 1.0, s).is_err());
    assert!(SoftBody::from_mesh(&tri, &[[0, 1, 1]], 1.0, s).is_err());
    assert!(SoftBody::from_mesh(&tri, &[[0, 1, 2]], 0.0, s).is_err());
    let open = SoftBodySettings {
        pressure: Some(1.0),
        ..s
    };
    assert!(SoftBody::from_mesh(&tri, &[[0, 1, 2]], 1.0, open).is_err());
    let bad = SoftBodySettings { substeps: 0, ..s };
    assert!(SoftBody::cloth(Vec3::ZERO, 1.0, 1.0, 3, 3, 1.0, bad).is_err());
    assert!(SoftBody::cloth(Vec3::ZERO, 1.0, 1.0, 1, 3, 1.0, s).is_err());
    let mut cloth = SoftBody::cloth(Vec3::ZERO, 1.0, 1.0, 3, 3, 1.0, s).unwrap();
    assert!(cloth.set_pinned(9, true).is_err());
    assert!(cloth.step(&mut world_with_floor(), 0.0).is_err());
}

#[test]
fn pressure_needs_a_closed_mesh_and_works_far_from_the_origin() {
    let pressure = SoftBodySettings {
        pressure: Some(1.0),
        ..SoftBodySettings::default()
    };
    // An open triangle away from the origin has a non-zero apparent volume.
    let open = [
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 1.0),
    ];
    assert!(SoftBody::from_mesh(&open, &[[0, 1, 2]], 1.0, pressure).is_err());
    // A tetrahedron with one face flipped is not consistently wound.
    let tet = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
    let good = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    assert!(SoftBody::from_mesh(&tet, &good, 1.0, pressure).is_ok());
    let flipped = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 3, 2]];
    assert!(SoftBody::from_mesh(&tet, &flipped, 1.0, pressure).is_err());
    // Inside-out winding is refused too.
    let inverted = good.map(|[a, b, c]| [a, c, b]);
    assert!(SoftBody::from_mesh(&tet, &inverted, 1.0, pressure).is_err());

    let near = SoftBody::sphere(Vec3::ZERO, 0.5, 0, 1.0, pressure).unwrap();
    let far = SoftBody::sphere(Vec3::new(1000.0, 1000.0, 1000.0), 0.5, 0, 1.0, pressure).unwrap();
    assert!((far.rest_volume() - near.rest_volume()).abs() < 1.0e-3 * near.rest_volume());
}
