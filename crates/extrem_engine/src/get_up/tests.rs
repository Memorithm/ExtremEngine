use super::*;
use crate::ragdoll_rig::{RagdollOptions, RigRagdoll};
use extrem_animation::rig::Rig;
use extrem_animation::rig::templates::{HumanoidOptions, QuadrupedOptions, humanoid, quadruped};
use std::f32::consts::FRAC_PI_2;

const STEPS: usize = 200;

/// The settings' own pose turned by `turn`, with its root at `at`.
fn lying(settings: &RagdollSettings, at: Vec3, turn: Quat) -> Vec<(Vec3, Quat)> {
    let root = settings.parts[0].position;
    settings
        .parts
        .iter()
        .map(|p| {
            let position = at + turn.rotate_vec3(p.position - root);
            (position, (turn * p.rotation).normalized())
        })
        .collect()
}

fn characters() -> Vec<(RagdollSettings, GetUp)> {
    let plain = RagdollSettings::humanoid(1.8, 70.).unwrap();
    let get_up = GetUp::humanoid(&plain);
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let roles = ragdoll.roles(&rig);
    let rigged = GetUp::new(&ragdoll.settings, &roles);
    vec![(plain, get_up), (ragdoll.settings, rigged)]
}

fn low(settings: &RagdollSettings, pose: &[(Vec3, Quat)]) -> f32 {
    settings
        .parts
        .iter()
        .zip(pose)
        .map(|(p, &(at, turn))| lowest(&p.shape, at, turn))
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn both_sides_lead_to_the_standing_pose() {
    for (settings, get_up) in characters() {
        assert_eq!(get_up.face_down.keys.len(), 4);
        // Lying along +X: the head is that way.
        let side = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2);
        for (angle, back) in [(FRAC_PI_2, false), (-FRAC_PI_2, true)] {
            let turn = side * pitch(angle);
            let start = lying(&settings, Vec3::new(3., 0.12, -2.), turn);
            let mut rise = get_up.begin(&start).unwrap();
            assert_eq!(rise.from_back(), back);
            assert!((rise.yaw() - FRAC_PI_2).abs() < 1e-3, "{}", rise.yaw());
            let mut place = rise.place();
            assert!((place - start[0].0).length() < 1., "{place:?}");
            place.y = 0.;
            rise.set_place(place);
            // It starts from the very pose on the ground.
            for (a, b) in start.iter().zip(get_up.pose(&rise, 0.)) {
                assert!((a.0 - b.0).length() < 1e-3);
                assert!(a.1.dot(b.1).abs() > 1. - 1e-4);
            }
            let end = get_up.pose(&rise, 1.);
            let chest = end[get_up.chest];
            let facing =
                (chest.1 * get_up.parts[get_up.chest].rotation.inverse()).rotate_vec3(Vec3::Z);
            assert!((facing - Vec3::X).length() < 1e-3, "{facing:?}");
            assert!((low(&settings, &end) - get_up.low).abs() < 1e-3);
            let root = flat(end[0].0 - place);
            let rest = flat(settings.parts[0].position);
            assert!((root.length() - rest.length()).abs() < 1e-3, "{root:?}");
        }
    }
}

