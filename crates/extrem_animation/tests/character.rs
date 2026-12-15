use extrem_animation::biped::{BipedRig, Bone, Motion, MotionInput, State};
use extrem_animation::ik::{IkError, align, two_bone};
use extrem_animation::layers::{JointMask, Layer};
use extrem_animation::skin::{SkinError, SkinVertex, deform};
use extrem_animation::{
    AnimationClip, AnimationError, InterpolationMode, JointId, Keyframe, LocalPose, ModelPose,
    Track, sample_clip,
};
use extrem_math::{Mat4, Quat, Vec3};
use std::f32::consts::FRAC_PI_2;

const DT: f32 = 1. / 120.;
fn ground(speed: f32) -> MotionInput {
    MotionInput {
        speed,
        vertical_speed: 0.,
        grounded: true,
        swimming: false,
    }
}

fn close(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 2e-5, "{a:?} != {b:?}");
}

#[test]
fn poles_choose_opposite_half_planes_and_out_of_reach_does_not_stretch() {
    let solve = |pole| two_bone(Vec3::ZERO, Vec3::X, pole, 1., 1.).unwrap();
    let a = solve(Vec3::Y);
    let b = solve(Vec3::Y * -1.);
    assert!(a.bend.y > 0. && b.bend.y < 0.);
    close(a.bend + b.bend, Vec3::X);
    for (x, expected) in [(0.01, 1.), (4., 3.), (2., 2.)] {
        let r = two_bone(Vec3::ZERO, Vec3::X * x, Vec3::X, 2., 1.).unwrap();
        assert_eq!(r.clamped, x != expected);
        close(r.end, Vec3::X * expected);
        assert!((r.bend.length() - 2.).abs() < 1e-5);
        assert!(((r.end - r.bend).length() - 1.).abs() < 1e-5);
    }
}

#[test]
fn spatial_targets_and_singular_directions() {
    let root = Vec3::new(0.3, 1.4, -3.);
    for i in 0..200 {
        let v = Quat::from_euler(i as f32 * 0.35, i as f32 * 0.7, 0.).rotate_vec3(Vec3::Z);
        let reach = two_bone(root, root + v, root + Vec3::X, 0.6, 0.9).unwrap();
        close(reach.end, root + v);
        assert!(((reach.bend - root).length() - 0.6).abs() < 2e-5);
        assert!(((reach.bend - reach.end).length() - 0.9).abs() < 2e-5);
        close(align(Vec3::Y, v).unwrap().rotate_vec3(Vec3::Y), v);
    }
    close(
        align(Vec3::Z, Vec3::Z * -1.).unwrap().rotate_vec3(Vec3::Z),
        Vec3::Z * -1.,
    );
    assert_eq!(
        two_bone(root, root, Vec3::Y, 1., 1.),
        Err(IkError::UndefinedDirection)
    );
    assert_eq!(
        two_bone(root, Vec3::Z, Vec3::Y, 0., 1.),
        Err(IkError::InvalidLength)
    );
    assert_eq!(
        two_bone(root, Vec3::Z, Vec3::Y, f32::NAN, 1.),
        Err(IkError::NonFinite)
    );
}

