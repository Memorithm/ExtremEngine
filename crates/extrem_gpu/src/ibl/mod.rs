//! Opt-in image-based lighting: distant environment and local reflection probes.
//!
//! An environment is a cube of linear radiance. Baking turns it into two
//! lighting terms consumed by the split-sum ambient response of [`crate::brdf`]:
//!
//! - **Irradiance**: the cube projected on nine spherical-harmonic
//!   coefficients and convolved with the clamped cosine lobe, evaluated per
//!   normal as the radiance a white Lambert surface reflects.
//! - **Prefiltered specular**: a mip chain where level `m` holds the cube
//!   convolved with the GGX lobe of perceptual roughness `m / (levels - 1)`,
//!   by importance sampling with filtered source lookups (the source mip is
//!   chosen from the sample density).
//!
//! The directional albedo table of the split sum is the shared [`PbrLut`].
//! Local probes are boxes whose captured cube is looked up with parallax
//! correction: the reflected ray is intersected with the box and the cube is
//! read towards the hit point from the capture position.
//!
//! This module is the CPU reference. The GPU authority (`gpu.rs`, `bake.wgsl`)
//! captures the physical sky, prefilters and projects on the device, and the
//! mesh shader samples the result (`sample.wgsl`).
use crate::brdf::{AmbientLight, MIN_ROUGHNESS, PbrLut, ShadingFrame};
use crate::{MeshError, PhysicalSky};
use std::f32::consts::PI;
use std::sync::Arc;

pub(crate) mod gpu;
#[cfg(test)]
mod tests;

/// Faces in sampling order: +X, -X, +Y, -Y, +Z, -Z.
pub const FACE_COUNT: usize = 6;
/// Face resolution of the GPU environment and of each prefiltered level 0.
pub const CUBE_SIZE: u32 = 128;
/// Prefiltered roughness levels on the GPU (128, 64, 32, 16, 8, 4 texels).
pub const PREFILTER_LEVELS: u32 = 6;
/// GGX samples per prefiltered texel on the GPU.
pub const PREFILTER_SAMPLES: u32 = 128;
/// Local reflection probes the renderer blends in addition to the distant environment.
pub const MAX_REFLECTION_PROBES: usize = 4;
/// Largest accepted face resolution of an uploaded cube.
pub const MAX_CUBE_SIZE: u32 = 1024;
/// Largest radiance stored on the device (half-float range).
pub const MAX_RADIANCE: f32 = 65_000.0;

type Rgb = [f32; 3];

fn dot(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: Rgb, b: Rgb) -> Rgb {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: Rgb, b: Rgb) -> Rgb {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: Rgb, s: f32) -> Rgb {
    a.map(|v| v * s)
}
fn normalize(v: Rgb) -> Rgb {
    scale(v, 1.0 / dot(v, v).sqrt().max(1e-20))
}
fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    add(scale(a, 1.0 - t), scale(b, t))
}

/// Unit direction through face coordinates `u, v` in `[0, 1]` (`v` downwards).
pub fn cube_direction(face: usize, u: f32, v: f32) -> Rgb {
    let (s, t) = (2.0 * u - 1.0, 2.0 * v - 1.0);
    normalize(match face {
        0 => [1.0, -t, -s],
        1 => [-1.0, -t, s],
        2 => [s, 1.0, t],
        3 => [s, -1.0, -t],
        4 => [s, -t, 1.0],
        _ => [-s, -t, -1.0],
    })
}

/// Face and coordinates in `[0, 1]` hit by a non-zero direction.
pub fn cube_face_uv(d: Rgb) -> (usize, f32, f32) {
    let [x, y, z] = d;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let (face, sc, tc, ma) = if ax >= ay && ax >= az {
        if x > 0.0 {
            (0, -z, -y, ax)
        } else {
            (1, z, -y, ax)
        }
    } else if ay >= az {
        if y > 0.0 {
            (2, x, z, ay)
        } else {
            (3, x, -z, ay)
        }
    } else if z > 0.0 {
        (4, x, -y, az)
    } else {
        (5, -x, -y, az)
    };
    let ma = ma.max(1e-20);
    (face, 0.5 * (sc / ma + 1.0), 0.5 * (tc / ma + 1.0))
}

