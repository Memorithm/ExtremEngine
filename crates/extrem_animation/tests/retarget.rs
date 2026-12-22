use extrem_animation::retarget::{RetargetMap, mirror_pose};
use extrem_animation::rig::Rig;
use extrem_animation::rig::limits::angle_between;
use extrem_animation::rig::templates::{HumanoidOptions, QuadrupedOptions, humanoid, quadruped};
use extrem_animation::root_motion::{apply, extract_root_motion, split_yaw};
use extrem_animation::{
    AnimationClip, InterpolationMode, JointId, Keyframe, LocalPose, ModelPose, Track, sample_clip,
};
use extrem_math::{Quat, Transform, Vec3};
use std::f32::consts::FRAC_PI_2;

fn close_v(a: Vec3, b: Vec3, tol: f32) {
    assert!((a - b).length() < tol, "{a:?} != {b:?}");
}

#[test]
fn yaw_split_recomposes() {
    let q =
        (Quat::from_axis_angle(Vec3::Y, 1.1) * Quat::from_axis_angle(Vec3::X, 0.4)).normalized();
    let (yaw, rest) = split_yaw(q);
    assert!(yaw.x.abs() < 1e-6 && yaw.z.abs() < 1e-6);
    assert!(angle_between(yaw * rest, q) < 1e-5);
    assert!(angle_between(yaw, Quat::from_axis_angle(Vec3::Y, 1.1)) < 1e-5);
}

fn walking_clip() -> AnimationClip {
    let keys_t = (0..=4)
        .map(|i| {
            let t = i as f32 * 0.25;
            Keyframe {
                time: t,
                value: Vec3::new(0.1 * t, 1. + 0.05 * (t * 12.).sin(), 2. * t),
            }
        })
        .collect();
    let keys_r = (0..=4)
        .map(|i| {
            let t = i as f32 * 0.25;
            Keyframe {
                time: t,
                value: (Quat::from_axis_angle(Vec3::Y, FRAC_PI_2 * t)
                    * Quat::from_axis_angle(Vec3::Z, 0.1 * t))
                .normalized(),
            }
        })
        .collect();
    AnimationClip::new(
        "walk",
        1.,
        vec![Track {
            joint: JointId(0),
            interpolation: InterpolationMode::Linear,
            keyframes: keys_t,
        }],
        vec![Track {
            joint: JointId(0),
            interpolation: InterpolationMode::Slerp,
            keyframes: keys_r,
        }],
        vec![],
    )
    .unwrap()
}

#[test]
fn root_motion_is_extracted_and_accumulates_consistently() {
    let clip = walking_clip();
    let (in_place, motion) = extract_root_motion(&clip, JointId(0)).unwrap();
    for key in &in_place.translation_tracks[0].keyframes {
        assert_eq!((key.value.x, key.value.z), (0., 0.));
    }
    // Vertical bob and roll stay in the clip.
    assert!(in_place.translation_tracks[0].keyframes[1].value.y != 1.);
    for key in &in_place.rotation_tracks[0].keyframes {
        assert!(split_yaw(key.value).0.y.abs() < 1e-5);
    }
    let end = motion.at(1.);
    close_v(end.translation, Vec3::new(0.1, 0., 2.), 1e-5);
    assert!(angle_between(end.rotation, Quat::from_axis_angle(Vec3::Y, FRAC_PI_2)) < 1e-4);

    // Integrating small looping steps equals one large delta.
    let dt = 1. / 90.;
    let mut stepped = Transform::IDENTITY;
    let mut t = 0.3f32;
    for _ in 0..270 {
        stepped = apply(stepped, motion.delta(t, t + dt, true).unwrap());
        t += dt;
    }
    let once = apply(Transform::IDENTITY, motion.delta(0.3, t, true).unwrap());
    close_v(stepped.translation, once.translation, 2e-3);
    assert!(angle_between(stepped.rotation, once.rotation) < 2e-3);
    // Three full cycles turn the character three quarter turns.
    let three = motion.delta(0., 3., true).unwrap();
    assert!(
        angle_between(
            three.rotation,
            Quat::from_axis_angle(Vec3::Y, 3. * FRAC_PI_2)
        ) < 1e-3
    );
    assert_eq!(motion.delta(0.5, 0.2, true).unwrap(), Transform::IDENTITY);
    assert!(motion.delta(f32::NAN, 1., true).is_err());
}

fn bone_dir(rig: &Rig, pose: &LocalPose, from: &str, to: &str) -> Vec3 {
    let m = ModelPose::from_local_pose(pose, rig.skeleton()).unwrap();
    let a = m.transforms[rig.joint(from).unwrap().0].translation;
    let b = m.transforms[rig.joint(to).unwrap().0].translation;
    (b - a).normalized()
}