#[test]
fn subtree_override_and_local_delta_preserve_other_limbs() {
    let rig = BipedRig::new().unwrap();
    let rest = LocalPose::from_bind_pose(rig.skeleton());
    let mut source = rest.clone();
    let mut base = rest.clone();
    let mask = JointMask::subtree(rig.skeleton(), Bone::LeftArm.id()).unwrap();
    assert_eq!(mask.weights().iter().sum::<f32>(), 3.);
    let roll = Quat::from_axis_angle(Vec3::Z, FRAC_PI_2);
    let yaw = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2);
    for t in &mut source.transforms {
        t.translation += Vec3::X;
        t.rotation = roll;
        t.scale = Vec3::ONE * 2.;
    }
    let i = Bone::LeftForearm as usize;
    base.transforms[i].rotation = yaw;
    let overlay = base.layered(&source, &mask, 0.5, Layer::Override).unwrap();
    close(
        overlay.transforms[i].translation,
        rest.transforms[i].translation + Vec3::X * 0.5,
    );
    let delta = base
        .layered(&source, &mask, 1., Layer::Additive(&rest))
        .unwrap();
    close(delta.transforms[i].rotation.rotate_vec3(Vec3::X), Vec3::Y);
    assert_eq!(delta.transforms[i].scale, Vec3::ONE * 2.);
    for (j, w) in mask.weights().iter().enumerate() {
        if *w == 0. {
            assert_eq!(base.transforms[j], overlay.transforms[j]);
            assert_eq!(base.transforms[j], delta.transforms[j]);
        }
    }
    assert!(JointMask::new(vec![f32::NAN]).is_err());
    assert!(
        base.layered(
            &source,
            &JointMask::new(vec![1.]).unwrap(),
            1.,
            Layer::Override
        )
        .is_err()
    );
    assert!(base.layered(&source, &mask, 1.2, Layer::Override).is_err());
    source.transforms.pop();
    assert!(
        base.layered(&base, &mask, 1., Layer::Additive(&source))
            .is_err()
    );
}

#[test]
fn step_keys_switch_at_exact_boundary_and_reject_corruption_after_construction() {
    let rig = BipedRig::new().unwrap();
    let times = [0., 0.5, 1.];
    let track = Track {
        joint: JointId(0),
        interpolation: InterpolationMode::Step,
        keyframes: times
            .map(|time| Keyframe {
                time,
                value: Vec3::X * time,
            })
            .to_vec(),
    };
    let rotations = Track {
        joint: JointId(0),
        interpolation: InterpolationMode::Step,
        keyframes: times
            .map(|time| Keyframe {
                time,
                value: Quat::from_axis_angle(Vec3::Y, time),
            })
            .to_vec(),
    };
    let mut clip = AnimationClip::new("pins", 1., vec![track], vec![rotations], vec![]).unwrap();
    for (time, expected) in [(0.499, 0.), (0.5, 0.5), (1., 0.), (-0.5, 0.5)] {
        let pose = sample_clip(&clip, rig.skeleton(), time, true).unwrap();
        assert_eq!(pose.transforms[0].translation.x, expected);
        assert_eq!(
            pose.transforms[0].rotation,
            Quat::from_axis_angle(Vec3::Y, expected)
        );
    }
    clip.rotation_tracks[0].keyframes[1].time = 0.;
    assert_eq!(
        sample_clip(&clip, rig.skeleton(), 0., false),
        Err(AnimationError::DuplicateKeyframeTime)
    );
}

#[test]
fn weighted_vertex_and_normal_follow_the_blended_affine_map() {
    let v = SkinVertex {
        position: Vec3::new(2., 0., 1.),
        normal: Vec3::new(1., 1., 0.).normalized(),
        influences: [
            (JointId(0), 0.25),
            (JointId(1), 0.25),
            (JointId(2), 0.25),
            (JointId(3), 0.25),
        ],
    };
    let palette = [
        Mat4::IDENTITY,
        Mat4::scale(Vec3::new(5., 1., 1.)),
        Mat4::translation(Vec3::Y * 4.),
        Mat4::IDENTITY,
    ];
    let out = v.deform(&palette).unwrap();
    close(out.position, Vec3::new(4., 1., 1.));
    close(out.normal, Vec3::new(0.5, 1., 0.).normalized());
    let mut bad = v;
    bad.influences[2].0 = JointId(7);
    assert_eq!(
        deform(&[v, bad], &palette),
        Err((1, SkinError::MissingJoint(JointId(7))))
    );
    bad.influences[2] = (JointId(0), -0.01);
    assert_eq!(bad.deform(&palette), Err(SkinError::Weight));
    bad.influences[2].1 = 0.;
    assert_eq!(bad.deform(&palette), Err(SkinError::Weight));
    assert_eq!(
        v.deform(&[Mat4::scale(Vec3::X); 4]),
        Err(SkinError::Singular)
    );
    let mut bad_palette = palette;
    bad_palette[0].data[3] = 0.1;
    assert_eq!(v.deform(&bad_palette), Err(SkinError::InvalidMatrix));
}

