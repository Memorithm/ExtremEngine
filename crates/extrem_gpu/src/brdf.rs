//! CPU reference of the layered material response evaluated by `pbr.wgsl`.
//!
//! Base layer: height-correlated GGX specular with Schlick Fresnel and Lambert diffuse, plus
//! multiple-scattering energy compensation from a precomputed directional-albedo table. Layers:
//! thin-surface specular transmission replaces part of the diffuse lobe, sheen is added with
//! albedo scaling of the base, and a clear coat attenuates everything beneath it by its Fresnel.
//! All vectors are world-space unit vectors; radiance values are linear.
use crate::SurfaceSample;
use std::f32::consts::PI;
use std::sync::OnceLock;

/// Lookup table resolution (NdotV by perceptual roughness).
pub const LUT_SIZE: usize = 32;
const LUT_SAMPLES: u32 = 512;
/// Smallest perceptual roughness used in shading, avoiding a singular distribution.
pub const MIN_ROUGHNESS: f32 = 0.03;

/// Directional albedo table: `[scale, bias, sheen albedo, 0]` per texel.
///
/// Row `y` is perceptual roughness `y / (LUT_SIZE - 1)`, column `x` is `NdotV` likewise, so the
/// first and last texel centres sit exactly on 0 and 1. A GPU sampler addresses texel `x` at
/// `(x + 0.5) / LUT_SIZE`, i.e. `uv = (value * (LUT_SIZE - 1) + 0.5) / LUT_SIZE`.
/// Specular directional albedo for normal-incidence reflectance `f0` is `f0 * scale + bias`.
pub struct PbrLut {
    texels: Vec<[f32; 4]>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}
