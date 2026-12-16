//! Unidirectional path tracing with direct sun sampling and Russian roulette.
use crate::bvh::{Bvh, Ray};
use crate::geometry::v3;
use crate::image::LinearImage;
use crate::sampling::{Bsdf, Frame, Sampler};
use crate::scene::{Scene, SceneError};
use extrem_math::Vec3;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Fraction of the roughest lobe seen so far imposed on later vertices.
const REGULARISATION: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub samples_per_pixel: u32,
    /// Scattering events after the camera hit; 0 renders direct light only.
    pub max_bounces: u32,
    pub seed: u32,
    /// Worker threads; `None` uses the available parallelism. Never changes the image.
    pub threads: Option<usize>,
}

impl RenderSettings {
    pub const fn new(width: u32, height: u32, samples_per_pixel: u32) -> Self {
        Self {
            width,
            height,
            samples_per_pixel,
            max_bounces: 8,
            seed: 0,
            threads: None,
        }
    }

    fn is_valid(&self) -> bool {
        (1..=8192).contains(&self.width)
            && (1..=8192).contains(&self.height)
            && (1..=1 << 20).contains(&self.samples_per_pixel)
            && self.max_bounces <= 64
            && self.threads != Some(0)
    }
}

/// Renders the linear radiance image of `scene`.
pub fn render(scene: &Scene, settings: &RenderSettings) -> Result<LinearImage, SceneError> {
    scene.validate()?;
    if !settings.is_valid() {
        return Err(SceneError::Camera);
    }
    let bvh = Bvh::build(scene);
    Ok(render_with(scene, &bvh, settings))
}

/// A reference image with an estimate of its remaining Monte Carlo noise.
pub struct ConvergedImage {
    /// Average of two independent halves.
    pub image: LinearImage,
    /// Root-mean-square difference of the two display-encoded halves divided
    /// by √2: the noise of one half, so a conservative bound for the average.
    pub display_noise: f32,
}

/// Renders two independently seeded halves of `samples_per_pixel` and merges
/// them, measuring how converged the result is.
pub fn render_converged(
    scene: &Scene,
    settings: &RenderSettings,
) -> Result<ConvergedImage, SceneError> {
    scene.validate()?;
    if !settings.is_valid() || settings.samples_per_pixel < 2 {
        return Err(SceneError::Camera);
    }
    let bvh = Bvh::build(scene);
    let half = RenderSettings {
        samples_per_pixel: settings.samples_per_pixel / 2,
        ..*settings
    };
    let a = render_with(scene, &bvh, &half);
    let b = render_with(
        scene,
        &bvh,
        &RenderSettings {
            seed: settings.seed ^ 0xa511_e9b3,
            ..half
        },
    );
    let da = a.to_display(1.0);
    let db = b.to_display(1.0);
    let mut sum = 0.0f64;
    for (x, y) in da.pixels.iter().zip(&db.pixels) {
        for c in 0..3 {
            let d = (f64::from(x[c]) - f64::from(y[c])) / 255.0;
            sum += d * d;
        }
    }
    let rms = (sum / (da.pixels.len() * 3) as f64).sqrt();
    let image = LinearImage {
        width: a.width,
        height: a.height,
        pixels: a
            .pixels
            .iter()
            .zip(&b.pixels)
            .map(|(x, y)| [0, 1, 2].map(|c| 0.5 * (x[c] + y[c])))
            .collect(),
    };
    Ok(ConvergedImage {
        image,
        display_noise: (rms / std::f64::consts::SQRT_2) as f32,
    })
}

fn render_with(scene: &Scene, bvh: &Bvh, settings: &RenderSettings) -> LinearImage {
    let width = settings.width as usize;
    let height = settings.height as usize;
    let threads = settings
        .threads
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .min(height);
    let next_row = AtomicUsize::new(0);
    let rows = Mutex::new(vec![Vec::new(); height]);
    let context = Context::new(scene, bvh, settings);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let y = next_row.fetch_add(1, Ordering::Relaxed);
                    if y >= height {
                        break;
                    }
                    let row: Vec<[f32; 3]> = (0..width).map(|x| context.pixel(x, y)).collect();
                    if let Ok(mut rows) = rows.lock() {
                        rows[y] = row;
                    }
                }
            });
        }
    });
    let rows = rows.into_inner().unwrap_or_default();
    LinearImage {
        width: settings.width,
        height: settings.height,
        pixels: rows.into_iter().flatten().collect(),
    }
}

struct Context<'a> {
    bvh: &'a Bvh,
    settings: RenderSettings,
    origin: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    tan_half: f32,
    aspect: f32,
    sun_direction: Vec3,
    sun_irradiance: Vec3,
    sky: Vec3,
    bsdfs: Vec<Bsdf>,
    epsilon: f32,
}

