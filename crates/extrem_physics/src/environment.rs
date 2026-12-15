//! Fixed-step, bounded models for interactive scenes. All lengths are in metres.
//! Neither a volumetric fluid solver nor a calibrated weather model.
use extrem_math::Vec3;

pub const STEP: f32 = 1.0 / 120.0;
pub const COLS: usize = 128;
pub const ROWS: usize = 64;
const LEN: usize = COLS * ROWS;

/// Damped wave equation with reflecting boundaries and a conservative CFL cap.
#[derive(Clone)]
pub struct Water {
    h: Vec<f32>,
    v: Vec<f32>,
    foam: Vec<f32>,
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
            foam: vec![0.; LEN],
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

    /// Mean surface slopes across an axis-aligned footprint. Use grid spacing
    /// after clipping to the basin, so a float at a wall still sees a slope.
    pub fn slopes(&self, u: f32, v: f32, half_x: f32, half_z: f32) -> Option<(f32, f32)> {
        let i = Self::index(u, v)?;
        if !half_x.is_finite() || !half_z.is_finite() || half_x <= 0. || half_z <= 0. {
            return None;
        }
        let x = i % COLS;
        let z = i / COLS;
        let rx = ((half_x / self.dx).round() as usize).clamp(1, COLS - 1);
        let rz = ((half_z / self.dz).round() as usize).clamp(1, ROWS - 1);
        let (left, right) = (x.saturating_sub(rx), (x + rx).min(COLS - 1));
        let (back, front) = (z.saturating_sub(rz), (z + rz).min(ROWS - 1));
        Some((
            (self.h[z * COLS + right] - self.h[z * COLS + left])
                / ((right - left) as f32 * self.dx),
            (self.h[front * COLS + x] - self.h[back * COLS + x])
                / ((front - back) as f32 * self.dz),
        ))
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
        let bubbles = (dv.abs() - 0.35).max(0.) * 0.9;
        self.foam[i] = (self.foam[i] + bubbles).min(1.);
        for j in [i - 1, i + 1, i - COLS, i + COLS] {
            self.v[j] += 0.25 * dv;
            self.foam[j] = (self.foam[j] + 0.48 * bubbles).min(1.);
        }
    }
    /// Object entry displaces a disc of water and raises a compensating
    /// annulus. Normalize the two areas separately, including at the edges.
    pub fn impact_disk(&mut self, u: f32, v: f32, radius: f32, speed: f32) {
        let Some(i) = Self::index(u, v) else { return };
        if !radius.is_finite() || radius <= 0. || !speed.is_finite() {
            return;
        }
        let r = radius.min(1.25);
        let x = i % COLS;
        let z = i / COLS;
        let dx = self.dx;
        let dz = self.dz;
        let span_x = (r * 1.6 / dx).ceil() as usize;
        let span_z = (r * 1.6 / dz).ceil() as usize;
        let cells = || {
            (z.saturating_sub(span_z)..=(z + span_z).min(ROWS - 1)).flat_map(move |row| {
                (x.saturating_sub(span_x)..=(x + span_x).min(COLS - 1)).filter_map(move |col| {
                    let d = (col.abs_diff(x) as f32 * dx).hypot(row.abs_diff(z) as f32 * dz) / r;
                    (d <= 1.6).then_some((row * COLS + col, d < 1.))
                })
            })
        };
        let (mut center, mut rim) = (0, 0);
        for (_, inside) in cells() {
            if inside {
                center += 1;
            } else {
                rim += 1;
            }
        }
        if rim == 0 {
            self.impact(u, v, speed);
            return;
        }
        let dv = speed.clamp(-2., 2.);
        let unit = dv / center.max(rim) as f32;
        for (j, inside) in cells() {
            self.v[j] += if inside {
                -unit * rim as f32
            } else {
                unit * center as f32
            };
            let bubbles = (dv.abs() - 0.15).max(0.) * if inside { 0.20 } else { 0.68 };
            self.foam[j] = (self.foam[j] + bubbles).min(1.);
        }
    }

