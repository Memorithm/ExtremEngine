use extrem_animation::ik::solver::{
    CcdOptions, ChainGoal, FootOptions, GroundHit, Leg, SolveError, fabrik, look_at,
    model_transform, place_feet, solve_chain, solve_goals,
};
use extrem_animation::rig::Rig;
use extrem_animation::rig::templates::{HumanoidOptions, SerpentineOptions, humanoid, serpentine};
use extrem_animation::{JointId, LocalPose};
use extrem_math::Vec3;

fn human() -> Rig {
    Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap()
}

fn pos(rig: &Rig, pose: &LocalPose, name: &str) -> Vec3 {
    model_transform(rig.skeleton(), pose, rig.joint(name).unwrap())
        .unwrap()
        .translation
}

#[test]
fn fabrik_keeps_lengths_and_root() {
    let chain = [Vec3::ZERO, Vec3::Y, Vec3::Y * 2., Vec3::Y * 3.];
    let target = Vec3::new(1.5, 1.5, 0.5);
    let solved = fabrik(&chain, target, 64, 1e-5).unwrap();
    assert_eq!(solved[0], Vec3::ZERO);
    assert!((solved[3] - target).length() < 1e-3);
    for w in solved.windows(2) {
        assert!(((w[1] - w[0]).length() - 1.).abs() < 1e-4);
    }
    let far = fabrik(&chain, Vec3::X * 10., 8, 1e-5).unwrap();
    assert!((far[3] - Vec3::X * 3.).length() < 1e-4);
    assert_eq!(
        fabrik(&chain[..1], target, 8, 0.),
        Err(SolveError::EmptyChain)
    );
    assert_eq!(
        fabrik(&chain, Vec3::new(f32::NAN, 0., 0.), 8, 0.),
        Err(SolveError::NonFiniteTarget)
    );
}

#[test]
fn arm_reaches_a_point_in_front_within_limits() {
    let rig = human();
    let mut pose = rig.bind_pose();
    let chain = rig.chain("arm.L").unwrap().to_vec();
    let shoulder = pos(&rig, &pose, "upper_arm.L");
    let target = shoulder + Vec3::new(0.15, -0.1, 0.3);
    let report = solve_chain(&rig, &mut pose, &chain, target, CcdOptions::default()).unwrap();
    assert!(report.reached, "{report:?}");
    assert!((pos(&rig, &pose, "hand.L") - target).length() < 2e-3);
    assert!(rig.admits(&pose, 1e-3).unwrap());
}

#[test]
fn limits_prevent_impossible_bends() {
    let rig = human();
    let mut pose = rig.bind_pose();
    let chain = rig.chain("arm.L").unwrap().to_vec();
    let shoulder = pos(&rig, &pose, "upper_arm.L");
    // Behind the back and toward the body: unreachable without breaking joints.
    let target = shoulder + Vec3::new(-0.05, 0., -0.25);
    let report = solve_chain(&rig, &mut pose, &chain, target, CcdOptions::default()).unwrap();
    assert!(rig.admits(&pose, 1e-3).unwrap());
    assert!(report.error.is_finite());
}

#[test]
fn several_goals_are_solved_together() {
    let rig = human();
    let mut pose = rig.bind_pose();
    let goals: Vec<ChainGoal> = ["L", "R"]
        .iter()
        .map(|side| {
            let shoulder = pos(&rig, &pose, &format!("upper_arm.{side}"));
            let sign = if *side == "L" { 1. } else { -1. };
            ChainGoal {
                chain: rig.chain(&format!("arm.{side}")).unwrap().to_vec(),
                offset: Vec3::ZERO,
                target: shoulder + Vec3::new(0.1 * sign, -0.15, 0.3),
            }
        })
        .collect();
    let report = solve_goals(&rig, &mut pose, &goals, CcdOptions::default()).unwrap();
    assert!(report.reached, "{report:?}");
}

#[test]
fn long_chains_curl_toward_targets() {
    let rig = Rig::from_definition(serpentine(SerpentineOptions::default())).unwrap();
    let mut pose = rig.bind_pose();
    let chain = rig.chain("body").unwrap().to_vec();
    let target = Vec3::new(0.6, 0.2, -0.2);
    let options = CcdOptions {
        iterations: 64,
        tolerance: 5e-3,
        ..CcdOptions::default()
    };
    let report = solve_chain(&rig, &mut pose, &chain, target, options).unwrap();
    assert!(report.reached, "{report:?}");
    assert!(rig.admits(&pose, 1e-3).unwrap());
}

#[test]
fn head_and_eyes_look_at_a_target() {
    let rig = human();
    let mut pose = rig.bind_pose();
    let id = |n| rig.joint(n).unwrap();
    let head = pos(&rig, &pose, "head");
    let target = head + Vec3::new(1., 0.3, 1.);
    let joints = [
        (id("chest"), 0.2),
        (id("neck.0"), 0.3),
        (id("neck.1"), 0.4),
        (id("head"), 1.),
    ];
    let rest = look_at(&rig, &mut pose, &joints, Vec3::Z, target).unwrap();
    assert!(rest < 1e-2, "{rest}");
    let eye = look_at(&rig, &mut pose, &[(id("eye.L"), 1.)], Vec3::Z, target).unwrap();
    assert!(eye < 1e-2, "{eye}");
    assert!(rig.admits(&pose, 1e-3).unwrap());

    // Straight behind is out of range: the head turns as far as allowed.
    let mut pose = rig.bind_pose();
    let rest = look_at(&rig, &mut pose, &joints, Vec3::Z, head - Vec3::Z * 2.).unwrap();
    assert!(rest > 0.5);
    assert!(rig.admits(&pose, 1e-3).unwrap());
}

