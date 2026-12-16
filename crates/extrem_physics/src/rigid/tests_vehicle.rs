use super::*;
use extrem_math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn world_with_floor() -> RigidWorld {
    let mut world = RigidWorld::new(WorldSettings::default()).unwrap();
    world
        .add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(500.0, 0.5, 500.0)).unwrap())
                .with_position(Vec3::new(0.0, -0.5, 0.0)),
        )
        .unwrap();
    world
}

fn car(world: &mut RigidWorld, at: Vec3) -> Vehicle {
    let chassis = world
        .add_body(
            BodySettings::dynamic(Shape::cuboid(Vec3::new(0.9, 0.3, 2.0)).unwrap())
                .with_position(at)
                .with_mass(1200.0),
        )
        .unwrap();
    Vehicle::new(world, chassis, VehicleSettings::four_wheels(0.8, 1.4, -0.1)).unwrap()
}

fn drive(world: &mut RigidWorld, v: &mut Vehicle, input: VehicleInput, seconds: f32) {
    v.set_input(input);
    for _ in 0..(seconds / DT).round() as usize {
        v.update(world, DT).unwrap();
        world.step(DT).unwrap();
    }
}

fn throttle(t: f32) -> VehicleInput {
    VehicleInput {
        throttle: t,
        ..VehicleInput::default()
    }
}

#[test]
fn vehicle_rests_on_its_suspension() {
    let mut w = world_with_floor();
    let mut v = car(&mut w, Vec3::new(0.0, 0.9, 0.0));
    drive(&mut w, &mut v, VehicleInput::default(), 3.0);
    let body = w.body(v.chassis()).unwrap();
    // Compression m·g / (4·k) = 0.074 m: origin at 0.326 + 0.35 + 0.1.
    assert!(
        (body.position().y - 0.776).abs() < 0.03,
        "{:?}",
        body.position()
    );
    assert!(body.linear_velocity().length() < 0.05);
    assert!(v.wheels().iter().all(|w| w.in_contact));
    let load: f32 = v.wheels().iter().map(|w| w.load).sum();
    assert!((load - 1200.0 * 9.81).abs() < 600.0, "{load}");
}

#[test]
fn vehicle_accelerates_shifts_and_brakes() {
    let mut w = world_with_floor();
    let mut v = car(&mut w, Vec3::new(0.0, 0.8, 0.0));
    drive(&mut w, &mut v, VehicleInput::default(), 1.0);
    drive(&mut w, &mut v, throttle(1.0), 5.0);
    let speed = v.forward_speed(&w);
    assert!(speed > 12.0, "{speed}");
    assert!(v.gear() > 1, "shifted up: {}", v.gear());
    let body = w.body(v.chassis()).unwrap();
    assert!(
        body.position().x.abs() < 0.5,
        "straight: {:?}",
        body.position()
    );
    assert!(body.rotation().rotate_vec3(Vec3::Y).y > 0.98, "level");
    drive(
        &mut w,
        &mut v,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::default()
        },
        5.0,
    );
    assert!(v.forward_speed(&w).abs() < 0.3, "{}", v.forward_speed(&w));
}

#[test]
fn vehicle_steers_towards_positive_x() {
    let mut w = world_with_floor();
    let mut v = car(&mut w, Vec3::new(0.0, 0.8, 0.0));
    drive(&mut w, &mut v, VehicleInput::default(), 1.0);
    drive(
        &mut w,
        &mut v,
        VehicleInput {
            throttle: 0.4,
            steering: 1.0,
            ..VehicleInput::default()
        },
        4.0,
    );
    let body = w.body(v.chassis()).unwrap();
    let heading = body.rotation().rotate_vec3(Vec3::Z);
    assert!(body.position().x > 1.0, "{:?}", body.position());
    assert!(heading.z < 0.7, "turned by more than 45°: {heading:?}");
    assert!(
        body.rotation().rotate_vec3(Vec3::Y).y > 0.95,
        "did not roll over"
    );
}

