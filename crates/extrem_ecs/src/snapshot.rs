//! Type-directed copies for local simulation checkpoints.
use super::{TypeId, TypedStorage, World};

/// Counts refer to distinct storage types, including empty component stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncompleteSnapshot {
    pub component_types: usize,
    pub resource_types: usize,
}

/// The candidate stays private until all component and resource stores are covered.
/// Each value follows its own Clone contract. Only share immutable data across
/// timelines. Handles keep their meaning inside the copied world, not across forks.
#[must_use]
pub struct SnapshotBuilder<'a> {
    source: &'a World,
    copy: World,
}

impl World {
    /// Preserve vacant slots, generations and reuse order as well as live entities.
    /// No blanket Clone requirement is imposed on the rest of the world API.
    pub fn snapshot(&self) -> SnapshotBuilder<'_> {
        SnapshotBuilder {
            source: self,
            copy: World {
                slots: self.slots.clone(),
                free_list: self.free_list.clone(),
                ..Self::default()
            },
        }
    }
}

impl SnapshotBuilder<'_> {
    pub fn component<T: Clone + 'static>(mut self) -> Self {
        let key = TypeId::of::<T>();
        if let Some(store) = self
            .source
            .components
            .get(&key)
            .and_then(|store| store.as_any().downcast_ref::<TypedStorage<T>>())
        {
            self.copy.components.insert(
                key,
                Box::new(TypedStorage {
                    values: store.values.clone(),
                }),
            );
        }
        self
    }

    pub fn resource<T: Clone + 'static>(mut self) -> Self {
        if let Some(value) = self.source.get_resource::<T>() {
            self.copy.insert_resource(value.clone());
        }
        self
    }

    pub fn finish(self) -> Result<World, IncompleteSnapshot> {
        // Both maps are subsets of the original key sets. Repeating a registration
        // or asking for an absent type cannot compensate for a missing store.
        let component_types = self.source.components.len() - self.copy.components.len();
        let resource_types = self.source.resources.len() - self.copy.resources.len();
        if component_types != 0 || resource_types != 0 {
            return Err(IncompleteSnapshot {
                component_types,
                resource_types,
            });
        }
        Ok(self.copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_preserves_generations_reuse_order_and_owned_data() {
        let mut w = World::new();
        let old = w.spawn(2_u32);
        let empty = w.spawn_empty();
        let id = w.spawn(vec![3_u8]);
        w.insert_resource(vec![4_u8]);
        w.despawn(old).unwrap();
        w.despawn(empty).unwrap();
        let mut other = w
            .snapshot()
            .component::<Vec<u8>>()
            .component::<u32>()
            .resource::<Vec<u8>>()
            .finish()
            .unwrap();
        assert_eq!(other.entity_count(), 1);
        assert!(!other.contains(old));
        for _ in 0..3 {
            let a = w.spawn_empty();
            let b = other.spawn_empty();
            assert_eq!(a, b);
            assert_ne!(a, old);
            assert_ne!(a, empty);
        }
        other.get_mut::<Vec<u8>>(id).unwrap().push(9);
        other.get_resource_mut::<Vec<u8>>().unwrap().clear();
        assert_eq!(w.get::<Vec<u8>>(id).unwrap(), &[3]);
        assert_eq!(w.get_resource::<Vec<u8>>().unwrap(), &[4]);
    }

    #[test]
    fn undeclared_stores_cannot_be_silently_discarded() {
        struct Unique;
        let mut w = World::new();
        let id = w.spawn(Unique);
        w.insert(id, 4_i32).unwrap();
        w.insert_resource(3_i32);
        let rejected = w
            .snapshot()
            .component::<i32>()
            .component::<i32>()
            .resource::<u32>()
            .finish();
        assert_eq!(
            rejected.err(),
            Some(IncompleteSnapshot {
                component_types: 1,
                resource_types: 1
            })
        );
        assert!(w.get::<Unique>(id).is_some());
        assert_eq!(w.get_resource::<i32>(), Some(&3));
        w.despawn(id).unwrap();
        assert_eq!(
            w.snapshot()
                .component::<i32>()
                .resource::<i32>()
                .finish()
                .err(),
            Some(IncompleteSnapshot {
                component_types: 1,
                resource_types: 0
            })
        );
    }
}
