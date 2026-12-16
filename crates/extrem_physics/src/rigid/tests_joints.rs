use super::*;
use extrem_math::Vec3;

const DT: f32 = 1.0 / 60.0;

fn run(world: &mut RigidWorld, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        world.step(DT).unwrap();
    }
}

fn ball(world: &mut RigidWorld, at: Vec3) -> BodyId {
    world
        .add_body(BodySettings::dynamic(Shape::sphere(0.1).unwrap()).with_position(at))
        .unwrap()
}

fn cube(world: &mut RigidWorld, at: Vec3, half: f32) -> BodyId {
    world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(half, half, half)).unwrap())
                .with_position(at),
        )
        .unwrap()
}

#[test]
fn pendulum_keeps_its_length_and_period() {
    let mut world = RigidWorld::default();
    let length = 2.0;
    let angle = 0.15_f32;
    let mut settings = BodySettings::dynamic(Shape::sphere(0.05).unwrap())
        .with_position(Vec3::new(length * angle.sin(), -length * angle.cos(), 0.0));
    settings.linear_damping = 0.0;
    settings.angular_damping = 0.0;
    let bob = world.add_body(settings).unwrap();
    world
        .add_constraint(ConstraintSettings::new(
            bob,
            None,
            ConstraintKind::Point { point: Vec3::ZERO },
        ))
        .unwrap();
    // Time of the first crossing of the vertical: a quarter period.
    let mut crossing = None;
    let mut max_error = 0.0_f32;
    for i in 0..300 {
        world.step(DT).unwrap();
        let p = world.body(bob).unwrap().position();
        max_error = max_error.max((p.length() - length).abs());
        if crossing.is_none() && p.x <= 0.0 {
            crossing = Some((i + 1) as f32 * DT);
        }
    }
    let quarter = 0.5 * std::f32::consts::PI * (length / 9.81_f32).sqrt();
    let t = crossing.expect("pendulum never swung");
    assert!(
        (t - quarter).abs() < 0.05,
        "quarter period {t} vs {quarter}"
    );
    assert!(max_error < 0.01, "length drift {max_error}");
}

#[test]
fn hanging_chain_stays_connected() {
    let mut world = RigidWorld::default();
    let mut prev: Option<BodyId> = None;
    let mut links = Vec::new();
    for i in 0..10 {
        let y = -0.5 - i as f32;
        let id = world
            .add_body(
                BodySettings::dynamic(Shape::capsule(0.3, 0.1).unwrap())
                    .with_position(Vec3::new(0.0, y, 0.0)),
            )
            .unwrap();
        let top = Vec3::new(0.0, y + 0.5, 0.0);
        world
            .add_constraint(ConstraintSettings::new(
                id,
                prev,
                ConstraintKind::Point { point: top },
            ))
            .unwrap();
        links.push(id);
        prev = Some(id);
    }
    // Kick the bottom link sideways and let the chain swing.
    world
        .add_impulse_at(
            *links.last().unwrap(),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(0.0, -10.0, 0.0),
        )
        .unwrap();
    run(&mut world, 3.0);
    for pair in links.windows(2) {
        let a = world.body(pair[0]).unwrap();
        let b = world.body(pair[1]).unwrap();
        let bottom_of_a = a.position() + a.rotation().rotate_vec3(Vec3::new(0.0, -0.5, 0.0));
        let top_of_b = b.position() + b.rotation().rotate_vec3(Vec3::new(0.0, 0.5, 0.0));
        assert!((bottom_of_a - top_of_b).length() < 0.02, "links separated");
    }
    let first = world.body(links[0]).unwrap();
    let top = first.position() + first.rotation().rotate_vec3(Vec3::new(0.0, 0.5, 0.0));
    assert!(top.length() < 0.02, "chain left its anchor: {top:?}");
}

#[test]
fn fixed_constraint_holds_a_cantilever() {
    let mut world = RigidWorld::default();
    let wall = world
        .add_body(BodySettings::fixed(
            Shape::cuboid(Vec3::new(0.5, 2.0, 2.0)).unwrap(),
        ))
        .unwrap();
    let beam = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(1.0, 0.1, 0.1)).unwrap())
                .with_position(Vec3::new(1.5, 1.0, 0.0)),
        )
        .unwrap();
    world
        .add_constraint(ConstraintSettings::new(
            wall,
            Some(beam),
            ConstraintKind::Fixed {
                point: Vec3::new(0.5, 1.0, 0.0),
            },
        ))
        .unwrap();
    run(&mut world, 2.0);
    let b = world.body(beam).unwrap();
    assert!(
        (b.position() - Vec3::new(1.5, 1.0, 0.0)).length() < 0.01,
        "{:?}",
        b.position()
    );
    assert!(b.rotation().rotate_vec3(Vec3::X).x > 0.9999);
}