fn area_element(x: f32, y: f32) -> f32 {
    (x * y).atan2((x * x + y * y + 1.0).sqrt())
}

/// Solid angle subtended by texel `(x, y)` of a face of `size` texels.
pub fn texel_solid_angle(size: u32, x: u32, y: u32) -> f32 {
    let inv = 1.0 / size as f32;
    let x0 = 2.0 * x as f32 * inv - 1.0;
    let y0 = 2.0 * y as f32 * inv - 1.0;
    let (x1, y1) = (x0 + 2.0 * inv, y0 + 2.0 * inv);
    area_element(x0, y0) - area_element(x0, y1) - area_element(x1, y0) + area_element(x1, y1)
}

/// View-projection matrix (column-major, depth 0..1) that renders face
/// `face` of a cube captured at `position`: row `y` of the image is face
/// coordinate `v`, column `x` is `u`. The basis is mirrored, as for every
/// cube face; draw without back-face culling.
pub fn cube_face_view_projection(face: usize, position: Rgb, near: f32, far: f32) -> [f32; 16] {
    let (right, up): (Rgb, Rgb) = match face {
        0 => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        1 => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        2 => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        3 => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        4 => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        _ => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    };
    let forward = cube_direction(face.min(5), 0.5, 0.5);
    let (a, b) = (far / (near - far), far * near / (near - far));
    let p = position;
    // Rows: x = right·d, y = up·d, z = -a·(forward·d) + b, w = forward·d.
    let rows = [
        [right[0], right[1], right[2], -dot(right, p)],
        [up[0], up[1], up[2], -dot(up, p)],
        [
            -a * forward[0],
            -a * forward[1],
            -a * forward[2],
            a * dot(forward, p) + b,
        ],
        [forward[0], forward[1], forward[2], -dot(forward, p)],
    ];
    std::array::from_fn(|i| rows[i % 4][i / 4])
}

/// Cube of linear radiance, faces in [`cube_direction`] order, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentCube {
    size: u32,
    texels: Vec<Rgb>,
}

impl EnvironmentCube {
    /// Validates a power-of-two face size up to [`MAX_CUBE_SIZE`] and finite,
    /// non-negative radiance up to [`MAX_RADIANCE`].
    pub fn new(size: u32, texels: Vec<Rgb>) -> Result<Self, MeshError> {
        if !size.is_power_of_two() || size > MAX_CUBE_SIZE {
            return Err(MeshError::InvalidExtent);
        }
        if texels.len() != FACE_COUNT * (size * size) as usize {
            return Err(MeshError::Capacity);
        }
        if !texels
            .iter()
            .flatten()
            .all(|c| c.is_finite() && (0.0..=MAX_RADIANCE).contains(c))
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(Self { size, texels })
    }

    /// Evaluates `radiance` at every texel centre.
    pub fn from_fn(size: u32, radiance: impl Fn(Rgb) -> Rgb) -> Result<Self, MeshError> {
        let mut texels = Vec::with_capacity(FACE_COUNT * (size * size) as usize);
        for face in 0..FACE_COUNT {
            for y in 0..size {
                for x in 0..size {
                    let u = (x as f32 + 0.5) / size as f32;
                    let v = (y as f32 + 0.5) / size as f32;
                    texels.push(radiance(cube_direction(face, u, v)));
                }
            }
        }
        Self::new(size, texels)
    }

    pub fn uniform(size: u32, radiance: Rgb) -> Result<Self, MeshError> {
        Self::from_fn(size, |_| radiance)
    }

