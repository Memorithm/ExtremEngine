use extrem_animation::rig::Archetype;
use extrem_animation::rig::limits::angle_between;
use extrem_animation::rig::templates::{
    HumanoidOptions, MultipedOptions, QuadrupedOptions, SerpentineOptions, humanoid, multiped,
    quadruped, serpentine,
};
use extrem_animation::rig::{
    BodyPart, ChainDef, JointLimit, JointRole, LimitError, MAX_RIG_JOINTS, Rig, RigDefinition,
    RigError, RigJointDef, Side,
};
use extrem_animation::{JointId, ModelPose};
use extrem_math::{Quat, Transform, Vec3};

fn templates() -> Vec<RigDefinition> {
    vec![
        humanoid(HumanoidOptions::default()),
        humanoid(HumanoidOptions {
            height: 1.1,
            spine_segments: 6,
            neck_segments: 4,
            fingers: false,
            face: false,
            twist_joints: false,
        }),
        quadruped(QuadrupedOptions::default()),
        quadruped(QuadrupedOptions {
            tail_segments: 0,
            ..QuadrupedOptions::default()
        }),
        multiped(MultipedOptions::default()),
        multiped(MultipedOptions {
            leg_pairs: 21,
            antennae: 2,
            ..MultipedOptions::default()
        }),
        serpentine(SerpentineOptions::default()),
    ]
}

/// Deterministic pseudo-random unit quaternions.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2. - 1.
    }
    fn quat(&mut self) -> Quat {
        loop {
            let q = Quat::new(self.next(), self.next(), self.next(), self.next());
            if q.length_squared() > 0.01 {
                return q.normalized();
            }
        }
    }
}

fn mirror_point(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}

fn mirror_rotation(q: Quat) -> Quat {
    Quat::new(q.x, -q.y, -q.z, q.w)
}

#[test]
fn every_template_builds_a_valid_rig() {
    for definition in templates() {
        let name = definition.name.clone();
        let rig = Rig::from_definition(definition).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!rig.is_empty());
        rig.skeleton().validate().unwrap();
        // Each chain resolves; mirrors are reciprocal.
        for (chain, ids) in rig.chains() {
            assert!(!ids.is_empty(), "{name}/{chain}");
        }
        for i in 0..rig.len() {
            if let Some(m) = rig.mirror_of(JointId(i)) {
                assert_eq!(rig.mirror_of(m), Some(JointId(i)), "{name}");
                let a = rig.role(JointId(i)).unwrap();
                let b = rig.role(m).unwrap();
                assert_eq!((a.part, a.limb, a.segment), (b.part, b.limb, b.segment));
                assert_eq!(a.side.mirrored(), b.side);
            }
        }
    }
}

#[test]
fn humanoid_has_detailed_articulations() {
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    assert_eq!(rig.len(), 72);
    for side in [Side::Left, Side::Right] {
        for part in [
            BodyPart::Thumb,
            BodyPart::IndexFinger,
            BodyPart::MiddleFinger,
            BodyPart::RingFinger,
            BodyPart::LittleFinger,
        ] {
            assert_eq!(rig.joints_with(part, side).len(), 3);
        }
    }
    assert_eq!(rig.chain("arm.L").unwrap().len(), 3);
    assert_eq!(rig.chain("leg.R").unwrap().len(), 4);
    assert_eq!(rig.chain("spine").unwrap().len(), 8);
    let jaw = rig
        .find_role(JointRole::new(BodyPart::Jaw, Side::Center))
        .unwrap();
    assert_eq!(rig.name(jaw), Some("jaw"));

    // Standing height: the head is near the top and the toes at ground level.
    let bind = ModelPose::from_local_pose(&rig.bind_pose(), rig.skeleton()).unwrap();
    let head = bind.transforms[rig.joint("head").unwrap().0].translation;
    let toes = bind.transforms[rig.joint("toes.L").unwrap().0].translation;
    assert!(head.y > 1.5 && head.y < 1.8, "{head:?}");
    assert!(toes.y.abs() < 0.05, "{toes:?}");
}

