use extrem_animation::affine_skinning::{AffinePalette, PaletteError};
use extrem_animation::skin::{self, SkinError, SkinVertex};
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
        position: p,
        normal: Vec3::X,
        influences: [
            (JointId(joint), 1.0),
            (JointId(usize::MAX), 0.0),
            (JointId(usize::MAX), 0.0),
            (JointId(usize::MAX), 0.0),
        ],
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
    let point = skin::deform(&[rigid(1, Vec3::X)], matrix.skin_matrices()).unwrap()[0].position;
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
            position: Vec3::new(i as f32 * 0.125, -0.75 + i as f32 * 0.125, 0.125),
            normal: Vec3::X,
            influences: [
                (JointId(0), 0.125),
                (JointId(1), 0.25),
                (JointId(2), 0.5),
                (JointId(3), 0.125),
            ],
        })
        .collect();
    let rest =
        AffinePalette::from_local_pose(&skeleton, &LocalPose::from_bind_pose(&skeleton)).unwrap();
    assert!(rest.skin_matrices().iter().all(|&m| m == Mat4::IDENTITY));
    for (p, v) in skin::deform(&vertices, rest.skin_matrices())
        .unwrap()
        .into_iter()
        .zip(&vertices)
    {
        near(p.position, v.position);
        near(p.normal, v.normal);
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
        for (i, p) in skin::deform(&vertices, palette.skin_matrices())
            .unwrap()
            .into_iter()
            .enumerate()
        {
            let v = vertices[i];
            let source = [
                f64::from(v.position.x),
                f64::from(v.position.y),
                f64::from(v.position.z),
            ];
            let mut expected = [0.; 3];
            let mut tangent = [0.; 2];
            for (j, b) in bind_positions.iter().enumerate() {
                let offset = std::array::from_fn(|k| source[k] - b[k]);
                let posed = f64_reference(j, offset, &locals);
                let along_y = f64_reference(j, [offset[0], offset[1] + 1.0, offset[2]], &locals);
                let weight = f64::from(v.influences[j].1);
                for k in 0..2 {
                    tangent[k] += (along_y[k] - posed[k]) * weight;
                }
                for k in 0..3 {
                    expected[k] += posed[k] * weight;
                }
            }
            near(
                p.position,
                Vec3::new(expected[0] as f32, expected[1] as f32, expected[2] as f32),
            );
            // Positive planar determinant in this fixture. A clockwise
            // perpendicular to the transformed tangent is the normal to +X.
            let norm = tangent[0].hypot(tangent[1]);
            near(
                p.normal,
                Vec3::new((tangent[1] / norm) as f32, (-tangent[0] / norm) as f32, 0.0),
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
    let output = skin::deform(&[rigid(0, Vec3::X), rigid(1, Vec3::X)], p.skin_matrices()).unwrap();
    near(output[0].position, Vec3::X * -1.0);
    near(output[0].normal, Vec3::X * -1.0);
    near(output[1].position, Vec3::X);
    near(output[1].normal, Vec3::X);
}

#[test]
fn malformed_assets_and_nonfinite_results_fail_closed() {
    let skeleton = Skeleton::new(vec![joint(None, Vec3::ZERO, Vec3::ZERO)]).unwrap();
    let mut pose = LocalPose::from_bind_pose(&skeleton);
    let mut bad = joint(None, Vec3::ZERO, Vec3::ZERO);
    bad.inverse_bind_matrix.data[3] = 0.1;
    let bad = Skeleton::new(vec![bad]).unwrap();
    assert_eq!(
        AffinePalette::from_local_pose(&bad, &pose).unwrap_err(),
        PaletteError::NonAffineInverseBind { joint: 0 }
    );
    pose.transforms[0].rotation = Quat::new(0.0, 0.0, 0.0, 2.0);
    assert_eq!(
        AffinePalette::from_local_pose(&skeleton, &pose).unwrap_err(),
        PaletteError::InvalidRotation { joint: 0 }
    );
    pose.transforms[0].rotation = Quat::IDENTITY;
    pose.transforms[0].scale = Vec3::new(2., 2., 2.);
    let palette = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
    assert_eq!(
        skin::deform(
            &[rigid(0, Vec3::X), rigid(0, Vec3::new(f32::MAX, 0., 0.))],
            palette.skin_matrices()
        ),
        Err((1, SkinError::InvalidVertex))
    );
    pose.transforms[0].scale = Vec3::new(0.0, 1.0, 1.0);
    let singular = AffinePalette::from_local_pose(&skeleton, &pose).unwrap();
    assert_eq!(
        skin::deform(&[rigid(0, Vec3::X)], singular.skin_matrices()),
        Err((0, SkinError::Singular))
    );
    let empty = LocalPose { transforms: vec![] };
    assert_eq!(
        AffinePalette::from_local_pose(&skeleton, &empty).unwrap_err(),
        PaletteError::Animation(AnimationError::PoseSkeletonMismatch {
            pose_len: 0,
            skeleton_len: 1
        })
    );
}

#[test]
fn existing_deformer_is_the_only_authority_for_weights_and_joint_indices() {
    let skeleton = Skeleton::new(vec![joint(None, Vec3::ZERO, Vec3::ZERO)]).unwrap();
    let p =
        AffinePalette::from_local_pose(&skeleton, &LocalPose::from_bind_pose(&skeleton)).unwrap();
    let vertices = [rigid(0, Vec3::Y), rigid(2, Vec3::Y)];
    assert_eq!(
        skin::deform(&vertices, p.skin_matrices()),
        Err((1, SkinError::MissingJoint(JointId(2))))
    );
    let near_unit = SkinVertex {
        influences: [
            (JointId(0), 0.50002),
            (JointId(0), 0.5),
            (JointId(1), 0.0),
            (JointId(1), 0.0),
        ],
        ..rigid(0, Vec3::new(3., 4., 5.))
    };
    near(
        skin::deform(&[near_unit], p.skin_matrices()).unwrap()[0].position,
        Vec3::new(3., 4., 5.),
    );
    let invalid = SkinVertex {
        influences: [
            (JointId(0), 0.8),
            (JointId(0), 0.0),
            (JointId(0), 0.0),
            (JointId(0), 0.0),
        ],
        ..near_unit
    };
    assert_eq!(
        skin::deform(&[invalid], p.skin_matrices()),
        Err((0, SkinError::Weight))
    );
}
