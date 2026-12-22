use extrem_animation::blend::{
    BlendSpace1D, BlendSpace2D, BlendSpaceError, ClipEvent, blend_many, events_crossed,
    sample_synced,
};
use extrem_animation::state_machine::{
    Condition, Parameter, State, StateMachine, StateMachineError, StateMotion, Transition,
};
use extrem_animation::{
    AnimationClip, AnimationError, InterpolationMode, Joint, Keyframe, LocalPose, Skeleton, Track,
    blend_poses,
};
use extrem_math::{Mat4, Quat, Transform, Vec3};
use std::collections::BTreeMap;

fn skeleton() -> Skeleton {
    Skeleton::new(vec![Joint {
        name: "root".into(),
        parent: None,
        bind_pose: Transform::IDENTITY,
        inverse_bind_matrix: Mat4::IDENTITY,
    }])
    .unwrap()
}

/// Translation X goes linearly from 0 to `end` over `duration`.
fn ramp(end: f32, duration: f32) -> AnimationClip {
    AnimationClip::new(
        "ramp",
        duration,
        vec![Track {
            joint: extrem_animation::JointId(0),
            interpolation: InterpolationMode::Linear,
            keyframes: vec![
                Keyframe {
                    time: 0.,
                    value: Vec3::ZERO,
                },
                Keyframe {
                    time: duration,
                    value: Vec3::new(end, 0., 0.),
                },
            ],
        }],
        vec![],
        vec![],
    )
    .unwrap()
}

fn pose(t: Vec3, r: Quat) -> LocalPose {
    LocalPose {
        transforms: vec![Transform {
            translation: t,
            rotation: r,
            scale: Vec3::ONE,
        }],
    }
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} != {b}");
}

#[test]
fn many_way_blend_matches_pairwise_and_normalises() {
    let a = pose(Vec3::ZERO, Quat::IDENTITY);
    let b = pose(
        Vec3::new(2., 0., 0.),
        Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2),
    );
    let many = blend_many(&[(&a, 3.), (&b, 3.)]).unwrap();
    let pair = blend_poses(&a, &b, 0.5).unwrap();
    close(many.transforms[0].translation.x, 1.);
    assert!(
        many.transforms[0]
            .rotation
            .dot(pair.transforms[0].rotation)
            .abs()
            > 0.99999
    );

    // The opposite quaternion sign describes the same rotation.
    let r = b.transforms[0].rotation;
    let flipped = pose(Vec3::new(2., 0., 0.), Quat::new(-r.x, -r.y, -r.z, -r.w));
    let again = blend_many(&[(&a, 1.), (&flipped, 1.)]).unwrap();
    assert!(
        again.transforms[0]
            .rotation
            .dot(pair.transforms[0].rotation)
            .abs()
            > 0.99999
    );

    let c = pose(Vec3::new(0., 3., 0.), Quat::IDENTITY);
    let three = blend_many(&[(&a, 1.), (&b, 1.), (&c, 2.)]).unwrap();
    close(three.transforms[0].translation.x, 0.5);
    close(three.transforms[0].translation.y, 1.5);

    assert_eq!(blend_many(&[]), Err(AnimationError::InvalidBlendWeight));
    assert_eq!(
        blend_many(&[(&a, -1.), (&b, 2.)]),
        Err(AnimationError::InvalidBlendWeight)
    );
    assert_eq!(
        blend_many(&[(&a, 0.), (&b, 0.)]),
        Err(AnimationError::InvalidBlendWeight)
    );
    let two = LocalPose {
        transforms: vec![Transform::IDENTITY; 2],
    };
    assert_eq!(
        blend_many(&[(&a, 1.), (&two, 1.)]),
        Err(AnimationError::PoseLengthMismatch { left: 1, right: 2 })
    );
}

#[test]
fn one_dimensional_space_interpolates_neighbours() {
    let space = BlendSpace1D::new(vec![(4., 2), (0., 0), (1.5, 1)]).unwrap();
    assert_eq!(space.weights(-3.), vec![(0, 1.)]);
    assert_eq!(space.weights(9.), vec![(2, 1.)]);
    assert_eq!(space.weights(1.5), vec![(1, 1.)]);
    let w = space.weights(2.75);
    assert_eq!(w.len(), 2);
    assert_eq!((w[0].0, w[1].0), (1, 2));
    close(w[0].1, 0.5);
    close(w[1].1, 0.5);
    assert_eq!(BlendSpace1D::new(vec![]), Err(BlendSpaceError::Empty));
    assert_eq!(
        BlendSpace1D::new(vec![(1., 0), (1., 1)]),
        Err(BlendSpaceError::DuplicatePoint)
    );
    assert_eq!(
        BlendSpace1D::new(vec![(f32::NAN, 0)]),
        Err(BlendSpaceError::NonFinite)
    );
}