    /// Captures the pre-exposed physical sky seen at height `eye_y`, without the
    /// solar disc (the sun stays the direct light). Directions below the horizon
    /// see the sunlit ground through the atmosphere. Mirrors the GPU capture:
    /// the sky-view table is built on the CPU and read with the same mapping.
    pub fn from_physical_sky(sky: &PhysicalSky, eye_y: f32, size: u32) -> Result<Self, MeshError> {
        let view = SkyView::new(sky, eye_y)?;
        Self::from_fn(size, |d| view.radiance(d))
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn texels(&self) -> &[Rgb] {
        &self.texels
    }

    pub fn texel(&self, face: usize, x: u32, y: u32) -> Rgb {
        self.texels[(face * self.size as usize + y as usize) * self.size as usize + x as usize]
    }

    /// Bilinear lookup inside the face hit by `d`, clamped at face edges.
    pub fn sample(&self, d: Rgb) -> Rgb {
        let (face, u, v) = cube_face_uv(d);
        let n = self.size as f32;
        let (x, y) = (u * n - 0.5, v * n - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let clamp = |c: f32| c.clamp(0.0, n - 1.0) as u32;
        let t = |cx: f32, cy: f32| self.texel(face, clamp(cx), clamp(cy));
        lerp(
            lerp(t(x0, y0), t(x0 + 1.0, y0), fx),
            lerp(t(x0, y0 + 1.0), t(x0 + 1.0, y0 + 1.0), fx),
            fy,
        )
    }

    /// Half resolution by 2×2 box averaging inside each face.
    pub fn downsample(&self) -> Self {
        let n = (self.size / 2).max(1);
        let step = self.size / n;
        let mut texels = Vec::with_capacity(FACE_COUNT * (n * n) as usize);
        for face in 0..FACE_COUNT {
            for y in 0..n {
                for x in 0..n {
                    let mut c = [0.0; 3];
                    for j in 0..step {
                        for i in 0..step {
                            c = add(c, self.texel(face, x * step + i, y * step + j));
                        }
                    }
                    texels.push(scale(c, 1.0 / (step * step) as f32));
                }
            }
        }
        Self { size: n, texels }
    }

    /// Box-filtered chain down to one texel per face, level 0 first.
    pub fn mip_chain(&self) -> Vec<Self> {
        let mut chain = vec![self.clone()];
        while chain[chain.len() - 1].size > 1 {
            let next = chain[chain.len() - 1].downsample();
            chain.push(next);
        }
        chain
    }

    /// Same environment at another face resolution (bilinear for upsampling,
    /// box chain then bilinear for downsampling).
    pub fn resampled(&self, size: u32) -> Result<Self, MeshError> {
        if size == self.size {
            return Ok(self.clone());
        }
        let mut source = self.clone();
        while source.size >= 2 * size {
            source = source.downsample();
        }
        Self::from_fn(size, |d| source.sample(d))
    }

    /// Mean radiance weighted by solid angle.
    pub fn mean(&self) -> Rgb {
        let mut sum = [0.0f64; 3];
        let mut weight = 0.0f64;
        for face in 0..FACE_COUNT {
            for y in 0..self.size {
                for x in 0..self.size {
                    let w = f64::from(texel_solid_angle(self.size, x, y));
                    let c = self.texel(face, x, y);
                    for (s, v) in sum.iter_mut().zip(c) {
                        *s += f64::from(v) * w;
                    }
                    weight += w;
                }
            }
        }
        sum.map(|s| (s / weight) as f32)
    }
}

/// Trilinear lookup in a mip chain at fractional `lod`.
pub fn sample_chain(chain: &[EnvironmentCube], d: Rgb, lod: f32) -> Rgb {
    let top = (chain.len() - 1) as f32;
    let lod = lod.clamp(0.0, top);
    let l0 = lod.floor();
    let l1 = (l0 + 1.0).min(top);
    lerp(
        chain[l0 as usize].sample(d),
        chain[l1 as usize].sample(d),
        lod - l0,
    )
}

/// Sky-view table and mapping shared with `bake.wgsl`.
struct SkyView {
    table: crate::sky::reference::Table,
    model: crate::AtmosphereModel,
    radius: f32,
    sun: Rgb,
}

impl SkyView {
    fn new(sky: &PhysicalSky, eye_y: f32) -> Result<Self, MeshError> {
        use crate::sky::reference::{Table, Tables, VIEW_SIZE};
        sky.validate()?;
        let tables = Tables::new(&sky.model);
        let state = sky.evaluate_with(&tables, eye_y)?;
        let radius = sky.eye_radius_km(eye_y);
        let illuminance = sky.sun_illuminance_lux * state.exposure;
        let mu_s = sky.sun_direction[1];
        let mut texels = Vec::with_capacity(VIEW_SIZE[0] * VIEW_SIZE[1]);
        for y in 0..VIEW_SIZE[1] {
            for x in 0..VIEW_SIZE[0] {
                texels.push(tables.view_texel(radius, mu_s, illuminance, x, y));
            }
        }
        Ok(Self {
            table: Table {
                size: VIEW_SIZE,
                texels,
            },
            model: sky.model,
            radius,
            sun: sky.sun_direction,
        })
    }

    fn radiance(&self, d: Rgb) -> Rgb {
        let elevation = d[1].clamp(-1.0, 1.0).asin();
        let (ls, ld) = (
            (self.sun[0] * self.sun[0] + self.sun[2] * self.sun[2]).sqrt(),
            (d[0] * d[0] + d[2] * d[2]).sqrt(),
        );
        let azimuth = if ls > 1e-5 && ld > 1e-5 {
            ((self.sun[0] * d[0] + self.sun[2] * d[2]) / (ls * ld))
                .clamp(-1.0, 1.0)
                .acos()
        } else {
            0.0
        };
        let uv = crate::sky::reference::view_uv(
            &self.model,
            self.table.size,
            self.radius,
            elevation,
            azimuth,
        );
        self.table.sample(uv)
    }
}

/// Real spherical-harmonic basis up to band 2 for a unit direction.
pub fn sh_basis(d: Rgb) -> [f32; 9] {
    let [x, y, z] = d;
    [
        0.282_095,
        0.488_603 * y,
        0.488_603 * z,
        0.488_603 * x,
        1.092_548 * x * y,
        1.092_548 * y * z,
        0.315_392 * (3.0 * z * z - 1.0),
        1.092_548 * x * z,
        0.546_274 * (x * x - y * y),
    ]
}

/// Clamped-cosine convolution per band divided by π: a white Lambert surface
/// reflects `Σ BAND_RESPONSE[l] · c_lm · Y_lm(n)`.
pub const BAND_RESPONSE: [f32; 9] = [
    1.0,
    2.0 / 3.0,
    2.0 / 3.0,
    2.0 / 3.0,
    0.25,
    0.25,
    0.25,
    0.25,
    0.25,
];

/// Nine RGB coefficients of radiance projected on [`sh_basis`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SphericalHarmonics {
    pub coefficients: [Rgb; 9],
}

impl SphericalHarmonics {
    /// Projection weighted by texel solid angle, normalised to 4π.
    pub fn project(cube: &EnvironmentCube) -> Self {
        let n = cube.size();
        let mut sum = [[0.0f64; 3]; 9];
        let mut total = 0.0f64;
        for face in 0..FACE_COUNT {
            for y in 0..n {
                for x in 0..n {
                    let d = cube_direction(
                        face,
                        (x as f32 + 0.5) / n as f32,
                        (y as f32 + 0.5) / n as f32,
                    );
                    let w = texel_solid_angle(n, x, y);
                    let basis = sh_basis(d);
                    let c = cube.texel(face, x, y);
                    for (coefficient, b) in sum.iter_mut().zip(basis) {
                        for (s, v) in coefficient.iter_mut().zip(c) {
                            *s += f64::from(v * b * w);
                        }
                    }
                    total += f64::from(w);
                }
            }
        }
        let norm = 4.0 * std::f64::consts::PI / total;
        Self {
            coefficients: sum.map(|c| c.map(|v| (v * norm) as f32)),
        }
    }

