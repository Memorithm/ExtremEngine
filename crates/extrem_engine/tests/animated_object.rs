//! An exported door, from the file to the frame.
use extrem_ecs::World;
use extrem_engine::animated_object::{
    ObjectError, ObjectInstance, ObjectModel, ObjectTrigger, animate_objects, object_draws,
    spawn_object,
};
use extrem_math::{Quat, Transform, Vec3};

const DOOR: &[u8] = include_bytes!("data/porte.glb");

/// Same file with one word replaced by another of the same length.
fn edited(from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut bytes = DOOR.to_vec();
    let at = bytes
        .windows(from.len())
        .position(|w| w == from.as_bytes())
        .unwrap();
    bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
    bytes
}

#[test]
fn the_file_carries_parts_motion_and_behaviour() {
    let door = ObjectModel::from_glb(DOOR).unwrap();
    assert!(door.is_described());
    assert_eq!(door.behavior().trigger, ObjectTrigger::Proximity(1.8));
    assert!((door.duration() - 1.2).abs() < 0.02);
    let b = door.bounds();
    assert!(b.min[1].abs() < 0.01 && (b.max[1] - 2.24).abs() < 0.01);

    let asset = door.asset();
    // Parts without a motion of their own join the part that carries them.
    assert_eq!(asset.skeleton.joints().len(), 2);
    let leaf = asset.joint("battant").unwrap();
    let still = asset.joint("objet").unwrap();
    assert!(asset.is_moving(leaf) && !asset.is_moving(still));
    let solids = &door.behavior().solids;
    assert_eq!(solids.iter().filter(|s| s.joint == still).count(), 3);
    assert_eq!(solids.iter().filter(|s| s.joint == leaf).count(), 3);

    let open = door.pose(0, door.duration(), false).unwrap();
    assert_eq!(open[still.0], door.rest()[still.0]);
    assert!((open[leaf.0].translation - Vec3::new(-0.44, 1.05, 0.)).length() < 1e-3);
    // The free edge swings around the hinge by the requested 95 degrees.
    let edge = open[leaf.0].rotation.rotate_vec3(Vec3::X);
    let wanted = Quat::from_axis_angle(Vec3::Y, 95f32.to_radians()).rotate_vec3(Vec3::X);
    assert!((edge - wanted).length() < 1e-2, "{edge:?}");
}

#[test]
fn a_placed_door_follows_its_visitors_and_draws_where_it_stands() {
    let door = ObjectModel::from_glb(DOOR).unwrap();
    let mut world = World::new();
    let place = Transform::from_translation(Vec3::new(10., 0., -4.));
    let id = spawn_object(&mut world, &door, place).unwrap();
    let time = |world: &World| world.get::<ObjectInstance>(id).unwrap().time;
    let step = |world: &mut World, visitors: &[Vec3], n: usize| {
        for _ in 0..n {
            animate_objects(world, 0.1, visitors).unwrap();
        }
    };
    step(&mut world, &[Vec3::ZERO], 5);
    assert_eq!(time(&world), 0., "nobody is near");
    step(&mut world, &[Vec3::ZERO, Vec3::new(10., 0., -3.)], 5);
    assert!((time(&world) - 0.5).abs() < 1e-3);
    step(&mut world, &[Vec3::new(10., 0., -3.)], 20);
    assert_eq!(time(&world), door.duration());
    step(&mut world, &[], 20);
    assert_eq!(time(&world), 0.);

    let draws = object_draws(&world).unwrap();
    assert_eq!(draws.len(), door.parts().len());
    let model = draws[0].model;
    assert!((model[12] - 10.).abs() < 1. && (model[14] + 4.).abs() < 1.);
}

#[test]
fn a_damaged_behaviour_is_refused() {
    for bytes in [
        edited("proximity", "proximitx"),
        edited("extrem.object", "extrem.objecy"),
    ] {
        match ObjectModel::from_glb(&bytes) {
            Err(ObjectError::Behavior(_)) => {}
            // Without the key the file is an ordinary animated object.
            Ok(model) => assert!(!model.is_described() && !model.asset().clips.is_empty()),
            Err(e) => panic!("{e}"),
        }
    }
    assert!(ObjectModel::from_glb(&edited("proximity", "proximitx")).is_err());
    assert!(ObjectModel::from_glb(&DOOR[..DOOR.len() / 2]).is_err());
    assert!(ObjectModel::from_glb(&[]).is_err());
}