#[test]
fn hinge_motor_spins_until_the_limit() {
    let mut world = RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap();
    let door = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.5, 1.0, 0.05)).unwrap())
                .with_position(Vec3::new(0.5, 0.0, 0.0)),
        )
        .unwrap();
    let hinge = world
        .add_constraint(ConstraintSettings::new(
            door,
            None,
            ConstraintKind::Hinge {
                point: Vec3::ZERO,
                axis: Vec3::Y,
                normal: Vec3::X,
                limits: Some((-1.0, 1.0)),
                motor: Motor::velocity(0.5, 10_000.0),
            },
        ))
        .unwrap();
    world.step(DT).unwrap();
    world.step(DT).unwrap();
    let w = world.body(door).unwrap().angular_velocity();
    assert!((w.y.abs() - 0.5).abs() < 0.02, "{w:?}");
    run(&mut world, 4.0);
    let angle = world.constraint_value(hinge).unwrap();
    assert!((angle.abs() - 1.0).abs() < 0.02, "angle {angle}");
    // The hinge point and axis held.
    let b = world.body(door).unwrap();
    let hinge_point = b.position() + b.rotation().rotate_vec3(Vec3::new(-0.5, 0.0, 0.0));
    assert!(hinge_point.length() < 0.01);
    assert!(b.rotation().rotate_vec3(Vec3::Y).y > 0.9999);
    // Switch to a position motor that drives back to -0.4 rad.
    world
        .set_motor(
            hinge,
            Motor::position(-0.4, 10_000.0, Spring::new(2.0, 1.0)),
        )
        .unwrap();
    run(&mut world, 3.0);
    let angle = world.constraint_value(hinge).unwrap();
    assert!((angle + 0.4).abs() < 0.02, "angle {angle}");
}

#[test]
fn slider_moves_along_its_axis_only() {
    let mut world = RigidWorld::default();
    let carriage = cube(&mut world, Vec3::new(0.0, 2.0, 0.0), 0.2);
    let slider = world
        .add_constraint(ConstraintSettings::new(
            carriage,
            None,
            ConstraintKind::Slider {
                point: Vec3::new(0.0, 2.0, 0.0),
                axis: Vec3::new(1.0, -1.0, 0.0),
                normal: Vec3::Z,
                limits: Some((-0.5, 1.5)),
                motor: Motor::default(),
            },
        ))
        .unwrap();
    world
        .add_impulse_at(carriage, Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.2, 2.2, 0.0))
        .unwrap();
    run(&mut world, 3.0);
    let b = world.body(carriage).unwrap();
    let travel = world.constraint_value(slider).unwrap();
    assert!((travel - 1.5).abs() < 0.02, "travel {travel}");
    let expected = Vec3::new(0.0, 2.0, 0.0) + Vec3::new(1.0, -1.0, 0.0).normalized() * 1.5;
    assert!(
        (b.position() - expected).length() < 0.02,
        "{:?}",
        b.position()
    );
    let q = b.rotation();
    assert!(q.w.abs() > 0.9999, "carriage rotated: {q:?}");
    // A velocity motor pulls it back up the rail.
    world
        .set_motor(slider, Motor::velocity(-1.0, 1000.0))
        .unwrap();
    run(&mut world, 1.0);
    let travel = world.constraint_value(slider).unwrap();
    assert!((0.4..0.6).contains(&travel), "travel {travel}");
}