    /// Coefficients premultiplied by [`BAND_RESPONSE`], as stored for the GPU.
    pub fn convolved(&self) -> [Rgb; 9] {
        std::array::from_fn(|k| scale(self.coefficients[k], BAND_RESPONSE[k]))
    }

    /// Radiance reflected by a white Lambert surface of unit normal `n`
    /// (irradiance over π), clamped at zero against ringing.
    pub fn irradiance(&self, n: Rgb) -> Rgb {
        let basis = sh_basis(n);
        let c = self.convolved();
        let mut out = [0.0; 3];
        for (coefficient, b) in c.iter().zip(basis) {
            out = add(out, scale(*coefficient, b));
        }
        out.map(|v| v.max(0.0))
    }

    /// Radiance in direction `d` reconstructed from the coefficients.
    pub fn radiance(&self, d: Rgb) -> Rgb {
        let basis = sh_basis(d);
        let mut out = [0.0; 3];
        for (c, b) in self.coefficients.iter().zip(basis) {
            out = add(out, scale(*c, b));
        }
        out
    }
}

/// Perceptual roughness stored in prefiltered level `level` of `levels`.
pub fn level_roughness(level: u32, levels: u32) -> f32 {
    if levels <= 1 {
        0.0
    } else {
        level as f32 / (levels - 1) as f32
    }
}

fn radical_inverse(bits: u32) -> f32 {
    bits.reverse_bits() as f32 * 2.328_306_4e-10
}

/// GGX half vector around +Z for the sample pair `(u1, u2)`, `alpha` = roughness².
pub fn ggx_half_vector(u1: f32, u2: f32, alpha: f32) -> Rgb {
    let phi = 2.0 * PI * u1;
    let a2 = alpha * alpha;
    let cos_t = ((1.0 - u2) / (1.0 + (a2 - 1.0) * u2)).max(0.0).sqrt();
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    [sin_t * phi.cos(), sin_t * phi.sin(), cos_t]
}

/// Orthonormal tangent basis around a unit normal (same branch as `bake.wgsl`).
pub fn tangent_basis(n: Rgb) -> (Rgb, Rgb) {
    let up = if n[1].abs() < 0.999 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t = normalize([
        up[1] * n[2] - up[2] * n[1],
        up[2] * n[0] - up[0] * n[2],
        up[0] * n[1] - up[1] * n[0],
    ]);
    let b = [
        n[1] * t[2] - n[2] * t[1],
        n[2] * t[0] - n[0] * t[2],
        n[0] * t[1] - n[1] * t[0],
    ];
    (t, b)
}

/// GGX-prefiltered levels; level `m` has face size `size >> m`.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefilteredCube {
    pub levels: Vec<EnvironmentCube>,
}