#[test]
fn mirrored_joints_are_symmetric_in_model_space() {
    for definition in templates() {
        let rig = Rig::from_definition(definition).unwrap();
        let bind = ModelPose::from_local_pose(&rig.bind_pose(), rig.skeleton()).unwrap();
        for i in 0..rig.len() {
            if let Some(m) = rig.mirror_of(JointId(i)) {
                let a = bind.transforms[i].translation;
                let b = bind.transforms[m.0].translation;
                assert!((mirror_point(a) - b).length() < 1e-5, "{a:?} {b:?}");
            }
        }
    }
}

#[test]
fn bind_pose_produces_an_identity_palette() {
    for definition in templates() {
        let rig = Rig::from_definition(definition).unwrap();
        let bind = ModelPose::from_local_pose(&rig.bind_pose(), rig.skeleton()).unwrap();
        for m in bind.matrix_palette(rig.skeleton()).unwrap() {
            for (k, v) in m.data.iter().enumerate() {
                let expected = if k % 5 == 0 { 1. } else { 0. };
                assert!((v - expected).abs() < 1e-4, "{:?}", m.data);
            }
        }
    }
}

#[test]
fn json_round_trip_and_any_listing_order() {
    let definition = humanoid(HumanoidOptions::default());
    let json = serde_json::to_string_pretty(&definition).unwrap();
    let parsed: RigDefinition = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, definition);

    let mut shuffled = definition.clone();
    shuffled.joints.reverse();
    let a = Rig::from_definition(definition).unwrap();
    let b = Rig::from_definition(shuffled).unwrap();
    assert_eq!(a.len(), b.len());
    for (i, joint) in b.skeleton().joints().iter().enumerate() {
        if let Some(p) = joint.parent {
            assert!(p.0 < i);
        }
        let ja = a.joint(&joint.name).unwrap();
        let pa = a.skeleton().joints()[ja.0]
            .parent
            .map(|p| a.name(p).unwrap());
        assert_eq!(pa, joint.parent.map(|p| b.name(p).unwrap()));
    }
    // A normalised definition rebuilds the same rig.
    let again = Rig::from_definition(b.definition().clone()).unwrap();
    assert_eq!(again.skeleton(), b.skeleton());
}

#[test]
fn minimal_json_uses_defaults() {
    let json = r#"{
        "format": "extrem.rig", "version": 1, "name": "stick",
        "joints": [
            {"name": "a", "bind": {"translation": {"x":0,"y":0,"z":0},
             "rotation": {"x":0,"y":0,"z":0,"w":1}, "scale": {"x":1,"y":1,"z":1}}},
            {"name": "b", "parent": "a",
             "bind": {"translation": {"x":0,"y":1,"z":0},
             "rotation": {"x":0,"y":0,"z":0,"w":1}, "scale": {"x":1,"y":1,"z":1}},
             "limit": {"kind": "hinge", "axis": {"x":1,"y":0,"z":0}, "min": 0, "max": 1},
             "role": {"part": "shin", "side": "left"}}
        ]
    }"#;
    let rig = Rig::from_definition(serde_json::from_str(json).unwrap()).unwrap();
    assert_eq!(rig.definition().archetype, Archetype::Custom);
    assert_eq!(rig.limit(JointId(0)), Some(&JointLimit::Free));
    assert_eq!(
        rig.role(JointId(1)),
        Some(JointRole::new(BodyPart::Shin, Side::Left))
    );
}

fn joint(name: &str, parent: Option<&str>) -> RigJointDef {
    RigJointDef {
        name: name.into(),
        parent: parent.map(Into::into),
        bind: Transform::from_translation(Vec3::Y),
        limit: JointLimit::Free,
        role: None,
        mirror: None,
    }
}

