use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn run(world: &mut RigidWorld, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        world.step(DT).unwrap();
    }
}

fn field(n: u32, spacing: f32, height: impl Fn(f32, f32) -> f32) -> HeightField {
    let mut heights = Vec::new();
    for z in 0..n {
        for x in 0..n {
            heights.push(height(x as f32 * spacing, z as f32 * spacing));
        }
    }
    HeightField::new(n, n, spacing, heights, None).unwrap()
}

/// Flat floor made of a grid of small triangles, centred on the origin.
fn grid_mesh(cells: u32, size: f32) -> Shape {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    let half = cells as f32 * size * 0.5;
    for z in 0..=cells {
        for x in 0..=cells {
            positions.push(Vec3::new(
                x as f32 * size - half,
                0.0,
                z as f32 * size - half,
            ));
        }
    }
    let row = cells + 1;
    for z in 0..cells {
        for x in 0..cells {
            let i = z * row + x;
            triangles.push([i, i + row + 1, i + 1]);
            triangles.push([i, i + row, i + row + 1]);
        }
    }
    Shape::mesh(&positions, &triangles).unwrap()
}

#[test]
fn box_rests_on_flat_height_field_and_sleeps() {
    let mut world = RigidWorld::default();
    world
        .add_body(
            BodySettings::fixed(Shape::height_field(field(21, 1.0, |_, _| 2.0)))
                .with_position(Vec3::new(-10.0, 0.0, -10.0)),
        )
        .unwrap();
    let id = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap())
                .with_position(Vec3::new(0.3, 4.0, 0.2)),
        )
        .unwrap();
    run(&mut world, 4.0);
    let b = world.body(id).unwrap();
    assert!((b.position().y - 2.5).abs() < 0.03, "{:?}", b.position());
    assert!(b.is_sleeping());
}

#[test]
fn box_slides_over_triangle_edges_without_bumping() {
    let mut world = RigidWorld::default();
    world
        .add_body(BodySettings::fixed(grid_mesh(40, 0.5)).with_friction(0.0))
        .unwrap();
    let id = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.4, 0.2, 0.4)).unwrap())
                .with_position(Vec3::new(-8.0, 0.2, 0.1))
                .with_linear_velocity(Vec3::new(6.0, 0.0, 0.0))
                .with_friction(0.0),
        )
        .unwrap();
    let mut max_up = 0.0_f32;
    for _ in 0..90 {
        world.step(DT).unwrap();
        max_up = max_up.max(world.body(id).unwrap().linear_velocity().y);
    }
    let b = world.body(id).unwrap();
    // 90 steps at 6 m/s with the default damping: about 8.6 m.
    assert!(b.position().x > 0.4, "{:?}", b.position());
    assert!(
        max_up < 0.15,
        "box bounced on internal edges: vy = {max_up}"
    );
    assert!((b.position().y - 0.2).abs() < 0.03);
}

#[test]
fn sphere_rolls_down_a_height_field_slope() {
    let mut world = RigidWorld::default();
    // Slope descending towards +X: height = 10 - 0.3 x.
    world
        .add_body(BodySettings::fixed(Shape::height_field(field(
            41,
            1.0,
            |x, _| 10.0 - 0.3 * x,
        ))))
        .unwrap();
    let id = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.5).unwrap())
                .with_position(Vec3::new(5.0, 10.0 - 1.5 + 0.6, 20.0))
                .with_friction(0.8),
        )
        .unwrap();
    run(&mut world, 3.0);
    let p = world.body(id).unwrap().position();
    assert!(p.x > 10.0, "sphere did not roll: {p:?}");
    let surface = 10.0 - 0.3 * p.x;
    let clearance = (p.y - surface) * (1.0_f32 + 0.09).sqrt().recip();
    assert!(
        (clearance - 0.5).abs() < 0.05,
        "sphere left the slope: {p:?}"
    );
    assert!((p.z - 20.0).abs() < 0.1);
}

#[test]
fn holes_let_bodies_fall_through() {
    let mut holes = vec![false; 10 * 10];
    holes[5 * 10 + 5] = true;
    let heights = vec![0.0; 11 * 11];
    let hf = HeightField::new(11, 11, 1.0, heights, Some(holes)).unwrap();
    let mut world = RigidWorld::default();
    world
        .add_body(BodySettings::fixed(Shape::height_field(hf)))
        .unwrap();
    let through = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.3).unwrap())
                .with_position(Vec3::new(5.5, 1.0, 5.5)),
        )
        .unwrap();
    let stays = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.3).unwrap())
                .with_position(Vec3::new(2.5, 1.0, 2.5)),
        )
        .unwrap();
    run(&mut world, 1.5);
    assert!(world.body(through).unwrap().position().y < -1.0);
    assert!((world.body(stays).unwrap().position().y - 0.3).abs() < 0.03);
    assert!(
        world
            .cast_ray(
                Vec3::new(5.5, 5.0, 5.5),
                Vec3::new(0.0, -1.0, 0.0),
                10.0,
                u32::MAX
            )
            .is_none()
    );
}

