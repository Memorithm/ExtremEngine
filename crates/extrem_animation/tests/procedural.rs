use extrem_animation::ik::solver::{CcdOptions, model_transform};
use extrem_animation::procedural::{
    ChainDynamics, DynamicsSettings, Gait, GaitLeg, GaitSettings, ProceduralError, travelling_wave,
};
use extrem_animation::rig::Rig;
use extrem_animation::rig::templates::{
    MultipedOptions, QuadrupedOptions, SerpentineOptions, multiped, quadruped, serpentine,
};
use extrem_math::{Transform, Vec3};

fn flat(_: Vec3) -> Option<f32> {
    Some(0.)
}

fn hexapod() -> (Rig, Vec<GaitLeg>) {
    let rig = Rig::from_definition(multiped(MultipedOptions {
        leg_pairs: 3,
        ..MultipedOptions::default()
    }))
    .unwrap();
    let bind = rig.bind_pose();
    let mut legs = Vec::new();
    for p in 0..3u8 {
        for (s, side) in ["L", "R"].iter().enumerate() {
            let chain = rig.chain(&format!("leg.{p}.{side}")).unwrap().to_vec();
            let tip = *chain.last().unwrap();
            let rest = model_transform(rig.skeleton(), &bind, tip)
                .unwrap()
                .translation;
            // Alternating tripods.
            legs.push(GaitLeg {
                chain,
                rest,
                group: (p + s as u8) % 2,
            });
        }
    }
    (rig, legs)
}

#[test]
fn tripod_gait_keeps_support_and_planted_feet_still() {
    let (rig, legs) = hexapod();
    let dt = 1. / 60.;
    let velocity = Vec3::new(0., 0., 0.3);
    let mut body = Transform::IDENTITY;
    let mut gait = Gait::new(legs, GaitSettings::default(), body, &flat).unwrap();
    let mut previous: Option<(Vec<bool>, Vec<Vec3>)> = None;
    let mut worst_ik = 0f32;
    for frame in 0..360 {
        body.translation += velocity * dt;
        let targets = gait.update(dt, body, velocity, &flat).unwrap();
        let planted = gait.planted();
        assert!(planted.iter().filter(|p| **p).count() >= 3, "frame {frame}");
        if let Some((was, before)) = &previous {
            for i in 0..planted.len() {
                if was[i] && planted[i] {
                    assert!((targets[i] - before[i]).length() < 1e-6, "foot {i} slid");
                }
            }
        }
        for t in &targets {
            assert!(t.y >= -1e-6);
        }
        if frame % 30 == 0 {
            let mut pose = rig.bind_pose();
            let error = gait
                .apply(&rig, &mut pose, body, &targets, CcdOptions::default())
                .unwrap();
            worst_ik = worst_ik.max(error);
            assert!(rig.admits(&pose, 1e-3).unwrap());
        }
        previous = Some((planted, targets));
    }
    assert!(gait.steps() >= 12, "{}", gait.steps());
    assert!(worst_ik < 0.03, "{worst_ik}");
}

#[test]
fn gait_follows_uneven_ground_and_rejects_bad_settings() {
    let (_, legs) = hexapod();
    let bumpy = |p: Vec3| Some(0.05 * (p.z * 7.).sin());
    let mut body = Transform::IDENTITY;
    let mut gait = Gait::new(legs.clone(), GaitSettings::default(), body, &bumpy).unwrap();
    let dt = 1. / 60.;
    for _ in 0..240 {
        body.translation.z += 0.3 * dt;
        let targets = gait
            .update(dt, body, Vec3::new(0., 0., 0.3), &bumpy)
            .unwrap();
        for (t, planted) in targets.iter().zip(gait.planted()) {
            if planted {
                assert!((t.y - 0.05 * (t.z * 7.).sin()).abs() < 1e-5);
            }
        }
    }
    let bad = GaitSettings {
        step_duration: 0.,
        ..GaitSettings::default()
    };
    assert_eq!(
        Gait::new(legs, bad, body, &bumpy),
        Err(ProceduralError::InvalidSettings)
    );
}

