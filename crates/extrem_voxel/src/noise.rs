//! Seeded, deterministic gradient noise and fractal sums.
//!
//! Lattice gradients come from an integer hash of the seed and cell coordinates, so the
//! same seed gives the same terrain on every platform and in any generation order.

/// Mixes a seed and lattice coordinates into a well distributed 32-bit value.
fn hash(seed: u32, x: i32, y: i32, z: i32) -> u32 {
    let mut h = seed ^ 0x9E37_79B9;
    for value in [x as u32, y as u32, z as u32] {
        h ^= value.wrapping_mul(0x85EB_CA6B);
        h = h.rotate_left(13).wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
    }
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^ (h >> 15)
}

const GRADIENTS_3D: [[f32; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

const GRADIENTS_2D: [[f32; 2]; 8] = [
    [1.0, 0.0],
    [-1.0, 0.0],
    [0.0, 1.0],
    [0.0, -1.0],
    [
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ],
    [
        -std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ],
    [
        std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ],
    [
        -std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ],
];

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 2D gradient noise in roughly `[-1, 1]`.
pub fn gradient_2d(seed: u32, x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ix, iy) = (x0 as i32, y0 as i32);
    let corner = |cx: i32, cy: i32, dx: f32, dy: f32| {
        let g = GRADIENTS_2D[(hash(seed, ix + cx, iy + cy, 0) & 7) as usize];
        g[0] * dx + g[1] * dy
    };
    let (u, v) = (fade(fx), fade(fy));
    let a = lerp(corner(0, 0, fx, fy), corner(1, 0, fx - 1.0, fy), u);
    let b = lerp(
        corner(0, 1, fx, fy - 1.0),
        corner(1, 1, fx - 1.0, fy - 1.0),
        u,
    );
    (lerp(a, b, v) * std::f32::consts::SQRT_2).clamp(-1.0, 1.0)
}

/// 3D gradient noise in roughly `[-1, 1]`.
pub fn gradient_3d(seed: u32, x: f32, y: f32, z: f32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let corner = |cx: i32, cy: i32, cz: i32| {
        let g = GRADIENTS_3D[(hash(seed, ix + cx, iy + cy, iz + cz) % 12) as usize];
        g[0] * (fx - cx as f32) + g[1] * (fy - cy as f32) + g[2] * (fz - cz as f32)
    };
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w).clamp(-1.0, 1.0)
}

/// Fractal sum of several noise octaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fractal {
    pub seed: u32,
    /// Frequency of the first octave, in cycles per world unit.
    pub frequency: f32,
    /// Number of octaves, at least one.
    pub octaves: u32,
    /// Frequency multiplier between octaves.
    pub lacunarity: f32,
    /// Amplitude multiplier between octaves.
    pub gain: f32,
}

impl Default for Fractal {
    fn default() -> Self {
        Self {
            seed: 0,
            frequency: 1.0 / 64.0,
            octaves: 4,
            lacunarity: 2.0,
            gain: 0.5,
        }
    }
}

impl Fractal {
    fn sum(&self, mut sample: impl FnMut(u32, f32) -> f32) -> f32 {
        let mut total = 0.0;
        let mut amplitude = 1.0;
        let mut norm = 0.0;
        let mut frequency = self.frequency;
        for octave in 0..self.octaves.clamp(1, 16) {
            total += sample(
                self.seed.wrapping_add(octave.wrapping_mul(0x632B_E5AB)),
                frequency,
            ) * amplitude;
            norm += amplitude;
            amplitude *= self.gain;
            frequency *= self.lacunarity;
        }
        if norm > 0.0 { total / norm } else { 0.0 }
    }

    /// Normalized 2D fractal value in roughly `[-1, 1]`.
    pub fn sample_2d(&self, x: f32, y: f32) -> f32 {
        self.sum(|seed, f| gradient_2d(seed, x * f, y * f))
    }

    /// Normalized 3D fractal value in roughly `[-1, 1]`.
    pub fn sample_3d(&self, x: f32, y: f32, z: f32) -> f32 {
        self.sum(|seed, f| gradient_3d(seed, x * f, y * f, z * f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_bounded_and_seed_dependent() {
        let mut differs = false;
        for i in 0..500 {
            let x = i as f32 * 0.37 - 40.0;
            let y = i as f32 * 0.11 + 3.0;
            let a = gradient_3d(1, x, y, -x);
            assert_eq!(a, gradient_3d(1, x, y, -x));
            assert!((-1.0..=1.0).contains(&a));
            assert!((-1.0..=1.0).contains(&gradient_2d(5, x, y)));
            differs |= a != gradient_3d(2, x, y, -x);
        }
        assert!(differs);
    }

    #[test]
    fn zero_on_lattice_and_continuous() {
        assert_eq!(gradient_3d(3, 4.0, -2.0, 7.0), 0.0);
        let a = gradient_2d(3, 1.4999, 2.5);
        let b = gradient_2d(3, 1.5001, 2.5);
        assert!((a - b).abs() < 1e-2);
    }

    #[test]
    fn fractal_stays_in_range() {
        let fractal = Fractal {
            octaves: 6,
            ..Fractal::default()
        };
        for i in 0..200 {
            let v = fractal.sample_2d(i as f32 * 3.1, i as f32 * -1.7);
            assert!((-1.0..=1.0).contains(&v));
        }
    }
}