#[test]
fn rays_hit_height_fields_and_meshes_from_the_front() {
    let mut world = RigidWorld::default();
    let terrain = world
        .add_body(
            BodySettings::fixed(Shape::height_field(field(33, 0.5, |x, z| {
                (x * 0.3).sin() + 0.1 * z
            })))
            .with_position(Vec3::new(-8.0, 0.0, -8.0)),
        )
        .unwrap();
    let floor = world
        .add_body(BodySettings::fixed(grid_mesh(10, 1.0)).with_position(Vec3::new(30.0, -2.0, 0.0)))
        .unwrap();
    // Diagonal ray into the terrain.
    let hit = world
        .cast_ray(
            Vec3::new(-6.0, 6.0, -5.0),
            Vec3::new(0.5, -1.0, 0.3),
            30.0,
            u32::MAX,
        )
        .unwrap();
    assert_eq!(hit.body, terrain);
    let lx = hit.point.x + 8.0;
    let lz = hit.point.z + 8.0;
    // Exact on sample lines, close elsewhere (linear interpolation of the curve).
    let expected = (lx * 0.3).sin() + 0.1 * lz;
    assert!(
        (hit.point.y - expected).abs() < 0.03,
        "{hit:?} vs {expected}"
    );
    assert!(hit.normal.y > 0.5);
    let down = world
        .cast_ray(
            Vec3::new(31.3, 5.0, 0.7),
            Vec3::new(0.0, -1.0, 0.0),
            20.0,
            u32::MAX,
        )
        .unwrap();
    assert_eq!(down.body, floor);
    assert!((down.distance - 7.0).abs() < 1.0e-4);
    assert!((down.normal.y - 1.0).abs() < 1.0e-5);
    // From underneath the floor: back faces are ignored.
    assert!(
        world
            .cast_ray(Vec3::new(31.3, -5.0, 0.7), Vec3::Y, 2.5, u32::MAX)
            .is_none()
    );
}

#[test]
fn compound_body_has_combined_mass_and_rests_on_both_ends() {
    let ball = Shape::sphere(0.3).unwrap();
    let bar = Shape::capsule(0.6, 0.08).unwrap();
    let dumbbell = Shape::compound(vec![
        CompoundChild {
            shape: ball.clone(),
            position: Vec3::new(-0.8, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
        CompoundChild {
            shape: ball.clone(),
            position: Vec3::new(0.8, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        },
        CompoundChild {
            shape: bar.clone(),
            position: Vec3::ZERO,
            rotation: Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2),
        },
    ])
    .unwrap();
    let props = dumbbell.mass_properties(1000.0);
    let expected = 2.0 * ball.mass_properties(1000.0).mass + bar.mass_properties(1000.0).mass;
    assert!((props.mass - expected).abs() < 1.0e-2);
    assert!(props.center_of_mass.length() < 1.0e-5);
    // Rolling about X is much easier than about Y or Z.
    assert!(props.inertia.cols[0].x < props.inertia.cols[1].y);

    let mut world = RigidWorld::default();
    world
        .add_body(
            BodySettings::fixed(Shape::height_field(field(9, 1.0, |_, _| 0.0)))
                .with_position(Vec3::new(-4.0, 0.0, -4.0)),
        )
        .unwrap();
    let id = world
        .add_body(
            BodySettings::dynamic(dumbbell)
                .with_position(Vec3::new(0.0, 1.0, 0.0))
                .with_rotation(Quat::from_axis_angle(Vec3::Z, 0.2)),
        )
        .unwrap();
    run(&mut world, 3.0);
    let b = world.body(id).unwrap();
    assert!((b.position().y - 0.3).abs() < 0.03, "{:?}", b.position());
    assert!(b.rotation().rotate_vec3(Vec3::X).y.abs() < 0.02);
}

#[test]
fn concave_shapes_cannot_be_dynamic() {
    let mut world = RigidWorld::default();
    assert_eq!(
        world.add_body(BodySettings::dynamic(grid_mesh(2, 1.0))),
        Err(RigidError::InvalidMass)
    );
    assert_eq!(
        world.add_body(BodySettings::dynamic(Shape::height_field(field(
            3,
            1.0,
            |_, _| 0.0
        )))),
        Err(RigidError::InvalidMass)
    );
    assert!(Shape::triangle(Vec3::ZERO, Vec3::X, Vec3::X * 2.0).is_err());
    assert!(Shape::mesh(&[Vec3::ZERO], &[[0, 0, 1]]).is_err());
    assert!(HeightField::new(1, 4, 1.0, vec![0.0; 4], None).is_err());
    assert!(HeightField::new(2, 2, 1.0, vec![0.0, f32::NAN, 0.0, 0.0], None).is_err());
    let nested = Shape::compound(vec![CompoundChild {
        shape: grid_mesh(1, 1.0),
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    }]);
    assert!(nested.is_err());
}

#[test]
fn sculpting_the_height_field_wakes_and_lifts_resting_bodies() {
    let mut world = RigidWorld::default();
    let terrain = world
        .add_body(BodySettings::fixed(Shape::height_field(field(
            11,
            1.0,
            |_, _| 0.0,
        ))))
        .unwrap();
    let id = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 0.5, 0.5)).unwrap())
                .with_position(Vec3::new(5.0, 0.5, 5.0)),
        )
        .unwrap();
    run(&mut world, 2.0);
    assert!(world.body(id).unwrap().is_sleeping());
    // Raise a 5x5 sample plateau under the box by 0.3 m.
    world
        .update_height_field(terrain, 3, 3, 5, 5, &[0.3; 25], None)
        .unwrap();
    assert!(!world.body(id).unwrap().is_sleeping());
    run(&mut world, 2.0);
    let y = world.body(id).unwrap().position().y;
    assert!((y - 0.8).abs() < 0.05, "box at {y}");
    assert!(
        world
            .update_height_field(terrain, 9, 9, 5, 5, &[0.0; 25], None)
            .is_err()
    );
}