    /// Oscillating wind stress on adjacent cells. Every impulse has a
    /// compensating neighbour. The signed direction sets wave travel.
    pub fn wind(&mut self, x: f32, z: f32, tick: u64) {
        let speed = x.hypot(z);
        if !speed.is_finite() || speed < 0.25 {
            return;
        }
        let amplitude = (speed / 9.).min(1.).powi(2) * 0.056;
        let t = (tick as f64 * 1.23 * f64::from(STEP) % std::f64::consts::TAU) as f32;
        let u = x / speed;
        let v = z / speed;
        let stride = if u.abs() > v.abs() { 1 } else { COLS };
        for j in 0..ROWS - 1 {
            for i in 0..COLS - 1 {
                let p = i as f32 * self.dx;
                let q = j as f32 * self.dz;
                let a = 9. * (u * p + v * q) - 10. * t;
                let b = 4. * (u * q - v * p);
                let dv = amplitude * ((a + b).sin() + 0.53 * (a * 1.81 - b + 4.1 * t).cos());
                let k = j * COLS + i;
                self.v[k] += dv;
                self.v[k + stride] -= dv;
            }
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
                // Foam persists after the impact. It does not feed back into wave energy.
                let breaking = (self.v[i].abs() - 0.36).max(0.);
                self.foam[i] = (self.foam[i] * 0.979 + breaking * STEP * 2.4).min(1.);
            }
        }
        for (h, v) in self.h.iter_mut().zip(&self.v) {
            *h = (*h + STEP * v).clamp(-0.09, 0.09)
        }
    }
    /// Same RGB as `encode`, with decaying foam coverage in the alpha channel.
    pub fn encode_foam(&self, pixels: &mut Vec<u8>) {
        self.encode(pixels);
        for (texel, &coverage) in pixels.chunks_exact_mut(4).zip(&self.foam) {
            texel[3] = (coverage * 255.).round() as u8;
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
    fn wind_balances_impulses_and_changes_direction() {
        let mut a = Water::new(4., 6.).unwrap();
        let mut b = Water::new(4., 6.).unwrap();
        a.wind(0., 0., 12);
        assert!(a.v.iter().all(|v| *v == 0.));
        for (x, z) in [(7., 1.), (1., 7.)] {
            a.wind(x, z, 12);
            b.wind(-x, -z, 12);
            assert!(a.v.iter().copied().map(f64::from).sum::<f64>().abs() < 1e-5);
            assert_ne!(a.v, b.v);
        }
    }
    #[test]
    fn slope_of_a_plane_at_center_and_clipped_corners() {
        let mut water = Water::new(4., 6.).unwrap();
        for (i, h) in water.h.iter_mut().enumerate() {
            *h = 0.1 * (i % COLS) as f32 * water.dx - 0.25 * (i / COLS) as f32 * water.dz;
        }
        for u in [0., 0.4, 1.] {
            for v in [0., 0.7, 1.] {
                let (x, z) = water.slopes(u, v, 0.2, 0.5).unwrap();
                assert!((x - 0.1).abs() < 0.00001 && (z + 0.25).abs() < 0.00001);
            }
        }
        assert!(water.slopes(1., 0., f32::NAN, 0.4).is_none());
        assert!(water.slopes(-0.2, 0., 0.1, 0.4).is_none());
    }
    #[test]
    fn object_footprint_compensates_water_even_on_the_rim() {
        for u in [0., 0.5, 1.] {
            let mut field = Water::new(8., 4.).unwrap();
            field.impact_disk(u, 0., 0.33, 1.5);
            let sum = field.v.iter().map(|&v| f64::from(v)).sum::<f64>();
            assert!(sum.abs() < 0.0001);
            assert!(field.v.iter().filter(|v| **v < 0.).count() > 5);
            assert!(field.v.iter().any(|v| *v > 0.));
            assert!(field.foam.iter().any(|v| *v > 0.));
            let before = field.v.clone();
            field.impact_disk(u, 0., f32::NAN, 1.);
            assert_eq!(field.v, before);
        }
    }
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
    fn foam_tracks_impacts_then_decays_without_changing_height_encoding() {
        let mut water = Water::new(7.9, 2.35).unwrap();
        let mut raw = Vec::new();
        let mut optical = Vec::new();
        water.impact(0.5, 0.5, f32::NAN);
        water.impact(0.5, 0.5, 0.1);
        assert!(water.foam.iter().all(|&f| f == 0.));
        for _ in 0..4 {
            water.impact(0.5, 0.5, 2.);
        }
        for _ in 0..20 {
            water.advance(9.81);
        }
        water.encode(&mut raw);
        water.encode_foam(&mut optical);
        assert_eq!(optical.len(), LEN * 4);
        assert!(
            raw.chunks_exact(4)
                .zip(optical.chunks_exact(4))
                .all(|(a, b)| a[..3] == b[..3])
        );
        assert!(water.foam.iter().all(|f| (0.0..=1.0).contains(f)));
        assert!(optical.chunks_exact(4).any(|p| p[3] > 100));
        for _ in 0..600 {
            water.advance(9.81);
        }
        water.encode_foam(&mut optical);
        assert!(optical.chunks_exact(4).all(|p| p[3] == 0));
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

/// Reconstruct a local optical field from moving thermal parcels. The origin
/// is at the centre of the base. Cells are cubic with an edge of 0.0625 m.
/// Components store optical density and density-weighted excess heat.
#[derive(Clone)]
pub struct Plume {
    cells: Vec<[f32; 2]>,
}
impl Default for Plume {
    fn default() -> Self {
        Self {
            cells: vec![[0.; 2]; 96 * 80 * 64],
        }
    }
}
impl Plume {
    pub fn clear(&mut self) {
        self.cells.fill([0.; 2])
    }
    /// Compact polynomial kernel, cropped at the open boundary.
    pub fn deposit(&mut self, local: Vec3, radius: f32, amount: f32, heat: f32) {
        if !local.is_finite()
            || !(0.06..=1.5).contains(&radius)
            || !(0.0..=1.0).contains(&amount)
            || !(0.0..=1.0).contains(&heat)
        {
            return;
        }
        let center = local * 16. + Vec3::new(47.5, -0.5, 31.5);
        let r = radius * 16.;
        let inv = 1. / (r * r);
        let range = |c: f32, n: usize| {
            ((c - r).ceil() as usize).min(n)..((c + r + 1.).floor() as usize).min(n)
        };
        for z in range(center.z, 64) {
            let dz = (z as f32 - center.z).powi(2);
            for y in range(center.y, 80) {
                let dy = dz + (y as f32 - center.y).powi(2);
                for x in range(center.x, 96) {
                    let w = 1. - (dy + (x as f32 - center.x).powi(2)) * inv;
                    if w <= 0. {
                        continue;
                    }
                    let a = w * w * amount;
                    let cell = &mut self.cells[(z * 80 + y) * 96 + x];
                    cell[0] += a;
                    cell[1] += heat * a;
                }
            }
        }
    }
    /// RG8, X fastest. Empty output disables the volume pass.
    pub fn encode(&self, bytes: &mut Vec<u8>) {
        bytes.clear();
        if !self.cells.iter().any(|c| c[0] > 0.002) {
            return;
        }
        bytes.reserve(self.cells.len() * 2);
        for &[density, heat] in &self.cells {
            let compression = 255. / (1. + density);
            bytes.extend_from_slice(&[
                (density * compression).round() as u8,
                (heat * compression).round() as u8,
            ])
        }
    }
}

#[cfg(test)]
mod plume_tests {
    use super::*;
    #[test]
    fn bounded_interleaved_field_and_clear() {
        let mut field = Plume::default();
        let mut out = vec![42];
        field.deposit(Vec3::Y, 0.2, 1., f32::NAN);
        field.deposit(Vec3::X * 100., 0.4, 1., 1.);
        field.encode(&mut out);
        assert!(out.is_empty());
        let p = Vec3::new(0.03125, 1.03125, 0.03125);
        field.deposit(p, 0.4, 1., 0.25);
        field.deposit(p, 0.4, 1., 0.75);
        field.encode(&mut out);
        let i = 2 * ((32 * 80 + 16) * 96 + 48);
        assert_eq!(out.len(), 96 * 80 * 64 * 2);
        assert_eq!(&out[i..i + 2], &[170, 85]);
        assert_eq!(out[i - 2], out[i + 2]);
        assert_eq!(out[i - 2], out[i + 2 * 96]);
        field.clear();
        field.encode(&mut out);
        assert!(out.is_empty());
    }
}