impl PrefilteredCube {
    /// Convolves `source` for each level's roughness with `samples` GGX
    /// samples per texel (N = V = R). Level 0 is the source itself.
    pub fn bake(source: &EnvironmentCube, levels: u32, samples: u32) -> Self {
        let chain = source.mip_chain();
        let src = source.size() as f32;
        let texel_angle = 4.0 * PI / (6.0 * src * src);
        let mut out = Vec::with_capacity(levels as usize);
        for level in 0..levels {
            let size = (source.size() >> level).max(1);
            let roughness = level_roughness(level, levels);
            if level == 0 {
                out.push(source.clone());
                continue;
            }
            let alpha = roughness * roughness;
            let cube = EnvironmentCube::from_fn(size, |n| {
                prefilter_texel(&chain, n, alpha, samples, texel_angle)
            })
            .unwrap_or_else(|_| source.clone());
            out.push(cube);
        }
        Self { levels: out }
    }

    /// Trilinear lookup for a perceptual roughness (lod = roughness · (levels − 1)).
    pub fn sample(&self, d: Rgb, roughness: f32) -> Rgb {
        let top = (self.levels.len() - 1) as f32;
        let lod = (roughness.clamp(0.0, 1.0) * top).clamp(0.0, top);
        let l0 = lod.floor();
        let l1 = (l0 + 1.0).min(top);
        lerp(
            self.levels[l0 as usize].sample(d),
            self.levels[l1 as usize].sample(d),
            lod - l0,
        )
    }
}

