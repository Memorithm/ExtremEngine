use extrem_ecs::{Entity, World};

use crate::{Parent, Visibility};

/// True when the entity is visible and no ancestor is `Visibility(false)`.
pub fn is_hierarchically_visible(world: &World, entity: Entity) -> bool {
    // A valid path has at most one edge per Parent component.
    let mut node = entity;
    for _ in 0..=world.component_count::<Parent>() {
        if !world.contains(node) || world.get::<Visibility>(node).is_some_and(|v| !v.0) {
            return false;
        }
        let Some(parent) = world.get::<Parent>(node) else {
            return true;
        };
        node = parent.0;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_hierarchically_visible;
    use crate::{Scene, Visibility};
    use extrem_ecs::World;
    use extrem_math::Transform;

    #[test]
    fn hidden_ancestor_hides_child() {
        let mut world = World::new();
        let mut scene = Scene::new("vis");
        let parent = scene
            .spawn_entity(&mut world, "parent", Transform::IDENTITY)
            .expect("parent");
        let child = scene
            .spawn_child(&mut world, parent, "child", Transform::IDENTITY)
            .expect("child");
        world.insert(parent, Visibility(false)).expect("hide");
        assert!(!is_hierarchically_visible(&world, child));
        assert!(!is_hierarchically_visible(&world, parent));
    }
}
