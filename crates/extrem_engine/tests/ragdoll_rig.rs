use extrem_engine::animation::rig::Rig;
use extrem_engine::animation::rig::limits::angle_between;
use extrem_engine::animation::rig::templates::{
    HumanoidOptions, MultipedOptions, QuadrupedOptions, SerpentineOptions, humanoid, multiped,
    quadruped, serpentine,
};
use extrem_engine::ragdoll_rig::{RagdollOptions, RigRagdoll, blend_with_physics};
use extrem_math::{Quat, Transform, Vec3};
use extrem_physics::rigid::{
    BodySettings, CollisionLayer, Ragdoll, RigidWorld, Shape, WorldSettings,
};

const DT: f32 = 1. / 120.;

fn world() -> RigidWorld {
    let mut w = RigidWorld::new(WorldSettings::default()).unwrap();
    w.add_body(
        BodySettings::fixed(Shape::cuboid(Vec3::new(50., 0.5, 50.)).unwrap())
            .with_position(Vec3::new(0., -0.5, 0.)),
    )
    .unwrap();
    // Ragdoll parts do not collide with each other; joints keep them apart.
    w.layers_mut()
        .set_collides(CollisionLayer(1), CollisionLayer(1), false);
    w
}

fn human() -> Rig {
    Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap()
}

#[test]
fn humanoid_bodies_follow_load_bearing_bones() {
    let rig = human();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let names: Vec<&str> = ragdoll
        .settings
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    for n in [
        "pelvis",
        "chest",
        "head",
        "upper_arm.L",
        "forearm.R",
        "hand.L",
        "thigh.R",
        "shin.L",
        "foot.R",
    ] {
        assert!(names.contains(&n), "{n} missing from {names:?}");
    }
    for n in [
        "index.0.L",
        "jaw",
        "eye.L",
        "clavicle.L",
        "toes.R",
        "upper_arm_twist.L",
    ] {
        assert!(!names.contains(&n), "{n} should have no body");
    }
    let mass: f32 = ragdoll.settings.parts.iter().map(|p| p.mass).sum();
    assert!((mass - 70.).abs() < 1e-3);
    // Parents follow the skeleton: the forearm hangs from the upper arm.
    let index = |n: &str| names.iter().position(|x| *x == n).unwrap();
    assert_eq!(
        ragdoll.settings.parts[index("forearm.L")].parent,
        Some(index("upper_arm.L"))
    );
    assert_eq!(
        ragdoll.settings.parts[index("upper_arm.L")].parent,
        Some(index("chest"))
    );
    assert_eq!(ragdoll.settings.parts[index("pelvis")].parent, None);
}

#[test]
fn every_template_spawns() {
    let rigs = [
        quadruped(QuadrupedOptions::default()),
        multiped(MultipedOptions::default()),
        serpentine(SerpentineOptions::default()),
        humanoid(HumanoidOptions {
            fingers: false,
            face: false,
            ..HumanoidOptions::default()
        }),
    ];
    for definition in rigs {
        let rig = Rig::from_definition(definition).unwrap();
        let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
        let mut w = world();
        let spawned = Ragdoll::spawn(
            &mut w,
            &ragdoll.settings,
            Vec3::new(0., 0.3, 0.),
            Quat::IDENTITY,
        )
        .unwrap();
        for _ in 0..60 {
            w.step(DT).unwrap();
        }
        for (p, q) in spawned.pose(&w).unwrap() {
            assert!(p.is_finite() && q.is_finite());
        }
    }
}

