//! Fixed-capacity arena per 256 m cell. The ECS owns lifetimes and generations.
//! Independent arenas can be updated by distinct workers before extraction.
use crate::bark::{Backend, Bark, Response, Tissue};
use extrem_ecs::{Entity, World};
use extrem_math::Vec3;
use extrem_math::coordinates::WorldPoint;

#[derive(Debug, PartialEq, Eq)]
pub enum InsertError {
    Stale,
    Duplicate,
    OtherCell,
    InvalidTissue,
    Full,
}
#[repr(C, align(64))]
pub struct Grove<const CAP: usize> {
    cell: [i64; 3],
    owners: [Option<Entity>; CAP],
    points: [WorldPoint; CAP],
    data: [Option<Bark>; CAP],
}
impl<const CAP: usize> Grove<CAP> {
    pub fn at(origin: WorldPoint) -> Self {
        Self {
            cell: origin.cell(),
            owners: [None; CAP],
            points: [WorldPoint::default(); CAP],
            data: std::array::from_fn(|_| None),
        }
    }
    pub fn insert(
        &mut self,
        world: &World,
        owner: Entity,
        point: WorldPoint,
        tissue: Tissue,
    ) -> Result<(), InsertError> {
        if !world.contains(owner) {
            return Err(InsertError::Stale);
        }
        if self.cell != point.cell() {
            return Err(InsertError::OtherCell);
        }
        if self.owners.contains(&Some(owner)) {
            return Err(InsertError::Duplicate);
        }
        let patch = Bark::new(tissue).ok_or(InsertError::InvalidTissue)?;
        let slot = self
            .owners
            .iter()
            .position(Option::is_none)
            .ok_or(InsertError::Full)?;
        self.points[slot] = point;
        self.data[slot] = Some(patch);
        self.owners[slot] = Some(owner);
        Ok(())
    }
    pub fn strike(&mut self, world: &World, owner: Entity, continuing: u8) -> bool {
        if !world.contains(owner) {
            return false;
        }
        let Some(slot) = self.owners.iter().position(|o| *o == Some(owner)) else {
            return false;
        };
        if let Some(b) = self.data[slot].as_mut() {
            b.strike(continuing);
            return true;
        }
        false
    }
    /// Use on the world-owning thread before releasing the batch for computation.
    pub fn collect(&mut self, world: &World) -> usize {
        let mut n = 0;
        for (slot, owner) in self.owners.iter_mut().enumerate() {
            if owner.is_some_and(|id| !world.contains(id)) {
                *owner = None;
                self.data[slot] = None;
                n += 1;
            }
        }
        n
    }
    pub fn tick(&mut self, rain: u8, wind: u8, backend: Backend) {
        for b in self.data.iter_mut().flatten() {
            b.tick(rain, wind, false, backend);
        }
    }
    /// Stable slot order. No hash-table walk, allocation, or remote coordinate cast.
    pub fn visible<'a>(
        &'a self,
        world: &'a World,
        origin: WorldPoint,
    ) -> impl Iterator<Item = (Entity, Vec3, &'a Response)> + 'a {
        (0..CAP).filter_map(move |i| {
            let owner = self.owners[i].filter(|e| world.contains(*e))?;
            Some((
                owner,
                self.points[i].relative_to(origin)?,
                self.data[i].as_ref()?.response(),
            ))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_ownership_and_fixed_capacity() {
        let mut w = World::new();
        let a = w.spawn_empty();
        let b = w.spawn_empty();
        let p = WorldPoint([-1, 0, 0]);
        let mut g = Grove::<1>::at(p);
        let t = Tissue::default();
        assert_eq!(
            g.insert(&w, a, WorldPoint::default(), t),
            Err(InsertError::OtherCell)
        );
        g.insert(&w, a, p, t).unwrap();
        assert_eq!(g.insert(&w, a, p, t), Err(InsertError::Duplicate));
        assert_eq!(g.insert(&w, b, p, t), Err(InsertError::Full));
        assert!(g.strike(&w, a, 150));
        g.tick(9, 4, Backend::Native);
        assert_eq!(g.visible(&w, p).next().unwrap().1, Vec3::ZERO);
        w.despawn(a).unwrap();
        let next = w.spawn_empty();
        assert_eq!(a.index(), next.index());
        assert_eq!(g.visible(&w, p).count(), 0);
        assert!(!g.strike(&w, a, 255));
        assert_eq!(g.collect(&w), 1);
        g.insert(&w, next, p, t).unwrap();
        assert_eq!(g.visible(&w, p).next().unwrap().0, next);
    }
}