fn prefilter_texel(
    chain: &[EnvironmentCube],
    n: Rgb,
    alpha: f32,
    samples: u32,
    texel_angle: f32,
) -> Rgb {
    let (t, b) = tangent_basis(n);
    let mut sum = [0.0f64; 3];
    let mut weight = 0.0f64;
    for i in 0..samples {
        let h = ggx_half_vector(i as f32 / samples as f32, radical_inverse(i), alpha);
        let h = add(add(scale(t, h[0]), scale(b, h[1])), scale(n, h[2]));
        let v_h = dot(n, h);
        let l = sub(scale(h, 2.0 * v_h), n);
        let n_l = dot(n, l);
        if n_l <= 0.0 {
            continue;
        }
        // pdf(l) = D · NdotH / (4 VdotH) = D / 4 with N = V.
        let pdf = crate::brdf::d_ggx(v_h.clamp(0.0, 1.0), alpha) * 0.25;
        let sample_angle = 1.0 / (samples as f32 * pdf + 1e-4);
        let lod = (0.5 * (sample_angle / texel_angle).log2() + 1.0).max(0.0);
        let c = sample_chain(chain, l, lod);
        for (s, v) in sum.iter_mut().zip(c) {
            *s += f64::from(v * n_l);
        }
        weight += f64::from(n_l);
    }
    if weight > 0.0 {
        sum.map(|s| (s / weight) as f32)
    } else {
        chain[0].sample(n)
    }
}

/// Box of influence of a local probe, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReflectionProbe {
    /// Capture position, inside the box.
    pub position: Rgb,
    pub box_min: Rgb,
    pub box_max: Rgb,
    /// Distance inside the box over which the probe fades out towards its faces.
    pub blend_distance: f32,
}

impl ReflectionProbe {
    pub fn validate(&self) -> Result<(), MeshError> {
        let finite = self
            .position
            .iter()
            .chain(&self.box_min)
            .chain(&self.box_max)
            .all(|c| c.is_finite() && c.abs() <= 1.0e6);
        let ordered = (0..3).all(|i| {
            self.box_min[i] < self.box_max[i]
                && (self.box_min[i]..=self.box_max[i]).contains(&self.position[i])
        });
        if !finite
            || !ordered
            || !self.blend_distance.is_finite()
            || !(0.0..=1.0e6).contains(&self.blend_distance)
        {
            return Err(MeshError::InvalidMatrix);
        }
        Ok(())
    }

    /// Influence in `[0, 1]`: zero outside the box, one deeper than the blend distance.
    pub fn weight(&self, p: Rgb) -> f32 {
        let depth = (0..3)
            .map(|i| (p[i] - self.box_min[i]).min(self.box_max[i] - p[i]))
            .fold(f32::INFINITY, f32::min);
        if depth < 0.0 {
            0.0
        } else if self.blend_distance <= 0.0 {
            1.0
        } else {
            (depth / self.blend_distance).min(1.0)
        }
    }

    /// Direction from the capture position towards the point where the ray
    /// `p + t·d` leaves the box. Outside the box the ray is returned unchanged.
    pub fn parallax_direction(&self, p: Rgb, d: Rgb) -> Rgb {
        if self.weight(p) <= 0.0 {
            return d;
        }
        let t = (0..3)
            .filter(|&i| d[i].abs() > 1e-8)
            .map(|i| {
                let plane = if d[i] > 0.0 {
                    self.box_max[i]
                } else {
                    self.box_min[i]
                };
                (plane - p[i]) / d[i]
            })
            .fold(f32::INFINITY, f32::min);
        if !t.is_finite() {
            return d;
        }
        let hit = add(p, scale(d, t.max(0.0)));
        let v = sub(hit, self.position);
        if dot(v, v) < 1e-12 { d } else { normalize(v) }
    }
}

/// Blend weights of the distant environment (index 0) and of each probe in
/// priority order: each probe takes its weight from what earlier probes left.
pub fn blend_weights(probes: &[ReflectionProbe], p: Rgb) -> Vec<f32> {
    let mut remaining = 1.0;
    let mut weights = vec![0.0; probes.len() + 1];
    for (i, probe) in probes.iter().enumerate() {
        let w = probe.weight(p) * remaining;
        weights[i + 1] = w;
        remaining -= w;
    }
    weights[0] = remaining;
    weights
}

/// Where the renderer's distant environment comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum EnvironmentSource {
    /// Captured on the GPU from the physical sky tables whenever they change.
    /// Lighting is off while no physical sky is set.
    PhysicalSky,
    /// A caller-provided cube, resampled to [`CUBE_SIZE`].
    Cube(Arc<EnvironmentCube>),
}

