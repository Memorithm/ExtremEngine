use extrem_animation::face::{
    Expression, FaceError, JointOffset, MorphSet, MorphTarget, Viseme, VisemeTrack,
    mix_expressions, standard_expressions,
};
use extrem_animation::rig::Rig;
use extrem_animation::rig::limits::angle_between;
use extrem_animation::rig::templates::{HumanoidOptions, humanoid};
use extrem_animation::{AnimationError, JointId};
use extrem_math::{Quat, Vec3};

fn morphs() -> MorphSet {
    MorphSet::new(
        4,
        vec![
            MorphTarget {
                name: "open".into(),
                deltas: vec![
                    (1, Vec3::new(0., -1., 0.), Vec3::ZERO),
                    (3, Vec3::Y, Vec3::ZERO),
                ],
            },
            MorphTarget {
                name: "pucker".into(),
                deltas: vec![(1, Vec3::Z, Vec3::new(0., 0., 1.))],
            },
        ],
    )
    .unwrap()
}

#[test]
fn morph_targets_add_weighted_deltas() {
    let set = morphs();
    let mut p = vec![Vec3::ZERO; 4];
    let mut n = vec![Vec3::Y; 4];
    set.apply(&mut p, &mut n, &[0.5, 1.]).unwrap();
    assert_eq!(p[1], Vec3::new(0., -0.5, 1.));
    assert_eq!(p[3], Vec3::new(0., 0.5, 0.));
    assert_eq!(p[0], Vec3::ZERO);
    assert!((n[1].length() - 1.).abs() < 1e-6);
    assert_eq!(n[0], Vec3::Y);
    assert_eq!(
        set.apply(&mut p, &mut n, &[2., 0.]),
        Err(FaceError::InvalidWeight)
    );
    assert_eq!(
        set.apply(&mut p, &mut n, &[0.]),
        Err(FaceError::WeightCount {
            expected: 2,
            actual: 1
        })
    );
    let bad = |deltas| {
        MorphSet::new(
            4,
            vec![MorphTarget {
                name: "x".into(),
                deltas,
            }],
        )
    };
    assert!(matches!(
        bad(vec![(9, Vec3::ZERO, Vec3::ZERO)]),
        Err(FaceError::VertexOutOfRange { .. })
    ));
    assert!(matches!(
        bad(vec![
            (2, Vec3::ZERO, Vec3::ZERO),
            (1, Vec3::ZERO, Vec3::ZERO)
        ]),
        Err(FaceError::UnsortedDeltas(_))
    ));
    assert!(matches!(
        bad(vec![(1, Vec3::new(f32::NAN, 0., 0.), Vec3::ZERO)]),
        Err(FaceError::NonFinite(_))
    ));
}

#[test]
fn expressions_mix_morphs_and_joints() {
    let set = morphs();
    let jaw = JointId(1);
    let expressions = vec![
        Expression {
            name: "talk".into(),
            morphs: vec![("open".into(), 0.8)],
            joints: vec![JointOffset {
                joint: jaw,
                rotation: Quat::from_axis_angle(Vec3::X, 0.4),
                translation: Vec3::ZERO,
            }],
        },
        Expression {
            name: "shout".into(),
            morphs: vec![("open".into(), 1.), ("pucker".into(), 0.3)],
            joints: vec![JointOffset {
                joint: jaw,
                rotation: Quat::from_axis_angle(Vec3::X, 0.2),
                translation: Vec3::new(0., 0., 0.01),
            }],
        },
    ];
    let face = mix_expressions(&expressions, &[(0, 0.5), (1, 1.)], Some(&set)).unwrap();
    // 0.8 × 0.5 + 1 = 1.4, clamped.
    assert_eq!(face.morph_weights, vec![1., 0.3]);
    assert_eq!(face.joints.len(), 1);
    assert!(angle_between(face.joints[0].rotation, Quat::from_axis_angle(Vec3::X, 0.4)) < 1e-5);
    assert_eq!(face.joints[0].translation, Vec3::new(0., 0., 0.01));
    assert!(matches!(
        mix_expressions(&expressions, &[(0, 1.)], None),
        Err(FaceError::UnknownTarget(_))
    ));
    assert_eq!(
        mix_expressions(&expressions, &[(0, 1.5)], Some(&set)),
        Err(FaceError::InvalidWeight)
    );
}

#[test]
fn standard_expressions_drive_the_humanoid_face_within_limits() {
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let expressions = standard_expressions(&rig);
    let index = |name: &str| expressions.iter().position(|e| e.name == name).unwrap();
    assert_eq!(expressions.len(), 5 + 15);
    let jaw = rig.joint("jaw").unwrap();
    let lid = rig.joint("eyelid_upper.L").unwrap();
    let corner = rig.joint("lip_corner.R").unwrap();

    let mut pose = rig.bind_pose();
    let face = mix_expressions(
        &expressions,
        &[
            (index("blink"), 1.),
            (index("viseme:open_a"), 1.),
            (index("smile"), 1.),
        ],
        None,
    )
    .unwrap();
    face.apply_joints(&mut pose, Some(&rig)).unwrap();
    assert!(angle_between(pose.transforms[jaw.0].rotation, Quat::IDENTITY) > 0.3);
    assert!(angle_between(pose.transforms[lid.0].rotation, Quat::IDENTITY) > 0.9);
    let rest = rig.skeleton().joints()[corner.0].bind_pose.translation;
    let moved = pose.transforms[corner.0].translation - rest;
    assert!(
        moved.y > 0. && moved.x < 0.,
        "right corner rises outward: {moved:?}"
    );
    assert!(rig.admits(&pose, 1e-3).unwrap());

    // A rig without a face gets empty but valid expressions.
    let plain = Rig::from_definition(humanoid(HumanoidOptions {
        face: false,
        ..HumanoidOptions::default()
    }))
    .unwrap();
    let simple = standard_expressions(&plain);
    assert!(simple.iter().all(|e| e.joints.is_empty()));
}

#[test]
fn viseme_tracks_coarticulate() {
    let track = VisemeTrack::new(vec![
        (0.2, Viseme::Bilabial),
        (0.4, Viseme::OpenA),
        (0.6, Viseme::RoundU),
    ])
    .unwrap();
    assert_eq!(track.weights(0., 0.1), vec![(Viseme::Silence, 1.)]);
    let w = track.weights(0.15, 0.1);
    assert_eq!(w.len(), 2);
    assert!((w[1].1 - 0.5).abs() < 1e-5);
    assert_eq!(track.weights(0.25, 0.1), vec![(Viseme::Bilabial, 1.)]);
    let w = track.weights(0.38, 0.1);
    assert_eq!((w[0].0, w[1].0), (Viseme::Bilabial, Viseme::OpenA));
    assert!((w.iter().map(|x| x.1).sum::<f32>() - 1.).abs() < 1e-5);
    assert_eq!(track.weights(5., 0.1), vec![(Viseme::RoundU, 1.)]);
    assert_eq!(
        VisemeTrack::new(vec![(0.3, Viseme::OpenA), (0.3, Viseme::MidE)]),
        Err(AnimationError::UnsortedKeyframes)
    );
}

#[test]
fn deserialized_viseme_tracks_are_validated() {
    assert!(
        serde_json::from_str::<VisemeTrack>(r#"{"keys":[[0.5,"open_a"],[0.2,"mid_e"]]}"#).is_err()
    );
    let ok: VisemeTrack =
        serde_json::from_str(r#"{"keys":[[0.2,"open_a"],[0.5,"mid_e"]]}"#).unwrap();
    assert_eq!(ok.keys.len(), 2);
}
