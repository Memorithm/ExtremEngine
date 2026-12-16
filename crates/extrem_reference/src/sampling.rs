//! Counter-based random numbers and the metallic-roughness scattering model.
use crate::geometry::Material;
use extrem_math::Vec3;
use std::f32::consts::PI;

/// Integer avalanche mix; every output bit depends on every input bit.
#[inline]
pub(crate) fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// Random stream of one camera path. Seeded only from the pixel, the sample
/// index and the render seed, so results never depend on thread scheduling.
pub(crate) struct Sampler {
    state: u32,
}

impl Sampler {
    pub fn new(pixel: u32, sample: u32, seed: u32) -> Self {
        Self {
            state: mix(pixel ^ mix(sample.wrapping_mul(0x9e37_79b9) ^ mix(seed ^ 0x5bd1_e995))),
        }
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(747_796_405)
            .wrapping_add(2_891_336_453);
        let word =
            ((self.state >> ((self.state >> 28) + 4)) ^ self.state).wrapping_mul(277_803_737);
        (word >> 22) ^ word
    }

    /// Uniform in [0, 1).
    #[inline]
    pub fn next(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
}

/// Orthonormal basis around a unit normal (z axis = normal).
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub t: Vec3,
    pub b: Vec3,
    pub n: Vec3,
}

impl Frame {
    pub fn new(n: Vec3) -> Self {
        let sign = if n.z >= 0.0 { 1.0 } else { -1.0 };
        let a = -1.0 / (sign + n.z);
        let b = n.x * n.y * a;
        Self {
            t: Vec3::new(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x),
            b: Vec3::new(b, sign + n.y * n.y * a, -n.y),
            n,
        }
    }

    pub fn to_local(self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.t), v.dot(self.b), v.dot(self.n))
    }

    pub fn to_world(self, v: Vec3) -> Vec3 {
        self.t * v.x + self.b * v.y + self.n * v.z
    }
}

/// Precomputed lobe parameters of one material.
#[derive(Clone, Copy)]
pub(crate) struct Bsdf {
    base: Vec3,
    metallic: f32,
    alpha: f32,
    /// Probability of sampling the specular lobe.
    specular_probability: f32,
}

#[inline]
fn schlick_weight(cos: f32) -> f32 {
    let m = (1.0 - cos).clamp(0.0, 1.0);
    let m2 = m * m;
    m2 * m2 * m
}

impl Bsdf {
    pub fn new(material: &Material) -> Self {
        let r = material.roughness;
        let metallic = material.metallic;
        Self {
            base: Vec3::new(
                material.base_color[0],
                material.base_color[1],
                material.base_color[2],
            ),
            metallic,
            alpha: (r * r).max(1e-4),
            specular_probability: if metallic >= 1.0 {
                1.0
            } else {
                0.25 + 0.75 * metallic
            },
        }
    }

    /// Path regularisation: widens the lobe to at least `alpha`. Used after
    /// a rough vertex so that sharp sun glints seen through a rough bounce
    /// (indirect caustics) blur instead of producing unconverged sparkles.
    /// Directly visible surfaces and mirror chains are never altered.
    pub fn widened(mut self, alpha: f32) -> Self {
        self.alpha = self.alpha.max(alpha);
        self
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    /// GGX normal distribution for a local half vector.
    fn distribution(&self, h: Vec3) -> f32 {
        let a2 = self.alpha * self.alpha;
        let d = h.z * h.z * (a2 - 1.0) + 1.0;
        a2 / (PI * d * d)
    }

    fn lambda(&self, v: Vec3) -> f32 {
        let a2 = self.alpha * self.alpha;
        let c2 = v.z * v.z;
        let t2 = (1.0 - c2).max(0.0) / c2.max(1e-12);
        0.5 * ((1.0 + a2 * t2).sqrt() - 1.0)
    }

    fn g1(&self, v: Vec3) -> f32 {
        1.0 / (1.0 + self.lambda(v))
    }

    /// Height-correlated masking-shadowing.
    fn g2(&self, wo: Vec3, wi: Vec3) -> f32 {
        1.0 / (1.0 + self.lambda(wo) + self.lambda(wi))
    }

    /// BRDF value (without the cosine) for local unit directions.
    pub fn eval(&self, wo: Vec3, wi: Vec3) -> Vec3 {
        if wo.z <= 0.0 || wi.z <= 0.0 {
            return Vec3::ZERO;
        }
        let h = (wo + wi).normalized();
        let voh = wo.dot(h).max(0.0);
        let w = schlick_weight(voh);
        let specular = self.distribution(h) * self.g2(wo, wi) / (4.0 * wo.z * wi.z);
        let f_dielectric = 0.04 + 0.96 * w;
        let dielectric =
            self.base * ((1.0 - f_dielectric) / PI) + Vec3::ONE * (f_dielectric * specular);
        let f_metal = self.base + (Vec3::ONE - self.base) * w;
        let metal = f_metal * specular;
        dielectric * (1.0 - self.metallic) + metal * self.metallic
    }

    /// Density, per solid angle, of `sample` producing `wi`.
    pub fn pdf(&self, wo: Vec3, wi: Vec3) -> f32 {
        if wo.z <= 0.0 || wi.z <= 0.0 {
            return 0.0;
        }
        let h = (wo + wi).normalized();
        let voh = wo.dot(h);
        let specular = if voh > 0.0 {
            self.g1(wo) * self.distribution(h) / (4.0 * wo.z)
        } else {
            0.0
        };
        let diffuse = wi.z / PI;
        let p = self.specular_probability;
        p * specular + (1.0 - p) * diffuse
    }

    /// Samples a local incident direction: visible GGX normals for the
    /// specular lobe, cosine-weighted hemisphere for the diffuse lobe.
    pub fn sample(&self, wo: Vec3, u0: f32, u1: f32, u2: f32) -> Option<Vec3> {
        let wi = if u0 < self.specular_probability {
            let h = self.sample_visible_normal(wo, u1, u2);
            h * (2.0 * wo.dot(h)) - wo
        } else {
            let r = u1.sqrt();
            let phi = 2.0 * PI * u2;
            Vec3::new(r * phi.cos(), r * phi.sin(), (1.0 - u1).max(0.0).sqrt())
        };
        (wi.z > 0.0).then_some(wi)
    }

    fn sample_visible_normal(&self, wo: Vec3, u1: f32, u2: f32) -> Vec3 {
        let a = self.alpha;
        // Stretch to the unit-roughness configuration.
        let vh = Vec3::new(a * wo.x, a * wo.y, wo.z).normalized();
        let len2 = vh.x * vh.x + vh.y * vh.y;
        let t1 = if len2 > 0.0 {
            Vec3::new(-vh.y, vh.x, 0.0) * (1.0 / len2.sqrt())
        } else {
            Vec3::X
        };
        let t2 = vh.cross(t1);
        let r = u1.sqrt();
        let phi = 2.0 * PI * u2;
        let p1 = r * phi.cos();
        let s = 0.5 * (1.0 + vh.z);
        let p2 = (1.0 - s) * (1.0 - p1 * p1).max(0.0).sqrt() + s * r * phi.sin();
        let p3 = (1.0 - p1 * p1 - p2 * p2).max(0.0).sqrt();
        let nh = t1 * p1 + t2 * p2 + vh * p3;
        Vec3::new(a * nh.x, a * nh.y, nh.z.max(1e-6)).normalized()
    }
}