fn custom(joints: Vec<RigJointDef>) -> RigDefinition {
    RigDefinition {
        joints,
        ..RigDefinition::new("t", Archetype::Custom)
    }
}

#[test]
fn invalid_descriptions_fail_closed() {
    let check = |d: RigDefinition, expected: RigError| {
        assert_eq!(Rig::from_definition(d), Err(expected));
    };
    let mut d = custom(vec![joint("a", None)]);
    d.format = "other".into();
    check(d, RigError::UnknownFormat("other".into()));
    let mut d = custom(vec![joint("a", None)]);
    d.version = 2;
    check(d, RigError::UnsupportedVersion(2));
    check(custom(vec![]), RigError::Empty);
    check(
        custom(vec![joint("a", None), joint("a", Some("a"))]),
        RigError::DuplicateJoint("a".into()),
    );
    check(
        custom(vec![joint("a", None), joint("b", Some("x"))]),
        RigError::UnknownParent {
            joint: "b".into(),
            parent: "x".into(),
        },
    );
    check(
        custom(vec![joint("a", None), joint("b", None)]),
        RigError::MultipleRoots("b".into()),
    );
    check(
        custom(vec![
            joint("a", None),
            joint("b", Some("c")),
            joint("c", Some("b")),
        ]),
        RigError::Cycle("b".into()),
    );
    check(
        custom(vec![joint("a", Some("b")), joint("b", Some("a"))]),
        RigError::Cycle("a".into()),
    );
    check(
        custom(vec![joint("", None)]),
        RigError::InvalidName("".into()),
    );
    check(
        custom(vec![joint("a b", None)]),
        RigError::InvalidName("a b".into()),
    );
    let mut bad = joint("a", None);
    bad.bind.scale = Vec3::new(1., 0., 1.);
    check(custom(vec![bad]), RigError::InvalidBind("a".into()));
    let mut bad = joint("a", None);
    bad.bind.translation.x = f32::NAN;
    check(custom(vec![bad]), RigError::InvalidBind("a".into()));
    let mut bad = joint("a", None);
    bad.limit = JointLimit::Hinge {
        axis: Vec3::X,
        min: 1.,
        max: 0.,
    };
    check(
        custom(vec![bad]),
        RigError::InvalidLimit {
            joint: "a".into(),
            error: LimitError::InvertedRange,
        },
    );
    let mut bad = joint("a", None);
    bad.limit = JointLimit::BallSocket {
        twist_axis: Vec3::X,
        swing_axis: Vec3::X * 2.,
        swing_limit_1: 0.5,
        swing_limit_2: 0.5,
        twist_min: 0.,
        twist_max: 0.,
    };
    check(
        custom(vec![bad]),
        RigError::InvalidLimit {
            joint: "a".into(),
            error: LimitError::ParallelAxes,
        },
    );
    let mut bad = joint("a", None);
    bad.mirror = Some("z".into());
    check(
        custom(vec![bad]),
        RigError::UnknownMirror {
            joint: "a".into(),
            mirror: "z".into(),
        },
    );
    let mut d = custom(vec![
        joint("a", None),
        joint("b", Some("a")),
        joint("c", Some("a")),
    ]);
    d.chains.push(ChainDef {
        name: "x".into(),
        joints: vec!["a".into(), "b".into(), "c".into()],
    });
    check(
        d,
        RigError::BrokenChain {
            chain: "x".into(),
            joint: "c".into(),
        },
    );
    let mut joints = vec![joint("j0", None)];
    for i in 1..=MAX_RIG_JOINTS {
        joints.push(joint(&format!("j{i}"), Some(&format!("j{}", i - 1))));
    }
    check(custom(joints), RigError::TooManyJoints(MAX_RIG_JOINTS + 1));
}