#[test]
fn poses_transfer_between_humanoids_of_different_builds() {
    let source = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let target = Rig::from_definition(humanoid(HumanoidOptions {
        height: 1.1,
        spine_segments: 2,
        fingers: false,
        face: false,
        twist_joints: false,
        ..HumanoidOptions::default()
    }))
    .unwrap();
    let map = RetargetMap::new(&source, &target);
    assert!(map.paired() >= target.len() - 2, "{}", map.paired());

    let mut pose = source.bind_pose();
    let set = |pose: &mut LocalPose, name: &str, q: Quat| {
        pose.transforms[source.joint(name).unwrap().0].rotation = q;
    };
    set(
        &mut pose,
        "upper_arm.L",
        Quat::from_axis_angle(Vec3::Z, -1.2),
    );
    set(&mut pose, "forearm.L", Quat::from_axis_angle(Vec3::Y, -1.3));
    set(&mut pose, "thigh.R", Quat::from_axis_angle(Vec3::X, -0.7));
    set(&mut pose, "shin.R", Quat::from_axis_angle(Vec3::X, 1.));
    let pelvis = source.joint("pelvis").unwrap();
    pose.transforms[pelvis.0].translation += Vec3::new(0., -0.18, 0.36);

    let out = map.pose(&source, &target, &pose, false).unwrap();
    for (a, b) in [
        ("forearm.L", "hand.L"),
        ("upper_arm.L", "forearm.L"),
        ("shin.R", "foot.R"),
    ] {
        let ds = bone_dir(&source, &pose, a, b);
        let dt = bone_dir(&target, &out, a, b);
        assert!(ds.dot(dt) > 0.999, "{a}: {ds:?} vs {dt:?}");
    }
    // The pelvis moves in proportion to the target's size.
    let tp = target.joint("pelvis").unwrap();
    let rest = target.skeleton().joints()[tp.0].bind_pose.translation;
    close_v(
        out.transforms[tp.0].translation - rest,
        Vec3::new(0., -0.18, 0.36) * (1.1 / 1.8),
        1e-4,
    );

    // Same rig both ways: identity.
    let same = RetargetMap::new(&source, &source);
    let back = same.pose(&source, &source, &pose, false).unwrap();
    for (a, b) in back.transforms.iter().zip(&pose.transforms) {
        assert!(angle_between(a.rotation, b.rotation) < 1e-4);
        close_v(a.translation, b.translation, 1e-5);
    }
}

#[test]
fn clips_transfer_to_a_quadruped_by_shared_roles() {
    let source = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let target = Rig::from_definition(quadruped(QuadrupedOptions::default())).unwrap();
    let map = RetargetMap::new(&source, &target);
    for name in [
        "pelvis",
        "head",
        "thigh.L",
        "shin.R",
        "upper_arm.L",
        "forearm.R",
        "jaw",
    ] {
        assert!(
            map.source_of(target.joint(name).unwrap()).is_some(),
            "{name}"
        );
    }
    let thigh = source.joint("thigh.L").unwrap();
    let clip = AnimationClip::new(
        "swing",
        1.,
        vec![],
        vec![Track {
            joint: thigh,
            interpolation: InterpolationMode::Slerp,
            keyframes: vec![
                Keyframe {
                    time: 0.,
                    value: Quat::from_axis_angle(Vec3::X, -0.5),
                },
                Keyframe {
                    time: 1.,
                    value: Quat::from_axis_angle(Vec3::X, 0.5),
                },
            ],
        }],
        vec![],
    )
    .unwrap();
    let out = map.clip(&source, &target, &clip, 30., true).unwrap();
    out.validate_for_skeleton(target.skeleton()).unwrap();
    let mid = sample_clip(&out, target.skeleton(), 0.5, false).unwrap();
    assert!(target.admits(&mid, 1e-3).unwrap());
    let first = sample_clip(&out, target.skeleton(), 0., false).unwrap();
    let last = sample_clip(&out, target.skeleton(), 1., false).unwrap();
    let t = target.joint("thigh.L").unwrap().0;
    assert!(angle_between(first.transforms[t].rotation, last.transforms[t].rotation) > 0.5);
}

#[test]
fn mirroring_swaps_sides_and_is_an_involution() {
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let mut pose = rig.bind_pose();
    let l = rig.joint("forearm.L").unwrap();
    let r = rig.joint("forearm.R").unwrap();
    pose.transforms[l.0].rotation = Quat::from_axis_angle(Vec3::Y, -1.);
    let pelvis = rig.joint("pelvis").unwrap();
    pose.transforms[pelvis.0].translation.x += 0.1;
    let mirrored = mirror_pose(&rig, &pose).unwrap();
    assert!(
        angle_between(
            mirrored.transforms[r.0].rotation,
            Quat::from_axis_angle(Vec3::Y, 1.)
        ) < 1e-5
    );
    assert!(angle_between(mirrored.transforms[l.0].rotation, Quat::IDENTITY) < 1e-5);
    let a = bone_dir(&rig, &pose, "forearm.L", "hand.L");
    let b = bone_dir(&rig, &mirrored, "forearm.R", "hand.R");
    close_v(Vec3::new(-a.x, a.y, a.z), b, 1e-5);
    assert_eq!(mirror_pose(&rig, &mirrored).unwrap(), pose);
}

#[test]
fn deserialized_root_motion_is_validated() {
    use extrem_animation::root_motion::RootMotion;
    let (_, motion) = extract_root_motion(&walking_clip(), JointId(0)).unwrap();
    let json = serde_json::to_string(&motion).unwrap();
    assert_eq!(serde_json::from_str::<RootMotion>(&json).unwrap(), motion);
    let mut broken = motion.clone();
    broken.translation.swap(0, 1);
    let json = serde_json::to_string(&broken).unwrap();
    assert!(serde_json::from_str::<RootMotion>(&json).is_err());
}

#[test]
fn stepped_root_motion_keeps_its_jumps() {
    let clip = AnimationClip::new(
        "teleport",
        1.,
        vec![Track {
            joint: JointId(0),
            interpolation: InterpolationMode::Step,
            keyframes: vec![
                Keyframe {
                    time: 0.,
                    value: Vec3::ZERO,
                },
                Keyframe {
                    time: 1.,
                    value: Vec3::new(10., 0., 0.),
                },
            ],
        }],
        vec![],
        vec![],
    )
    .unwrap();
    let (_, motion) = extract_root_motion(&clip, JointId(0)).unwrap();
    assert_eq!(motion.at(0.5).translation, Vec3::ZERO);
    assert_eq!(motion.at(1.).translation, Vec3::new(10., 0., 0.));
}