#[test]
fn poses_round_trip_through_bodies() {
    let rig = human();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let mut pose = rig.bind_pose();
    let set = |pose: &mut extrem_engine::animation::LocalPose, n: &str, q: Quat| {
        pose.transforms[rig.joint(n).unwrap().0].rotation = q;
    };
    set(&mut pose, "forearm.L", Quat::from_axis_angle(Vec3::Y, -1.));
    set(&mut pose, "thigh.R", Quat::from_axis_angle(Vec3::X, -0.6));
    set(&mut pose, "spine.1", Quat::from_axis_angle(Vec3::Z, 0.2));
    let pelvis = rig.joint("pelvis").unwrap();
    pose.transforms[pelvis.0].translation += Vec3::new(0.1, -0.05, 0.2);
    let world = Transform {
        translation: Vec3::new(3., 0., -2.),
        rotation: Quat::from_axis_angle(Vec3::Y, 0.8),
        scale: Vec3::ONE,
    };
    let bodies = ragdoll.body_targets(&rig, &pose, world).unwrap();
    let back = ragdoll
        .pose_from_bodies(&rig, &bodies, world, &rig.bind_pose())
        .unwrap();
    for b in &ragdoll.bindings {
        let (a, c) = (pose.transforms[b.joint.0], back.transforms[b.joint.0]);
        assert!(
            angle_between(a.rotation, c.rotation) < 1e-4,
            "{}",
            rig.name(b.joint).unwrap()
        );
    }
    let d = back.transforms[pelvis.0].translation - pose.transforms[pelvis.0].translation;
    assert!(d.length() < 1e-4, "{d:?}");
    assert!(
        ragdoll
            .pose_from_bodies(&rig, &bodies[1..], world, &pose)
            .is_err()
    );
}

#[test]
fn ragdoll_falls_within_limits_and_can_be_driven() {
    let rig = human();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let mut w = world();
    let place = Transform {
        translation: Vec3::new(0., 0.05, 0.),
        ..Transform::IDENTITY
    };
    let spawned =
        Ragdoll::spawn(&mut w, &ragdoll.settings, place.translation, Quat::IDENTITY).unwrap();

    // Driven toward the bind pose, it stands.
    let standing = ragdoll.body_targets(&rig, &rig.bind_pose(), place).unwrap();
    for _ in 0..120 {
        spawned.drive_to_pose(&mut w, &standing, DT, 1.).unwrap();
        w.step(DT).unwrap();
    }
    for ((p, _), (t, _)) in spawned.pose(&w).unwrap().iter().zip(&standing) {
        assert!((*p - *t).length() < 0.05, "{p:?} vs {t:?}");
    }

    // Released, it collapses onto the floor and stays assembled.
    for _ in 0..360 {
        w.step(DT).unwrap();
    }
    let bodies = spawned.pose(&w).unwrap();
    let head = bodies[ragdoll
        .settings
        .parts
        .iter()
        .position(|p| p.name == "head")
        .unwrap()]
    .0;
    assert!(head.y < 0.6, "head should be down: {head:?}");
    for (p, q) in &bodies {
        assert!(p.is_finite() && q.is_finite());
        assert!(p.y > -0.05, "{p:?}");
    }
    // Each joint pivot seen from the parent and from the child stays together.
    let rest_model =
        extrem_engine::animation::ModelPose::from_local_pose(&rig.bind_pose(), rig.skeleton())
            .unwrap();
    for (i, part) in ragdoll.settings.parts.iter().enumerate() {
        if let Some(parent) = part.parent {
            let pivot0 = place
                .transform_point(rest_model.transforms[ragdoll.bindings[i].joint.0].translation);
            let seen = |k: usize| {
                let (p0, q0) = standing[k];
                let (p, q) = bodies[k];
                p + q.rotate_vec3(q0.inverse().rotate_vec3(pivot0 - p0))
            };
            let gap = (seen(i) - seen(parent)).length();
            assert!(gap < 0.05, "{} separated by {gap}", part.name);
        }
    }
    let limp = ragdoll
        .pose_from_bodies(&rig, &bodies, place, &rig.bind_pose())
        .unwrap();
    // Knees and elbows of the fallen body respect their hinges.
    for n in ["shin.L", "shin.R", "forearm.L", "forearm.R"] {
        let id = rig.joint(n).unwrap();
        let limit = rig.limit(id).unwrap();
        let q = limp.transforms[id.0].rotation;
        assert!(limit.admits(Quat::IDENTITY, q, 0.15), "{n}: {q:?}");
    }
    let half = blend_with_physics(&rig.bind_pose(), &limp, 0.5).unwrap();
    half.validate_for_skeleton(rig.skeleton()).unwrap();
    assert!(blend_with_physics(&rig.bind_pose(), &limp, 1.5).is_err());
}