#[test]
fn hinge_keeps_one_axis_within_range() {
    let limit = JointLimit::Hinge {
        axis: Vec3::X,
        min: 0.,
        max: 2.,
    };
    let bind = Quat::IDENTITY;
    let inside = Quat::from_axis_angle(Vec3::X, 1.2);
    assert!(angle_between(limit.clamp(bind, inside), inside) < 1e-5);
    let beyond = Quat::from_axis_angle(Vec3::X, 2.8);
    let clamped = limit.clamp(bind, beyond);
    assert!(angle_between(clamped, Quat::from_axis_angle(Vec3::X, 2.)) < 1e-5);
    let backward = Quat::from_axis_angle(Vec3::X, -0.5);
    assert!(angle_between(limit.clamp(bind, backward), Quat::IDENTITY) < 1e-5);
    // Off-axis motion is removed.
    let mixed = Quat::from_axis_angle(Vec3::Y, 0.7) * Quat::from_axis_angle(Vec3::X, 1.);
    let clamped = limit.clamp(bind, mixed);
    let axis = Vec3::new(clamped.x, clamped.y, clamped.z).normalized();
    assert!(axis.cross(Vec3::X).length() < 1e-4, "{clamped:?}");
    // Limits are relative to the bind rotation.
    let bind = Quat::from_axis_angle(Vec3::Y, 1.);
    let r = bind * Quat::from_axis_angle(Vec3::X, 3.);
    let expected = bind * Quat::from_axis_angle(Vec3::X, 2.);
    assert!(angle_between(limit.clamp(bind, r), expected) < 1e-5);
}

#[test]
fn ball_socket_clamps_an_elliptical_cone_and_twist() {
    let limit = JointLimit::BallSocket {
        twist_axis: Vec3::Y,
        swing_axis: Vec3::X,
        swing_limit_1: 0.4,
        swing_limit_2: 1.2,
        twist_min: -0.3,
        twist_max: 0.5,
    };
    let id = Quat::IDENTITY;
    // Swing around the first half-axis (X) is limited to 0.4.
    let r = Quat::from_axis_angle(Vec3::X, 1.);
    assert!(angle_between(limit.clamp(id, r), Quat::from_axis_angle(Vec3::X, 0.4)) < 1e-5);
    // Around the second (Y × X = -Z) up to 1.2.
    let r = Quat::from_axis_angle(Vec3::Z, 1.);
    assert!(angle_between(limit.clamp(id, r), r) < 1e-5);
    let r = Quat::from_axis_angle(Vec3::Z, -1.5);
    assert!(angle_between(limit.clamp(id, r), Quat::from_axis_angle(Vec3::Z, -1.2)) < 1e-5);
    // Twist is asymmetric.
    let r = Quat::from_axis_angle(Vec3::Y, 0.9);
    assert!(angle_between(limit.clamp(id, r), Quat::from_axis_angle(Vec3::Y, 0.5)) < 1e-5);
    let r = Quat::from_axis_angle(Vec3::Y, -0.9);
    assert!(angle_between(limit.clamp(id, r), Quat::from_axis_angle(Vec3::Y, -0.3)) < 1e-5);
    // The bone direction after clamping stays inside the cone.
    let mut rng = Lcg(7);
    for _ in 0..2000 {
        let q = rng.quat();
        let c = limit.clamp(id, q);
        assert!(limit.admits(id, c, 1e-4), "{q:?} -> {c:?}");
        let dir = c.rotate_vec3(Vec3::Y);
        assert!(dir.dot(Vec3::Y) >= 1.2f32.cos() - 1e-4);
    }
}

#[test]
fn fixed_and_free_limits() {
    let bind = Quat::from_axis_angle(Vec3::Z, 0.3);
    let r = Quat::from_axis_angle(Vec3::X, 1.);
    assert_eq!(JointLimit::Fixed.clamp(bind, r), bind);
    assert_eq!(JointLimit::Free.clamp(bind, r), r);
}