#[test]
fn tail_lags_behind_motion_and_settles() {
    let rig = Rig::from_definition(quadruped(QuadrupedOptions::default())).unwrap();
    let tail = rig.chain("tail").unwrap().to_vec();
    let mut chain = vec![rig.joint("pelvis").unwrap()];
    chain.extend(&tail);
    let settings = DynamicsSettings {
        gravity: Vec3::ZERO,
        ..DynamicsSettings::default()
    };
    let mut body = Transform::IDENTITY;
    let mut dynamics =
        ChainDynamics::new(&rig, &rig.bind_pose(), chain.clone(), body, settings).unwrap();
    let dt = 1. / 120.;
    // At rest nothing moves.
    let mut pose = rig.bind_pose();
    dynamics.step(&rig, &mut pose, body, dt).unwrap();
    let tip = *tail.last().unwrap();
    let rest_tip = model_transform(rig.skeleton(), &rig.bind_pose(), tip)
        .unwrap()
        .translation;
    assert!(
        (model_transform(rig.skeleton(), &pose, tip)
            .unwrap()
            .translation
            - rest_tip)
            .length()
            < 1e-4
    );

    // A quick sideways move: the tip lags to the opposite side.
    let mut lag = 0f32;
    for _ in 0..12 {
        body.translation.x += 2. * dt;
        let mut pose = rig.bind_pose();
        dynamics.step(&rig, &mut pose, body, dt).unwrap();
        let x = model_transform(rig.skeleton(), &pose, tip)
            .unwrap()
            .translation
            .x;
        lag = lag.min(x - rest_tip.x);
        assert!(rig.admits(&pose, 1e-3).unwrap());
    }
    assert!(lag < -0.02, "{lag}");
    // Then it settles back.
    let mut pose = rig.bind_pose();
    for _ in 0..360 {
        pose = rig.bind_pose();
        dynamics.step(&rig, &mut pose, body, dt).unwrap();
    }
    let settled = model_transform(rig.skeleton(), &pose, tip)
        .unwrap()
        .translation;
    assert!(
        (settled - rest_tip).length() < 5e-3,
        "{settled:?} vs {rest_tip:?}"
    );
}

#[test]
fn travelling_wave_undulates_a_snake() {
    let rig = Rig::from_definition(serpentine(SerpentineOptions::default())).unwrap();
    let body: Vec<_> = rig.chain("body").unwrap()[1..].to_vec();
    let mut pose = rig.bind_pose();
    let largest = travelling_wave(&rig, &mut pose, &body, Vec3::Y, 0.3, 8., 0.).unwrap();
    assert!(largest > 0.25 && largest <= 0.3 + 1e-4);
    assert!(rig.admits(&pose, 1e-3).unwrap());
    let yaw = |pose: &extrem_animation::LocalPose, i: usize| {
        let q = pose.transforms[body[i].0].rotation;
        2. * q.y.atan2(q.w)
    };
    // Joints a half wavelength apart turn opposite ways.
    let (a, b) = (yaw(&pose, 2), yaw(&pose, 6));
    assert!(a * b < 0., "{a} {b}");
    // Advancing the phase moves the wave along the body.
    let mut later = rig.bind_pose();
    travelling_wave(&rig, &mut later, &body, Vec3::Y, 0.3, 8., 0.125).unwrap();
    assert!((yaw(&later, 3) - yaw(&pose, 2)).abs() < 1e-4);
    // Limits clamp large amplitudes.
    let mut wild = rig.bind_pose();
    travelling_wave(&rig, &mut wild, &body, Vec3::Y, 3., 8., 0.).unwrap();
    assert!(rig.admits(&wild, 1e-3).unwrap());
    assert!(travelling_wave(&rig, &mut wild, &body, Vec3::ZERO, 0.3, 8., 0.).is_err());
}
