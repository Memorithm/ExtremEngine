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

/// Retains allocations across extraction passes, never visibility decisions.
/// One query borrows exactly one immutable World for its entire lifetime.
#[derive(Debug, Default)]
pub struct VisibilityScratch {
    resolved: std::collections::HashMap<Entity, bool>,
    path: Vec<Entity>,
}

impl VisibilityScratch {
    pub fn query<'a>(&'a mut self, world: &'a World) -> impl FnMut(Entity) -> bool + 'a {
        self.resolved.clear();
        let flat = world.component_count::<Parent>() == 0;
        move |entity| {
            if flat {
                return world.contains(entity)
                    && world.get::<Visibility>(entity).is_none_or(|v| v.0);
            }
            let mut node = entity;
            let visible = loop {
                if let Some(&known) = self.resolved.get(&node) {
                    break known;
                }
                // During this walk a provisional false also detects a cycle.
                self.resolved.insert(node, false);
                self.path.push(node);
                if !world.contains(node) || world.get::<Visibility>(node).is_some_and(|v| !v.0) {
                    break false;
                }
                let Some(parent) = world.get::<Parent>(node) else {
                    break true;
                };
                node = parent.0;
            };
            if visible {
                for &id in &self.path {
                    self.resolved.insert(id, true);
                }
            }
            self.path.clear();
            visible
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Parent, VisibilityScratch, is_hierarchically_visible};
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

    #[test]
    fn deep_paths_reuse_ancestors_and_never_reuse_decisions_across_frames() {
        let mut world = World::new();
        let root = world.spawn_empty();
        let mut chain = vec![root];
        for _ in 1..20_000 {
            let child = world.spawn(Parent(*chain.last().unwrap()));
            chain.push(child);
        }
        let mut scratch = VisibilityScratch::default();
        assert!(chain.iter().rev().copied().all(scratch.query(&world)));
        assert_eq!(scratch.resolved.len(), chain.len());
        world.insert(root, Visibility(false)).unwrap();
        assert!(!chain.iter().copied().any(scratch.query(&world)));
        world.insert(root, Visibility(true)).unwrap();
        world.insert(root, Parent(chain[10])).unwrap();
        assert!(!chain.iter().rev().copied().any(scratch.query(&world)));
        world.despawn(root).unwrap();
        assert!(!chain.iter().copied().any(scratch.query(&world)));
        let mut other = World::new();
        let id = other.spawn_empty();
        assert_eq!(id, root);
        assert!(scratch.query(&other)(id));
    }
}
