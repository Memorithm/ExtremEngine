use extrem_engine::{Camera, CameraPriority, Engine, Scene, Visibility};
use extrem_math::Transform;

#[test]
fn shared_engine_applies_scene_policy_and_records_successful_frames() {
    let mut engine = Engine::new();
    let world = engine.world_mut();
    let mut scene = Scene::new("visibility");
    let root = scene
        .spawn_entity(world, "root", Transform::IDENTITY)
        .unwrap();
    let child = scene
        .spawn_child(world, root, "child", Transform::IDENTITY)
        .unwrap();
    world.insert(root, Visibility(false)).unwrap();
    let first = world.spawn(Transform::IDENTITY);
    let second = world.spawn(Transform::IDENTITY);
    world.insert(first, Camera::default()).unwrap();
    world.insert(second, Camera::default()).unwrap();
    world.insert(second, CameraPriority(1)).unwrap();
    assert_eq!(engine.scaled_extent(800, 600), Some((800, 600)));
    engine.tick(0.01).unwrap();
    let stats = engine.last_extraction_stats();
    assert_eq!(stats.selected_camera, Some(second));
    assert_eq!(stats.camera_matrices, 1);
    assert_eq!(stats.transform_commands, 2);
    assert_eq!(engine.quality().stats().count(), 1);
    let world = engine.world_mut();
    world.despawn(child).unwrap();
    world.despawn(root).unwrap();
    scene.prune_roots(world);
    assert!(scene.try_document(world).unwrap().roots.is_empty());
}
