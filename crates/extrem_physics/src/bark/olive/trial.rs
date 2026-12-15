//! Fixed 30 Hz inputs shared between the scene and the numerical replay.
mod checkpoint;
mod materials;
use super::Axis::*;
use super::{Axis, Backend, Balance, Bark, Contacts, Olive, Response, Tissue};
pub use checkpoint::ResumeError;
use materials::Medium;
pub use materials::{Bond, ContactError, Reading, Site, Solid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepError {
    Clock,
    Contacts,
    Transfer,
    Heat,
    Water,
    Fuel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Split,
    Local,
    Spread,
    Isolated,
}

impl Case {
    pub const ALL: [Self; 4] = [Self::Split, Self::Local, Self::Spread, Self::Isolated];

    pub fn name(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::Local => "local",
            Self::Spread => "spread",
            Self::Isolated => "isolated",
        }
    }

    pub fn rain(self, step: u32) -> u8 {
        if self == Self::Local && step > 90 {
            255
        } else {
            0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    case: Case,
    tree: Olive,
    network: Contacts,
    medium: Option<Box<Medium>>,
    elapsed: u32,
    pulse: Balance,
    budget: Balance,
}

impl Trial {
    /// The impact is identical thermally. Only confinement and subsequent
    /// input, weather and the east junction can differ between these cases.
    pub fn new(case: Case) -> Self {
        let mut tree = Olive::new(Tissue {
            moisture: 156,
            cavity: Some(12),
        })
        .unwrap();
        tree.strips[East as usize] = Bark::new(Tissue {
            moisture: 6,
            cavity: None,
        })
        .unwrap();
        let links = [(West, 4), (Root, 4), (Litter, 8), (Pocket, 1), (East, 32)];
        let connected = matches!(case, Case::Split | Case::Spread);
        let network = Contacts::new(&tree, &links[..if connected { 5 } else { 4 }]).unwrap();
        let pulse = tree.strike(if case == Case::Split { 255 } else { 80 }, 0);
        assert!(pulse.closes(0, tree.heat()));
        Self {
            case,
            tree,
            network,
            medium: None,
            elapsed: 0,
            pulse,
            budget: Balance::default(),
        }
    }

    pub fn tree(&self) -> &Olive {
        &self.tree
    }

    pub fn step(&self) -> u32 {
        self.elapsed
    }

    pub fn response(&self, axis: Axis) -> &Response {
        self.tree.strips[axis as usize].response()
    }

    pub fn budget(&self) -> Balance {
        self.budget
    }

    pub fn east_used(&self) -> u32 {
        self.tree.strips[East as usize]
            .fuel
            .0
            .iter()
            .map(|&x| u32::from(u16::MAX - x))
            .sum()
    }

    /// Validate the candidate state before publishing it. The first ledger
    /// includes the pulse, so its opening heat is zero.
    pub fn advance(&mut self, backend: Backend) -> bool {
        self.elapsed
            .checked_add(1)
            .is_some_and(|step| self.advance_at(step, backend).is_ok())
    }

    /// Require exactly the next material step. On any failure leave all stocks intact.
    pub fn advance_at(&mut self, step: u32, backend: Backend) -> Result<Balance, StepError> {
        if self.elapsed.checked_add(1) != Some(step) {
            return Err(StepError::Clock);
        }
        let mut next = self.tree.clone();
        let mut dose = if step == 1 {
            self.pulse
        } else {
            Balance::default()
        };
        let before = if step == 1 {
            self.solid_heat()
        } else {
            self.heat()
        };
        if self.case != Case::Split && step <= 80 {
            let source = &mut next.strips[Stem as usize].heat.0[12];
            dose.input += 6000;
            dose.clipped += u32::from(6000_u16.saturating_sub(u16::MAX - *source));
            *source = source.saturating_add(6000);
        }
        let rain = self.case.rain(step);
        let Some(mut ledger) = self.network.step(&mut next, rain, 20, false, backend) else {
            return Err(StepError::Contacts);
        };
        ledger.input += dose.input;
        ledger.clipped += dose.clipped;
        let mut external = 0;
        let mut candidate = None;
        if let Some(m) = &self.medium {
            let Some((energy, east)) = m.exchange(&mut next) else {
                return Err(StepError::Transfer);
            };
            external = energy.iter().sum::<u32>();
            ledger.east_flux += east;
            candidate = Some(energy);
        }
        if !ledger.closes(before, next.heat() + external) {
            return Err(StepError::Heat);
        }
        if self.tree.water() + ledger.water_in != next.water() + ledger.evaporated {
            return Err(StepError::Water);
        }
        if self.tree.fuel() != next.fuel() + ledger.consumed {
            return Err(StepError::Fuel);
        }
        if let (Some(m), Some(energy)) = (&mut self.medium, candidate) {
            m.energy = energy;
        }
        self.elapsed = step;
        self.tree = next;
        self.budget = ledger;
        Ok(ledger)
    }

    /// Exact emitted values shared by numerical and visual consumers.
    pub fn record(&self) -> String {
        let b = self.budget;
        let r = self.tree.response();
        let columns = [
            i64::from(self.elapsed),
            i64::from(self.case.rain(self.elapsed)),
            i64::from(self.tree.opening()[6]),
            i64::from(self.heat()),
            i64::from(self.tree.water()),
            i64::from(self.tree.fuel()),
            i64::from(b.input),
            i64::from(b.reaction),
            i64::from(b.cooling),
            i64::from(b.boundary),
            i64::from(b.clipped),
            i64::from(b.water_in),
            i64::from(b.evaporated),
            i64::from(b.consumed),
            i64::from(b.east_flux),
            i64::from(self.east_used()),
            i64::from(self.response(Stem).flame),
            i64::from(self.response(East).flame),
            i64::from(r.smoke),
            i64::from(r.vapour),
            i64::from(r.flame),
        ];
        let mut row = if self.medium.is_some() {
            format!("coupled-{}", self.case.name())
        } else {
            self.case.name().to_owned()
        };
        for value in columns {
            use std::fmt::Write;
            write!(row, ",{value}").unwrap();
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_fracture_local_quench_and_contact_ignition() {
        let mut trials = Case::ALL.map(Trial::new);
        let mut stem = None;
        let mut east = None;
        let mut transfer = None;
        let mut local = false;
        for step in 1..=360 {
            for t in &mut trials {
                let mut other = t.clone();
                assert!(t.advance(Backend::Portable));
                assert!(other.advance(Backend::Native));
                assert_eq!(t, &other);
            }
            let [split, cooled, spread, isolated] = &trials;
            assert_eq!(split.tree.response().flame, 0);
            assert_eq!(split.budget.consumed, 0);
            if step >= 3 {
                assert_eq!(split.tree.opening()[6], 255);
            }
            assert_eq!(cooled.east_used(), 0);
            assert_eq!(isolated.east_used(), 0);
            assert_eq!(isolated.budget.east_flux, 0);
            assert_eq!(spread.budget.input, isolated.budget.input);
            if step <= 90 {
                assert_eq!(cooled.tree, isolated.tree);
            }
            local |= cooled.response(Stem).flame > 0;
            if spread.budget.east_flux > 0 {
                transfer.get_or_insert(step);
            }
            if spread.response(Stem).flame > 0 {
                stem.get_or_insert(step);
            }
            if spread.response(East).flame > 0 {
                east.get_or_insert(step);
            }
            if step == 192 {
                assert!(local);
                assert_eq!(cooled.tree.response().flame, 0);
                assert_eq!(cooled.tree.response().smoke, 0);
                assert!(spread.east_used() > 0);
                assert!(transfer.unwrap() < east.unwrap());
                assert!(stem.unwrap() < east.unwrap());
            }
        }
    }
}