#[test]
fn bind_scale_is_applied_once() {
    use extrem_engine::animation::rig::{
        Archetype, BodyPart, JointLimit, JointRole, RigDefinition, RigJointDef, Side,
    };
    let joint = |name: &str, parent: Option<&str>, y: f32, scale: f32, part| RigJointDef {
        name: name.into(),
        parent: parent.map(Into::into),
        bind: Transform {
            translation: Vec3::new(0., y, 0.),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE * scale,
        },
        limit: JointLimit::Free,
        role: Some(JointRole::new(part, Side::Center)),
        mirror: None,
    };
    let rig = Rig::from_definition(RigDefinition {
        joints: vec![
            joint("pelvis", None, 0.5, 2., BodyPart::Pelvis),
            joint("spine", Some("pelvis"), 0.3, 1., BodyPart::Spine),
            joint("head", Some("spine"), 0.2, 1., BodyPart::Head),
            joint("top", Some("head"), 0.1, 1., BodyPart::Other),
        ],
        ..RigDefinition::new("scaled", Archetype::Custom)
    })
    .unwrap();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let targets = ragdoll
        .body_targets(&rig, &rig.bind_pose(), Transform::IDENTITY)
        .unwrap();
    for (part, (p, _)) in ragdoll.settings.parts.iter().zip(&targets) {
        assert!(
            (part.position - *p).length() < 1e-5,
            "{}: {:?} vs {p:?}",
            part.name,
            part.position
        );
    }
    let back = ragdoll
        .pose_from_bodies(&rig, &targets, Transform::IDENTITY, &rig.bind_pose())
        .unwrap();
    let pelvis = rig.joint("pelvis").unwrap();
    assert!((back.transforms[pelvis.0].translation - Vec3::new(0., 0.5, 0.)).length() < 1e-5);
}

#[test]
fn a_scaled_ragdoll_stands_on_its_origin_and_maps_back_to_the_pose() {
    let rig = human();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let (scale, origin) = (0.5, Vec3::new(0.2, 0.1, -0.3));
    let settings = ragdoll.scaled_settings(scale, origin).unwrap();
    let mut w = world();
    let (at, turn) = (Vec3::new(3., 0., 1.), Quat::from_axis_angle(Vec3::Y, 0.7));
    let bodies = Ragdoll::spawn(&mut w, &settings, at, turn).unwrap();
    let place = Transform {
        translation: at - turn.rotate_vec3(origin * scale),
        rotation: turn,
        scale: Vec3::ONE * scale,
    };
    let bind = rig.bind_pose();
    let spawned = bodies.pose(&w).unwrap();
    let wanted = ragdoll.body_targets(&rig, &bind, place).unwrap();
    for ((p, _), (q, _)) in spawned.iter().zip(&wanted) {
        assert!((*p - *q).length() < 1e-4, "{p:?} {q:?}");
    }
    let back = ragdoll
        .pose_from_bodies(&rig, &spawned, place, &bind)
        .unwrap();
    for (a, b) in back.transforms.iter().zip(&bind.transforms) {
        assert!((a.translation - b.translation).length() < 1e-3);
        assert!(angle_between(a.rotation, b.rotation) < 1e-2);
    }
    for bad in [0., -1., f32::NAN] {
        assert!(ragdoll.scaled_settings(bad, origin).is_err());
    }
}