#[test]
fn static_shapes_can_be_swapped_in_place() {
    let mut world = RigidWorld::default();
    let piece = world
        .add_body(BodySettings::fixed(grid_mesh(4, 1.0)))
        .unwrap();
    let ball = world
        .add_body(
            BodySettings::dynamic(Shape::sphere(0.25).unwrap())
                .with_position(Vec3::new(0.2, 0.25, 0.2)),
        )
        .unwrap();
    run(&mut world, 1.0);
    assert!((world.body(ball).unwrap().position().y - 0.25).abs() < 0.03);
    // Replace the block by a lower one: the resting ball wakes up and drops onto it.
    let lower = grid_mesh(4, 1.0);
    world.set_shape(piece, lower).unwrap();
    world
        .set_transform(piece, Vec3::new(0.0, -1.0, 0.0), Quat::IDENTITY)
        .unwrap();
    run(&mut world, 1.5);
    assert!((world.body(ball).unwrap().position().y + 0.75).abs() < 0.03);
    assert_eq!(
        world.set_shape(ball, Shape::sphere(1.0).unwrap()),
        Err(RigidError::WrongMotionType)
    );
}

#[test]
fn terrain_replays_are_bit_identical() {
    let make = || {
        let mut world = RigidWorld::default();
        world
            .add_body(
                BodySettings::fixed(Shape::height_field(field(25, 1.0, |x, z| {
                    (x * 0.4).sin() * 0.5 + (z * 0.3).cos() * 0.5
                })))
                .with_position(Vec3::new(-12.0, 0.0, -12.0)),
            )
            .unwrap();
        for i in 0..12 {
            let f = i as f32;
            let shape = if i % 2 == 0 {
                Shape::sphere(0.3).unwrap()
            } else {
                Shape::cuboid(Vec3::new(0.3, 0.2, 0.25)).unwrap()
            };
            world
                .add_body(
                    BodySettings::dynamic(shape)
                        .with_position(Vec3::new(
                            (f * 0.9).sin() * 4.0,
                            3.0 + f * 0.5,
                            (f * 0.7).cos() * 4.0,
                        ))
                        .with_rotation(Quat::from_euler(f, 0.5 * f, 0.2)),
                )
                .unwrap();
        }
        world
    };
    let (mut a, mut b) = (make(), make());
    for _ in 0..300 {
        a.step(DT).unwrap();
        b.step(DT).unwrap();
    }
    let bits = |w: &RigidWorld| {
        w.bodies()
            .flat_map(|body| {
                let p = body.position();
                [p.x, p.y, p.z].map(f32::to_bits)
            })
            .collect::<Vec<u32>>()
    };
    assert_eq!(bits(&a), bits(&b));
    for body in a
        .bodies()
        .filter(|b| b.motion_type() == MotionType::Dynamic)
    {
        assert!(
            body.position().y > -1.1,
            "fell through the terrain: {:?}",
            body.position()
        );
    }
}
