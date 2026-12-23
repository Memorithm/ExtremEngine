//! Opt-in participating media: volumetric fog lit by the sun and the local
//! lights, and a raymarched cloud layer with its shadow on the ground.
//!
//! The fog fills a camera-aligned froxel volume with the same cascades,
//! light clusters and shadow atlas as the surfaces, and continues in closed
//! form beyond it. Clouds are marched against the physical sky once for the
//! main camera, once for an environment map (reflections, image-based
//! lighting) and once towards the sun for their shadow map. Lengths are
//! metres; [`crate::PhysicalSky::metres_per_unit`] converts world units.
use crate::{MeshError, PhysicalSky, SkyState};
use std::f32::consts::PI;

pub(crate) mod gpu;

/// Contrast at which a black object vanishes, defining the visibility range.
const VISIBILITY_DEPTH: f32 = 3.912;
/// Largest number of froxels of the fog volume.
pub const MAX_FROXELS: u32 = 160 * 90 * 128;

/// Ground fog: constant density up to `base_m`, exponential decay above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightFog {
    /// Meteorological visibility inside the densest layer, in metres.
    pub visibility_m: f32,
    /// Height below which the density is constant, measured from world Y = 0.
    pub base_m: f32,
    /// Height over which the density falls by e above the base. Zero fills
    /// all space uniformly; the sunlight reaching such a fog is not attenuated.
    pub falloff_m: f32,
    /// Fraction of extinguished light that is scattered, per channel.
    pub albedo: [f32; 3],
    /// Forward anisotropy of the droplets in `-0.95..=0.95`.
    pub anisotropy: f32,
    /// Share of the ambient light reaching the fog in `0..=1`; lower it in
    /// interiors, where walls hide the sky.
    pub ambient: f32,
    /// Relative density variation of drifting banks in `0..=1`.
    pub turbulence: f32,
    /// Size of the banks, in metres.
    pub turbulence_scale_m: f32,
    /// Drift along X and Z, in metres per second.
    pub wind: [f32; 2],
    /// Distance covered by the froxel volume; beyond it the fog has no
    /// shadows, local lights or banks.
    pub range_m: f32,
    /// Froxel columns, rows and slices.
    pub grid: [u32; 3],
    /// Lighting samples per froxel in `1..=8`.
    pub samples: u32,
}

impl Default for HeightFog {
    fn default() -> Self {
        Self {
            visibility_m: 600.0,
            base_m: 0.0,
            falloff_m: 30.0,
            albedo: [0.99, 0.99, 0.99],
            anisotropy: 0.6,
            ambient: 1.0,
            turbulence: 0.0,
            turbulence_scale_m: 12.0,
            wind: [0.0; 2],
            range_m: 160.0,
            grid: [160, 90, 64],
            samples: 2,
        }
    }
}

impl HeightFog {
    pub fn validate(&self) -> Result<(), MeshError> {
        let [x, y, z] = self.grid;
        let ok = (1.0..=1.0e6).contains(&self.visibility_m)
            && (-1.0e4..=1.0e4).contains(&self.base_m)
            && (self.falloff_m == 0.0 || (0.1..=1.0e5).contains(&self.falloff_m))
            && self.albedo.iter().all(|a| (0.0..=1.0).contains(a))
            && (-0.95..=0.95).contains(&self.anisotropy)
            && (0.0..=1.0).contains(&self.ambient)
            && (0.0..=1.0).contains(&self.turbulence)
            && (0.1..=1.0e4).contains(&self.turbulence_scale_m)
            && self.wind.iter().all(|w| (-100.0..=100.0).contains(w))
            && (1.0..=5000.0).contains(&self.range_m)
            && [x, y, z].iter().all(|n| (4..=256).contains(n))
            && x * y * z <= MAX_FROXELS
            && (1..=8).contains(&self.samples);
        if ok {
            Ok(())
        } else {
            Err(MeshError::InvalidColor)
        }
    }

    /// Extinction in the densest layer, per metre.
    pub fn extinction(&self) -> f32 {
        VISIBILITY_DEPTH / self.visibility_m
    }

    fn inverse_falloff(&self) -> f32 {
        if self.falloff_m > 0.0 {
            1.0 / self.falloff_m
        } else {
            0.0
        }
    }

    /// Integral of the relative density from the base to `h` above it.
    fn height_integral(&self, h: f32) -> f32 {
        let k = self.inverse_falloff();
        if h <= 0.0 || k <= 0.0 {
            h
        } else {
            (1.0 - (-h * k).exp()) / k
        }
    }