#[test]
fn constraining_random_poses_is_admissible_and_idempotent() {
    let mut rng = Lcg(42);
    for definition in templates() {
        let rig = Rig::from_definition(definition).unwrap();
        let mut pose = rig.bind_pose();
        for t in &mut pose.transforms {
            t.rotation = rng.quat();
        }
        assert!(!rig.admits(&pose, 1e-3).unwrap());
        let moved = rig.constrain(&mut pose).unwrap();
        assert!(moved > 0);
        assert!(rig.admits(&pose, 1e-3).unwrap());
        let before = pose.clone();
        assert_eq!(rig.constrain(&mut pose).unwrap(), 0);
        for (a, b) in before.transforms.iter().zip(&pose.transforms) {
            assert!(angle_between(a.rotation, b.rotation) < 1e-4);
        }
        // The bind pose is always admissible.
        assert!(rig.admits(&rig.bind_pose(), 1e-5).unwrap());
    }
}

#[test]
fn mirrored_limits_clamp_mirrored_rotations() {
    let mut rng = Lcg(3);
    for definition in templates() {
        let rig = Rig::from_definition(definition).unwrap();
        for i in 0..rig.len() {
            let Some(m) = rig.mirror_of(JointId(i)) else {
                continue;
            };
            let (a, b) = (rig.limit(JointId(i)).unwrap(), rig.limit(m).unwrap());
            for _ in 0..50 {
                let q = rng.quat();
                let left = a.clamp(Quat::IDENTITY, q);
                let right = b.clamp(Quat::IDENTITY, mirror_rotation(q));
                assert!(
                    angle_between(mirror_rotation(left), right) < 2e-3,
                    "{}",
                    rig.name(JointId(i)).unwrap()
                );
            }
        }
    }
}

#[test]
fn humanoid_elbow_and_knee_bend_the_natural_way() {
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let bend = |joint: &str, axis: Vec3, angle: f32, rest: Vec3| {
        let id = rig.joint(joint).unwrap();
        let limit = rig.limit(id).unwrap();
        let q = limit.clamp(Quat::IDENTITY, Quat::from_axis_angle(axis, angle));
        q.rotate_vec3(rest)
    };
    // Bending toward the front is allowed for both forearms.
    for (joint, rest) in [("forearm.L", Vec3::X), ("forearm.R", Vec3::X * -1.)] {
        let allowed = [Vec3::Y, Vec3::Y * -1.]
            .into_iter()
            .map(|axis| bend(joint, axis, 1.5, rest))
            .find(|d| d.z > 0.9);
        assert!(allowed.is_some(), "{joint}");
        let backward = [Vec3::Y, Vec3::Y * -1.]
            .into_iter()
            .map(|axis| bend(joint, axis, 1.5, rest))
            .all(|d| d.z > -1e-4);
        assert!(backward, "{joint} must not bend backward");
    }
    // Knees fold the shin backward only.
    for joint in ["shin.L", "shin.R"] {
        let d = bend(joint, Vec3::X, 1.5, Vec3::Y * -1.);
        assert!(d.z < -0.9, "{joint} {d:?}");
        let d = bend(joint, Vec3::X, -1.5, Vec3::Y * -1.);
        assert!((d - Vec3::Y * -1.).length() < 1e-4, "{joint} {d:?}");
    }
}

fn hip_like() -> JointLimit {
    // Twist along -Y (bone hanging down), first swing axis +X.
    JointLimit::AsymmetricSocket {
        twist_axis: Vec3::new(0., -1., 0.),
        swing_axis: Vec3::X,
        swing_positive_1: 1.5,
        swing_negative_1: 0.4,
        swing_positive_2: 0.8,
        swing_negative_2: 0.2,
        twist_min: -0.5,
        twist_max: 0.5,
    }
}

