//! Reduced, dimensionless visual models. This is not a hazard estimator.
use extrem_math::Vec3;
const W: usize = 36;
const H: usize = 52;
const PLANE: usize = W * H;
const N: usize = W * PLANE;
#[derive(Clone, Copy)]
struct Cell {
    heat: f32,
    fuel: f32,
    oxygen: f32,
    rate: f32,
}
const AIR: Cell = Cell {
    heat: 0.,
    fuel: 0.,
    oxygen: 1.,
    rate: 0.,
};
#[derive(Clone)]
pub struct Gas {
    cells: Vec<Cell>,
    next: Vec<Cell>,
    wood: Vec<f32>,
    rgba: Vec<u8>,
}
impl Default for Gas {
    fn default() -> Self {
        Self {
            cells: vec![AIR; N],
            next: vec![AIR; N],
            wood: vec![0.; N],
            rgba: vec![0; 4 * N],
        }
    }
}
fn exchange(gas: &mut f32, wood: &mut f32) {
    let flux = (*wood - *gas) * 0.10718;
    *gas += flux;
    *wood -= flux * 0.25;
}
impl Gas {
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
    pub fn clear(&mut self) {
        self.cells.fill(AIR);
        self.next.fill(AIR);
        self.wood.fill(0.);
        self.rgba.fill(0);
    }
    /// One 1/30 s update. Fixed ambient halo supplies oxygen.
    /// Source height is relative to the local combustion volume.
    pub fn step(&mut self, wind: Vec3, power: f32, rain: f32, source_height: f32) {
        if !wind.is_finite()
            || [power, rain, source_height]
                .iter()
                .any(|q| !(0.0..=1.).contains(q))
        {
            return;
        }
        // Twice the spatial frequency uses two transport steps per 30 Hz tick.
        // Split the chemical source and cooling terms over those same steps.
        for _ in 0..2 {
            self.substep(wind, power, rain, source_height);
        }
    }
    fn substep(&mut self, wind: Vec3, power: f32, rain: f32, source_height: f32) {
        let wx = wind.x.clamp(-8., 8.) * 0.021;
        let wz = wind.z.clamp(-8., 8.) * 0.021;
        let level = 2.5 + source_height * 40.;
        let retention = (0.966 - 0.16 * rain).sqrt();
        let solid_retention = (0.995 - 0.09 * rain).sqrt();
        for z in 1..W - 1 {
            for y in 1..H - 1 {
                for x in 1..W - 1 {
                    let i = x + W * y + PLANE * z;
                    let old = self.cells[i];
                    let up = 0.11 + 0.29 * old.heat;
                    // Tangential drift along the heat front. Cap both components
                    // so all seven weights are nonnegative even in strong winds.
                    let wx = (wx
                        + 0.072 * (self.cells[i + PLANE].heat - self.cells[i - PLANE].heat))
                        .clamp(-0.19, 0.19);
                    let wz = (wz - 0.072 * (self.cells[i + 1].heat - self.cells[i - 1].heat))
                        .clamp(-0.19, 0.19);
                    // Convex first-order upwind stencil plus symmetric diffusion.
                    let d = 0.032;
                    let mut a = Cell {
                        heat: 0.,
                        fuel: 0.,
                        oxygen: 0.,
                        rate: 0.,
                    };
                    for (j, w) in [
                        (i, 1. - 6. * d - wx.abs() - wz.abs() - up),
                        (i - 1, d + wx.max(0.)),
                        (i + 1, d + (-wx).max(0.)),
                        (i - W, d + up),
                        (i + W, d),
                        (i - PLANE, d + wz.max(0.)),
                        (i + PLANE, d + (-wz).max(0.)),
                    ] {
                        let b = self.cells[j];
                        a.heat += w * b.heat;
                        a.fuel += w * b.fuel;
                        a.oxygen += w * b.oxygen;
                    }
                    let dx = x as f32 - 17.5;
                    let dz = z as f32 - 17.5;
                    let solid = &mut self.wood[i];
                    if dx * dx + dz * dz < 40. + source_height * 68.
                        && (y as f32 - level).abs() < 3.2
                    {
                        *solid += 0.09446 * power * (1. - *solid);
                        exchange(&mut a.heat, solid);
                        a.fuel += (1. - a.fuel) * 0.15147 * power * *solid;
                    }
                    *solid *= solid_retention;
                    let ignition = ((a.heat - 0.035) * 5.).clamp(0., 1.);
                    a.rate = a.fuel.min(a.oxygen) * 0.46148 * ignition;
                    a.fuel -= a.rate;
                    a.oxygen = (a.oxygen - a.rate).clamp(0., 1.);
                    a.heat = ((a.heat + 2.6 * a.rate) * retention).clamp(0., 1.);
                    self.next[i] = a;
                    let pixel = &mut self.rgba[i * 4..i * 4 + 4];
                    pixel.copy_from_slice(&[
                        (a.heat * 255.) as u8,
                        (a.rate * 2800.) as u8,
                        (*solid * 255.) as u8,
                        (a.fuel * 255.) as u8,
                    ]);
                }
            }
        }
        std::mem::swap(&mut self.cells, &mut self.next);
    }
}
/// Surface conductance and decaying potential, with no SI calibration.
#[derive(Clone)]
pub struct GroundPulse {
    potential: [f32; 1024],
    map: [u8; 1024],
}
impl Default for GroundPulse {
    fn default() -> Self {
        Self {
            potential: [0.; 1024],
            map: [0; 1024],
        }
    }
}
impl GroundPulse {
    pub fn bytes(&self) -> &[u8; 1024] {
        &self.map
    }
    pub fn step(&mut self, wet: &[f32; 1024], source: bool) {
        let old = self.potential;
        for z in 1..31 {
            for x in 1..31 {
                let i = x + z * 32;
                let mut v = old[i];
                for j in [i - 1, i + 1, i - 32, i + 32] {
                    let g = wet[i].min(wet[j]).clamp(0., 1.);
                    v += 0.225 * g * (old[j] - old[i]);
                }
                if source && i == 528 && wet[i] > 0. {
                    v = 1.;
                }
                self.potential[i] = v * 0.987;
                self.map[i] = (self.potential[i].sqrt() * 255.) as u8;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn high_resolution_transport_stays_finite_and_replayable() {
        let mut a = Gas::default();
        for _ in 0..12 {
            a.step(Vec3::new(8., 0., -8.), 1., 0.15, 0.2);
        }
        assert_eq!(a.rgba().len(), 36 * 52 * 36 * 4);
        assert!(a.cells.iter().all(|c| {
            [c.heat, c.oxygen, c.rate, c.fuel]
                .iter()
                .all(|x| (0.0..=1.).contains(x))
        }));
        let state = a.rgba().to_vec();
        a.clear();
        assert!(a.rgba().iter().all(|v| *v == 0));
        for _ in 0..12 {
            a.step(Vec3::new(8., 0., -8.), 1., 0.15, 0.2);
        }
        assert_eq!(state, a.rgba());
    }
    #[test]
    fn wood_exchange_balances_energy() {
        let (mut a, mut b) = (0.2, 0.8);
        exchange(&mut a, &mut b);
        assert!(a > 0.2 && b < 0.8 && (a + 4. * b - 3.4).abs() < 1e-5);
    }
    #[test]
    fn ignition_rise_wind_and_cooling() {
        let mut gas = Gas::default();
        for _ in 0..80 {
            gas.step(Vec3::X * 4., 1., 0., 0.);
        }
        assert!(gas.cells.iter().any(|c| c.rate > 0. && c.oxygen < 1.));
        assert!(
            gas.cells[20 + W * 12 + PLANE * 18].heat > gas.cells[10 + W * 12 + PLANE * 18].heat
        );
        for _ in 0..96 {
            gas.step(Vec3::ZERO, 0., 1., 0.);
        }
        assert!(gas.cells.iter().all(|c| c.heat < 0.01));
    }
    #[test]
    fn a_dry_strip_interrupts_the_surface_path() {
        let mut wet = [1.; 1024];
        for z in 0..32 {
            wet[z * 32 + 18] = 0.;
        }
        let mut p = GroundPulse::default();
        for _ in 0..60 {
            p.step(&wet, true);
        }
        assert!(p.map[527] > 0 && p.map[531] == 0);
        for _ in 0..800 {
            p.step(&wet, false);
        }
        assert!(p.map[528] < 2);
    }
}
