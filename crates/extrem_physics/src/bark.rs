//! Reduced visual model for a narrow lightning scar, ordered from root to crown.
//! All quantities are integer indices, not SI units. One update is one 30 Hz gas tick.
//! Shooting a flash does not directly set fire, char, fuel consumption or smoke.
pub use extrem_kernels::Backend;
use extrem_kernels::{Line, N};

mod olive;
pub use olive::{Axis, Balance, Olive};
pub use olive::{
    Bond, Case, ContactError, Contacts, Reading, ResumeError, Site, Solid, StepError, Trial,
};

pub const CONTACT: usize = 21;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tissue {
    /// Initial moisture outside any cavity. Zero is dry.
    pub moisture: u8,
    /// Optional locally decayed wood (centre and one neighbour on each side).
    pub cavity: Option<u8>,
}
impl Default for Tissue {
    fn default() -> Self {
        Self {
            moisture: 186,
            cavity: None,
        }
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Response {
    pub flame: u8,
    pub smoke: u8,
    pub vapour: u8,
    pub source: u8,
    /// Spatial extent is independent of the contact scar.
    pub charred: [u8; N],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bark {
    heat: Line,
    water: Line,
    fuel: Line,
    gas: Line,
    cavity: u32,
    struck: bool,
    response: Response,
}

impl Bark {
    pub fn new(tissue: Tissue) -> Option<Self> {
        if tissue.cavity.is_some_and(|c| usize::from(c) >= N) {
            return None;
        }
        let mut water = Line([u16::from(tissue.moisture) * 257; N]);
        let mut cavity = 0;
        if let Some(i) = tissue.cavity {
            for (j, m) in water.0.iter_mut().enumerate() {
                if j.abs_diff(usize::from(i)) <= 1 {
                    cavity |= 1u32 << j;
                    *m /= 24;
                }
            }
        }
        Some(Self {
            heat: Line::default(),
            water,
            fuel: Line([u16::MAX; N]),
            gas: Line::default(),
            cavity,
            struck: false,
            response: Response {
                source: CONTACT as u8,
                ..Default::default()
            },
        })
    }
    pub fn struck(&self) -> bool {
        self.struck
    }
    pub fn response(&self) -> &Response {
        &self.response
    }
    /// Mechanical scarring is persistent. Extra heating is a scenario input
    /// independent of the visual return strokes. A repeat strike preserves damage.
    pub fn strike(&mut self, continuing: u8) {
        self.deposit(continuing);
    }

    fn deposit(&mut self, continuing: u8) -> Balance {
        let mut budget = Balance::default();
        self.struck = true;
        for i in 0..=CONTACT {
            let contact = match CONTACT - i {
                0 => 12500,
                1 => 5900,
                _ => 1150,
            };
            let local = if self.cavity & (1 << i) != 0 {
                180
            } else if i == CONTACT {
                94
            } else {
                21
            };
            let dose = contact + local * u16::from(continuing);
            let h = &mut self.heat.0[i];
            budget.input += u32::from(dose);
            budget.clipped += u32::from(dose.saturating_sub(u16::MAX - *h));
            *h = h.saturating_add(dose);
        }
        budget
    }

    /// Rain enters from outside. Drying consumes heat before fuel can react.
    /// Heat is exchanged from an immutable previous row, including across SIMD lanes.
    pub fn tick(&mut self, rain: u8, wind: u8, submerged: bool, backend: Backend) {
        if !self.struck {
            return;
        }
        self.advance(rain, wind, submerged, 255, backend);
    }

    fn advance(
        &mut self,
        rain: u8,
        wind: u8,
        submerged: bool,
        oxygen: u8,
        backend: Backend,
    ) -> Balance {
        let mut budget = Balance::default();
        let mut add = Line::default();
        let mut loss = Line::default();
        let mut out = Response {
            source: self.response.source,
            ..Default::default()
        };
        let mut peak = 0u32;
        for i in 0..N {
            let sheltered = self.cavity & (1 << i) != 0;
            let h = self.heat.0[i];
            let wet = &mut self.water.0[i];
            let fuel = &mut self.fuel.0[i];
            let gas = &mut self.gas.0[i];
            if submerged {
                budget.water_in += u32::from(u16::MAX - *wet);
                *wet = u16::MAX;
                *gas = 0;
                loss.0[i] = u16::MAX;
            } else {
                let shower = u16::from(rain) * if sheltered { 2 } else { 7 };
                budget.water_in += u32::from(shower.min(u16::MAX - *wet));
                *wet = wet.saturating_add(shower);
                let evap = (*wet).min(h / 66);
                budget.evaporated += u32::from(evap);
                *wet -= evap;
                out.vapour = out.vapour.max((evap / 4).min(255) as u8);
                loss.0[i] = h / 100 + 85 + u16::from(wind) / 3 + evap * 4 + shower;
                let active = *wet < 14500 && h > 10500 && *fuel > 0;
                let pyro = if active { (h - 10500) / 110 } else { 0 };
                *gas = gas.saturating_sub(*gas / 25 + 2).saturating_add(pyro);
                let lit = active && oxygen >= 96 && *gas > 5100 && h > 23000 && *wet < 6500;
                let burn = if !active {
                    0
                } else if lit {
                    210 + pyro / 2
                } else {
                    12 + pyro / 7
                };
                let used = (*fuel).min((u32::from(burn) * u32::from(oxygen) / 255) as u16);
                budget.consumed += u32::from(used);
                *fuel -= used;
                if used != 0 {
                    let convection = if lit {
                        used * (1 + u16::from(wind) / 96)
                    } else {
                        0
                    };
                    if i + 1 < N {
                        add.0[i + 1] = convection;
                    } else {
                        budget.boundary += u32::from(convection);
                    }
                    budget.reaction += u32::from(used) * if lit { 5 } else { 15 };
                    add.0[i] += if lit {
                        used * 5 - convection
                    } else {
                        used * 15
                    };
                    let smoke = (used * 2).min(255) as u8;
                    let light = if lit { (used / 2).min(255) as u8 } else { 0 };
                    out.flame = out.flame.max(light);
                    out.smoke = out.smoke.max(smoke);
                    let score = u32::from(used) * 65536 + u32::from(h);
                    if score > peak {
                        peak = score;
                        out.source = i as u8;
                    }
                }
            }
            out.charred[i] = ((u16::MAX - *fuel) >> 8) as u8;
        }
        // Account for both clamps separately. Integer face residues stay at the source.
        let old = &self.heat.0;
        budget.boundary += u32::from(old[0] / 64 + old[N - 1] / 64);
        let next = backend.transport(&self.heat, &add, &loss);
        for (i, &h) in old.iter().enumerate() {
            let left = if i == 0 { 0 } else { old[i - 1] / 64 };
            let right = old.get(i + 1).copied().unwrap_or(0) / 64;
            let mixed = h - 2 * (h / 64) + left + right;
            let supplied = mixed.saturating_add(add.0[i]);
            budget.clipped += u32::from(add.0[i].saturating_sub(u16::MAX - mixed));
            budget.cooling += u32::from(loss.0[i].min(supplied));
        }
        self.heat = next;
        self.response = out;
        budget
    }

    /// Fixed byte order, versioned and independent of padding, host ABI and address.
    pub fn snapshot(&self) -> [u8; 302] {
        let mut out = [0; 302];
        out[0..4].copy_from_slice(b"BRK1");
        out[4..8].copy_from_slice(&self.cavity.to_le_bytes());
        out[8] = u8::from(self.struck);
        out[9] = N as u8;
        for (dst, cell) in out[10..266].chunks_exact_mut(2).zip(
            [&self.heat, &self.water, &self.fuel, &self.gas]
                .into_iter()
                .flat_map(|x| x.0.iter()),
        ) {
            dst.copy_from_slice(&cell.to_le_bytes());
        }
        let r = &self.response;
        out[266..270].copy_from_slice(&[r.flame, r.smoke, r.vapour, r.source]);
        out[270..].copy_from_slice(&r.charred);
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn dry() -> Bark {
        Bark::new(Tissue {
            moisture: 156,
            cavity: Some(8),
        })
        .unwrap()
    }
    #[test]
    fn moist_tree_scar_without_fire() {
        let mut b = Bark::new(Tissue::default()).unwrap();
        b.strike(0);
        assert!(b.struck());
        let mut vapour = 0;
        for _ in 0..360 {
            b.tick(85, 31, false, Backend::Native);
            let r = b.response();
            assert_eq!((r.flame, r.smoke, r.charred), (0, 0, [0; N]));
            vapour += u32::from(r.vapour);
        }
        assert!(vapour > 0);
        assert_eq!(b.heat, Line::default());
    }
    #[test]
    fn prolonged_discharge_requires_suitable_tissue() {
        let mut b = Bark::new(Tissue::default()).unwrap();
        b.strike(240);
        let mut c = dry();
        c.strike(0);
        for _ in 0..200 {
            for t in [&mut b, &mut c] {
                t.tick(0, 40, false, Backend::Native);
                assert_eq!(t.response.flame, 0);
            }
        }
        assert!(
            Bark::new(Tissue {
                moisture: 0,
                cavity: Some(32)
            })
            .is_none()
        );
    }
    #[test]
    fn local_smoulder_then_flame_then_rain() {
        let mut b = dry();
        b.strike(250);
        let mut smoke = None;
        let mut flame = None;
        for i in 0..120 {
            b.tick(0, 40, false, Backend::Native);
            let r = b.response();
            if r.smoke > 0 {
                smoke.get_or_insert(i);
            }
            if r.flame > 0 {
                flame.get_or_insert(i);
                assert!((7..=9).contains(&r.source));
            }
            assert_eq!(r.charred[CONTACT..], [0; N - CONTACT]);
        }
        assert!(smoke.unwrap() < flame.unwrap());
        assert_ne!(b.response.flame, 0);
        let before = b.response.charred;
        let mut control = b.clone();
        for _ in 0..42 {
            b.tick(255, 60, false, Backend::Native);
            control.tick(0, 60, false, Backend::Native);
        }
        assert_ne!(control.response.flame, 0);
        assert_eq!((b.response.flame, b.response.smoke), (0, 0));
        assert!(b.response.charred.iter().zip(before).all(|(&x, y)| x >= y));
        b.strike(255);
        b.tick(0, 0, true, Backend::Native);
        assert_eq!(b.heat, Line::default());
        assert!(b.response.charred[8] > 0);
    }
    #[test]
    fn replay_every_tick() {
        let mut a = dry();
        let mut b = a.clone();
        for i in 0..800 {
            if i % 173 == 0 {
                a.strike(240);
                b.strike(240);
            }
            let rain = if i < 240 { 0 } else { (i * 53) as u8 };
            a.tick(rain, i as u8, false, Backend::Native);
            b.tick(rain, i as u8, false, Backend::Portable);
            assert_eq!(a.snapshot(), b.snapshot());
        }
    }
}
