//! Connected wood strips. Only the stem receives lightning. Positions are local
//! integer coordinates (height = 3100). Proximity never introduces a contact.
use super::{Backend, Bark, N, Response, Tissue};

mod contacts;
mod trial;
pub use contacts::Contacts;
pub use trial::{Bond, Case, ContactError, Reading, ResumeError, Site, Solid, StepError, Trial};

const COUNT: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Axis {
    Stem,
    East,
    West,
    Root,
    Litter,
    Pocket,
}
use Axis::*;

const AXES: [Axis; COUNT] = [Stem, East, West, Root, Litter, Pocket];

/// Heat indices per operation. Internal transfers cancel exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    pub input: u32,
    pub reaction: u32,
    pub cooling: u32,
    pub boundary: u32,
    pub clipped: u32,
    pub water_in: u32,
    pub evaporated: u32,
    pub consumed: u32,
    /// Signed net transfer into the east strip on the explicit contact path.
    pub east_flux: i32,
}

impl Balance {
    pub fn closes(self, before: u32, after: u32) -> bool {
        u64::from(before) + u64::from(self.input) + u64::from(self.reaction)
            == u64::from(after)
                + u64::from(self.cooling)
                + u64::from(self.boundary)
                + u64::from(self.clipped)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Olive {
    strips: [Bark; COUNT],
    pocket: Option<u8>,
    oxygen: [u8; COUNT],
    target: [u8; N],
    opening: [u8; N],
    source: Axis,
}

impl Olive {
    pub fn new(tissue: Tissue) -> Option<Self> {
        let stem = Bark::new(tissue)?;
        let wood = Bark::new(Tissue {
            cavity: None,
            ..tissue
        })?;
        let mut strips = std::array::from_fn(|_| wood.clone());
        strips[Stem as usize] = stem;
        let inside = &mut strips[Pocket as usize];
        if tissue.cavity.is_some() {
            inside.cavity = u32::MAX;
            inside.water.0.fill(u16::from(tissue.moisture) * 257 / 24);
        } else {
            inside.fuel.0.fill(0);
            inside.water.0.fill(0);
        }
        let mut oxygen = [255; COUNT];
        oxygen[Pocket as usize] = 72;
        oxygen[Root as usize] = 24;
        Some(Self {
            strips,
            pocket: tissue.cavity,
            oxygen,
            target: [0; N],
            opening: [0; N],
            source: Stem,
        })
    }

    pub fn position(&self, axis: Axis, index: usize) -> Option<[i32; 3]> {
        if index >= N {
            return None;
        }
        let i = index as i32;
        Some(match axis {
            Stem => [0, 100 * i, 0],
            East => [32 * i, 1200 + 37 * i, 9 * i],
            West => [-28 * i, 1000 + 41 * i, -15 * i],
            Root => [9 * i, -3 * i, 19 * i],
            Litter => [45 - 19 * i, 0, 95 + 7 * i],
            Pocket => [0, 100 * i32::from(self.pocket?), 3 * i],
        })
    }

    pub fn set_oxygen(&mut self, axis: Axis, oxygen: u8) {
        self.oxygen[axis as usize] = oxygen;
    }

    pub fn struck(&self) -> bool {
        self.strips[0].struck()
    }

    pub fn opening(&self) -> &[u8; N] {
        &self.opening
    }

    pub fn response(&self) -> &Response {
        self.strips[self.source as usize].response()
    }

    pub fn stem(&self) -> &Bark {
        &self.strips[0]
    }

    pub fn source_position(&self) -> [i32; 3] {
        self.position(self.source, usize::from(self.response().source))
            .expect("dominant strip is present")
    }

    pub fn heat(&self) -> u32 {
        self.strips
            .iter()
            .flat_map(|b| b.heat.0)
            .map(u32::from)
            .sum()
    }

    pub fn water(&self) -> u32 {
        self.strips
            .iter()
            .flat_map(|b| b.water.0)
            .map(u32::from)
            .sum()
    }

    pub fn fuel(&self) -> u32 {
        self.strips
            .iter()
            .flat_map(|b| b.fuel.0)
            .map(u32::from)
            .sum()
    }

    /// The impulse describes confinement of the short pulse. Equal thermal
    /// doses can have very different mechanical outcomes. No SI calibration.
    pub fn strike(&mut self, impulse: u8, continuing: u8) -> Balance {
        let stem = &mut self.strips[0];
        for i in 1..=12 {
            let wet = stem.water.0[i] / 257;
            let load = u16::from(impulse) * wet / 255;
            let intact = stem.fuel.0[i] / 2048;
            let strength = 53 + intact + 10 * i.abs_diff(6) as u16;
            let excess = load.saturating_sub(strength);
            let gap = (excess * 4).min(255) as u8;
            self.target[i] = self.target[i].max(gap);
        }
        stem.deposit(continuing)
    }

    /// Contacts use distinct endpoints. Reading and writing them in any order
    /// gives the same answer, with no transfer through two contacts in one pass.
    fn exchange(&mut self) {
        let links = [
            (Stem, 12, East, 0, 64),
            (Stem, 10, West, 0, 64),
            (Stem, 0, Root, 0, 64),
            (Root, 5, Litter, 0, 32),
        ];
        for (a, i, b, j, divisor) in links {
            self.link(a, i, b, j, divisor);
        }
        // A pocket can share a stem site with a limb. It is a second,
        // ordered substep, after the four disjoint contacts above.
        if let Some(i) = self.pocket {
            self.link(Stem, usize::from(i), Pocket, 0, 256);
        }
    }

    fn link(&mut self, a: Axis, i: usize, b: Axis, j: usize, divisor: i32) {
        let x = self.strips[a as usize].heat.0[i];
        let y = self.strips[b as usize].heat.0[j];
        let flux = (i32::from(x) - i32::from(y)) / divisor;
        self.strips[a as usize].heat.0[i] = (i32::from(x) - flux) as u16;
        self.strips[b as usize].heat.0[j] = (i32::from(y) + flux) as u16;
    }

    pub fn tick(&mut self, rain: u8, wind: u8, submerged: bool, backend: Backend) -> Balance {
        self.advance(rain, wind, submerged, backend, None)
    }

    fn advance(
        &mut self,
        rain: u8,
        wind: u8,
        submerged: bool,
        backend: Backend,
        contacts: Option<&Contacts>,
    ) -> Balance {
        let mut total = Balance::default();
        if !self.struck() {
            return total;
        }
        for (width, limit) in self.opening.iter_mut().zip(self.target) {
            *width = width.saturating_add(100).min(limit);
        }
        if let Some(network) = contacts {
            total.east_flux = network.exchange(self);
        } else {
            self.exchange();
        }
        self.source = Stem;
        let mut peak = (0, 0, 0);
        for axis in AXES {
            if axis == Pocket && self.pocket.is_none() {
                continue;
            }
            let k = axis as usize;
            let b = &mut self.strips[k];
            let shower = if axis == Root { 0 } else { rain };
            let t = b.advance(shower, wind, submerged, self.oxygen[k], backend);
            total.reaction += t.reaction;
            total.cooling += t.cooling;
            total.boundary += t.boundary;
            total.clipped += t.clipped;
            total.water_in += t.water_in;
            total.evaporated += t.evaporated;
            total.consumed += t.consumed;
            let r = b.response();
            let score = (r.flame, r.smoke, r.vapour);
            if score > peak {
                self.source = axis;
                peak = score;
            }
        }
        total
    }

    /// OLV1, six BRK1 rows in Axis order. No native padding or float fields.
    pub fn snapshot(&self) -> [u8; 1888] {
        let mut bytes = [0; 1888];
        bytes[..4].copy_from_slice(b"OLV1");
        bytes[4] = self.pocket.unwrap_or(255);
        bytes[5] = self.source as u8;
        bytes[6..12].copy_from_slice(&self.oxygen);
        bytes[12..44].copy_from_slice(&self.opening);
        bytes[44..76].copy_from_slice(&self.target);
        for (dst, b) in bytes[76..].chunks_exact_mut(302).zip(&self.strips) {
            dst.copy_from_slice(&b.snapshot());
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(cavity: Option<u8>) -> Olive {
        Olive::new(Tissue {
            moisture: 156,
            cavity,
        })
        .unwrap()
    }

    #[test]
    fn identical_thermal_history_can_leave_a_scar_or_a_deep_cleft() {
        let mut a = tree(None);
        let mut b = a.clone();
        let initial = a.fuel();
        a.strike(80, 0);
        b.strike(255, 0);
        assert_eq!(a.opening(), b.opening());
        for i in 1..=360 {
            for t in [&mut a, &mut b] {
                let old = t.heat();
                let ledger = t.tick(85, 40, false, Backend::Native);
                assert!(ledger.closes(old, t.heat()));
                assert_eq!(t.fuel(), initial);
                assert_eq!((t.response().flame, t.response().smoke), (0, 0));
                assert_eq!(t.stem().response().charred, [0; N]);
            }
            assert_eq!(a.strips, b.strips);
            assert_eq!(*a.opening(), [0; N]);
            assert_eq!(b.opening()[6], (i * 100).min(255) as u8);
        }
        assert_eq!(b.heat(), 0);
        let before = *b.opening();
        b.strike(1, 0);
        b.tick(0, 0, true, Backend::Native);
        assert_eq!(before, *b.opening());
        assert_eq!((b.heat(), b.fuel()), (0, initial));
    }

    #[test]
    fn pressure_depends_on_local_water_and_residual_strength() {
        let mut t = tree(Some(8));
        t.strike(255, 0);
        assert!(t.target[6] > 0);
        assert_eq!(t.target[8], 0);
        let mut u = tree(None);
        u.strike(120, 0);
        assert_eq!(u.target[6], 0);
        u.strips[0].fuel.0[6] = 0;
        u.strike(120, 0);
        assert!(u.target[6] > 0);
    }

    #[test]
    fn dry_pocket_needs_heat_and_air_then_rain_extinguishes_it() {
        let mut t = tree(Some(8));
        let mut cold = t.clone();
        let mut sealed = t.clone();
        sealed.set_oxygen(Stem, 0);
        cold.strike(80, 0);
        sealed.strike(80, 250);
        t.strike(80, 250);
        let mut smoulder = None;
        let mut flame = None;
        for i in 0..120 {
            for u in [&mut t, &mut cold, &mut sealed] {
                u.tick(0, 40, false, Backend::Portable);
            }
            assert_eq!(cold.response().flame, 0);
            assert_eq!(sealed.response().flame, 0);
            let r = t.response();
            if r.smoke > 0 && r.flame == 0 {
                smoulder.get_or_insert(i);
            }
            if r.flame > 0 {
                flame.get_or_insert(i);
            }
        }
        assert!(smoulder.unwrap() < flame.unwrap());
        assert_ne!(t.response().flame, 0);
        for _ in 0..120 {
            t.tick(255, 40, false, Backend::Portable);
        }
        assert_eq!((t.response().flame, t.response().smoke), (0, 0));
    }

    #[test]
    fn simultaneous_contacts_conserve_heat_and_never_jump_to_the_litter() {
        let mut t = tree(None);
        t.strips[0].heat.0.fill(65535);
        let h = t.heat();
        t.exchange();
        assert_eq!(t.heat(), h);
        for axis in [East, West, Root] {
            assert_eq!(t.strips[axis as usize].heat.0[0], 1023);
        }
        for axis in [Pocket, Litter] {
            assert_eq!(t.strips[axis as usize].heat.0, [0; N]);
        }
        assert_eq!(t.position(Pocket, 0), None);
        assert_eq!(t.position(Stem, N), None);
        t.strips[Root as usize].heat.0[5] = 6400;
        t.exchange();
        assert_eq!(t.strips[Litter as usize].heat.0[0], 200);
        t.exchange();
        assert_eq!(t.heat(), h + 6400);
    }

    #[test]
    fn heat_can_start_smouldering_across_a_branch_junction() {
        let mut t = Olive::new(Tissue {
            moisture: 0,
            cavity: None,
        })
        .unwrap();
        // Artificial boundary source at site 12, no direct deposit on a branch.
        t.strips[0].struck = true;
        t.set_oxygen(Stem, 0);
        let mut detached = t.clone();
        let mut reacted = false;
        for _ in 0..180 {
            t.strips[0].heat.0[12] = u16::MAX;
            let h = t.heat();
            let b = t.tick(0, 0, false, Backend::Native);
            assert!(b.closes(h, t.heat()));
            reacted |= t.strips[East as usize].response().smoke != 0;
            // Keep the isolated control on its own strip, with identical weather.
            detached.strips[East as usize].advance(0, 0, false, 255, Backend::Portable);
        }
        assert!(reacted);
        assert_eq!(detached.strips[East as usize].fuel.0, [u16::MAX; N]);
        assert_eq!(t.strips[Litter as usize].heat.0, [0; N]);
    }

    #[test]
    fn exhausted_cells_and_repeated_overloads_balance_on_both_paths() {
        let mut a = tree(Some(10));
        a.strips[0].fuel.0.fill(0);
        let mut b = a.clone();
        let mut clipped = 0;
        for i in 0..480 {
            for (tree, backend) in [(&mut a, Backend::Native), (&mut b, Backend::Portable)] {
                let fuel = tree.fuel();
                if i % 11 <= 2 {
                    let before = tree.heat();
                    let t = tree.strike(i as u8, 255);
                    assert!(t.closes(before, tree.heat()));
                    clipped += t.clipped;
                }
                let h = tree.heat();
                let t = tree.tick((i * 37) as u8, i as u8, i % 97 == 90, backend);
                assert!(t.closes(h, tree.heat()), "tick {i}");
                assert!(tree.fuel() <= fuel);
                assert_eq!(tree.stem().response().flame, 0);
            }
            assert_eq!(a.snapshot(), b.snapshot(), "tick {i}");
        }
        assert!(clipped > 0);
    }
}