fn legs(rig: &Rig) -> Vec<Leg> {
    ["L", "R"]
        .iter()
        .map(|s| Leg {
            hip: rig.joint(&format!("thigh.{s}")).unwrap(),
            knee: rig.joint(&format!("shin.{s}")).unwrap(),
            ankle: rig.joint(&format!("foot.{s}")).unwrap(),
        })
        .collect()
}

#[test]
fn feet_follow_uneven_ground() {
    let rig = human();
    let pelvis = rig.joint("pelvis").unwrap();
    let legs = legs(&rig);
    // A slight knee bend gives every leg a bend plane.
    let mut pose = rig.bind_pose();
    for s in ["L", "R"] {
        let shin = rig.joint(&format!("shin.{s}")).unwrap();
        pose.transforms[shin.0].rotation = extrem_math::Quat::from_axis_angle(Vec3::X, 0.2);
    }
    let rest_l = pos(&rig, &rig.bind_pose(), "foot.L").y;

    let flat = |_: Vec3| {
        Some(GroundHit {
            height: 0.,
            normal: Vec3::Y,
        })
    };
    let mut on_flat = pose.clone();
    let report = place_feet(
        &rig,
        &mut on_flat,
        pelvis,
        &legs,
        FootOptions::default(),
        flat,
    )
    .unwrap();
    assert!(report.pelvis_offset < 0.);
    assert!(report.errors.iter().all(|e| *e < 1e-3), "{report:?}");
    assert!((pos(&rig, &on_flat, "foot.L").y - rest_l).abs() < 1e-3);

    // Left foot on a step, right foot in a hole.
    let step = |p: Vec3| {
        Some(GroundHit {
            height: if p.x > 0. { 0.1 } else { -0.1 },
            normal: Vec3::Y,
        })
    };
    let mut stepped = pose.clone();
    let report = place_feet(
        &rig,
        &mut stepped,
        pelvis,
        &legs,
        FootOptions::default(),
        step,
    )
    .unwrap();
    assert!(report.errors.iter().all(|e| *e < 1e-3), "{report:?}");
    assert!((pos(&rig, &stepped, "foot.L").y - (rest_l + 0.1)).abs() < 1e-3);
    assert!((pos(&rig, &stepped, "foot.R").y - (rest_l - 0.1)).abs() < 1e-3);

    // A slope tilts the feet toward its normal.
    let normal = Vec3::new(0., 1., -0.3).normalized();
    let slope = move |_: Vec3| Some(GroundHit { height: 0., normal });
    let mut sloped = pose.clone();
    place_feet(
        &rig,
        &mut sloped,
        pelvis,
        &legs,
        FootOptions::default(),
        slope,
    )
    .unwrap();
    let foot = model_transform(rig.skeleton(), &sloped, rig.joint("foot.L").unwrap()).unwrap();
    assert!(foot.rotation.rotate_vec3(Vec3::Y).dot(normal) > 0.999);

    // No ground: nothing moves.
    let mut untouched = pose.clone();
    let report = place_feet(
        &rig,
        &mut untouched,
        pelvis,
        &legs,
        FootOptions::default(),
        |_| None,
    )
    .unwrap();
    assert_eq!(report.pelvis_offset, 0.);
    assert_eq!(untouched, pose);
}

#[test]
fn invalid_requests_are_refused() {
    let rig = human();
    let mut pose = rig.bind_pose();
    let a = rig.joint("upper_arm.L").unwrap();
    let h = rig.joint("hand.L").unwrap();
    assert_eq!(
        solve_chain(&rig, &mut pose, &[], Vec3::ZERO, CcdOptions::default()),
        Err(SolveError::EmptyChain)
    );
    assert_eq!(
        solve_chain(&rig, &mut pose, &[a, h], Vec3::ZERO, CcdOptions::default()),
        Err(SolveError::BrokenChain(h))
    );
    let chain = rig.chain("arm.L").unwrap().to_vec();
    assert_eq!(
        solve_chain(
            &rig,
            &mut pose,
            &chain,
            Vec3::ZERO,
            CcdOptions {
                iterations: 0,
                ..CcdOptions::default()
            }
        ),
        Err(SolveError::InvalidOption)
    );
    assert_eq!(
        solve_chain(
            &rig,
            &mut pose,
            &chain,
            Vec3::new(0., f32::INFINITY, 0.),
            CcdOptions::default()
        ),
        Err(SolveError::NonFiniteTarget)
    );
    assert_eq!(
        look_at(&rig, &mut pose, &[(JointId(0), 1.5)], Vec3::Z, Vec3::Z),
        Err(SolveError::InvalidOption)
    );
}