#[test]
fn rest_matrices_cancel_and_rigid_weights_follow_the_wrist() {
    let rig = BipedRig::new().unwrap();
    assert_eq!(rig.skeleton().len(), 16);
    let bind = rig.bind().matrix_palette(rig.skeleton()).unwrap();
    for matrix in bind {
        close(matrix.transform_point3(Vec3::ONE), Vec3::ONE);
    }
    let mut motion = Motion::default();
    for _ in 0..70 {
        motion.advance(ground(5.6), DT).unwrap();
    }
    let model = rig.sample(&motion).unwrap();
    let wrist = Bone::RightHand;
    let mut v = SkinVertex {
        position: wrist.transform(rig.bind()).unwrap().translation,
        normal: Vec3::X,
        influences: [(JointId(usize::MAX), 0.); 4],
    };
    v.influences[0] = (wrist.id(), 1.);
    let out = v
        .deform(&model.matrix_palette(rig.skeleton()).unwrap())
        .unwrap();
    let joint = wrist.transform(&model).unwrap();
    close(out.position, joint.translation);
    close(out.normal, joint.rotation.rotate_vec3(Vec3::X));
}

fn check_lengths(rig: &BipedRig, pose: &ModelPose) {
    for (i, joint) in rig.skeleton().joints().iter().enumerate() {
        let here = pose.transforms[i];
        assert!(here.is_valid() && here.rotation.is_normalized(1e-5));
        if let Some(parent) = joint.parent {
            let distance = (here.translation - pose.transforms[parent.0].translation).length();
            assert!((distance - joint.bind_pose.translation.length()).abs() < 2e-5);
        }
    }
}

#[test]
fn ankle_stays_planted_in_world_space_on_flat_ground() {
    let rig = BipedRig::new().unwrap();
    for speed in [3.1, 5.6] {
        let mut motion = Motion::default();
        for _ in 0..240 {
            motion.advance(ground(speed), DT).unwrap();
        }
        let mut previous = [Vec3::ZERO; 2];
        let mut support = [0; 2];
        let mut highest = [0_f32; 2];
        for i in 0..240 {
            motion.advance(ground(speed), DT).unwrap();
            let pose = rig.sample(&motion).unwrap();
            check_lengths(&rig, &pose);
            for (j, bone) in [Bone::LeftFoot, Bone::RightFoot].into_iter().enumerate() {
                let t = bone.transform(&pose).unwrap();
                let p = t.translation - Vec3::Z * (i as f32 * speed * DT);
                highest[j] = highest[j].max(p.y);
                assert!(p.y >= 0.084 - 1e-5);
                if (p.y - 0.084).abs() < 1e-6 && (previous[j].y - 0.084).abs() < 1e-6 {
                    close(p, previous[j]);
                    close(t.rotation.rotate_vec3(Vec3::Y), Vec3::Y);
                    support[j] += 1;
                }
                previous[j] = p;
            }
        }
        assert!(support.iter().all(|n| *n > 30));
        assert!(highest.iter().all(|h| *h > 0.19));
    }
}

#[test]
fn transitions_preserve_lengths_and_replay_from_mid_flight() {
    let rig = BipedRig::new().unwrap();
    let mut motion = Motion::default();
    let jump = |v| MotionInput {
        grounded: false,
        vertical_speed: v,
        ..ground(3.1)
    };
    let water = MotionInput {
        swimming: true,
        ..jump(0.)
    };
    for (input, state) in [
        (ground(0.), State::Idle),
        (ground(3.1), State::Walk),
        (ground(5.6), State::Run),
        (jump(4.75), State::Rising),
    ] {
        for _ in 0..42 {
            motion.advance(input, DT).unwrap();
        }
        assert_eq!(motion.state(), state);
    }
    let saved = motion.clone();
    let replay = |checkpoint: &Motion| {
        let mut m = checkpoint.clone();
        let mut poses = vec![];
        for (input, count, state) in [
            (jump(-4.), 47, State::Falling),
            (ground(0.), 5, State::Landing),
            (ground(0.), 90, State::Idle),
            (water, 240, State::Swim),
            (ground(3.1), 140, State::Walk),
        ] {
            for _ in 0..count {
                m.advance(input, DT).unwrap();
                let pose = rig.sample(&m).unwrap();
                check_lengths(&rig, &pose);
                poses.push(pose);
            }
            assert_eq!(m.state(), state);
        }
        poses
    };
    let a = replay(&saved);
    assert_eq!(saved, motion);
    let b = replay(&saved);
    assert_eq!(saved, motion);
    assert_eq!(a.len(), b.len());
    for (i, (left, right)) in a.iter().zip(&b).enumerate() {
        for (j, (x, y)) in left.transforms.iter().zip(&right.transforms).enumerate() {
            assert_eq!(x, y, "frame {i} bone {j}");
        }
    }
    assert_ne!(a[0], a[300]);
    assert!(a[51].transforms[0].translation.y < a[141].transforms[0].translation.y - 0.03);
}

