//! Each child has one possible parent junction. Absent edges are insulating.
use super::Axis::*;
use super::{Axis, Backend, Balance, Olive};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contacts {
    pocket: Option<u8>,
    weights: [u8; 5],
}

impl Contacts {
    /// Weights are fractions of 256. The unique child key fixes both endpoints.
    /// Reject duplicate, zero, missing and excessive contacts before publication.
    pub fn new(tree: &Olive, entries: &[(Axis, u8)]) -> Option<Self> {
        let mut weights = [0; 5];
        if entries.len() > weights.len() {
            return None;
        }
        for &(axis, weight) in entries {
            if axis == Stem || (axis == Pocket && tree.pocket.is_none()) {
                return None;
            }
            let slot = &mut weights[axis as usize - 1];
            if *slot != 0 || !(1..=64).contains(&weight) {
                return None;
            }
            *slot = weight;
        }
        Some(Self {
            pocket: tree.pocket,
            weights,
        })
    }

    /// A map built for another cavity cannot move heat or advance the crack.
    pub fn step(
        &self,
        tree: &mut Olive,
        rain: u8,
        wind: u8,
        submerged: bool,
        backend: Backend,
    ) -> Option<Balance> {
        if self.pocket != tree.pocket {
            return None;
        }
        Some(tree.advance(rain, wind, submerged, backend, Some(self)))
    }

    pub(super) fn exchange(&self, tree: &mut Olive) -> i32 {
        let links = [
            (Stem, 12, East),
            (Stem, 10, West),
            (Stem, 0, Root),
            (Root, 5, Litter),
            (Stem, usize::from(self.pocket.unwrap_or(0)), Pocket),
        ];
        // At most two links touch a site, each at most 1/4 of the difference.
        // Even coincident endpoints stay in range without a lossy clamp.
        let mut flux = [0_i32; 5];
        for (k, (a, i, b)) in links.into_iter().enumerate() {
            let weight = i32::from(self.weights[k]);
            let gap = if a == Stem { tree.opening[i] } else { 0 };
            let x = i32::from(tree.strips[a as usize].heat.0[i]);
            let y = i32::from(tree.strips[b as usize].heat.0[0]);
            flux[k] = (x - y) * weight * i32::from(255 - gap) / (256 * 255);
        }
        for ((a, i, b), q) in links.into_iter().zip(flux) {
            let parent = &mut tree.strips[a as usize].heat.0[i];
            *parent = (i32::from(*parent) - q) as u16;
            let child = &mut tree.strips[b as usize].heat.0[0];
            *child = (i32::from(*child) + q) as u16;
        }
        flux[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bark::Tissue;

    #[test]
    fn coincident_sites_need_contacts_and_use_one_snapshot() {
        let mut tree = Olive::new(Tissue {
            moisture: 0,
            cavity: Some(12),
        })
        .unwrap();
        assert_eq!(tree.position(Stem, 12), tree.position(East, 0));
        tree.strips[0].heat.0[12] = u16::MAX;
        Contacts::new(&tree, &[]).unwrap().exchange(&mut tree);
        assert_eq!(tree.strips[East as usize].heat.0[0], 0);
        let network = Contacts::new(&tree, &[(East, 64), (Pocket, 64)]).unwrap();
        let reverse = Contacts::new(&tree, &[(Pocket, 64), (East, 64)]).unwrap();
        assert_eq!(network, reverse);
        let mut broken = tree.clone();
        broken.opening[12] = 255;
        assert_eq!(network.exchange(&mut broken), 0);
        assert_eq!(broken.strips[0].heat.0[12], u16::MAX);
        assert_eq!(network.exchange(&mut tree), 16383);
        assert_eq!(tree.strips[Pocket as usize].heat.0[0], 16383);
        assert_eq!(tree.heat(), 65535);
        let mut equal = tree.clone();
        for strip in &mut equal.strips {
            strip.heat.0.fill(4000);
        }
        let before = equal.clone();
        network.exchange(&mut equal);
        assert_eq!(equal, before);
    }

    #[test]
    fn invalid_contacts_are_transactional() {
        let mut tree = Olive::new(Tissue::default()).unwrap();
        for entry in [(Stem, 1), (Pocket, 1), (East, 0), (West, 65)] {
            assert!(Contacts::new(&tree, &[entry]).is_none());
        }
        assert!(Contacts::new(&tree, &[(Root, 1), (Root, 2)]).is_none());
        let other = Olive::new(Tissue {
            cavity: Some(4),
            ..Tissue::default()
        })
        .unwrap();
        let net = Contacts::new(&other, &[(Pocket, 2)]).unwrap();
        tree.strike(255, 0);
        let old = tree.clone();
        assert_eq!(net.step(&mut tree, 0, 0, false, Backend::Portable), None);
        assert_eq!(old, tree);
    }

    #[test]
    fn root_then_litter_needs_two_exchanges_and_connected_weight() {
        let mut t = Olive::new(Tissue::default()).unwrap();
        let net = Contacts::new(&t, &[(Root, 4), (Litter, 8), (West, 4)]).unwrap();
        t.strips[0].heat.0[0] = 6400;
        t.strips[0].heat.0[10] = 6400;
        net.exchange(&mut t);
        assert_eq!(t.strips[Root as usize].heat.0[0], 100);
        assert_eq!(t.strips[West as usize].heat.0[0], 100);
        assert_eq!(t.strips[Litter as usize].heat.0[0], 0);
        t.strips[Root as usize].heat.0[5] = 6400;
        net.exchange(&mut t);
        assert_eq!(t.strips[Litter as usize].heat.0[0], 200);
        assert_eq!(t.heat(), 19200);
    }
}