#[test]
fn vehicle_reverses_from_rest() {
    let mut w = world_with_floor();
    let mut v = car(&mut w, Vec3::new(0.0, 0.8, 0.0));
    drive(&mut w, &mut v, VehicleInput::default(), 1.0);
    drive(&mut w, &mut v, throttle(-1.0), 2.0);
    assert_eq!(v.gear(), -1);
    assert!(v.forward_speed(&w) < -2.0, "{}", v.forward_speed(&w));
}

#[test]
fn airborne_wheels_have_no_contact() {
    let mut w = world_with_floor();
    let mut v = car(&mut w, Vec3::new(0.0, 5.0, 0.0));
    v.update(&mut w, DT).unwrap();
    assert!(v.wheels().iter().all(|w| !w.in_contact && w.load == 0.0));
    drive(&mut w, &mut v, VehicleInput::default(), 3.0);
    assert!(v.wheels().iter().all(|w| w.in_contact));
}

#[test]
fn vehicle_rejects_bad_settings() {
    let mut w = world_with_floor();
    let fixed = w
        .add_body(BodySettings::fixed(Shape::sphere(1.0).unwrap()).with_position(Vec3::Y * 10.0))
        .unwrap();
    let settings = VehicleSettings::four_wheels(0.8, 1.4, -0.1);
    assert_eq!(
        Vehicle::new(&w, fixed, settings.clone()).unwrap_err(),
        RigidError::WrongMotionType
    );
    let chassis = w
        .add_body(BodySettings::dynamic(Shape::sphere(1.0).unwrap()).with_position(Vec3::Y * 20.0))
        .unwrap();
    let mut bad = settings.clone();
    bad.gear_ratios.clear();
    assert!(Vehicle::new(&w, chassis, bad).is_err());
    let mut bad = settings;
    bad.wheels[0].radius = 0.0;
    assert!(Vehicle::new(&w, chassis, bad).is_err());
}

#[test]
fn humanoid_ragdoll_falls_and_stays_assembled() {
    let mut w = world_with_floor();
    let settings = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    let total: f32 = settings.parts.iter().map(|p| p.mass).sum();
    assert!((total - 70.0).abs() < 1.0e-3);
    let tilt = Quat::from_axis_angle(Vec3::X, 0.3);
    let ragdoll = Ragdoll::spawn(&mut w, &settings, Vec3::new(0.0, 0.5, 0.0), tilt).unwrap();
    assert_eq!(ragdoll.bodies().len(), 11);
    assert_eq!(ragdoll.constraints().iter().flatten().count(), 10);
    // Each joint pivot, stored in the parent's and the child's frames.
    let anchors: Vec<(BodyId, Vec3, BodyId, Vec3)> = settings
        .parts
        .iter()
        .enumerate()
        .filter_map(|(i, part)| {
            let pivot = match part.joint? {
                RagdollJoint::SwingTwist { pivot, .. }
                | RagdollJoint::Hinge { pivot, .. }
                | RagdollJoint::Fixed { pivot } => pivot,
            };
            let world_pivot = Vec3::new(0.0, 0.5, 0.0) + tilt.rotate_vec3(pivot);
            let local = |id: BodyId| {
                let b = w.body(id).unwrap();
                b.rotation()
                    .conjugate()
                    .rotate_vec3(world_pivot - b.position())
            };
            let a = ragdoll.bodies()[part.parent?];
            let b = ragdoll.bodies()[i];
            Some((a, local(a), b, local(b)))
        })
        .collect();
    for _ in 0..300 {
        w.step(DT).unwrap();
    }
    for &(a, la, b, lb) in &anchors {
        let ba = w.body(a).unwrap();
        let bb = w.body(b).unwrap();
        let pa = ba.position() + ba.rotation().rotate_vec3(la);
        let pb = bb.position() + bb.rotation().rotate_vec3(lb);
        assert!(
            (pa - pb).length() < 0.02,
            "joint separated by {}",
            (pa - pb).length()
        );
    }
    for &id in ragdoll.bodies() {
        let b = w.body(id).unwrap();
        assert!(b.position().y > 0.0, "above the floor");
        assert!(b.position().y < 0.6, "lying down: {:?}", b.position());
        assert!(b.linear_velocity().length() < 0.3);
    }
    let head = ragdoll.body("head").unwrap();
    assert_eq!(ragdoll.part("head"), Some(2));
    assert!(w.body(head).is_some());
}