#[test]
fn bad_inputs_do_not_advance_the_clock() {
    let mut motion = Motion::default();
    motion.advance(ground(3.), DT).unwrap();
    let saved = motion.clone();
    for (speed, dt) in [
        (2., -DT),
        (1., 0.11),
        (f32::NAN, DT),
        (-1., DT),
        (1., f32::INFINITY),
    ] {
        assert!(motion.advance(ground(speed), dt).is_err());
        assert_eq!(motion, saved);
    }
    motion.advance(ground(5.6), 0.).unwrap();
    assert_eq!(motion, saved);
}

#[test]
fn supported_ankles_match_the_solved_pose_at_slow_walk_walk_and_run() {
    let rig = BipedRig::new().unwrap();
    for speed in [0.12, 0.6, 1.5, 3.1, 3.99, 4., 5.6] {
        let mut m = Motion::default();
        for _ in 0..240 {
            m.advance(ground(speed), DT).unwrap();
        }
        let mut previous = m.feet();
        let mut strikes = [0; 2];
        let mut flight = 0;
        let mut double = 0;
        for _ in 0..360 {
            m.advance(ground(speed), DT).unwrap();
            let feet = m.feet();
            let pose = rig.sample(&m).unwrap();
            check_lengths(&rig, &pose);
            match feet.iter().filter(|f| f.planted).count() {
                0 => flight += 1,
                2 => double += 1,
                _ => {}
            }
            for (i, foot) in feet.iter().enumerate() {
                let bone = [Bone::LeftFoot, Bone::RightFoot][i];
                let ankle = bone.transform(&pose).unwrap();
                close(ankle.translation, foot.ankle);
                if foot.planted {
                    close(ankle.rotation.rotate_vec3(Vec3::Y), Vec3::Y);
                    assert_eq!(foot.ankle.y, 0.084);
                    if previous[i].planted {
                        close(foot.ankle - Vec3::Z * speed * DT, previous[i].ankle);
                    } else {
                        strikes[i] += 1;
                    }
                }
            }
            previous = feet;
        }
        assert!(strikes.iter().all(|n| *n >= 3));
        if speed < 4. {
            assert_eq!(flight, 0, "walk speed {speed}");
            assert!(double > 0);
        } else {
            assert!(flight > 0);
            assert_eq!(double, 0);
        }
    }
}

#[test]
fn support_resets_in_air_and_water_and_both_feet_land_together() {
    let mut m = Motion::default();
    for _ in 0..65 {
        m.advance(ground(5.6), DT).unwrap();
    }
    for (swimming, vertical_speed) in [(false, 3.), (false, -4.), (true, 0.)] {
        let input = MotionInput {
            swimming,
            grounded: false,
            vertical_speed,
            speed: 2.,
        };
        m.advance(input, DT).unwrap();
        assert!(m.feet().iter().all(|f| !f.planted));
        if !swimming && vertical_speed < 0. {
            m.advance(ground(3.1), DT).unwrap();
            assert!(m.feet().iter().all(|f| f.planted && f.ankle.y == 0.084));
            assert_eq!(m.state(), State::Landing);
        }
    }
    for _ in 0..240 {
        m.advance(ground(0.), DT).unwrap();
    }
    assert!(m.feet().iter().all(|f| f.planted));
}