#[test]
fn bones_stay_joined_and_the_supporting_foot_stays_put() {
    for (settings, get_up) in characters() {
        for angle in [FRAC_PI_2, -FRAC_PI_2, 2.4, 0.4] {
            let turn = pitch(angle) * Quat::from_axis_angle(Vec3::Y, 0.6);
            let start = lying(&settings, Vec3::new(0., 0.3, 0.), turn);
            let mut rise = get_up.begin(&start).unwrap();
            rise.set_place(flat(rise.place()));
            let path = get_up.path(&rise);
            let feet = |pose: &[(Vec3, Quat)]| {
                let turned: Vec<_> = pose
                    .iter()
                    .zip(&get_up.parts)
                    .map(|(&(p, q), part)| (p, q * part.rotation.inverse()))
                    .collect();
                flat(get_up.support(path, &turned))
            };
            let end = feet(&get_up.pose(&rise, 1.));
            let mut last = start.clone();
            for step in 0..=STEPS {
                let progress = step as f32 / STEPS as f32;
                let pose = get_up.pose(&rise, progress);
                for (i, p) in get_up.parts.iter().enumerate() {
                    let Some(k) = p.parent else { continue };
                    let joint = |i: usize| {
                        let part = &get_up.parts[i];
                        let turn = pose[i].1 * part.rotation.inverse();
                        pose[i].0 + turn.rotate_vec3(p.pivot - part.position)
                    };
                    assert!((joint(i) - joint(k)).length() < 1e-3);
                }
                // No jump: a share of 1/200 moves no part by more than 6 cm.
                for (a, b) in last.iter().zip(&pose) {
                    assert!((a.0 - b.0).length() < 0.06, "{progress}");
                }
                if progress >= path.keys[0].at {
                    assert!((low(&settings, &pose) - get_up.low).abs() < 1e-3);
                }
                if progress >= path.planted {
                    assert!((feet(&pose) - end).length() < 1e-3);
                }
                last = pose;
            }
        }
    }
}

#[test]
fn other_creatures_straighten_and_foreign_poses_are_refused() {
    let rig = Rig::from_definition(quadruped(QuadrupedOptions::default())).unwrap();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let get_up = GetUp::new(&ragdoll.settings, &ragdoll.roles(&rig));
    assert_eq!(get_up.face_up.keys.len(), 1);
    let start = lying(
        &ragdoll.settings,
        Vec3::Y,
        Quat::from_axis_angle(Vec3::Z, 1.5),
    );
    let mut rise = get_up.begin(&start).unwrap();
    rise.set_place(flat(rise.place()));
    let end = get_up.pose(&rise, 1.);
    assert!((low(&ragdoll.settings, &end) - get_up.low).abs() < 1e-3);
    assert!(get_up.begin(&start[1..]).is_none());
    let mut broken = start;
    broken[0].0.x = f32::NAN;
    assert!(get_up.begin(&broken).is_none());
}

#[test]
fn the_movement_can_end_in_another_standing_pose() {
    let rig = Rig::from_definition(humanoid(HumanoidOptions::default())).unwrap();
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default()).unwrap();
    let roles = ragdoll.roles(&rig);
    let settings = &ragdoll.settings;
    // Arms lowered from the template's T pose.
    let rotations: Vec<Quat> = settings
        .parts
        .iter()
        .zip(&roles)
        .map(|(p, role)| match role {
            Some(r) if r.part == BodyPart::UpperArm => {
                let s = if r.side == Side::Right { 1. } else { -1. };
                (Quat::from_axis_angle(Vec3::Z, s * 1.3) * p.rotation).normalized()
            }
            _ => p.rotation,
        })
        .collect();
    let get_up = GetUp::new(settings, &roles).ending_in(&rotations);
    let side = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2);
    for angle in [FRAC_PI_2, -FRAC_PI_2] {
        let start = lying(settings, Vec3::new(1., 0.12, 0.), side * pitch(angle));
        let rise = get_up.begin(&start).unwrap();
        let heading = Quat::from_axis_angle(Vec3::Y, rise.yaw());
        let end = get_up.pose(&rise, 1.);
        for ((_, q), want) in end.iter().zip(&rotations) {
            assert!(q.dot(heading * *want).abs() > 1. - 1e-4);
        }
        // Bones stay joined at the end too.
        let assembled = get_up.assemble(&get_up.face_down.keys.last().unwrap().turns);
        assert_eq!(assembled.len(), settings.parts.len());
    }
    // A wrong number of rotations changes nothing.
    let same = GetUp::new(settings, &roles).ending_in(&rotations[1..]);
    let plain = GetUp::new(settings, &roles);
    assert_eq!(
        same.face_up.keys.last().unwrap().turns,
        plain.face_up.keys.last().unwrap().turns
    );
}