#[test]
fn two_dimensional_space_is_exact_at_samples_and_partitions_unity() {
    let space = BlendSpace2D::new(vec![
        ([0., 0.], 0),
        ([0., 1.], 1),
        ([1., 0.], 2),
        ([-1., 0.], 3),
        ([0., -1.], 4),
    ])
    .unwrap();
    for (p, clip) in space.points().to_vec() {
        assert_eq!(space.weights(p), vec![(clip, 1.)]);
    }
    for p in [[0.3, 0.2], [-0.7, 0.5], [0.9, -0.9], [3., 3.], [0.5, 0.]] {
        let w = space.weights(p);
        let sum: f32 = w.iter().map(|(_, w)| w).sum();
        close(sum, 1.);
        assert!(w.iter().all(|(_, w)| *w > 0.));
    }
    // Halfway between the centre and the forward sample.
    let w = space.weights([0., 0.5]);
    let get = |c| w.iter().find(|(k, _)| *k == c).map_or(0., |(_, w)| *w);
    close(get(0), 0.5);
    close(get(1), 0.5);
    let square = BlendSpace2D::new(vec![
        ([0., 0.], 0),
        ([1., 0.], 1),
        ([0., 1.], 2),
        ([1., 1.], 3),
    ])
    .unwrap();
    for (_, w) in square.weights([0.5, 0.5]) {
        close(w, 0.25);
    }
    assert_eq!(
        BlendSpace2D::new(vec![([0., 0.], 0), ([0., 0.], 1)]),
        Err(BlendSpaceError::DuplicatePoint)
    );
}

#[test]
fn synced_sampling_reads_every_clip_at_the_same_phase() {
    let clips = [ramp(1., 1.), ramp(10., 4.)];
    let p = sample_synced(&clips, &[(0, 0.5), (1, 0.5)], &skeleton(), 0.5, true).unwrap();
    close(p.transforms[0].translation.x, (0.5 + 5.) / 2.);
    let end = sample_synced(&clips, &[(1, 1.)], &skeleton(), 1., false).unwrap();
    close(end.transforms[0].translation.x, 10.);
}

#[test]
fn events_fire_once_per_crossing() {
    let events = vec![
        ClipEvent {
            phase: 0.25,
            name: "left".into(),
        },
        ClipEvent {
            phase: 0.75,
            name: "right".into(),
        },
    ];
    let names = |v: Vec<&ClipEvent>| {
        v.into_iter()
            .map(|e| e.name.clone())
            .collect::<Vec<String>>()
    };
    assert_eq!(names(events_crossed(&events, 0., 0.25, true)), ["left"]);
    assert!(events_crossed(&events, 0.25, 0.5, true).is_empty());
    assert_eq!(
        names(events_crossed(&events, 0.7, 1.3, true)),
        ["right", "left"]
    );
    assert_eq!(
        names(events_crossed(&events, 0.1, 2.1, true)),
        ["left", "right", "left", "right"]
    );
    assert_eq!(names(events_crossed(&events, 0.5, 3., false)), ["right"]);
    assert!(events_crossed(&events, 0.5, 0.5, true).is_empty());
}