/// Opt-in configuration for [`crate::MeshRenderer::set_environment_lighting`].
#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentLighting {
    pub source: EnvironmentSource,
    /// Multiplies every image-based term (1 for physically consistent units).
    pub intensity: f32,
    /// Local probes in priority order, at most [`MAX_REFLECTION_PROBES`].
    pub probes: Vec<(ReflectionProbe, Arc<EnvironmentCube>)>,
}

impl EnvironmentLighting {
    pub fn new(source: EnvironmentSource) -> Self {
        Self {
            source,
            intensity: 1.0,
            probes: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), MeshError> {
        if !self.intensity.is_finite() || !(0.0..=1.0e4).contains(&self.intensity) {
            return Err(MeshError::InvalidColor);
        }
        if self.probes.len() > MAX_REFLECTION_PROBES {
            return Err(MeshError::Capacity);
        }
        for (probe, _) in &self.probes {
            probe.validate()?;
        }
        Ok(())
    }
}

/// One environment reduced to its two lighting terms.
#[derive(Clone, Debug, PartialEq)]
pub struct BakedEnvironment {
    pub irradiance: SphericalHarmonics,
    pub specular: PrefilteredCube,
}

impl BakedEnvironment {
    /// The GPU recipe on the CPU: [`CUBE_SIZE`] faces, [`PREFILTER_LEVELS`]
    /// levels, [`PREFILTER_SAMPLES`] samples, SH projected from the 32-texel mip.
    pub fn bake(source: &EnvironmentCube) -> Result<Self, MeshError> {
        let source = source.resampled(CUBE_SIZE)?;
        Ok(Self::bake_with(
            &source,
            PREFILTER_LEVELS,
            PREFILTER_SAMPLES,
        ))
    }

    /// Bakes at the source resolution with explicit level and sample counts.
    pub fn bake_with(source: &EnvironmentCube, levels: u32, samples: u32) -> Self {
        let chain = source.mip_chain();
        let sh_level = chain
            .iter()
            .position(|c| c.size() <= gpu::SH_SIZE)
            .unwrap_or(chain.len() - 1);
        Self {
            irradiance: SphericalHarmonics::project(&chain[sh_level]),
            specular: PrefilteredCube::bake(source, levels, samples),
        }
    }
}

/// CPU evaluation of the renderer's image-based lighting at one point.
#[derive(Clone, Debug)]
pub struct EnvironmentReference {
    pub distant: BakedEnvironment,
    pub probes: Vec<(ReflectionProbe, BakedEnvironment)>,
    pub intensity: f32,
}

impl EnvironmentReference {
    /// Lighting inputs of the split-sum response at `point` for a surface of
    /// perceptual `roughness` (and clear-coat roughness).
    pub fn ambient(
        &self,
        point: Rgb,
        frame: &ShadingFrame,
        roughness: f32,
        clearcoat_roughness: f32,
    ) -> AmbientLight {
        let probes: Vec<ReflectionProbe> = self.probes.iter().map(|(p, _)| *p).collect();
        let weights = blend_weights(&probes, point);
        let reflect = |n: Rgb| {
            let v = frame.view;
            sub(scale(n, 2.0 * dot(n, v)), v)
        };
        let lookup = |d: Rgb, rough: f32| {
            let rough = rough.clamp(MIN_ROUGHNESS, 1.0);
            let mut c = scale(self.distant.specular.sample(d, rough), weights[0]);
            for (i, (probe, baked)) in self.probes.iter().enumerate() {
                if weights[i + 1] > 0.0 {
                    let pd = probe.parallax_direction(point, d);
                    c = add(c, scale(baked.specular.sample(pd, rough), weights[i + 1]));
                }
            }
            scale(c, self.intensity)
        };
        let mut irradiance = scale(self.distant.irradiance.irradiance(frame.normal), weights[0]);
        for (i, (_, baked)) in self.probes.iter().enumerate() {
            irradiance = add(
                irradiance,
                scale(baked.irradiance.irradiance(frame.normal), weights[i + 1]),
            );
        }
        AmbientLight {
            irradiance: scale(irradiance, self.intensity),
            specular: lookup(reflect(frame.normal), roughness),
            clearcoat_specular: lookup(reflect(frame.clearcoat_normal), clearcoat_roughness),
            transmitted: lookup(scale(frame.view, -1.0), roughness),
        }
    }
}

/// Directional albedo table packed for the mesh shader: `(scale, bias)` of two
/// consecutive [`PbrLut`] texels per `vec4`.
pub(crate) fn packed_dfg() -> Vec<[f32; 4]> {
    let texels = PbrLut::shared().texels();
    texels
        .chunks(2)
        .map(|pair| [pair[0][0], pair[0][1], pair[1][0], pair[1][1]])
        .collect()
}

/// IEEE half-precision bits of `v`, rounded to nearest even, saturating to the largest finite value.
pub(crate) fn f32_to_half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let abs = v.abs();
    if abs.is_nan() {
        return sign | 0x7e00;
    }
    if abs >= 65_520.0 {
        return sign | 0x7bff;
    }
    if abs < 6.103_515_6e-5 {
        // Subnormal: units of 2^-24.
        let m = (abs * 16_777_216.0).round_ties_even() as u16;
        return sign | m;
    }
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x7f_ffff;
    let mut half = ((exp as u32) << 10) | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && half & 1 == 1) {
        half += 1;
    }
    sign | half as u16
}

