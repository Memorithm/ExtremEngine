use extrem_animation::affine_skinning::{AffinePalette, PositionSkin, SkinVertex, SkinningError};
use extrem_animation::{
    AnimationClip, AnimationError, InterpolationMode, Joint, JointId, Keyframe, LocalPose,
    ModelPose, Skeleton, Track, sample_clip,
};
use extrem_math::{Mat4, Quat, Transform, Vec3};
use std::f32::consts::FRAC_PI_2;

fn near(a: Vec3, b: Vec3) {
    for (x, y) in [(a.x, b.x), (a.y, b.y), (a.z, b.z)] {
        assert!((x - y).abs() <= 3e-5, "{a:?} differs from {b:?}");
    }
}

fn joint(parent: Option<usize>, local: Vec3, model: Vec3) -> Joint {
    Joint {
        name: format!("joint_{parent:?}_{local:?}"),
        parent: parent.map(JointId),
        bind_pose: Transform::from_translation(local),
        inverse_bind_matrix: Mat4::translation(model * -1.0),
    }
}

fn rigid(joint: usize, p: Vec3) -> SkinVertex {
    SkinVertex {
        bind_position: p,
        joints: [
            JointId(joint),
            JointId(usize::MAX),
            JointId(usize::MAX),
            JointId(usize::MAX),
        ],
        weights: [1.0, 0.0, 0.0, 0.0],
    }
}

#[test]
fn scaled_parent_and_rotated_child_require_affine_composition() {
    let skeleton = Skeleton::new(vec![
        joint(None, Vec3::ZERO, Vec3::ZERO),
        joint(Some(0), Vec3::ZERO, Vec3::ZERO),
    ])
    .unwrap();
    let mut pose = LocalPose::from_bind_pose(&skeleton);
    pose.transforms[0].scale = Vec3::new(2.0, 1.0, 1.0);
    pose.transforms[1].rotation = Quat::from_axis_angle(Vec3::Z, FRAC_PI_2);
    let matrix = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
    let mesh = PositionSkin::new(&skeleton, vec![rigid(1, Vec3::X)]).unwrap();
    let point = mesh.deform(&matrix).unwrap()[0];
    near(point, Vec3::Y);
    let lossy = ModelPose::from_local_pose(&pose, &skeleton)
        .unwrap()
        .matrix_palette(&skeleton)
        .unwrap()[1]
        .transform_point3(Vec3::X);
    assert!((lossy.y - point.y).abs() > 0.99);
}

#[derive(Clone, Copy)]
struct Trs2 {
    xyz: [f64; 3],
    rad: f64,
    scale: [f64; 3],
}

fn act(a: Trs2, p: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = std::array::from_fn(|i| p[i] * a.scale[i]);
    let (sin, cos) = a.rad.sin_cos();
    [
        a.xyz[0] + cos * x - sin * y,
        a.xyz[1] + sin * x + cos * y,
        a.xyz[2] + z,
    ]
}

fn f64_reference(j: usize, mut p: [f64; 3], locals: &[Trs2; 4]) -> [f64; 3] {
    const PARENTS: [Option<usize>; 4] = [None, Some(0), Some(1), Some(0)];
    let mut next = Some(j);
    while let Some(i) = next {
        p = act(locals[i], p);
        next = PARENTS[i];
    }
    p
}

#[test]
fn independent_reference_for_sampled_poses_and_weighted_vertices() {
    let skeleton = Skeleton::new(vec![
        joint(None, Vec3::ZERO, Vec3::ZERO),
        joint(Some(0), Vec3::X, Vec3::X),
        joint(Some(1), Vec3::Y, Vec3::new(1.0, 1.0, 0.0)),
        joint(
            Some(0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
        ),
    ])
    .unwrap();
    let clip = AnimationClip::new(
        "reference",
        1.0,
        vec![Track {
            joint: JointId(0),
            interpolation: InterpolationMode::Linear,
            keyframes: vec![
                Keyframe {
                    time: 0.0,
                    value: Vec3::ZERO,
                },
                Keyframe {
                    time: 1.0,
                    value: Vec3::new(2.0, 0.25, 0.5),
                },
            ],
        }],
        vec![Track {
            joint: JointId(1),
            interpolation: InterpolationMode::Slerp,
            keyframes: vec![
                Keyframe {
                    time: 0.0,
                    value: Quat::IDENTITY,
                },
                Keyframe {
                    time: 1.0,
                    value: Quat::from_axis_angle(Vec3::Z, 1.25),
                },
            ],
        }],
        vec![Track {
            joint: JointId(0),
            interpolation: InterpolationMode::Linear,
            keyframes: vec![
                Keyframe {
                    time: 0.0,
                    value: Vec3::ONE,
                },
                Keyframe {
                    time: 1.0,
                    value: Vec3::new(2.0, 0.5, 1.5),
                },
            ],
        }],
    )
    .unwrap();
    let vertices: Vec<_> = (0..16)
        .map(|i| SkinVertex {
            bind_position: Vec3::new(i as f32 * 0.125, -0.75 + i as f32 * 0.125, 0.125),
            joints: [JointId(0), JointId(1), JointId(2), JointId(3)],
            weights: [0.125, 0.25, 0.5, 0.125],
        })
        .collect();
    let binding = PositionSkin::new(&skeleton, vertices.clone()).unwrap();
    let rest =
        AffinePalette::from_local_pose(&skeleton, &LocalPose::from_bind_pose(&skeleton)).unwrap();
    assert!(rest.skin_matrices().iter().all(|&m| m == Mat4::IDENTITY));
    for (p, v) in binding.deform(&rest).unwrap().into_iter().zip(&vertices) {
        near(p, v.bind_position);
    }
    let bind_positions = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., -1., 0.]];
    let mut comparisons = 0;
    for frame in 0..=256 {
        let t = f64::from(frame) / 256.0;
        let locals = [
            Trs2 {
                xyz: [2. * t, 0.25 * t, 0.5 * t],
                rad: 0.,
                scale: [1. + t, 1. - 0.5 * t, 1. + 0.5 * t],
            },
            Trs2 {
                xyz: [1., 0., 0.],
                rad: 1.25 * t,
                scale: [1.; 3],
            },
            Trs2 {
                xyz: [0., 1., 0.],
                rad: 0.,
                scale: [1.; 3],
            },
            Trs2 {
                xyz: [0., -1., 0.],
                rad: 0.,
                scale: [1.; 3],
            },
        ];
        let pose = sample_clip(&clip, &skeleton, t as f32, false).unwrap();
        let palette = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
        for (i, p) in binding.deform(&palette).unwrap().into_iter().enumerate() {
            let v = vertices[i];
            let source = [
                f64::from(v.bind_position.x),
                f64::from(v.bind_position.y),
                f64::from(v.bind_position.z),
            ];
            let mut expected = [0.; 3];
            for (j, b) in bind_positions.iter().enumerate() {
                let offset = std::array::from_fn(|k| source[k] - b[k]);
                let posed = f64_reference(j, offset, &locals);
                for k in 0..3 {
                    expected[k] += posed[k] * f64::from(v.weights[j]);
                }
            }
            near(
                p,
                Vec3::new(expected[0] as f32, expected[1] as f32, expected[2] as f32),
            );
            comparisons += 1;
        }
    }
    assert_eq!(comparisons, 4112);
}

