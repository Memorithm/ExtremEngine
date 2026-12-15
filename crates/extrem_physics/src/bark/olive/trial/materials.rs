//! A bounded contact graph between the living strips and passive solids.
//! Geometry is local to the tree. A declared link is the only path across materials.
use super::{Axis, Case, Olive, Trial};
use crate::impact::Material;
use extrem_kernels::N;

const WOOD: usize = super::super::COUNT * N;
const LIMIT: usize = 32;
const MAX_LINKS: usize = 64;

/// External ids are independent of array order and of the wood index space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Site {
    Wood(Axis, u8),
    Solid(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Solid {
    pub id: u16,
    pub material: Material,
    pub position: [i16; 3],
    pub mass: u8,
    pub initial_temperature: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bond {
    pub a: Site,
    pub b: Site,
    pub weight: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactError {
    Size,
    Material,
    Mass,
    DuplicateId,
    MissingSite,
    InvalidPair,
    DuplicatePair,
    Weight,
    Overloaded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub energy: u32,
    pub capacity: u32,
    pub temperature: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Medium {
    pub(super) bodies: Vec<Solid>,
    pub(super) bonds: Vec<Bond>,
    links: Vec<Link>,
    pub(super) energy: [u32; LIMIT],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link {
    ends: [usize; 2],
    gain: i64,
    divisor: i64,
}

impl Solid {
    // All coefficients are indices for this study. Wood retains its own reaction model.
    fn properties(self) -> (u32, u8) {
        let (specific, conduction) = match self.material {
            Material::Steel => (1, 64),
            Material::Glass => (2, 16),
            Material::Masonry => (3, 24),
            Material::Soil => (4, 8),
            Material::Wood => (0, 0),
        };
        (specific * u32::from(self.mass), conduction)
    }
}

impl Medium {
    fn new(tree: &Olive, bodies: &[Solid], bonds: &[Bond]) -> Result<Self, ContactError> {
        use ContactError::*;
        if bodies.is_empty() || bodies.len() > LIMIT || bonds.len() > MAX_LINKS {
            return Err(Size);
        }
        let mut bodies = bodies.to_vec();
        bodies.sort_unstable_by_key(|s| s.id);
        let mut energy = [0; LIMIT];
        for (i, body) in bodies.iter().enumerate() {
            if i > 0 && body.id == bodies[i - 1].id {
                return Err(DuplicateId);
            }
            if body.material == crate::impact::Material::Wood {
                return Err(Material);
            }
            if !(1..=16).contains(&body.mass) {
                return Err(Mass);
            }
            energy[i] = u32::from(body.initial_temperature) * body.properties().0;
        }
        let mut bonds = bonds.to_vec();
        for b in &mut bonds {
            if b.b < b.a {
                std::mem::swap(&mut b.a, &mut b.b);
            }
        }
        bonds.sort_unstable_by_key(|b| (b.a, b.b));
        let mut links = Vec::with_capacity(bonds.len());
        let mut load = [0_u16; WOOD + LIMIT];
        let resolve = |site| match site {
            Site::Wood(axis, index) => {
                let i = usize::from(index);
                let pos = tree.position(axis, i).ok_or(MissingSite)?;
                Ok((axis as usize * N + i, pos, 1, 64))
            }
            Site::Solid(id) => {
                let i = bodies
                    .binary_search_by_key(&id, |s| s.id)
                    .map_err(|_| MissingSite)?;
                let (capacity, k) = bodies[i].properties();
                Ok((WOOD + i, bodies[i].position.map(i32::from), capacity, k))
            }
        };
        for (i, b) in bonds.iter().enumerate() {
            if b.a == b.b || matches!(b.b, Site::Wood(..)) {
                return Err(InvalidPair);
            }
            if i > 0 && (b.a, b.b) == (bonds[i - 1].a, bonds[i - 1].b) {
                return Err(DuplicatePair);
            }
            if !(1..=64).contains(&b.weight) {
                return Err(Weight);
            }
            let (a, pa, ca, ka) = resolve(b.a)?;
            let (z, pz, cz, kz) = resolve(b.b)?;
            for site in [a, z] {
                load[site] += u16::from(b.weight);
                if load[site] > 128 {
                    return Err(Overloaded);
                }
            }
            let span = (0..3).map(|d| pa[d].abs_diff(pz[d])).max().unwrap();
            let length = span.div_ceil(100).max(1);
            links.push(Link {
                ends: [a, z],
                gain: i64::from(b.weight) * i64::from(ka.min(kz)),
                divisor: i64::from(ca * cz) * 256 * 64 * 255 * i64::from(length),
            });
        }
        Ok(Self {
            bodies,
            bonds,
            links,
            energy,
        })
    }

    fn sample(&self, i: usize) -> Reading {
        let capacity = self.bodies[i].properties().0;
        let energy = self.energy[i];
        Reading {
            energy,
            capacity,
            temperature: (energy / capacity) as u16,
        }
    }

    /// Compute every signed transfer from the same state, then apply once per site.
    /// The sum of incident weights is at most 128/256 and all capacities are >= 1.
    pub(super) fn exchange(&self, tree: &mut Olive) -> Option<([u32; LIMIT], i32)> {
        let state = |site: usize| {
            if site < WOOD {
                let heat = tree.strips[site / N].heat.0[site % N];
                (i64::from(heat), 1_i64)
            } else {
                let s = self.sample(site - WOOD);
                (i64::from(s.energy), i64::from(s.capacity))
            }
        };
        let mut delta = [0_i32; WOOD + LIMIT];
        for link in &self.links {
            let [a, b] = link.ends;
            let (ea, ca) = state(a);
            let (eb, cb) = state(b);
            let intact = if a < N { 255 - tree.opening[a] } else { 255 };
            let q = (ea * cb - eb * ca) * link.gain * i64::from(intact) / link.divisor;
            let q = i32::try_from(q).ok()?;
            delta[a] -= q;
            delta[b] += q;
        }
        let mut energy = self.energy;
        let mut east = 0;
        for (site, &change) in delta.iter().enumerate().filter(|(_, d)| **d != 0) {
            if site < WOOD {
                let heat = &mut tree.strips[site / N].heat.0[site % N];
                *heat = heat.checked_add_signed(i16::try_from(change).ok()?)?;
                if site / N == Axis::East as usize {
                    east += change;
                }
            } else {
                let i = site - WOOD;
                energy[i] = energy[i].checked_add_signed(change)?;
                if energy[i] > self.bodies[i].properties().0 * u32::from(u16::MAX) {
                    return None;
                }
            }
        }
        Some((energy, east))
    }
}

impl Trial {
    /// Build and validate the entire contact set before returning a live trial.
    pub fn coupled(case: Case, bodies: &[Solid], bonds: &[Bond]) -> Result<Self, ContactError> {
        let mut trial = Self::new(case);
        trial.medium = Some(Box::new(Medium::new(&trial.tree, bodies, bonds)?));
        Ok(trial)
    }

    /// A pair of passive inserts bridges two otherwise disconnected wood sites.
    /// The matched control removes only the last junction.
    pub fn bridge(material: Material, connected: bool) -> Result<Self, ContactError> {
        let bodies = [1, 2].map(|id| Solid {
            id,
            material,
            position: [if id == 1 { -10 } else { 10 }, 1200, 0],
            mass: 1,
            initial_temperature: 0,
        });
        let edges = [
            (Site::Wood(Axis::Stem, 12), Site::Solid(1)),
            (Site::Solid(1), Site::Solid(2)),
            (Site::Solid(2), Site::Wood(Axis::East, 0)),
        ]
        .map(|(a, b)| Bond { a, b, weight: 64 });
        Self::coupled(
            Case::Isolated,
            &bodies,
            &edges[..if connected { 3 } else { 2 }],
        )
    }

    /// Ordered thermal stocks followed by the crossing flux and reaction indices.
    pub fn material_record(&self) -> String {
        use std::fmt::Write;
        let mut row = format!("{},{}", self.step(), self.tree.heat());
        if let Some(m) = &self.medium {
            for energy in &m.energy[..m.bodies.len()] {
                write!(row, ",{energy}").unwrap();
            }
        }
        let b = self.budget();
        for v in [
            i64::from(b.east_flux),
            i64::from(self.east_used()),
            i64::from(self.response(Axis::Stem).flame),
            i64::from(self.response(Axis::East).flame),
            i64::from(b.input),
            i64::from(b.reaction),
            i64::from(b.cooling),
            i64::from(b.boundary),
            i64::from(b.clipped),
        ] {
            write!(row, ",{v}").unwrap();
        }
        row
    }

    pub fn solid(&self, id: u16) -> Option<Reading> {
        let m = self.medium.as_ref()?;
        let i = m.bodies.binary_search_by_key(&id, |s| s.id).ok()?;
        Some(m.sample(i))
    }

    /// Total thermal stock including all attached solids, in internal indices.
    pub fn heat(&self) -> u32 {
        self.tree.heat() + self.solid_heat()
    }

    pub(super) fn solid_heat(&self) -> u32 {
        self.medium.as_ref().map_or(0, |m| m.energy.iter().sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bark::{Backend, StepError, Tissue};
    use Site::{Solid as Id, Wood};

    fn solid(id: u16, material: Material) -> Solid {
        Solid {
            id,
            material,
            mass: 1,
            position: [0; 3],
            initial_temperature: 0,
        }
    }

    fn bond(a: Site, b: Site) -> Bond {
        Bond { a, b, weight: 64 }
    }

    #[test]
    fn canonical_graph_one_hop_per_step_and_exact_equilibrium() {
        let mut a = solid(9, Material::Steel);
        a.initial_temperature = 4000;
        let b = solid(3, Material::Soil);
        let c = solid(7, Material::Masonry);
        let mut tree = Olive::new(Tissue::default()).unwrap();
        let mut m =
            Medium::new(&tree, &[a, b, c], &[bond(Id(9), Id(3)), bond(Id(3), Id(7))]).unwrap();
        let reverse =
            Medium::new(&tree, &[b, c, a], &[bond(Id(7), Id(3)), bond(Id(3), Id(9))]).unwrap();
        assert_eq!(m, reverse);
        m.energy = m.exchange(&mut tree).unwrap().0;
        assert_eq!(&m.energy[..3], &[125, 0, 3875]);
        m.energy = m.exchange(&mut tree).unwrap().0;
        // At step two the second transfer is 125 / (4 * 32), rounded down.
        assert_eq!(&m.energy[..3], &[245, 0, 3755]);
        m.energy = m.exchange(&mut tree).unwrap().0;
        assert_eq!(&m.energy[..3], &[359, 1, 3640]);
        assert_eq!(m.energy.iter().sum::<u32>(), 4000);
        m.energy[..3].copy_from_slice(&[4000, 3000, 1000]);
        assert_eq!(m.exchange(&mut tree).unwrap().0, m.energy);
        assert_eq!(tree.heat(), 0);
    }

    #[test]
    fn opening_severs_only_its_attachment_and_distance_weakens_flux() {
        let mut tree = Olive::new(Tissue::default()).unwrap();
        tree.strips[0].heat.0[6] = u16::MAX;
        let mut a = solid(1, Material::Steel);
        a.position = [0, 600, 0];
        let mut b = solid(2, Material::Steel);
        b.position = [0, 600, 200];
        let bonds = [
            bond(Wood(Axis::Stem, 6), Id(1)),
            bond(Wood(Axis::Stem, 6), Id(2)),
        ];
        let m = Medium::new(&tree, &[a, b], &bonds).unwrap();
        let mut broken = tree.clone();
        broken.opening[6] = 255;
        assert_eq!(m.exchange(&mut broken).unwrap().0[..2], [0, 0]);
        assert_eq!(broken.heat(), 65535);
        let e = m.exchange(&mut tree).unwrap().0;
        assert_eq!(e[..2], [16383, 8191]);
        assert_eq!(tree.heat() + e[0] + e[1], 65535);
        a.initial_temperature = u16::MAX;
        b.initial_temperature = u16::MAX;
        b.position = a.position;
        tree.strips[0].heat.0[6] = 0;
        let m = Medium::new(&tree, &[a, b], &bonds).unwrap();
        let e = m.exchange(&mut tree).unwrap().0;
        assert_eq!(tree.heat(), 32766);
        assert_eq!(tree.heat() + e[0] + e[1], 2 * 65535);
    }

    #[test]
    fn topology_and_out_of_sequence_commands_fail_closed() {
        use crate::impact::Material::Steel;
        use ContactError::*;
        let one = solid(1, Steel);
        let two = solid(2, Steel);
        let three = solid(3, Steel);
        let check = |s: &[Solid], b: &[Bond]| Trial::coupled(Case::Isolated, s, b).unwrap_err();
        let join = bond(Id(1), Id(2));
        let stem = Wood(Axis::Stem, 6);
        assert_eq!(check(&[], &[]), Size);
        assert_eq!(check(&[one; LIMIT + 1], &[]), Size);
        assert_eq!(check(&[one, two], &[join; MAX_LINKS + 1]), Size);
        assert_eq!(
            check(&[solid(1, crate::impact::Material::Wood)], &[]),
            Material
        );
        for mass in [0, 17] {
            assert_eq!(check(&[Solid { mass, ..one }], &[]), Mass);
        }
        assert_eq!(check(&[one, one], &[]), DuplicateId);
        assert_eq!(check(&[one], &[join]), MissingSite);
        assert_eq!(
            check(&[one], &[bond(Wood(Axis::East, 32), Id(1))]),
            MissingSite
        );
        assert_eq!(check(&[one], &[bond(Id(1), Id(1))]), InvalidPair);
        assert_eq!(
            check(&[one], &[bond(stem, Wood(Axis::Root, 0))]),
            InvalidPair
        );
        assert_eq!(
            check(&[one, two], &[join, bond(Id(2), Id(1))]),
            DuplicatePair
        );
        for weight in [0, 65] {
            assert_eq!(check(&[one, two], &[Bond { weight, ..join }]), Weight);
        }
        assert_eq!(
            check(
                &[one, two, three],
                &[bond(stem, Id(1)), bond(stem, Id(2)), bond(stem, Id(3))]
            ),
            Overloaded
        );
        let mut trial = Trial::bridge(Steel, true).unwrap();
        assert_eq!(trial.solid(9), None);
        let before = trial.clone();
        for step in [0, 2, u32::MAX] {
            assert_eq!(
                trial.advance_at(step, Backend::Portable),
                Err(StepError::Clock)
            );
            assert_eq!(trial, before);
        }
    }

    #[test]
    fn two_site_refinement_reduces_the_gap_error_at_fixed_duration() {
        // With unit capacities the continuous difference is 60000 * exp(-1/2).
        let mut a = solid(1, Material::Steel);
        a.initial_temperature = 60000;
        let b = solid(2, Material::Steel);
        let mut tree = Olive::new(Tissue::default()).unwrap();
        let mut error = u32::MAX;
        for n in [1, 2, 4, 8] {
            let pair = Bond {
                weight: 64 / n,
                ..bond(Id(1), Id(2))
            };
            let mut m = Medium::new(&tree, &[a, b], &[pair]).unwrap();
            for _ in 0..n {
                m.energy = m.exchange(&mut tree).unwrap().0;
                assert_eq!(m.energy[0] + m.energy[1], 60000);
            }
            let gap = m.energy[0] - m.energy[1];
            assert!(gap.abs_diff(36392) < error);
            error = gap.abs_diff(36392);
        }
        assert!(error < 650);
    }

    #[test]
    fn full_graph_handles_hot_and_cold_extremes_and_nonzero_initial_stock() {
        let bodies: Vec<_> = (0..32_u16)
            .map(|id| Solid {
                id,
                material: if id.is_multiple_of(2) {
                    Material::Soil
                } else {
                    Material::Steel
                },
                position: [
                    if id.is_multiple_of(2) {
                        i16::MIN
                    } else {
                        i16::MAX
                    },
                    0,
                    0,
                ],
                mass: 16,
                initial_temperature: if id.is_multiple_of(2) { u16::MAX } else { 0 },
            })
            .collect();
        let bonds: Vec<_> = (0..32_u16)
            .flat_map(|i| {
                [1, 3].map(move |d| Bond {
                    a: Id(i),
                    b: Id((i + d) % 32),
                    weight: 32,
                })
            })
            .collect();
        let mut t = Trial::coupled(Case::Split, &bodies, &bonds).unwrap();
        let initial = 16 * 64 * 65535;
        assert_eq!(t.solid_heat(), initial);
        let ledger = t.advance_at(1, Backend::Portable).unwrap();
        assert!(ledger.closes(initial, t.heat()));
        assert_eq!(t.solid_heat(), initial);
        assert!(t.solid(1).unwrap().energy > 0);
        let mut saved = t.clone();
        let bytes = t.checkpoint().unwrap();
        assert_eq!(bytes.len(), 2995);
        saved.advance_at(2, Backend::Native).unwrap();
        saved.restore(&bytes, Backend::Native).unwrap();
        assert_eq!(t, saved);
    }

    #[test]
    fn four_materials_share_exact_budgets_across_native_and_portable_paths() {
        for material in [
            Material::Steel,
            Material::Glass,
            Material::Masonry,
            Material::Soil,
        ] {
            let mut active = Trial::bridge(material, true).unwrap();
            let mut isolated = Trial::bridge(material, false).unwrap();
            let mut portable = active.clone();
            let mut flow = None;
            let mut ignition = None;
            for step in 1..=360 {
                let b = active.advance_at(step, Backend::Native).unwrap();
                portable.advance_at(step, Backend::Portable).unwrap();
                assert_eq!(active, portable);
                let d = isolated.advance_at(step, Backend::Portable).unwrap();
                assert_eq!(d.input, b.input);
                assert_eq!(d.east_flux, 0);
                assert_eq!(isolated.east_used(), 0);
                assert_eq!(isolated.response(Axis::East).flame, 0);
                if b.east_flux > 0 {
                    flow.get_or_insert(step);
                }
                if active.response(Axis::East).flame > 0 {
                    ignition.get_or_insert(step);
                }
            }
            assert!(flow.unwrap() >= 3);
            if material == Material::Steel {
                assert_eq!(ignition, Some(66));
            } else {
                assert_eq!(ignition, None);
            }
        }
    }
}