/// Standalone GPU bake on its own context, returning the baked terms to the
/// CPU (offline probe baking, qualification against [`BakedEnvironment`]).
pub struct EnvironmentBaker {
    context: crate::GpuContext,
    resources: gpu::IblResources,
    sky: Option<crate::sky::gpu::SkyTables>,
}

impl EnvironmentBaker {
    pub fn new(context: crate::GpuContext) -> Result<Self, MeshError> {
        let device = context.device();
        let scope = crate::mesh_safety::GpuScopes::new(device);
        let resources = gpu::IblResources::new(device, context.queue());
        scope.check()?;
        Ok(Self {
            context,
            resources,
            sky: None,
        })
    }

    pub fn adapter_description(&self) -> String {
        format!("{:?}", self.context.adapter().get_info())
    }

    /// GPU equivalent of [`BakedEnvironment::bake`].
    pub fn bake(&mut self, cube: &EnvironmentCube) -> Result<BakedEnvironment, MeshError> {
        let (device, queue) = (self.context.device(), self.context.queue());
        let scope = crate::mesh_safety::GpuScopes::new(device);
        self.resources.upload(device, queue, cube, 0)?;
        scope.check()?;
        self.read()
    }

    /// Captures the physical sky on the GPU (as the renderer does) and bakes
    /// it. Returns the captured source cube with the baked terms.
    pub fn bake_physical_sky(
        &mut self,
        sky: &PhysicalSky,
        eye_y: f32,
    ) -> Result<(EnvironmentCube, BakedEnvironment), MeshError> {
        let state = sky.evaluate(eye_y)?;
        let (device, queue) = (self.context.device(), self.context.queue());
        let scope = crate::mesh_safety::GpuScopes::new(device);
        let tables = self
            .sky
            .get_or_insert_with(|| crate::sky::gpu::SkyTables::new(device));
        tables.update(device, queue, state.uniforms(sky, eye_y));
        let media = crate::volumetric::gpu::MediaResources::new(device);
        self.resources.capture_sky(device, queue, tables, &media, 0);
        scope.check()?;
        let source = self.resources.read_level(device, queue, false, 0, 0)?;
        Ok((source, self.read()?))
    }

    fn read(&self) -> Result<BakedEnvironment, MeshError> {
        let (device, queue) = (self.context.device(), self.context.queue());
        let convolved = self.resources.read_harmonics(device, queue, 0)?;
        let levels = (0..PREFILTER_LEVELS)
            .map(|level| self.resources.read_level(device, queue, true, 0, level))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(BakedEnvironment {
            irradiance: SphericalHarmonics {
                coefficients: std::array::from_fn(|k| scale(convolved[k], 1.0 / BAND_RESPONSE[k])),
            },
            specular: PrefilteredCube { levels },
        })
    }
}