#[test]
fn rope_and_spring_distance_constraints() {
    let mut world = RigidWorld::default();
    let rope_end = ball(&mut world, Vec3::new(0.5, -0.5, 0.0));
    world
        .add_constraint(ConstraintSettings::new(
            rope_end,
            None,
            ConstraintKind::Distance {
                point_a: Vec3::new(0.5, -0.5, 0.0),
                point_b: Vec3::ZERO,
                min_distance: 0.0,
                max_distance: 2.0,
                spring: Spring::RIGID,
            },
        ))
        .unwrap();
    let bouncy = ball(&mut world, Vec3::new(5.0, -1.0, 0.0));
    world
        .add_constraint(ConstraintSettings::new(
            bouncy,
            None,
            ConstraintKind::Distance {
                point_a: Vec3::new(5.0, -1.0, 0.0),
                point_b: Vec3::new(5.0, 0.0, 0.0),
                min_distance: 1.0,
                max_distance: 1.0,
                spring: Spring::new(1.0, 0.0),
            },
        ))
        .unwrap();
    let mut lowest = 0.0_f32;
    for _ in 0..240 {
        world.step(DT).unwrap();
        lowest = lowest.min(world.body(bouncy).unwrap().position().y);
    }
    let r = world.body(rope_end).unwrap().position();
    assert!((r.length() - 2.0).abs() < 0.02, "rope end at {r:?}");
    // A 1 Hz spring holding 1 kg-ish against gravity stretches noticeably.
    assert!(lowest < -1.3, "spring did not stretch: {lowest}");
}

#[test]
fn cone_and_swing_twist_limits_hold() {
    let mut world = RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap();
    let arm = world
        .add_body(
            BodySettings::dynamic(Shape::capsule(0.4, 0.1).unwrap())
                .with_position(Vec3::new(0.0, -0.5, 0.0)),
        )
        .unwrap();
    world
        .add_constraint(ConstraintSettings::new(
            arm,
            None,
            ConstraintKind::Cone {
                point: Vec3::ZERO,
                axis: neg_y(),
                half_angle: 0.5,
            },
        ))
        .unwrap();
    world
        .set_linear_velocity(arm, Vec3::new(3.0, 0.0, 0.0))
        .unwrap();
    let mut worst = 0.0_f32;
    for _ in 0..120 {
        world.step(DT).unwrap();
        let down = world.body(arm).unwrap().rotation().rotate_vec3(neg_y());
        worst = worst.max(down.dot(neg_y()).clamp(-1.0, 1.0).acos());
    }
    assert!(worst < 0.55, "cone exceeded: {worst}");
    assert!(worst > 0.4, "arm never reached the cone: {worst}");

    let limb = world
        .add_body(
            BodySettings::dynamic(Shape::capsule(0.4, 0.1).unwrap())
                .with_position(Vec3::new(3.0, -0.5, 0.0)),
        )
        .unwrap();
    world
        .add_constraint(ConstraintSettings::new(
            limb,
            None,
            ConstraintKind::SwingTwist {
                point: Vec3::new(3.0, 0.0, 0.0),
                twist_axis: neg_y(),
                normal: Vec3::X,
                swing_half_angle: 0.6,
                twist_min: -0.3,
                twist_max: 0.3,
            },
        ))
        .unwrap();
    world
        .set_angular_velocity(limb, Vec3::new(0.0, 4.0, 0.0))
        .unwrap();
    let mut twist = 0.0_f32;
    for _ in 0..120 {
        world.step(DT).unwrap();
        let x = world.body(limb).unwrap().rotation().rotate_vec3(Vec3::X);
        twist = twist.max(x.z.atan2(x.x).abs());
    }
    assert!(twist < 0.35, "twist exceeded: {twist}");
    assert!(twist > 0.25, "never reached the twist limit: {twist}");
}

fn neg_y() -> Vec3 {
    Vec3::new(0.0, -1.0, 0.0)
}

#[test]
fn overloaded_constraint_breaks() {
    let mut world = RigidWorld::default();
    let weak = cube(&mut world, Vec3::new(0.0, -1.0, 0.0), 0.5);
    let joint = world
        .add_constraint(
            ConstraintSettings::new(weak, None, ConstraintKind::Point { point: Vec3::ZERO })
                .with_break_impulse(5.0),
        )
        .unwrap();
    // 1000 kg under gravity needs about 160 N·s per step: far above the limit.
    world.step(DT).unwrap();
    assert!(world.constraint(joint).unwrap().is_broken());
    run(&mut world, 1.0);
    assert!(world.body(weak).unwrap().position().y < -4.0);
}