#[test]
fn asymmetric_cone_reaches_further_on_one_side() {
    let limit = hip_like();
    assert_eq!(limit.validate(), Ok(()));
    assert_eq!(limit.max_swing(), Some(1.5));
    let b = Quat::IDENTITY;
    let about = |axis: Vec3, angle: f32| Quat::from_axis_angle(axis, angle);
    // First axis: +X admits 1.2, -X is cut at 0.4.
    assert!(limit.admits(b, about(Vec3::X, 1.2), 1e-4));
    let back = limit.clamp(b, about(Vec3::X, -1.2));
    assert!(angle_between(back, about(Vec3::X, -0.4)) < 1e-4);
    // Second axis is twist × swing = -Y × X = +Z.
    assert!(limit.admits(b, about(Vec3::Z, 0.7), 1e-4));
    let side = limit.clamp(b, about(Vec3::Z, -0.7));
    assert!(angle_between(side, about(Vec3::Z, -0.2)) < 1e-4);
    // The boundary is continuous across quarters: the clamp of directions
    // just either side of +X agree.
    let d = 1e-3;
    let a = limit.clamp(b, about(Vec3::new(1., 0., d).normalized(), 2.));
    let c = limit.clamp(b, about(Vec3::new(1., 0., -d).normalized(), 2.));
    assert!(angle_between(a, c) < 1e-2);
    // A symmetric socket with the same numbers on both sides behaves alike.
    let symmetric = JointLimit::BallSocket {
        twist_axis: Vec3::new(0., -1., 0.),
        swing_axis: Vec3::X,
        swing_limit_1: 0.4,
        swing_limit_2: 0.2,
        twist_min: -0.5,
        twist_max: 0.5,
    };
    for q in [
        about(Vec3::X, -1.),
        about(Vec3::Z, -1.),
        about(Vec3::Y, 0.9),
    ] {
        assert!(angle_between(limit.clamp(b, q), symmetric.clamp(b, q)) < 1e-5);
    }
    let bad = JointLimit::AsymmetricSocket {
        twist_axis: Vec3::Y,
        swing_axis: Vec3::X,
        swing_positive_1: -0.1,
        swing_negative_1: 0.4,
        swing_positive_2: 0.8,
        swing_negative_2: 0.2,
        twist_min: 0.,
        twist_max: 0.,
    };
    assert_eq!(bad.validate(), Err(LimitError::AngleOutOfRange));
    let json = serde_json::to_string(&limit).unwrap();
    assert!(json.contains("asymmetric_socket"));
    assert_eq!(serde_json::from_str::<JointLimit>(&json).unwrap(), limit);
}

#[test]
fn mirrored_asymmetric_cones_mirror_the_motion() {
    use extrem_animation::rig::templates::RigBuilder;
    let mut builder = RigBuilder::new("pair", Archetype::Custom);
    builder.joint("pelvis", None, Vec3::Y, JointLimit::Free, None);
    builder.pair(
        "thigh",
        "pelvis",
        Vec3::new(0.1, 0., 0.),
        hip_like(),
        JointRole::new(BodyPart::Thigh, Side::Left),
    );
    let rig = Rig::from_definition(builder.build()).unwrap();
    let left = rig.limit(rig.joint("thigh.L").unwrap()).copied().unwrap();
    let right = rig.limit(rig.joint("thigh.R").unwrap()).copied().unwrap();
    // A rotation and its mirror image clamp to mirror images.
    let reflect = |q: Quat| Quat::new(q.x, -q.y, -q.z, q.w);
    for (axis, angle) in [
        (Vec3::X, 1.2),
        (Vec3::X, -1.2),
        (Vec3::Z, 0.7),
        (Vec3::Z, -0.7),
        (Vec3::new(1., 0.3, -1.).normalized(), 1.8),
    ] {
        let q = Quat::from_axis_angle(axis, angle);
        let l = left.clamp(Quat::IDENTITY, q);
        let r = right.clamp(Quat::IDENTITY, reflect(q));
        assert!(
            angle_between(r, reflect(l)) < 1e-4,
            "axis {axis:?} angle {angle}"
        );
    }
}