#[test]
fn ragdoll_follows_a_driven_pose() {
    let mut w = world_with_floor();
    let settings = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    let ragdoll = Ragdoll::spawn(&mut w, &settings, Vec3::ZERO, Quat::IDENTITY).unwrap();
    let standing = ragdoll.pose(&w).unwrap();
    for _ in 0..120 {
        ragdoll.drive_to_pose(&mut w, &standing, DT, 1.0).unwrap();
        w.step(DT).unwrap();
    }
    for ((p, q), (tp, tq)) in ragdoll.pose(&w).unwrap().iter().zip(&standing) {
        assert!((*p - *tp).length() < 0.03, "{p:?} vs {tp:?}");
        assert!((q.w * tq.w + q.x * tq.x + q.y * tq.y + q.z * tq.z).abs() > 0.995);
    }
    // Teleport the whole pose one metre along X.
    let moved: Vec<_> = standing.iter().map(|&(p, q)| (p + Vec3::X, q)).collect();
    ragdoll.set_pose(&mut w, &moved).unwrap();
    let pelvis = ragdoll.body("pelvis").unwrap();
    assert!((w.body(pelvis).unwrap().position().x - 1.0).abs() < 1.0e-5);
    assert!(ragdoll.set_pose(&mut w, &moved[1..]).is_err());
    ragdoll.remove(&mut w);
    assert_eq!(w.body_count(), 1);
}

#[test]
fn invalid_ragdolls_create_nothing() {
    let mut w = world_with_floor();
    let mut settings = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    settings.parts[1].parent = Some(5);
    assert!(Ragdoll::spawn(&mut w, &settings, Vec3::ZERO, Quat::IDENTITY).is_err());
    let mut settings = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    settings.parts[3].joint = None;
    assert!(Ragdoll::spawn(&mut w, &settings, Vec3::ZERO, Quat::IDENTITY).is_err());
    assert_eq!(w.body_count(), 1);
    assert!(RagdollSettings::humanoid(0.0, 70.0).is_err());
}

fn bend(part: &str, spin: Vec3) -> (f32, Vec3) {
    let mut w = RigidWorld::new(WorldSettings {
        gravity: Vec3::ZERO,
        ..WorldSettings::default()
    })
    .unwrap();
    let settings = RagdollSettings::humanoid(1.8, 70.0).unwrap();
    let r = Ragdoll::spawn(&mut w, &settings, Vec3::ZERO, Quat::IDENTITY).unwrap();
    let i = r.part(part).unwrap();
    for _ in 0..30 {
        w.set_angular_velocity(r.bodies()[i], spin * 3.0).unwrap();
        w.step(DT).unwrap();
    }
    let value = w.constraint_value(r.constraints()[i].unwrap()).unwrap();
    let parent = w
        .body(r.bodies()[settings.parts[i].parent.unwrap()])
        .unwrap()
        .position();
    let child = w.body(r.bodies()[i]).unwrap().position();
    (value, child - parent)
}

#[test]
fn humanoid_knees_and_elbows_bend_the_natural_way() {
    // Knees: the foot goes backwards (-Z), never forwards.
    let (value, offset) = bend("shin_l", Vec3::X);
    assert!(value > 1.0 && offset.z < -0.1, "{value} {offset:?}");
    let (value, _) = bend("shin_r", Vec3::X * -1.0);
    assert!(value < 0.06, "{value}");
    // Elbows: the hand comes forwards (+Z), never backwards.
    for (part, spin) in [("forearm_l", Vec3::Y * -1.0), ("forearm_r", Vec3::Y)] {
        let (value, offset) = bend(part, spin);
        assert!(value > 1.0 && offset.z > 0.1, "{part} {value} {offset:?}");
        let (value, _) = bend(part, spin * -1.0);
        assert!(value < 0.06, "{part} {value}");
    }
}