#[test]
fn reflected_scale_and_multiple_roots_are_not_silently_removed() {
    let skeleton = Skeleton::new(vec![
        joint(None, Vec3::ZERO, Vec3::ZERO),
        joint(None, Vec3::X, Vec3::X),
    ])
    .unwrap();
    let mut pose = LocalPose::from_bind_pose(&skeleton);
    pose.transforms[0].scale = Vec3::new(-1., 1., 1.);
    let p = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
    let skin = PositionSkin::new(&skeleton, vec![rigid(0, Vec3::X), rigid(1, Vec3::X)]).unwrap();
    let output = skin.deform(&p).unwrap();
    near(output[0], Vec3::X * -1.0);
    near(output[1], Vec3::X);
    let clone = skeleton.clone();
    let foreign = AffinePalette::from_local_pose(&clone, &pose).unwrap();
    assert_eq!(skin.deform(&foreign), Err(SkinningError::SkeletonMismatch));
}

#[test]
fn malformed_assets_and_nonfinite_results_fail_closed() {
    let skeleton = Skeleton::new(vec![joint(None, Vec3::ZERO, Vec3::ZERO)]).unwrap();
    let mut pose = LocalPose::from_bind_pose(&skeleton);
    assert_eq!(
        PositionSkin::new(&skeleton, vec![rigid(1, Vec3::ZERO)]).unwrap_err(),
        SkinningError::InvalidInfluence {
            vertex: 0,
            joint: 1
        }
    );
    for weights in [
        [0.; 4],
        [f32::NAN, 0., 0., 0.],
        [1.1, -0.1, 0., 0.],
        [0.1, 0., 0., 0.],
    ] {
        assert_eq!(
            PositionSkin::new(
                &skeleton,
                vec![SkinVertex {
                    weights,
                    ..rigid(0, Vec3::ZERO)
                }]
            )
            .unwrap_err(),
            SkinningError::InvalidWeights { vertex: 0 }
        );
    }
    let mut bad = joint(None, Vec3::ZERO, Vec3::ZERO);
    bad.inverse_bind_matrix.data[3] = 0.1;
    let bad = Skeleton::new(vec![bad]).unwrap();
    assert_eq!(
        AffinePalette::from_local_pose(&bad, &pose).unwrap_err(),
        SkinningError::NonAffineInverseBind { joint: 0 }
    );
    pose.transforms[0].rotation = Quat::new(0.0, 0.0, 0.0, 2.0);
    assert_eq!(
        AffinePalette::from_local_pose(&skeleton, &pose).unwrap_err(),
        SkinningError::InvalidRotation { joint: 0 }
    );
    pose.transforms[0].rotation = Quat::IDENTITY;
    pose.transforms[0].scale = Vec3::new(2., 2., 2.);
    let palette = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
    let s = PositionSkin::new(
        &skeleton,
        vec![rigid(0, Vec3::X), rigid(0, Vec3::new(f32::MAX, 0., 0.))],
    )
    .unwrap();
    assert_eq!(
        s.deform(&palette),
        Err(SkinningError::NonFiniteOutput { vertex: 1 })
    );
    let empty = LocalPose { transforms: vec![] };
    assert_eq!(
        AffinePalette::from_local_pose(&skeleton, &empty).unwrap_err(),
        SkinningError::Animation(AnimationError::PoseSkeletonMismatch {
            pose_len: 0,
            skeleton_len: 1
        })
    );
}

#[test]
fn near_unit_input_weights_are_normalized() {
    let skeleton = Skeleton::new(vec![joint(None, Vec3::ZERO, Vec3::ZERO)]).unwrap();
    let p =
        AffinePalette::from_local_pose(&skeleton, &LocalPose::from_bind_pose(&skeleton)).unwrap();
    let s = PositionSkin::new(
        &skeleton,
        vec![SkinVertex {
            joints: [JointId(0); 4],
            weights: [0.5002, 0.5, 0., 0.],
            ..rigid(0, Vec3::new(3., 4., 5.))
        }],
    )
    .unwrap();
    near(s.deform(&p).unwrap()[0], Vec3::new(3., 4., 5.));
}
