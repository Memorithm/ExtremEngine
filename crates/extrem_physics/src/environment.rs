//! Fixed-step, bounded models for interactive scenes. All lengths are in metres.
//! Neither a volumetric fluid solver nor a calibrated weather model.
use extrem_math::Vec3;

pub const STEP: f32 = 1.0 / 120.0;
pub const COLS: usize = 128;
pub const ROWS: usize = 64;
const LEN: usize = COLS * ROWS;

/// Damped wave equation with reflecting boundaries and a conservative CFL cap.
pub struct Water {
    h: Vec<f32>,
    v: Vec<f32>,
    dx: f32,
    dz: f32,
}

impl Water {
    pub fn new(width: f32, depth: f32) -> Option<Self> {
        if ![width, depth].iter().all(|v| (0.25..=100.0).contains(v)) {
            return None;
        }
        Some(Self {
            h: vec![0.; LEN],
            v: vec![0.; LEN],
            dx: width / (COLS - 1) as f32,
            dz: depth / (ROWS - 1) as f32,
        })
    }
    fn index(u: f32, v: f32) -> Option<usize> {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        Some(
            (v * (ROWS - 1) as f32).round() as usize * COLS
                + (u * (COLS - 1) as f32).round() as usize,
        )
    }
    pub fn height(&self, u: f32, v: f32) -> Option<f32> {
        Self::index(u, v).map(|i| self.h[i])
    }

    /// Apply a local velocity impulse, with a compensating ring to avoid adding water.
    pub fn impact(&mut self, u: f32, v: f32, speed: f32) {
        let Some(i) = Self::index(u, v) else { return };
        if !speed.is_finite() {
            return;
        }
        let dv = speed.clamp(-2.0, 2.0);
        let x = (i % COLS).clamp(1, COLS - 2);
        let z = (i / COLS).clamp(1, ROWS - 2);
        let i = z * COLS + x;
        self.v[i] -= dv;
        for j in [i - 1, i + 1, i - COLS, i + COLS] {
            self.v[j] += 0.25 * dv
        }
    }
    pub fn advance(&mut self, gravity: f32) {
        if !(0.0..=30.0).contains(&gravity) {
            return;
        }
        let ax = self.dx.recip().powi(2);
        let az = self.dz.recip().powi(2);
        let c2 = (gravity * 0.22).min(0.82 / (STEP * STEP * (ax + az)));
        for z in 0..ROWS {
            let above = z.saturating_sub(1) * COLS;
            let below = (z + 1).min(ROWS - 1) * COLS;
            for x in 0..COLS {
                let i = z * COLS + x;
                let hx = self.h[i - usize::from(x > 0)] + self.h[i + usize::from(x + 1 < COLS)]
                    - 2. * self.h[i];
                let hz = self.h[above + x] + self.h[below + x] - 2. * self.h[i];
                self.v[i] = ((self.v[i] + STEP * c2 * (hx * ax + hz * az)) * 0.988).clamp(-3., 3.);
            }
        }
        for (h, v) in self.h.iter_mut().zip(&self.v) {
            *h = (*h + STEP * v).clamp(-0.09, 0.09)
        }
    }
    /// Encodes displacement, X/Z gradients and velocity for one filtered GPU field.
    pub fn encode(&self, pixels: &mut Vec<u8>) {
        pixels.clear();
        for (i, &h) in self.h.iter().enumerate() {
            let x = i % COLS;
            let z = i / COLS;
            let sx = (self.h[i + usize::from(x + 1 < COLS)] - self.h[i - usize::from(x > 0)])
                / (2. * self.dx);
            let sz = (self.h[i + usize::from(z + 1 < ROWS) * COLS]
                - self.h[i - usize::from(z > 0) * COLS])
                / (2. * self.dz);
            pixels.extend_from_slice(&[
                (128. + h * 1200.) as u8,
                (128. + sx * 150.) as u8,
                (128. + sz * 150.) as u8,
                (self.v[i].abs() * 220.) as u8,
            ]);
        }
    }
}

/// Vertical acceleration from displaced volume and simple linear drag.
/// The caller applies gravity separately. Density is relative to the fluid.
pub fn buoyancy(fraction: f32, density: f32, gravity: f32, vertical_speed: f32) -> Option<f32> {
    if !(0.0..=1.0).contains(&fraction)
        || !(0.1..=100.0).contains(&density)
        || !(0.0..=30.0).contains(&gravity)
        || !vertical_speed.is_finite()
    {
        return None;
    }
    let a = fraction * (gravity / density - 7.5 * vertical_speed);
    a.is_finite().then_some(a)
}

/// Lagrangian hot gas parcel. Heat is a normalized excess over ambient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parcel {
    pub position: Vec3,
    pub velocity: Vec3,
    pub heat: f32,
}
impl Parcel {
    pub fn advance(&mut self, wind: Vec3, gravity: f32) -> bool {
        if !wind.is_finite() || !(0.0..=30.).contains(&gravity) || !(0.0..=1.).contains(&self.heat)
        {
            return false;
        }
        let mut next = *self;
        next.velocity +=
            (wind - self.velocity) * (1.6 * STEP) + Vec3::Y * (0.62 * gravity * self.heat * STEP);
        next.position += next.velocity * STEP;
        next.heat *= 0.991;
        if !next.velocity.is_finite() || !next.position.is_finite() {
            return false;
        }
        *self = next;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn propagation_decay_and_bounded_extremes() {
        assert!(Water::new(f32::NAN, 1.).is_none());
        let mut pool = Water::new(8., 3.).unwrap();
        pool.impact(0.5, 0.5, 2.);
        pool.impact(0.5, 0.5, f32::NAN);
        for _ in 0..30 {
            pool.advance(9.81)
        }
        assert!(pool.height(0.52, 0.5).unwrap().abs() > 1e-7);
        let rms = |w: &Water| w.h.iter().map(|h| h * h).sum::<f32>();
        let energy = rms(&pool);
        for _ in 0..480 {
            pool.advance(9.81)
        }
        assert!(rms(&pool) < energy * 0.1);
        let mut pool = Water::new(0.25, 100.).unwrap();
        for _ in 0..45 {
            pool.impact(0., 1., 1e6);
            pool.advance(30.)
        }
        assert!(pool.h.iter().all(|x| x.abs() <= 0.09));
        assert_eq!(pool.height(-0.1, 1.), None);
    }
    #[test]
    fn float_equilibrium_and_hot_gas_transport() {
        assert_eq!(buoyancy(0.4, 0.4, 9.81, 0.), Some(9.81));
        assert!(buoyancy(0.9, 0.4, 9.81, 0.).unwrap() > 9.81);
        assert!(buoyancy(1., 2., 9.81, 0.).unwrap() < 9.81);
        assert!(buoyancy(0., 0., 9.81, 0.).is_none());
        let mut gas = Parcel {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            heat: 1.,
        };
        for _ in 0..120 {
            assert!(gas.advance(Vec3::X, 9.81))
        }
        assert!(gas.position.x > 0.4 && gas.position.y > 1. && gas.heat < 0.4);
        let old = gas;
        assert!(!gas.advance(Vec3::X, f32::NAN));
        assert_eq!(old, gas);
    }
}