fn mul(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn normalize(v: [f32; 3]) -> [f32; 3] {
    scale(v, 1.0 / dot(v, v).sqrt().max(1e-12))
}
fn max3(v: [f32; 3]) -> f32 {
    v[0].max(v[1]).max(v[2])
}

/// GGX normal distribution, `alpha` = perceptual roughness squared.
pub fn d_ggx(n_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let f = n_h * n_h * (a2 - 1.0) + 1.0;
    a2 / (PI * f * f)
}

/// Height-correlated Smith visibility `G / (4 NdotL NdotV)`.
pub fn v_smith(n_v: f32, n_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let gv = n_l * (n_v * n_v * (1.0 - a2) + a2).sqrt();
    let gl = n_v * (n_l * n_l * (1.0 - a2) + a2).sqrt();
    let sum = gv + gl;
    if sum > 0.0 { 0.5 / sum } else { 0.0 }
}

pub fn f_schlick(f0: [f32; 3], v_h: f32) -> [f32; 3] {
    let k = (1.0 - v_h).clamp(0.0, 1.0).powi(5);
    f0.map(|f| f + (1.0 - f) * k)
}

/// Sheen fibre distribution, `alpha` = sheen roughness squared.
pub fn d_charlie(n_h: f32, alpha: f32) -> f32 {
    let alpha = alpha.max(1e-3);
    let inv = 1.0 / alpha;
    let sin2 = (1.0 - n_h * n_h).max(0.0);
    (2.0 + inv) * sin2.powf(inv * 0.5) / (2.0 * PI)
}

/// Sheen visibility for cloth-like fibres.
pub fn v_sheen(n_v: f32, n_l: f32) -> f32 {
    (1.0 / (4.0 * (n_l + n_v - n_l * n_v))).clamp(0.0, 1.0)
}

fn radical_inverse(mut bits: u32) -> f32 {
    bits = bits.reverse_bits();
    bits as f32 * 2.328_306_4e-10
}

impl PbrLut {
    fn generate() -> Self {
        let mut texels = Vec::with_capacity(LUT_SIZE * LUT_SIZE);
        for y in 0..LUT_SIZE {
            let roughness = (y as f32 / (LUT_SIZE - 1) as f32).max(MIN_ROUGHNESS);
            for x in 0..LUT_SIZE {
                let n_v = (x as f32 / (LUT_SIZE - 1) as f32).max(1e-3);
                let (a, b) = integrate_specular(n_v, roughness);
                let sheen = integrate_sheen(n_v, roughness);
                texels.push([a, b, sheen, 0.0]);
            }
        }
        Self { texels }
    }

    /// Process-wide table; generation is deterministic.
    pub fn shared() -> &'static Self {
        static LUT: OnceLock<PbrLut> = OnceLock::new();
        LUT.get_or_init(Self::generate)
    }

    pub fn texels(&self) -> &[[f32; 4]] {
        &self.texels
    }

    /// Bilinear lookup with clamp-to-edge, identical to the GPU sampler at texel centres.
    pub fn lookup(&self, n_v: f32, roughness: f32) -> [f32; 4] {
        let n = (LUT_SIZE - 1) as f32;
        let x = n_v.clamp(0.0, 1.0) * n;
        let y = roughness.clamp(0.0, 1.0) * n;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(LUT_SIZE - 1), (y0 + 1).min(LUT_SIZE - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let t = |x: usize, y: usize| self.texels[y * LUT_SIZE + x];
        std::array::from_fn(|i| {
            let top = t(x0, y0)[i] + (t(x1, y0)[i] - t(x0, y0)[i]) * fx;
            let bottom = t(x0, y1)[i] + (t(x1, y1)[i] - t(x0, y1)[i]) * fx;
            top + (bottom - top) * fy
        })
    }
}

fn integrate_specular(n_v: f32, roughness: f32) -> (f32, f32) {
    let alpha = roughness * roughness;
    let v = [(1.0 - n_v * n_v).sqrt(), 0.0, n_v];
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for i in 0..LUT_SAMPLES {
        let (u1, u2) = (i as f32 / LUT_SAMPLES as f32, radical_inverse(i));
        let phi = 2.0 * PI * u1;
        let cos_t = ((1.0 - u2) / (1.0 + (alpha * alpha - 1.0) * u2)).sqrt();
        let sin_t = (1.0 - cos_t * cos_t).sqrt();
        let h = [sin_t * phi.cos(), sin_t * phi.sin(), cos_t];
        let v_h = dot(v, h);
        let l = add(scale(h, 2.0 * v_h), scale(v, -1.0));
        let (n_l, n_h) = (l[2], h[2]);
        if n_l > 0.0 && v_h > 0.0 {
            // pdf(l) = D * NdotH / (4 VdotH); estimator = F * V * 4 * NdotL * VdotH / NdotH.
            let g = v_smith(n_v, n_l, alpha) * 4.0 * n_l * v_h / n_h;
            let fc = (1.0 - v_h).powi(5);
            a += f64::from((1.0 - fc) * g);
            b += f64::from(fc * g);
        }
    }
    let n = f64::from(LUT_SAMPLES);
    ((a / n) as f32, (b / n) as f32)
}

fn integrate_sheen(n_v: f32, roughness: f32) -> f32 {
    let alpha = roughness * roughness;
    let v = [(1.0 - n_v * n_v).sqrt(), 0.0, n_v];
    let mut sum = 0.0f64;
    let count = LUT_SAMPLES * 2;
    for i in 0..count {
        // Cosine-weighted hemisphere: estimator = f * pi.
        let (u1, u2) = (i as f32 / count as f32, radical_inverse(i));
        let r = u2.sqrt();
        let phi = 2.0 * PI * u1;
        let l = [r * phi.cos(), r * phi.sin(), (1.0 - u2).sqrt()];
        let h = normalize(add(v, l));
        let f = d_charlie(h[2], alpha) * v_sheen(n_v, l[2]);
        sum += f64::from(f * PI);
    }
    ((sum / f64::from(count)) as f32).clamp(0.0, 1.0)
}

/// Shading frame at one point: unit geometric/shading normal, clear-coat normal and view vector.
#[derive(Clone, Copy, Debug)]
pub struct ShadingFrame {
    pub normal: [f32; 3],
    pub clearcoat_normal: [f32; 3],
    pub view: [f32; 3],
}

/// Reflectance at normal incidence for the dielectric part, from the index of refraction.
pub fn dielectric_f0(ior: f32) -> f32 {
    if ior <= 1.0 {
        // ior 0 is the glTF sentinel for an infinitely reflective dielectric.
        return if ior == 0.0 { 1.0 } else { 0.0 };
    }
    let r = (ior - 1.0) / (ior + 1.0);
    r * r
}

struct Lobes {
    f0: [f32; 3],
    diffuse: [f32; 3],
    alpha: f32,
    roughness: f32,
}

fn lobes(s: &SurfaceSample) -> Lobes {
    let roughness = s.roughness.clamp(MIN_ROUGHNESS, 1.0);
    let dielectric = dielectric_f0(s.ior);
    Lobes {
        f0: mix([dielectric; 3], s.base_color, s.metallic),
        diffuse: scale(s.base_color, 1.0 - s.metallic),
        alpha: roughness * roughness,
        roughness,
    }
}

/// Multiple-scattering compensation factor `1 + f0 (1 / E - 1)` for the specular lobe.
pub fn energy_compensation(f0: [f32; 3], n_v: f32, roughness: f32) -> [f32; 3] {
    let lut = PbrLut::shared().lookup(n_v, roughness);
    let e = (lut[0] + lut[1]).max(1e-4);
    f0.map(|f| 1.0 + f * (1.0 / e - 1.0))
}

/// Single- and multiple-scattering specular directional albedo `(Fss*Ess, Fms*Ems)`.
pub fn specular_albedo(f0: [f32; 3], n_v: f32, roughness: f32) -> ([f32; 3], [f32; 3]) {
    let lut = PbrLut::shared().lookup(n_v, roughness);
    let ems = 1.0 - (lut[0] + lut[1]);
    let fss_ess = f0.map(|f| f * lut[0] + lut[1]);
    let fms_ems = std::array::from_fn(|i| {
        let f_avg = f0[i] + (1.0 - f0[i]) / 21.0;
        fss_ess[i] * f_avg / (1.0 - ems * f_avg) * ems
    });
    (fss_ess, fms_ems)
}

/// Energy left for the diffuse lobe after all specular scattering towards the viewer.
pub fn diffuse_weight(f0: [f32; 3], n_v: f32, roughness: f32) -> [f32; 3] {
    let (fss_ess, fms_ems) = specular_albedo(f0, n_v, roughness);
    std::array::from_fn(|i| (1.0 - fss_ess[i] - fms_ems[i]).max(0.0))
}

/// Outgoing radiance towards `frame.view` from one light of `radiance` arriving along `light`.
pub fn evaluate_direct(
    s: &SurfaceSample,
    frame: &ShadingFrame,
    light: [f32; 3],
    radiance: [f32; 3],
) -> [f32; 3] {
    let n = frame.normal;
    let v = frame.view;
    let n_v = dot(n, v).clamp(1e-4, 1.0);
    let n_l_signed = dot(n, light);
    let lobe = lobes(s);
    let mut base = [0.0; 3];
    if n_l_signed > 0.0 {
        let n_l = n_l_signed.min(1.0);
        let h = normalize(add(v, light));
        let (n_h, v_h) = (dot(n, h).clamp(0.0, 1.0), dot(v, h).clamp(0.0, 1.0));
        let f = f_schlick(lobe.f0, v_h);
        let compensation = energy_compensation(lobe.f0, n_v, lobe.roughness);
        let spec = d_ggx(n_h, lobe.alpha) * v_smith(n_v, n_l, lobe.alpha);
        let specular = mul(scale(f, spec), compensation);
        let lambert = scale(lobe.diffuse, (1.0 - s.transmission) / PI);
        let diffuse = mul(diffuse_weight(lobe.f0, n_v, lobe.roughness), lambert);
        base = scale(add(specular, diffuse), n_l * sheen_scaling(s, n_v, n_l));
        if let Some(sheen) = sheen_direct(s, n, v, light, n_v, n_l) {
            base = add(base, sheen);
        }
    } else if s.transmission > 0.0 {
        // Thin surface: mirror the light through the tangent plane and use the same lobe.
        let mirrored = add(light, scale(n, -2.0 * n_l_signed));
        let n_l = (-n_l_signed).min(1.0);
        let h = normalize(add(v, mirrored));
        let (n_h, v_h) = (dot(n, h).clamp(0.0, 1.0), dot(v, h).clamp(0.0, 1.0));
        let f = f_schlick(lobe.f0, v_h);
        let spec = d_ggx(n_h, lobe.alpha) * v_smith(n_v, n_l, lobe.alpha);
        let tint = mul(s.base_color, f.map(|f| 1.0 - f));
        base = scale(tint, spec * n_l * s.transmission * (1.0 - s.metallic));
    }
    let lit = apply_clearcoat(s, frame, light, base);
    mul(lit, radiance)
}

fn sheen_direct(
    s: &SurfaceSample,
    n: [f32; 3],
    v: [f32; 3],
    l: [f32; 3],
    n_v: f32,
    n_l: f32,
) -> Option<[f32; 3]> {
    let strength = max3(s.sheen_color);
    if strength <= 0.0 {
        return None;
    }
    let h = normalize(add(v, l));
    let alpha = s.sheen_roughness.max(0.07).powi(2);
    let lobe = d_charlie(dot(n, h).clamp(0.0, 1.0), alpha) * v_sheen(n_v, n_l);
    Some(scale(s.sheen_color, lobe * n_l))
}

/// Base attenuation below the sheen layer for the given view and light cosines.
fn sheen_scaling(s: &SurfaceSample, n_v: f32, n_l: f32) -> f32 {
    let strength = max3(s.sheen_color);
    if strength <= 0.0 {
        return 1.0;
    }
    let lut = PbrLut::shared();
    let r = s.sheen_roughness.max(0.07);
    let ev = lut.lookup(n_v, r)[2];
    let el = lut.lookup(n_l, r)[2];
    (1.0 - strength * ev).min(1.0 - strength * el).max(0.0)
}

fn apply_clearcoat(
    s: &SurfaceSample,
    frame: &ShadingFrame,
    light: [f32; 3],
    base: [f32; 3],
) -> [f32; 3] {
    let mut base = base;
    if s.clearcoat <= 0.0 {
        return base;
    }
    let nc = frame.clearcoat_normal;
    let c_v = dot(nc, frame.view).clamp(1e-4, 1.0);
    let fc_view = f_schlick([0.04; 3], c_v)[0] * s.clearcoat;
    base = scale(base, 1.0 - fc_view);
    let c_l = dot(nc, light);
    if c_l <= 0.0 {
        return base;
    }
    let h = normalize(add(frame.view, light));
    let r = s.clearcoat_roughness.clamp(MIN_ROUGHNESS, 1.0);
    let alpha = r * r;
    let fc = f_schlick([0.04; 3], dot(frame.view, h).clamp(0.0, 1.0))[0];
    let coat = fc
        * d_ggx(dot(nc, h).clamp(0.0, 1.0), alpha)
        * v_smith(c_v, c_l.min(1.0), alpha)
        * c_l.min(1.0)
        * s.clearcoat;
    add(base, [coat; 3])
}

/// Image-based lighting inputs at one point, all linear radiance.
#[derive(Clone, Copy, Debug)]
pub struct AmbientLight {
    /// Cosine-convolved environment for the shading normal (white Lambert response).
    pub irradiance: [f32; 3],
    /// Environment prefiltered for the base roughness along the reflected direction.
    pub specular: [f32; 3],
    /// Environment prefiltered for the clear-coat roughness along its reflected direction.
    pub clearcoat_specular: [f32; 3],
    /// Radiance seen through the surface along the view ray (thin transmission).
    pub transmitted: [f32; 3],
}

/// Split-sum ambient response with multiple-scattering compensation and all layers.
pub fn evaluate_ambient(s: &SurfaceSample, frame: &ShadingFrame, env: &AmbientLight) -> [f32; 3] {
    let n_v = dot(frame.normal, frame.view).clamp(1e-4, 1.0);
    let lobe = lobes(s);
    let (fss_ess, fms_ems) = specular_albedo(lobe.f0, n_v, lobe.roughness);
    let specular = add(mul(fss_ess, env.specular), mul(fms_ems, env.irradiance));
    let k_d: [f32; 3] = std::array::from_fn(|i| (1.0 - fss_ess[i] - fms_ems[i]).max(0.0));
    let diffuse = mul(mul(lobe.diffuse, k_d), env.irradiance);
    let transmitted = mul(mul(lobe.diffuse, k_d), env.transmitted);
    let diffuse = mix(diffuse, transmitted, s.transmission);
    let mut base = scale(add(specular, diffuse), s.occlusion);
    if max3(s.sheen_color) > 0.0 {
        let r = s.sheen_roughness.max(0.07);
        let albedo = PbrLut::shared().lookup(n_v, r)[2];
        base = scale(base, 1.0 - max3(s.sheen_color) * albedo);
        base = add(
            base,
            scale(mul(s.sheen_color, env.irradiance), albedo * s.occlusion),
        );
    }
    if s.clearcoat > 0.0 {
        let c_v = dot(frame.clearcoat_normal, frame.view).clamp(1e-4, 1.0);
        let r = s.clearcoat_roughness.clamp(MIN_ROUGHNESS, 1.0);
        let c = PbrLut::shared().lookup(c_v, r);
        let coat_albedo = 0.04 * c[0] + c[1];
        let fc = f_schlick([0.04; 3], c_v)[0] * s.clearcoat;
        base = add(
            scale(base, 1.0 - fc),
            scale(
                env.clearcoat_specular,
                coat_albedo * s.clearcoat * s.occlusion,
            ),
        );
    }
    add(base, s.emissive)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n_v: f32) -> ShadingFrame {
        ShadingFrame {
            normal: [0.0, 0.0, 1.0],
            clearcoat_normal: [0.0, 0.0, 1.0],
            view: [(1.0 - n_v * n_v).sqrt(), 0.0, n_v],
        }
    }

    fn uniform_env() -> AmbientLight {
        AmbientLight {
            irradiance: [1.0; 3],
            specular: [1.0; 3],
            clearcoat_specular: [1.0; 3],
            transmitted: [1.0; 3],
        }
    }

    /// Hemispherical integral of the direct response under unit radiance from every direction.
    fn furnace(s: &SurfaceSample, n_v: f32) -> [f32; 3] {
        let f = frame(n_v);
        let (rings, segments) = (256, 256);
        let mut sum = [0.0f64; 3];
        for i in 0..rings {
            let cos_t = (i as f32 + 0.5) / rings as f32;
            let sin_t = (1.0 - cos_t * cos_t).sqrt();
            for j in 0..segments {
                let phi = (j as f32 + 0.5) / segments as f32 * 2.0 * PI;
                let l = [sin_t * phi.cos(), sin_t * phi.sin(), cos_t];
                let r = evaluate_direct(s, &f, l, [1.0; 3]);
                for c in 0..3 {
                    // dw = dcos * dphi; evaluate_direct already includes NdotL.
                    sum[c] += f64::from(r[c]);
                }
            }
        }
        let dw = (1.0 / rings as f64) * (2.0 * std::f64::consts::PI / segments as f64);
        sum.map(|v| (v * dw) as f32)
    }

    #[test]
    fn lut_is_bounded_and_monotonic_in_roughness_at_grazing() {
        let lut = PbrLut::shared();
        for t in lut.texels() {
            assert!(t[0] >= 0.0 && t[1] >= 0.0 && t[0] + t[1] <= 1.01, "{t:?}");
            assert!((0.0..=1.0).contains(&t[2]));
        }
        // Rough surfaces lose more energy to single scattering than smooth ones.
        let smooth = lut.lookup(0.5, 0.1);
        let rough = lut.lookup(0.5, 1.0);
        assert!(smooth[0] + smooth[1] > 0.97, "{smooth:?}");
        assert!(rough[0] + rough[1] < 0.85, "{rough:?}");
    }

    #[test]
    fn white_rough_metal_conserves_energy_only_with_compensation() {
        let s = SurfaceSample {
            base_color: [1.0; 3],
            metallic: 1.0,
            roughness: 1.0,
            ..SurfaceSample::default()
        };
        for n_v in [0.3, 0.7, 1.0] {
            let total = furnace(&s, n_v)[0];
            assert!((total - 1.0).abs() < 0.04, "NdotV {n_v}: {total}");
            let single = PbrLut::shared().lookup(n_v, 1.0);
            assert!(single[0] + single[1] < 0.9);
        }
        let ambient = evaluate_ambient(&s, &frame(0.5), &uniform_env());
        assert!((ambient[0] - 1.0).abs() < 1e-5, "{ambient:?}");
    }

    #[test]
    fn white_dielectric_never_creates_energy() {
        for roughness in [0.05, 0.5, 1.0] {
            let s = SurfaceSample {
                roughness,
                ..SurfaceSample::default()
            };
            for n_v in [0.2, 0.6, 1.0] {
                let total = furnace(&s, n_v)[0];
                assert!(total < 1.03, "r {roughness} NdotV {n_v}: {total}");
                let ambient = evaluate_ambient(&s, &frame(n_v), &uniform_env())[0];
                assert!(ambient <= 1.0 + 1e-4 && ambient > 0.9, "{ambient}");
            }
        }
    }

    #[test]
    fn layers_stay_bounded_in_the_furnace() {
        let coated = SurfaceSample {
            base_color: [0.8, 0.1, 0.1],
            roughness: 0.6,
            clearcoat: 1.0,
            clearcoat_roughness: 0.05,
            ..SurfaceSample::default()
        };
        let cloth = SurfaceSample {
            base_color: [0.2, 0.2, 0.6],
            roughness: 0.9,
            sheen_color: [1.0; 3],
            sheen_roughness: 0.5,
            ..SurfaceSample::default()
        };
        for s in [coated, cloth] {
            let a = evaluate_ambient(&s, &frame(0.6), &uniform_env());
            assert!(a.iter().all(|v| *v <= 1.0 + 1e-3 && *v >= 0.0), "{a:?}");
        }
        // A clear coat adds a sharp highlight along the mirror direction.
        let f = frame(0.8);
        let mirror = [-f.view[0], 0.0, f.view[2]];
        let plain = SurfaceSample {
            clearcoat: 0.0,
            ..coated
        };
        assert!(
            evaluate_direct(&coated, &f, mirror, [1.0; 3])[1]
                > 5.0 * evaluate_direct(&plain, &f, mirror, [1.0; 3])[1]
        );
    }

    #[test]
    fn transmission_passes_light_from_behind_and_trades_diffuse() {
        let glass = SurfaceSample {
            base_color: [0.9, 1.0, 0.9],
            roughness: 0.2,
            transmission: 1.0,
            ..SurfaceSample::default()
        };
        let opaque = SurfaceSample {
            transmission: 0.0,
            ..glass
        };
        let f = frame(1.0);
        let behind = [0.0, 0.0, -1.0];
        assert!(evaluate_direct(&glass, &f, behind, [1.0; 3])[1] > 1.0);
        assert_eq!(evaluate_direct(&opaque, &f, behind, [1.0; 3]), [0.0; 3]);
        let mut env = uniform_env();
        env.transmitted = [0.0, 2.0, 0.0];
        env.irradiance = [0.0; 3];
        env.specular = [0.0; 3];
        let through = evaluate_ambient(&glass, &f, &env);
        assert!(through[1] > 1.5 && through[0] == 0.0, "{through:?}");
    }

    #[test]
    fn ior_controls_dielectric_reflectance() {
        assert!((dielectric_f0(1.5) - 0.04).abs() < 1e-6);
        assert_eq!(dielectric_f0(1.0), 0.0);
        assert_eq!(dielectric_f0(0.0), 1.0);
        assert!(dielectric_f0(2.4) > 0.16);
    }
}