fn locomotion() -> (StateMachine, Vec<AnimationClip>) {
    let clips = vec![ramp(0.1, 2.), ramp(1., 1.), ramp(3., 0.6), ramp(5., 0.8)];
    let states = vec![
        State {
            name: "idle".into(),
            motion: StateMotion::Clip { clip: 0 },
            speed: 1.,
            looping: true,
            events: vec![],
        },
        State {
            name: "move".into(),
            motion: StateMotion::Blend1D {
                space: BlendSpace1D::new(vec![(1.5, 1), (5., 2)]).unwrap(),
                parameter: "speed".into(),
            },
            speed: 1.,
            looping: true,
            events: vec![
                ClipEvent {
                    phase: 0.,
                    name: "step_left".into(),
                },
                ClipEvent {
                    phase: 0.5,
                    name: "step_right".into(),
                },
            ],
        },
        State {
            name: "jump".into(),
            motion: StateMotion::Clip { clip: 3 },
            speed: 1.,
            looping: false,
            events: vec![ClipEvent {
                phase: 1.,
                name: "land".into(),
            }],
        },
    ];
    let transitions = vec![
        Transition {
            from: Some("idle".into()),
            to: "move".into(),
            conditions: vec![Condition::Greater {
                parameter: "speed".into(),
                value: 0.1,
            }],
            duration: 0.2,
            exit_phase: None,
            sync_phase: false,
        },
        Transition {
            from: Some("move".into()),
            to: "idle".into(),
            conditions: vec![Condition::Less {
                parameter: "speed".into(),
                value: 0.1,
            }],
            duration: 0.3,
            exit_phase: None,
            sync_phase: false,
        },
        Transition {
            from: Some("jump".into()),
            to: "move".into(),
            conditions: vec![Condition::Is {
                parameter: "grounded".into(),
                value: true,
            }],
            duration: 0.1,
            exit_phase: Some(1.),
            sync_phase: false,
        },
        Transition {
            from: None,
            to: "jump".into(),
            conditions: vec![Condition::Trigger {
                parameter: "jump".into(),
            }],
            duration: 0.1,
            exit_phase: None,
            sync_phase: false,
        },
    ];
    let mut parameters = BTreeMap::new();
    parameters.insert("speed".into(), Parameter::Float(0.));
    parameters.insert("grounded".into(), Parameter::Bool(true));
    parameters.insert("jump".into(), Parameter::Trigger(false));
    let machine = StateMachine::new(states, transitions, parameters, clips.len()).unwrap();
    (machine, clips)
}

#[test]
fn state_machine_cross_fades_emits_events_and_consumes_triggers() {
    let (machine, clips) = locomotion();
    let skeleton = skeleton();
    let mut player = machine.player();
    let dt = 1. / 60.;
    assert_eq!(player.current_state(), 0);
    player.update(&machine, &clips, dt).unwrap();
    assert_eq!(player.current_state(), 0);

    player.set_float("speed", 3.25).unwrap();
    let report = player.update(&machine, &clips, dt).unwrap();
    assert_eq!(report.entered, ["move"]);
    assert_eq!(player.fade_progress(), Some(0.));
    // Mid-fade the pose lies between idle and move.
    for _ in 0..6 {
        player.update(&machine, &clips, dt).unwrap();
    }
    let fading = player.fade_progress().unwrap();
    assert!(fading > 0. && fading < 1.);
    player.sample(&machine, &clips, &skeleton).unwrap();

    // Footstep events at the blended cycle length (0.8 s at speed 3.25).
    let mut steps = Vec::new();
    for _ in 0..96 {
        steps.extend(player.update(&machine, &clips, dt).unwrap().events);
    }
    assert_eq!(player.fade_progress(), None);
    assert!(steps.len() >= 2, "{steps:?}");
    assert!(steps.windows(2).all(|w| w[0] != w[1]), "{steps:?}");

    // A trigger fires the any-state jump once and is consumed.
    player.trigger("jump").unwrap();
    let report = player.update(&machine, &clips, dt).unwrap();
    assert_eq!(report.entered, ["jump"]);
    assert_eq!(player.parameter("jump"), Some(Parameter::Trigger(false)));
    // The one-shot must finish before returning to motion.
    let mut entered = Vec::new();
    let mut events = Vec::new();
    for _ in 0..30 {
        let r = player.update(&machine, &clips, dt).unwrap();
        entered.extend(r.entered);
        events.extend(r.events);
    }
    assert!(entered.is_empty());
    for _ in 0..40 {
        let r = player.update(&machine, &clips, dt).unwrap();
        entered.extend(r.entered);
        events.extend(r.events);
    }
    assert_eq!(entered, ["move"]);
    assert!(events.contains(&"land".to_owned()));
}

#[test]
fn state_machine_is_deterministic_and_sampling_is_pure() {
    let (machine, clips) = locomotion();
    let skeleton = skeleton();
    let run = || {
        let mut p = machine.player();
        let mut log = Vec::new();
        for i in 0..400 {
            p.set_float("speed", (i as f32 * 0.03).sin().abs() * 5.)
                .unwrap();
            if i % 97 == 0 {
                p.trigger("jump").unwrap();
            }
            let r = p.update(&machine, &clips, 1. / 120.).unwrap();
            let pose = p.sample(&machine, &clips, &skeleton).unwrap();
            log.push((r, pose.transforms[0].translation.x.to_bits()));
        }
        (p, log)
    };
    let (a, la) = run();
    let (b, lb) = run();
    assert_eq!(a, b);
    assert_eq!(la, lb);
    let first = a.sample(&machine, &clips, &skeleton).unwrap();
    assert_eq!(first, a.sample(&machine, &clips, &skeleton).unwrap());
}