impl<'a> Context<'a> {
    fn new(scene: &Scene, bvh: &'a Bvh, settings: &RenderSettings) -> Self {
        let (right, up, forward) = scene.camera.basis();
        let sun = &scene.sun;
        // Irradiance on a surface facing the sun.
        let sun_irradiance = v3(sun.color) * sun.intensity;
        let extent = scene
            .objects
            .iter()
            .flat_map(|o| o.shape.positions.iter().map(|&p| o.world_position(p)))
            .fold(1.0f32, |m, p| {
                m.max(p.x.abs()).max(p.y.abs()).max(p.z.abs())
            });
        Self {
            bvh,
            settings: *settings,
            origin: v3(scene.camera.position),
            right,
            up,
            forward,
            tan_half: (scene.camera.fov_y * 0.5).tan(),
            aspect: settings.width as f32 / settings.height as f32,
            sun_direction: v3(sun.direction_to_light).normalized(),
            sun_irradiance,
            sky: v3(scene.sky.radiance),
            bsdfs: bvh.materials.iter().map(Bsdf::new).collect(),
            epsilon: extent * 2e-5,
        }
    }

    fn pixel(&self, x: usize, y: usize) -> [f32; 3] {
        let s = &self.settings;
        let index = (y * s.width as usize + x) as u32;
        let mut sum = [0.0f64; 3];
        for sample in 0..s.samples_per_pixel {
            let mut rng = Sampler::new(index, sample, s.seed);
            let px = (x as f32 + rng.next()) / s.width as f32;
            let py = (y as f32 + rng.next()) / s.height as f32;
            let ndc_x = 2.0 * px - 1.0;
            let ndc_y = 1.0 - 2.0 * py;
            let direction = (self.forward
                + self.right * (ndc_x * self.tan_half * self.aspect)
                + self.up * (ndc_y * self.tan_half))
                .normalized();
            let l = self.radiance(
                Ray {
                    origin: self.origin,
                    direction,
                },
                &mut rng,
            );
            for c in 0..3 {
                sum[c] += f64::from(l[c]);
            }
        }
        let n = f64::from(s.samples_per_pixel);
        sum.map(|c| (c / n) as f32)
    }

    fn radiance(&self, mut ray: Ray, rng: &mut Sampler) -> [f32; 3] {
        let mut throughput = Vec3::ONE;
        let mut result = Vec3::ZERO;
        let mut bounce = 0;
        let mut path_alpha = 0.0f32;
        loop {
            let Some(hit) = self.bvh.intersect(&ray, f32::INFINITY) else {
                result += throughput.component_mul(self.sky);
                break;
            };
            let triangle = &self.bvh.triangles[hit.triangle as usize];
            let material = &self.bvh.materials[triangle.material as usize];
            result += throughput.component_mul(v3(material.emission));
            let wo_world = ray.direction * -1.0;
            let mut ng = triangle.geometric_normal();
            if ng.dot(wo_world) < 0.0 {
                ng *= -1.0;
            }
            let mut ns = triangle.shading_normal(hit.u, hit.v);
            if ns.dot(ng) < 0.0 {
                ns *= -1.0;
            }
            // An interpolated normal facing away from the viewer falls back
            // to the geometric normal.
            let frame = if ns.dot(wo_world) > 1e-6 {
                Frame::new(ns)
            } else {
                Frame::new(ng)
            };
            let wo = frame.to_local(wo_world);
            let position = ray.origin + ray.direction * hit.t;
            let own = self.bsdfs[triangle.material as usize];
            let bsdf = &own.widened(path_alpha * REGULARISATION);
            path_alpha = path_alpha.max(own.alpha());

            // Direct sun light: a delta direction, so only next-event estimation.
            let sun_local = frame.to_local(self.sun_direction);
            if sun_local.z > 0.0 && self.sun_direction.dot(ng) > 0.0 {
                let shadow = Ray {
                    origin: position + ng * self.epsilon,
                    direction: self.sun_direction,
                };
                if !self.bvh.occluded(&shadow, f32::INFINITY) {
                    let f = bsdf.eval(wo, sun_local);
                    result += throughput
                        .component_mul(f)
                        .component_mul(self.sun_irradiance)
                        * sun_local.z;
                }
            }

            if bounce == self.settings.max_bounces {
                break;
            }
            let (u0, u1, u2) = (rng.next(), rng.next(), rng.next());
            let Some(wi) = bsdf.sample(wo, u0, u1, u2) else {
                break;
            };
            let pdf = bsdf.pdf(wo, wi);
            if pdf <= 1e-8 {
                break;
            }
            let wi_world = frame.to_world(wi);
            if wi_world.dot(ng) <= 0.0 {
                break;
            }
            throughput = throughput.component_mul(bsdf.eval(wo, wi)) * (wi.z / pdf);
            bounce += 1;
            if bounce >= 3 {
                let survive = throughput.x.max(throughput.y).max(throughput.z).min(0.95);
                if rng.next() >= survive {
                    break;
                }
                throughput *= 1.0 / survive;
            }
            ray = Ray {
                origin: position + ng * self.epsilon,
                direction: wi_world,
            };
        }
        [result.x, result.y, result.z]
    }
}
