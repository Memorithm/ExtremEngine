use extrem_animation::face::{
    Expression, FaceError, JointOffset, Viseme, VisemeTrack, mix_expressions, standard_expressions,
};
use extrem_animation::morph::{self, MorphSet, MorphTarget};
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
                vertices: vec![1, 3],
                positions: vec![Vec3::new(0., -1., 0.), Vec3::Y],
                normals: vec![Vec3::ZERO, Vec3::ZERO],
            },
            MorphTarget {
                name: "pucker".into(),
                vertices: vec![1],
                positions: vec![Vec3::Z],
                normals: vec![Vec3::new(0., 0., 1.)],
            },
        ],
    )
    .unwrap()
}

#[test]
fn mixed_expressions_deform_through_the_shared_morph_set() {
    let set = morphs();
    let expressions = vec![
        Expression::from(morph::Expression::new("half_open", &[("open", 0.5)])),
        Expression {
            name: "pucker".into(),
            morphs: vec![("pucker".into(), 1.)],
            joints: Vec::new(),
        },
    ];
    assert!(expressions[0].joints.is_empty());
    let face = mix_expressions(&expressions, &[(0, 1.), (1, 1.)], Some(&set)).unwrap();
    assert_eq!(face.morph_weights, vec![0.5, 1.]);
    let (mut p, mut n) = (Vec::new(), Vec::new());
    set.apply(
        &face.morph_weights,
        &[Vec3::ZERO; 4],
        &[Vec3::Y; 4],
        &mut p,
        &mut n,
    )
    .unwrap();
    assert_eq!(p[1], Vec3::new(0., -0.5, 1.));
    assert_eq!(p[3], Vec3::new(0., 0.5, 0.));
    assert_eq!(p[0], Vec3::ZERO);
    assert!((n[1].length() - 1.).abs() < 1e-6);
    assert_eq!(n[0], Vec3::Y);
    let unknown = Expression::from(morph::Expression::new("x", &[("blink", 1.)]));
    assert_eq!(
        mix_expressions(&[unknown], &[(0, 1.)], Some(&set)),
        Err(FaceError::UnknownTarget("blink".into()))
    );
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