#[test]
fn jointed_bodies_do_not_collide_unless_asked() {
    let mut world = RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap();
    let a = cube(&mut world, Vec3::ZERO, 0.5);
    let b = cube(&mut world, Vec3::new(0.6, 0.0, 0.0), 0.5);
    world
        .add_constraint(ConstraintSettings::new(
            a,
            Some(b),
            ConstraintKind::Point {
                point: Vec3::new(0.3, 0.0, 0.0),
            },
        ))
        .unwrap();
    run(&mut world, 0.5);
    assert!(world.contacts().is_empty());
    let pa = world.body(a).unwrap().position();
    assert!(pa.length() < 0.01, "bodies pushed apart: {pa:?}");
}

#[test]
fn constraint_validation_and_cleanup() {
    let mut world = RigidWorld::default();
    let a = cube(&mut world, Vec3::ZERO, 0.5);
    let fixed = world
        .add_body(
            BodySettings::fixed(Shape::sphere(1.0).unwrap())
                .with_position(Vec3::new(5.0, 0.0, 0.0)),
        )
        .unwrap();
    let point = ConstraintKind::Point { point: Vec3::ZERO };
    assert_eq!(
        world.add_constraint(ConstraintSettings::new(a, Some(a), point)),
        Err(RigidError::InvalidConstraint)
    );
    assert_eq!(
        world.add_constraint(ConstraintSettings::new(fixed, None, point)),
        Err(RigidError::InvalidConstraint)
    );
    let bad_axis = ConstraintKind::Hinge {
        point: Vec3::ZERO,
        axis: Vec3::ZERO,
        normal: Vec3::X,
        limits: None,
        motor: Motor::default(),
    };
    assert_eq!(
        world.add_constraint(ConstraintSettings::new(a, None, bad_axis)),
        Err(RigidError::InvalidConstraint)
    );
    let bad_limits = ConstraintKind::Hinge {
        point: Vec3::ZERO,
        axis: Vec3::Y,
        normal: Vec3::X,
        limits: Some((1.0, -1.0)),
        motor: Motor::default(),
    };
    assert!(
        world
            .add_constraint(ConstraintSettings::new(a, None, bad_limits))
            .is_err()
    );
    let id = world
        .add_constraint(ConstraintSettings::new(a, Some(fixed), point))
        .unwrap();
    assert_eq!(
        world.set_motor(id, Motor::velocity(1.0, 1.0)),
        Err(RigidError::InvalidConstraint)
    );
    world.remove_body(a);
    assert!(world.constraint(id).is_none());
    assert_eq!(world.constraints().count(), 0);
}

#[test]
fn jointed_replays_are_bit_identical() {
    let make = || {
        let mut world = RigidWorld::default();
        world
            .add_body(
                BodySettings::fixed(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap())
                    .with_position(Vec3::new(0.0, -0.5, 0.0)),
            )
            .unwrap();
        let torso = cube(&mut world, Vec3::new(0.0, 3.0, 0.0), 0.25);
        let mut parts = vec![torso];
        for (i, dir) in [
            Vec3::X,
            Vec3::Z,
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
        ]
        .into_iter()
        .enumerate()
        {
            let limb = world
                .add_body(
                    BodySettings::dynamic(Shape::capsule(0.2, 0.08).unwrap())
                        .with_position(Vec3::new(0.0, 3.0, 0.0) + dir * 0.6),
                )
                .unwrap();
            let kind = if i % 2 == 0 {
                ConstraintKind::SwingTwist {
                    point: Vec3::new(0.0, 3.0, 0.0) + dir * 0.3,
                    twist_axis: dir,
                    normal: Vec3::Y,
                    swing_half_angle: 0.8,
                    twist_min: -0.4,
                    twist_max: 0.4,
                }
            } else {
                ConstraintKind::Hinge {
                    point: Vec3::new(0.0, 3.0, 0.0) + dir * 0.3,
                    axis: Vec3::Y.cross(dir),
                    normal: dir,
                    limits: Some((-1.2, 0.3)),
                    motor: Motor::default(),
                }
            };
            world
                .add_constraint(ConstraintSettings::new(torso, Some(limb), kind))
                .unwrap();
            parts.push(limb);
        }
        world
            .set_angular_velocity(torso, Vec3::new(1.0, 2.0, 0.5))
            .unwrap();
        world
    };
    let (mut a, mut b) = (make(), make());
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
    for body in a
        .bodies()
        .filter(|b| b.motion_type() == MotionType::Dynamic)
    {
        assert!(
            body.position().y > 0.0 && body.position().y < 1.0,
            "{:?}",
            body.position()
        );
    }
}