#[test]
fn state_machine_rejects_inconsistent_definitions() {
    let state = |name: &str, clip| State {
        name: name.into(),
        motion: StateMotion::Clip { clip },
        speed: 1.,
        looping: true,
        events: vec![],
    };
    let mut floats = BTreeMap::new();
    floats.insert("speed".into(), Parameter::Float(0.));
    floats.insert("flag".into(), Parameter::Bool(false));
    assert_eq!(
        StateMachine::new(vec![], vec![], BTreeMap::new(), 1),
        Err(StateMachineError::NoState)
    );
    assert_eq!(
        StateMachine::new(
            vec![state("a", 0), state("a", 0)],
            vec![],
            BTreeMap::new(),
            1
        ),
        Err(StateMachineError::DuplicateState("a".into()))
    );
    assert_eq!(
        StateMachine::new(vec![state("a", 3)], vec![], BTreeMap::new(), 1),
        Err(StateMachineError::ClipOutOfRange {
            clip: 3,
            library: 1
        })
    );
    let to_b = |conditions| Transition {
        from: Some("a".into()),
        to: "b".into(),
        conditions,
        duration: 0.,
        exit_phase: None,
        sync_phase: false,
    };
    assert_eq!(
        StateMachine::new(vec![state("a", 0)], vec![to_b(vec![])], floats.clone(), 1),
        Err(StateMachineError::UnknownState("b".into()))
    );
    let states = vec![state("a", 0), state("b", 0)];
    assert_eq!(
        StateMachine::new(
            states.clone(),
            vec![to_b(vec![Condition::Is {
                parameter: "speed".into(),
                value: true
            }])],
            floats.clone(),
            1
        ),
        Err(StateMachineError::ParameterKind("speed".into()))
    );
    assert_eq!(
        StateMachine::new(
            states,
            vec![to_b(vec![Condition::Trigger {
                parameter: "nope".into()
            }])],
            floats,
            1
        ),
        Err(StateMachineError::UnknownParameter("nope".into()))
    );
}

#[test]
fn deserialized_definitions_are_validated() {
    let (machine, _) = locomotion();
    let json = serde_json::to_string(&machine).unwrap();
    let back: StateMachine = serde_json::from_str(&json).unwrap();
    assert_eq!(back, machine);
    let empty = r#"{"states":[],"transitions":[],"parameters":{},"entry":0}"#;
    assert!(serde_json::from_str::<StateMachine>(empty).is_err());
    let bad_entry = json.replace(r#""entry":0"#, r#""entry":9"#);
    assert!(serde_json::from_str::<StateMachine>(&bad_entry).is_err());
    assert!(serde_json::from_str::<BlendSpace1D>(r#"{"points":[]}"#).is_err());
    assert!(serde_json::from_str::<BlendSpace1D>(r#"{"points":[[1.0,0],[1.0,1]]}"#).is_err());
    let sorted: BlendSpace1D = serde_json::from_str(r#"{"points":[[2.0,1],[0.0,0]]}"#).unwrap();
    assert_eq!(sorted.points(), &[(0., 0), (2., 1)]);
    assert!(serde_json::from_str::<BlendSpace2D>(r#"{"points":[]}"#).is_err());
}

#[test]
fn looping_exit_phase_is_detected_when_crossed() {
    let clips = vec![ramp(1., 1.), ramp(1., 1.)];
    let looping = |name: &str, clip| State {
        name: name.into(),
        motion: StateMotion::Clip { clip },
        speed: 1.,
        looping: true,
        events: vec![],
    };
    for exit in [0.9, 1.] {
        let machine = StateMachine::new(
            vec![looping("a", 0), looping("b", 1)],
            vec![Transition {
                from: Some("a".into()),
                to: "b".into(),
                conditions: vec![],
                duration: 0.,
                exit_phase: Some(exit),
                sync_phase: false,
            }],
            BTreeMap::new(),
            clips.len(),
        )
        .unwrap();
        let mut player = machine.player();
        // Steps of 0.25 land on 0.25, 0.5, 0.75 and 0 again.
        let mut entered = Vec::new();
        for _ in 0..4 {
            entered.extend(player.update(&machine, &clips, 0.25).unwrap().entered);
        }
        assert_eq!(entered, ["b"], "exit phase {exit}");
    }
}