    /// Optical depth between two points in metres, without banks. CPU
    /// reference of the shader's closed form.
    pub fn optical_depth(&self, a: [f32; 3], b: [f32; 3]) -> f32 {
        let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let h = a[1] - self.base_m;
        if d[1].abs() < 0.05 {
            let mid = (h + 0.5 * d[1]).max(0.0);
            return self.extinction() * (-mid * self.inverse_falloff()).exp() * length;
        }
        let slope = d[1] / length;
        self.extinction()
            * ((self.height_integral(h + d[1]) - self.height_integral(h)) / slope).max(0.0)
    }

    /// Optical depth between a height in metres and a light at `sine` above
    /// the horizon. Zero for a uniform fog, which has no top.
    pub fn light_depth(&self, height: f32, sine: f32) -> f32 {
        let k = self.inverse_falloff();
        if k <= 0.0 {
            return 0.0;
        }
        self.extinction() * (1.0 / k - self.height_integral(height - self.base_m)) / sine.max(0.05)
    }
}

/// One layer of water clouds between `base_m` and `base_m + thickness_m`.
/// It is rendered only while the physical sky is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudLayer {
    /// Altitude of the cloud base above the ground sphere, in metres.
    pub base_m: f32,
    pub thickness_m: f32,
    /// Fraction of the ground shaded under a high sun; 1 is a closed deck.
    pub coverage: f32,
    /// Extinction inside the densest cloud, per metre.
    pub extinction: f32,
    /// 0 for flat stratiform decks, 1 for towers narrowing with height.
    pub cumuliform: f32,
    /// Horizontal repeat of the shape noise, in metres. The largest clouds
    /// span about a quarter of it.
    pub scale_m: f32,
    /// Erosion of the edges by fine billows in `0..=1`.
    pub detail: f32,
    /// Drift along X and Z, in metres per second.
    pub wind: [f32; 2],
    /// Forward anisotropy of the droplets in `0..=0.95`.
    pub anisotropy: f32,
    pub view_steps: u32,
    pub light_steps: u32,
    /// Main camera extent divided by the cloud image extent, `1..=4`.
    pub resolution_divisor: u32,
    /// Half extent of the shadow map around the camera, in metres.
    pub shadow_extent_m: f32,
    /// Distance at which the layer has faded into the horizon, in metres.
    pub max_distance_m: f32,
    /// Seconds between two refreshes of the environment map, which feeds
    /// reflections and image-based lighting.
    pub environment_period_s: f32,
}

impl Default for CloudLayer {
    fn default() -> Self {
        Self {
            base_m: 1500.0,
            thickness_m: 1800.0,
            coverage: 0.45,
            extinction: 0.04,
            cumuliform: 0.8,
            scale_m: 9000.0,
            detail: 0.35,
            wind: [8.0, 3.0],
            anisotropy: 0.85,
            view_steps: 64,
            light_steps: 6,
            resolution_divisor: 2,
            shadow_extent_m: 6000.0,
            max_distance_m: 60_000.0,
            environment_period_s: 4.0,
        }
    }
}

impl CloudLayer {
    pub fn validate(&self) -> Result<(), MeshError> {
        let ok = (50.0..=15_000.0).contains(&self.base_m)
            && (50.0..=12_000.0).contains(&self.thickness_m)
            && (0.0..=1.0).contains(&self.coverage)
            && (1e-4..=1.0).contains(&self.extinction)
            && (0.0..=1.0).contains(&self.cumuliform)
            && (500.0..=1.0e5).contains(&self.scale_m)
            && (0.0..=1.0).contains(&self.detail)
            && self.wind.iter().all(|w| (-100.0..=100.0).contains(w))
            && (0.0..=0.95).contains(&self.anisotropy)
            && (8..=256).contains(&self.view_steps)
            && (1..=16).contains(&self.light_steps)
            && (1..=4).contains(&self.resolution_divisor)
            && (500.0..=50_000.0).contains(&self.shadow_extent_m)
            && (5000.0..=200_000.0).contains(&self.max_distance_m)
            && (0.0..=3600.0).contains(&self.environment_period_s);
        if ok {
            Ok(())
        } else {
            Err(MeshError::InvalidColor)
        }
    }

    /// Noise level above which there is cloud, fitted so that the mean shadow
    /// of the layer under a high sun is `coverage` (checked by the tests).
    fn threshold(&self) -> f32 {
        const FIT: [f32; 11] = [
            0.79, 0.646, 0.595, 0.559, 0.529, 0.5015, 0.4735, 0.4445, 0.4095, 0.3615, 0.25,
        ];
        let x = self.coverage * 10.0;
        let i = (x as usize).min(9);
        let fit = FIT[i] + (FIT[i + 1] - FIT[i]) * (x - i as f32);
        // Flat clouds keep their width up to the top, erosion and thin layers
        // let more light through.
        let flat = 0.08 * (1.0 - 1.25 * self.cumuliform).max(0.0).powf(1.6);
        let eroded = 0.067 * (self.detail - 0.35);
        let thin = 0.037
            * (72.0 / (self.extinction * self.thickness_m))
                .ln()
                .clamp(0.0, 2.0);
        // The last twentieth fills the remaining gaps into a solid deck.
        let closing = ((self.coverage - 0.95) * 20.0).max(0.0);
        fit + flat - eroded - thin - 1.8 * closing * closing
    }

