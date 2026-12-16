//! CPU reference for the atmosphere tables. Each function mirrors the
//! compute pass of the same name in `luts.wgsl`, texel for texel.
use super::AtmosphereModel;
use std::f32::consts::PI;

pub const TRANSMITTANCE_SIZE: [usize; 2] = [256, 64];
pub const SCATTER_SIZE: [usize; 2] = [32, 32];
pub const VIEW_SIZE: [usize; 2] = [192, 108];
pub const AERIAL_SIZE: [usize; 3] = [32, 32, 32];
const TRANSMITTANCE_STEPS: usize = 40;
const SCATTER_DIRECTIONS: usize = 8;
const SCATTER_STEPS: usize = 20;
pub const VIEW_STEPS: usize = 32;
pub const AERIAL_STEPS: usize = 12;

type Rgb = [f32; 3];

fn add(a: Rgb, b: Rgb) -> Rgb {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: Rgb, b: Rgb) -> Rgb {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn scale(a: Rgb, k: f32) -> Rgb {
    a.map(|c| c * k)
}
fn exp(a: Rgb) -> Rgb {
    a.map(|c| (-c).exp())
}
fn dot3(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: Rgb) -> f32 {
    dot3(a, a).sqrt()
}

/// Scattering and extinction of the medium at radius `r`.
pub struct Medium {
    pub rayleigh: Rgb,
    pub mie: f32,
    pub extinction: Rgb,
}

pub fn medium(m: &AtmosphereModel, r: f32) -> Medium {
    let h = (r - m.bottom_radius_km).max(0.0);
    let rayleigh = (-h / m.rayleigh_scale_height_km).exp();
    let mie = (-h / m.mie_scale_height_km).exp();
    let ozone = (1.0 - (h - m.ozone_center_km).abs() / m.ozone_half_width_km).max(0.0);
    let scattering = scale(m.rayleigh_scattering, rayleigh);
    let extinction = add(
        add(scattering, [(m.mie_scattering + m.mie_absorption) * mie; 3]),
        scale(m.ozone_absorption, ozone),
    );
    Medium {
        rayleigh: scattering,
        mie: m.mie_scattering * mie,
        extinction,
    }
}

fn sphere_far(r: f32, mu: f32, radius: f32) -> f32 {
    let d = r * r * (mu * mu - 1.0) + radius * radius;
    if d < 0.0 { -1.0 } else { -r * mu + d.sqrt() }
}
fn sphere_near(r: f32, mu: f32, radius: f32) -> f32 {
    let d = r * r * (mu * mu - 1.0) + radius * radius;
    if d < 0.0 {
        return -1.0;
    }
    let t = -r * mu - d.sqrt();
    if t > 0.0 { t } else { -1.0 }
}
pub fn hits_ground(m: &AtmosphereModel, r: f32, mu: f32) -> bool {
    mu < 0.0 && r * r * (mu * mu - 1.0) + m.bottom_radius_km * m.bottom_radius_km >= 0.0
}

/// Transmittance from radius `r` along zenith cosine `mu` to the top.
pub fn transmittance_direct(m: &AtmosphereModel, r: f32, mu: f32, steps: usize) -> Rgb {
    let length = sphere_far(r, mu, m.top_radius_km).max(0.0);
    let dt = length / steps as f32;
    let mut depth = [0.0; 3];
    for i in 0..steps {
        let t = (i as f32 + 0.5) * dt;
        let rp = (r * r + t * t + 2.0 * r * mu * t).sqrt();
        depth = add(depth, scale(medium(m, rp).extinction, dt));
    }
    exp(depth)
}

pub fn rayleigh_phase(c: f32) -> f32 {
    3.0 / (16.0 * PI) * (1.0 + c * c)
}
pub fn mie_phase(g: f32, c: f32) -> f32 {
    let g2 = g * g;
    let k = 3.0 / (8.0 * PI) * (1.0 - g2) / (2.0 + g2);
    k * (1.0 + c * c) / (1.0 + g2 - 2.0 * g * c).max(1e-4).powf(1.5)
}

/// RGB table with clamp-to-edge bilinear filtering at texel centres.
#[derive(Clone, Debug)]
pub struct Table {
    pub size: [usize; 2],
    pub texels: Vec<Rgb>,
}

impl Table {
    fn build(size: [usize; 2], f: impl Fn([f32; 2]) -> Rgb) -> Self {
        let mut texels = Vec::with_capacity(size[0] * size[1]);
        for y in 0..size[1] {
            for x in 0..size[0] {
                texels.push(f([
                    (x as f32 + 0.5) / size[0] as f32,
                    (y as f32 + 0.5) / size[1] as f32,
                ]));
            }
        }
        Self { size, texels }
    }
    pub fn at(&self, x: usize, y: usize) -> Rgb {
        self.texels[y * self.size[0] + x]
    }
    pub fn sample(&self, uv: [f32; 2]) -> Rgb {
        let p = [
            uv[0] * self.size[0] as f32 - 0.5,
            uv[1] * self.size[1] as f32 - 0.5,
        ];
        let base = p.map(f32::floor);
        let f = [p[0] - base[0], p[1] - base[1]];
        let clamp = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
        let x0 = clamp(base[0], self.size[0]);
        let x1 = clamp(base[0] + 1.0, self.size[0]);
        let y0 = clamp(base[1], self.size[1]);
        let y1 = clamp(base[1] + 1.0, self.size[1]);
        let lerp = |a: Rgb, b: Rgb, t: f32| add(scale(a, 1.0 - t), scale(b, t));
        lerp(
            lerp(self.at(x0, y0), self.at(x1, y0), f[0]),
            lerp(self.at(x0, y1), self.at(x1, y1), f[0]),
            f[1],
        )
    }
}

fn horizon_k(m: &AtmosphereModel) -> f32 {
    (m.top_radius_km * m.top_radius_km - m.bottom_radius_km * m.bottom_radius_km)
        .max(0.0)
        .sqrt()
}

pub fn transmittance_uv(m: &AtmosphereModel, size: [usize; 2], r: f32, mu: f32) -> [f32; 2] {
    let h = horizon_k(m);
    let rho = (r * r - m.bottom_radius_km * m.bottom_radius_km)
        .max(0.0)
        .sqrt();
    let d = sphere_far(r, mu, m.top_radius_km).max(0.0);
    let d_min = m.top_radius_km - r;
    let d_max = rho + h;
    let x = [(d - d_min) / (d_max - d_min).max(1e-6), rho / h];
    std::array::from_fn(|i| (x[i] * (size[i] as f32 - 1.0) + 0.5) / size[i] as f32)
}

fn transmittance_rmu(m: &AtmosphereModel, size: [usize; 2], uv: [f32; 2]) -> (f32, f32) {
    let x: [f32; 2] = std::array::from_fn(|i| {
        ((uv[i] * size[i] as f32 - 0.5) / (size[i] as f32 - 1.0)).clamp(0.0, 1.0)
    });
    let h = horizon_k(m);
    let rho = h * x[1];
    let r = (rho * rho + m.bottom_radius_km * m.bottom_radius_km).sqrt();
    let d_min = m.top_radius_km - r;
    let d_max = rho + h;
    let d = d_min + x[0] * (d_max - d_min);
    let mu = if d > 0.0 {
        ((h * h - rho * rho - d * d) / (2.0 * r * d)).clamp(-1.0, 1.0)
    } else {
        1.0
    };
    (r, mu)
}

pub fn scatter_uv(m: &AtmosphereModel, size: [usize; 2], r: f32, mu_s: f32) -> [f32; 2] {
    let x = [
        (0.5 + 0.5 * mu_s).clamp(0.0, 1.0),
        ((r - m.bottom_radius_km) / (m.top_radius_km - m.bottom_radius_km)).clamp(0.0, 1.0),
    ];
    std::array::from_fn(|i| (x[i] * (size[i] as f32 - 1.0) + 0.5) / size[i] as f32)
}

pub fn horizon_elevation(m: &AtmosphereModel, r: f32) -> f32 {
    -(m.bottom_radius_km / r).clamp(0.0, 1.0).acos()
}

pub fn view_uv(
    m: &AtmosphereModel,
    size: [usize; 2],
    r: f32,
    elevation: f32,
    azimuth: f32,
) -> [f32; 2] {
    let h0 = horizon_elevation(m, r);
    let v = if elevation >= h0 {
        0.5 + 0.5 * ((elevation - h0) / (0.5 * PI - h0)).clamp(0.0, 1.0).sqrt()
    } else {
        0.5 - 0.5 * ((h0 - elevation) / (h0 + 0.5 * PI)).clamp(0.0, 1.0).sqrt()
    };
    let x = [(azimuth / PI).clamp(0.0, 1.0), v];
    std::array::from_fn(|i| (x[i] * (size[i] as f32 - 1.0) + 0.5) / size[i] as f32)
}

/// Elevation and azimuth from the sun for a view-table coordinate.
pub fn view_angles(m: &AtmosphereModel, size: [usize; 2], r: f32, uv: [f32; 2]) -> (f32, f32) {
    let x: [f32; 2] = std::array::from_fn(|i| {
        ((uv[i] * size[i] as f32 - 0.5) / (size[i] as f32 - 1.0)).clamp(0.0, 1.0)
    });
    let h0 = horizon_elevation(m, r);
    let elevation = if x[1] >= 0.5 {
        let k = 2.0 * x[1] - 1.0;
        h0 + k * k * (0.5 * PI - h0)
    } else {
        let k = 1.0 - 2.0 * x[1];
        h0 - k * k * (h0 + 0.5 * PI)
    };
    (elevation, x[0] * PI)
}

fn local_dir(elevation: f32, azimuth: f32) -> Rgb {
    let c = elevation.cos();
    [c * azimuth.cos(), elevation.sin(), c * azimuth.sin()]
}
fn local_sun(mu_s: f32) -> Rgb {
    let y = mu_s.clamp(-1.0, 1.0);
    [(1.0 - y * y).max(0.0).sqrt(), y, 0.0]
}

/// Transmittance and multiple-scattering tables for one medium.
pub struct Tables {
    pub model: AtmosphereModel,
    pub transmittance: Table,
    pub scatter: Table,
    scatter_directions: usize,
}

impl Tables {
    /// The full-resolution tables built by the GPU passes.
    pub fn new(m: &AtmosphereModel) -> Self {
        Self::with_sizes(m, TRANSMITTANCE_SIZE, SCATTER_SIZE, SCATTER_DIRECTIONS)
    }

    /// Smaller tables for per-change photometry on the CPU.
    pub fn coarse(m: &AtmosphereModel) -> Self {
        Self::with_sizes(m, [64, 16], [16, 8], 4)
    }

    fn with_sizes(
        m: &AtmosphereModel,
        t_size: [usize; 2],
        s_size: [usize; 2],
        directions: usize,
    ) -> Self {
        let transmittance = Table::build(t_size, |uv| {
            let (r, mu) = transmittance_rmu(m, t_size, uv);
            transmittance_direct(m, r, mu, TRANSMITTANCE_STEPS)
        });
        let mut tables = Self {
            model: *m,
            transmittance,
            scatter: Table {
                size: s_size,
                texels: vec![[0.0; 3]; s_size[0] * s_size[1]],
            },
            scatter_directions: directions,
        };
        let mut texels = Vec::with_capacity(s_size[0] * s_size[1]);
        for y in 0..s_size[1] {
            for x in 0..s_size[0] {
                texels.push(tables.scatter_texel(x, y));
            }
        }
        tables.scatter.texels = texels;
        tables
    }

    pub fn sun_transmittance(&self, r: f32, mu: f32) -> Rgb {
        if hits_ground(&self.model, r, mu) {
            return [0.0; 3];
        }
        self.transmittance.sample(transmittance_uv(
            &self.model,
            self.transmittance.size,
            r,
            mu,
        ))
    }

    pub fn multiple(&self, r: f32, mu_s: f32) -> Rgb {
        self.scatter
            .sample(scatter_uv(&self.model, self.scatter.size, r, mu_s))
    }

    fn scatter_texel(&self, ix: usize, iy: usize) -> Rgb {
        let m = &self.model;
        let size = self.scatter.size;
        let x = [
            ix as f32 / (size[0] - 1) as f32,
            iy as f32 / (size[1] - 1) as f32,
        ];
        let mu_s = 2.0 * x[0] - 1.0;
        let r = m.bottom_radius_km + x[1].max(1e-3) * (m.top_radius_km - m.bottom_radius_km)
            - 1e-3 * x[1];
        let sun = local_sun(mu_s);
        let n = self.scatter_directions as f32;
        let mut second = [0.0; 3];
        let mut transfer = [0.0; 3];
        for a in 0..self.scatter_directions {
            for b in 0..self.scatter_directions {
                let cos_theta = 1.0 - 2.0 * (a as f32 + 0.5) / n;
                let phi = 2.0 * PI * (b as f32 + 0.5) / n;
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let dir = [sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin()];
                let ground = hits_ground(m, r, dir[1]);
                let length = if ground {
                    sphere_near(r, dir[1], m.bottom_radius_km)
                } else {
                    sphere_far(r, dir[1], m.top_radius_km)
                }
                .max(0.0);
                let dt = length / SCATTER_STEPS as f32;
                let mut throughput = [1.0; 3];
                let mut light = [0.0; 3];
                let mut f = [0.0; 3];
                for i in 0..SCATTER_STEPS {
                    let t = (i as f32 + 0.5) * dt;
                    let p = [dir[0] * t, r + dir[1] * t, dir[2] * t];
                    let rp = norm(p);
                    let md = medium(m, rp);
                    let scattering = add(md.rayleigh, [md.mie; 3]);
                    let step = exp(scale(md.extinction, dt));
                    let weight: Rgb =
                        std::array::from_fn(|c| (1.0 - step[c]) / md.extinction[c].max(1e-7));
                    let lit = self.sun_transmittance(rp, dot3(p, sun) / rp);
                    light = add(
                        light,
                        scale(
                            mul(mul(throughput, scattering), mul(lit, weight)),
                            1.0 / (4.0 * PI),
                        ),
                    );
                    f = add(f, mul(mul(throughput, scattering), weight));
                    throughput = mul(throughput, step);
                }
                if ground {
                    let p = [dir[0] * length, r + dir[1] * length, dir[2] * length];
                    let mu = dot3(p, sun) / norm(p);
                    let bounce = scale(
                        mul(
                            self.sun_transmittance(m.bottom_radius_km, mu),
                            m.ground_albedo,
                        ),
                        mu.max(0.0) / PI,
                    );
                    light = add(light, mul(throughput, bounce));
                }
                second = add(second, scale(light, 1.0 / (n * n)));
                transfer = add(transfer, scale(f, 1.0 / (n * n)));
            }
        }
        std::array::from_fn(|c| second[c] / (1.0 - transfer[c].min(0.999)))
    }

    /// In-scattered radiance and transmittance for `illuminance` along a
    /// ray from radius `r` in the sun-aligned frame.
    #[allow(clippy::too_many_arguments)]
    pub fn march(
        &self,
        r: f32,
        mu_s: f32,
        dir: Rgb,
        length: f32,
        steps: usize,
        ground: bool,
        quadratic: bool,
        illuminance: f32,
    ) -> (Rgb, Rgb) {
        let m = &self.model;
        let r0 = r.clamp(m.bottom_radius_km + 1e-3, m.top_radius_km - 1e-3);
        let sun = local_sun(mu_s);
        let c = dot3(dir, sun);
        let phase_r = rayleigh_phase(c);
        let phase_m = mie_phase(m.mie_anisotropy, c);
        let mut radiance = [0.0; 3];
        let mut transmittance = [1.0; 3];
        let mut previous = 0.0;
        for i in 0..steps {
            let mut k = (i as f32 + 1.0) / steps as f32;
            if quadratic {
                k *= k;
            }
            let t1 = length * k;
            let dt = t1 - previous;
            let t = 0.5 * (previous + t1);
            previous = t1;
            let p = [dir[0] * t, r0 + dir[1] * t, dir[2] * t];
            let rp = norm(p);
            let mu = dot3(p, sun) / rp;
            let md = medium(m, rp);
            let single = mul(
                add(scale(md.rayleigh, phase_r), [md.mie * phase_m; 3]),
                self.sun_transmittance(rp, mu),
            );
            let many = mul(add(md.rayleigh, [md.mie; 3]), self.multiple(rp, mu));
            let source = scale(add(single, many), illuminance);
            let step = exp(scale(md.extinction, dt));
            for ch in 0..3 {
                radiance[ch] +=
                    transmittance[ch] * source[ch] * (1.0 - step[ch]) / md.extinction[ch].max(1e-7);
                transmittance[ch] *= step[ch];
            }
        }
        if ground {
            let p = [dir[0] * length, r0 + dir[1] * length, dir[2] * length];
            let mu = dot3(p, sun) / norm(p);
            let bounce = scale(
                mul(
                    self.sun_transmittance(m.bottom_radius_km, mu),
                    m.ground_albedo,
                ),
                illuminance * mu.max(0.0) / PI,
            );
            radiance = add(radiance, mul(transmittance, bounce));
        }
        (radiance, transmittance)
    }

    /// Sky radiance seen from radius `r` (sun-view table texel content).
    pub fn radiance(
        &self,
        r: f32,
        mu_s: f32,
        elevation: f32,
        azimuth: f32,
        illuminance: f32,
        steps: usize,
    ) -> Rgb {
        let m = &self.model;
        let r = r.clamp(m.bottom_radius_km + 1e-3, m.top_radius_km - 1e-3);
        let dir = local_dir(elevation, azimuth);
        let ground = hits_ground(m, r, dir[1]);
        let length = if ground {
            sphere_near(r, dir[1], m.bottom_radius_km)
        } else {
            sphere_far(r, dir[1], m.top_radius_km)
        }
        .max(0.0);
        self.march(r, mu_s, dir, length, steps, ground, true, illuminance)
            .0
    }

    /// Content of one sky-view texel.
    pub fn view_texel(&self, r: f32, mu_s: f32, illuminance: f32, x: usize, y: usize) -> Rgb {
        let uv = [
            (x as f32 + 0.5) / VIEW_SIZE[0] as f32,
            (y as f32 + 0.5) / VIEW_SIZE[1] as f32,
        ];
        let r = r.clamp(
            self.model.bottom_radius_km + 1e-3,
            self.model.top_radius_km - 1e-3,
        );
        let (elevation, azimuth) = view_angles(&self.model, VIEW_SIZE, r, uv);
        self.radiance(r, mu_s, elevation, azimuth, illuminance, VIEW_STEPS)
    }

    /// Content of one aerial-perspective texel: in-scattering and mean
    /// transmittance up to the slice distance.
    #[allow(clippy::too_many_arguments)]
    pub fn aerial_texel(
        &self,
        r: f32,
        mu_s: f32,
        illuminance: f32,
        range_km: f32,
        x: usize,
        y: usize,
        z: usize,
    ) -> [f32; 4] {
        let m = &self.model;
        let r = r.clamp(m.bottom_radius_km + 1e-3, m.top_radius_km - 1e-3);
        let size = [AERIAL_SIZE[0], AERIAL_SIZE[1]];
        let uv = [
            (x as f32 + 0.5) / size[0] as f32,
            (y as f32 + 0.5) / size[1] as f32,
        ];
        let (elevation, azimuth) = view_angles(m, size, r, uv);
        let dir = local_dir(elevation, azimuth);
        let k = (z as f32 + 1.0) / AERIAL_SIZE[2] as f32;
        let mut length = range_km * k * k;
        if hits_ground(m, r, dir[1]) {
            length = length.min(sphere_near(r, dir[1], m.bottom_radius_km));
        }
        let length = length.clamp(0.0, sphere_far(r, dir[1], m.top_radius_km).max(0.0));
        let (l, t) = self.march(
            r,
            mu_s,
            dir,
            length,
            AERIAL_STEPS,
            false,
            false,
            illuminance,
        );
        [l[0], l[1], l[2], (t[0] + t[1] + t[2]) / 3.0]
    }
}