    /// Mean fraction of direct sunlight crossing the layer.
    pub fn mean_sunlight(&self) -> f32 {
        1.0 - self.coverage
    }

    /// Fraction of the light entering the top of a covered area that leaves
    /// its base diffusely (two-stream estimate for non-absorbing droplets).
    pub fn diffuse_transmission(&self) -> f32 {
        let filled = 0.35 + 0.65 * self.coverage * self.coverage;
        let depth = self.extinction * self.thickness_m * filled;
        1.0 / (1.0 + 0.75 * (1.0 - self.anisotropy) * depth)
    }
}

/// Participating media of a frame, see [`crate::MeshRenderer::set_volumetrics`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Volumetrics {
    pub fog: Option<HeightFog>,
    pub clouds: Option<CloudLayer>,
    /// Clock driving the wind, in seconds.
    pub time_s: f32,
}

impl Volumetrics {
    pub fn validate(&self) -> Result<(), MeshError> {
        if !(0.0..=1.0e7).contains(&self.time_s) {
            return Err(MeshError::InvalidColor);
        }
        self.fog.as_ref().map_or(Ok(()), HeightFog::validate)?;
        self.clouds.as_ref().map_or(Ok(()), CloudLayer::validate)
    }
}

impl SkyState {
    /// Photometric state below a cloud layer: the mean diffuse light of the
    /// covered and open parts of the sky, and an automatic exposure metering
    /// sunlit ground until the deck closes. The sun transmittance is left
    /// to the shadow map. Above the layer the state is unchanged.
    pub fn under_clouds(&self, sky: &PhysicalSky, layer: &CloudLayer, eye_y: f32) -> Self {
        let altitude = sky.origin_altitude_m + eye_y * sky.metres_per_unit;
        if altitude > layer.base_m + layer.thickness_m {
            return *self;
        }
        let f = layer.coverage;
        let through = layer.diffuse_transmission();
        let sky_illuminance: [f32; 3] = std::array::from_fn(|c| {
            let clear = self.sky_illuminance[c];
            clear * (1.0 - f) + f * through * (clear + self.direct_illuminance[c])
        });
        let mut state = Self {
            sky_illuminance,
            direct_illuminance: self.direct_illuminance.map(|e| e * layer.mean_sunlight()),
            ..*self
        };
        if let crate::Exposure::Auto { compensation } = sky.exposure {
            let sun = crate::sky::luminance(self.sun_transmittance) * sky.sun_illuminance_lux;
            let incident = sun * (1.0 - f * f) + crate::sky::luminance(sky_illuminance);
            state.ev100 = (crate::sky::ev100_from_luminance(0.18 * incident / PI) - compensation)
                .clamp(
                    *crate::sky::EV100_RANGE.start(),
                    *crate::sky::EV100_RANGE.end(),
                );
            state.exposure = crate::sky::exposure_from_ev100(state.ev100);
        }
        state
    }
}

/// Everything the uniform block needs about one frame.
pub(crate) struct FrameInputs {
    pub camera: [f32; 16],
    pub eye: [f32; 3],
    pub extent: (u32, u32),
    /// Unit direction and irradiance of the frame light.
    pub light: ([f32; 3], [f32; 3]),
    /// Mean pre-exposed sky radiance without and under the clouds.
    pub sky: [f32; 3],
    pub under: [f32; 3],
    pub metres_per_unit: f32,
    pub origin_altitude_m: f32,
    pub planet_radius_m: f32,
    /// The physical sky tables are valid, so clouds can be drawn.
    pub physical: bool,
}

pub(crate) const UNIFORM_FLOATS: usize = 32 + 17 * 4;
/// First float after the two matrices.
const BLOCK: usize = 32;
/// First float of the block that locates the maps in their buffer.
pub(crate) const STORE: usize = 60;
const GROUND_ALBEDO: f32 = 0.2;
pub(crate) const SHADOW_SIDE: u32 = 512;

impl Volumetrics {
    /// Clouds drawn this frame.
    pub(crate) fn active_clouds(&self, physical: bool) -> Option<&CloudLayer> {
        self.clouds
            .as_ref()
            .filter(|c| physical && c.coverage > 0.0)
    }

    /// Diffuse light added to the surfaces by the fog above the eye, as an
    /// ambient radiance: half of what the layer removes from the sun beam
    /// and scatters again.
    pub(crate) fn fog_fill(&self, light: ([f32; 3], f32), eye_m: f32) -> f32 {
        let Some(fog) = &self.fog else { return 0.0 };
        let sine = light.0[1].max(0.0);
        let depth = fog.light_depth(eye_m, sine);
        let lost = 1.0 - (-depth).exp();
        0.5 * light.1 * sine * lost / (1.0 + 0.75 * (1.0 - fog.anisotropy) * depth) / PI
    }

    /// `VolumetricFrame` of `common.wgsl`.
    pub(crate) fn uniform(&self, f: &FrameInputs) -> [f32; UNIFORM_FLOATS] {
        let mut out = [0.0; UNIFORM_FLOATS];
        let perspective = f.camera[3] != 0.0 || f.camera[7] != 0.0 || f.camera[11] != 0.0;
        let inverse = crate::cascades::inverse(&f.camera);
        let clouds = self.active_clouds(f.physical);
        if let Some(inverse) = &inverse {
            for (dst, v) in out.iter_mut().zip(inverse) {
                *dst = *v as f32;
            }
        }
        out[16..32].copy_from_slice(&f.camera);
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let (sun, e) = f.light;
        let shade = clouds.map_or(1.0, CloudLayer::mean_sunlight);
        let ground: [f32; 3] = std::array::from_fn(|c| {
            GROUND_ALBEDO * (e[c] * sun[1].max(0.0) * shade / PI + f.under[c])
        });
        let share = self.fog.map_or(0.0, |fog| 0.5 * fog.ambient);
        let mist: [f32; 3] = std::array::from_fn(|c| share * (f.under[c] + ground[c]));
        // The last two rows locate the maps and are filled by their owner.
        let mut rows = [[0.0f32; 4]; 17];
        rows[0] = [f.eye[0], f.eye[1], f.eye[2], f.metres_per_unit];
        rows[1] = [sun[0], sun[1], sun[2], f.origin_altitude_m];
        rows[2] = [e[0], e[1], e[2], on(self.fog.is_some())];
        rows[3] = [f.sky[0], f.sky[1], f.sky[2], on(clouds.is_some())];
        rows[4] = [mist[0], mist[1], mist[2], 0.0];
        rows[5] = [ground[0], ground[1], ground[2], on(f.physical)];
        let main = perspective && inverse.is_some();
        rows[9] = [0.0, 0.0, on(main), 1.0];
        // Offsets wrap at whole periods, keeping lookups precise over time.
        let drift = |w: f32, period: f32| {
            (f64::from(w) * f64::from(self.time_s)).rem_euclid(f64::from(period)) as f32
        };
        if let Some(fog) = &self.fog {
            let scale = fog.turbulence_scale_m;
            rows[6] = [
                fog.extinction(),
                fog.inverse_falloff(),
                fog.base_m,
                fog.range_m,
            ];
            rows[7] = [fog.albedo[0], fog.albedo[1], fog.albedo[2], fog.anisotropy];
            rows[8] = [
                fog.turbulence,
                1.0 / scale,
                fog.wind[0] * self.time_s,
                fog.wind[1] * self.time_s,
            ];
            if main {
                let [x, y, z] = fog.grid.map(|n| n as f32);
                rows[9] = [x, y, z, fog.samples as f32];
            }
        }
        rows[13][1] = 1.0;
        if let Some(c) = clouds {
            // The wide variation repeats at 1/0.137 of the noise period.
            let period = c.scale_m * 1000.0;
            rows[10] = [c.base_m, c.thickness_m, c.coverage, c.extinction];
            rows[11] = [1.0 / c.scale_m, c.detail, c.cumuliform, c.threshold()];
            rows[12] = [
                drift(c.wind[0], period),
                drift(c.wind[1], period),
                c.view_steps as f32,
                c.light_steps as f32,
            ];
            rows[13] = [
                c.anisotropy,
                c.mean_sunlight(),
                c.max_distance_m,
                f.planet_radius_m,
            ];
            // Snap the map to its texels so shadows do not swim with the eye.
            let texel = 2.0 * c.shadow_extent_m / SHADOW_SIDE as f32;
            let rise = (c.base_m - f.eye[1] * f.metres_per_unit - f.origin_altitude_m).max(0.0);
            let centre = [0usize, 2].map(|i| {
                let at = f.eye[i] * f.metres_per_unit + sun[i] * rise / sun[1].max(0.05);
                (at / texel).round() * texel
            });
            rows[14] = [
                centre[0],
                centre[1],
                c.shadow_extent_m,
                on(sun[1] > 0.0 && e.iter().any(|v| *v > 0.0)),
            ];
        }
        out[BLOCK..].copy_from_slice(rows.as_flattened());
        out
    }
}

#[cfg(test)]
mod tests;
