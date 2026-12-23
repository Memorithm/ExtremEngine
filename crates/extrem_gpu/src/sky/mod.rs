//! Opt-in physical atmosphere: a participating medium of molecules, aerosols
//! and an absorbing ozone layer around a spherical ground, lit by the sun in
//! photometric units.
//!
//! The GPU authority fills four lookup tables (transmittance, multiple
//! scattering, sky view and aerial perspective) with compute passes. The CPU
//! reference in [`mod@reference`] integrates the same equations and is the oracle
//! for those tables. Radiance reaching the image is pre-exposed: luminance in
//! cd/m² multiplied by the photographic exposure derived from EV100.
use crate::{MeshError, MeshLight};

pub(crate) mod gpu;
pub mod reference;

/// Physical constants of the medium. Lengths in kilometres, coefficients
/// per kilometre, linear RGB channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereModel {
    pub bottom_radius_km: f32,
    pub top_radius_km: f32,
    pub rayleigh_scattering: [f32; 3],
    pub rayleigh_scale_height_km: f32,
    pub mie_scattering: f32,
    pub mie_absorption: f32,
    pub mie_scale_height_km: f32,
    /// Forward anisotropy of the aerosol phase function in `0..0.95`.
    pub mie_anisotropy: f32,
    pub ozone_absorption: [f32; 3],
    pub ozone_center_km: f32,
    pub ozone_half_width_km: f32,
    pub ground_albedo: [f32; 3],
}

impl AtmosphereModel {
    /// Clear terrestrial air at sea level.
    pub const fn earth() -> Self {
        Self {
            bottom_radius_km: 6360.0,
            top_radius_km: 6460.0,
            rayleigh_scattering: [5.802e-3, 13.558e-3, 33.1e-3],
            rayleigh_scale_height_km: 8.0,
            mie_scattering: 3.996e-3,
            mie_absorption: 0.444e-3,
            mie_scale_height_km: 1.2,
            mie_anisotropy: 0.8,
            ozone_absorption: [0.650e-3, 1.881e-3, 0.085e-3],
            ozone_center_km: 25.0,
            ozone_half_width_km: 15.0,
            ground_albedo: [0.3; 3],
        }
    }

    /// Multiplies the aerosol density, e.g. 4 for a hazy summer afternoon.
    pub fn with_turbidity(mut self, factor: f32) -> Self {
        self.mie_scattering *= factor;
        self.mie_absorption *= factor;
        self
    }

    pub fn validate(&self) -> Result<(), MeshError> {
        let thickness = self.top_radius_km - self.bottom_radius_km;
        let mie = [self.mie_scattering, self.mie_absorption];
        let ok = (100.0..=1.0e5).contains(&self.bottom_radius_km)
            && (1.0..=1000.0).contains(&thickness)
            && self
                .rayleigh_scattering
                .iter()
                .chain(&self.ozone_absorption)
                .chain(&mie)
                .all(|c| (0.0..=1.0).contains(c))
            && [
                self.rayleigh_scale_height_km,
                self.mie_scale_height_km,
                self.ozone_half_width_km,
            ]
            .iter()
            .all(|h| (0.01..=thickness).contains(h))
            && (0.0..=thickness).contains(&self.ozone_center_km)
            && (0.0..0.95).contains(&self.mie_anisotropy)
            && self.ground_albedo.iter().all(|a| (0.0..=1.0).contains(a));
        if ok {
            Ok(())
        } else {
            Err(MeshError::InvalidColor)
        }
    }
}

impl Default for AtmosphereModel {
    fn default() -> Self {
        Self::earth()
    }
}

/// How luminance maps to the stored frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Exposure {
    /// Fixed exposure value at ISO 100.
    Manual { ev100: f32 },
    /// Meters the light falling on a mid-grey card facing the sun under the
    /// whole sky, then offsets the result by `compensation` stops.
    Auto { compensation: f32 },
}

/// Photographic exposure for an exposure value at ISO 100: the reciprocal
/// of the luminance that saturates a sensor with a 1.2 headroom.
pub fn exposure_from_ev100(ev100: f32) -> f32 {
    1.0 / (1.2 * ev100.exp2())
}

/// Exposure value at ISO 100 that renders `luminance` (cd/m²) as the
/// reflected-light meter reference, with calibration constant 12.5.
pub fn ev100_from_luminance(luminance: f32) -> f32 {
    (luminance.max(1e-6) * 100.0 / 12.5).log2()
}

pub const EV100_RANGE: std::ops::RangeInclusive<f32> = -6.0..=18.0;

/// Complete opt-in sky description for [`crate::MeshRenderer::set_physical_sky`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalSky {
    pub model: AtmosphereModel,
    /// Unit world direction towards the sun centre.
    pub sun_direction: [f32; 3],
    /// Solar illuminance at the top of the atmosphere, in lux.
    pub sun_illuminance_lux: f32,
    /// Angular radius of the solar disc, in radians.
    pub sun_angular_radius: f32,
    pub exposure: Exposure,
    /// Altitude of world Y = 0 above the ground sphere, in metres.
    pub origin_altitude_m: f32,
    /// Length of one world unit, in metres.
    pub metres_per_unit: f32,
    /// Farthest aerial-perspective distance, in kilometres.
    pub aerial_range_km: f32,
    /// Luminance of the brightest stars, in cd/m². Zero draws none.
    pub star_luminance: f32,
}

/// Illuminance of the full moon outside the atmosphere, in lux.
pub const FULL_MOON_LUX: f32 = 0.32;

impl PhysicalSky {
    pub fn earth(sun_direction: [f32; 3]) -> Self {
        Self {
            model: AtmosphereModel::earth(),
            sun_direction,
            sun_illuminance_lux: 120_000.0,
            sun_angular_radius: 0.004_675,
            exposure: Exposure::Auto { compensation: 0.0 },
            origin_altitude_m: 2.0,
            metres_per_unit: 1.0,
            aerial_range_km: 32.0,
            star_luminance: 0.0,
        }
    }

    /// Night sky lit by the moon in place of the sun, with stars. The disc
    /// is drawn full; `illuminated` only scales its light. The exposure is
    /// that of a night photograph, so the scene stays darker than by day.
    pub fn moonlit(moon_direction: [f32; 3], illuminated: f32) -> Self {
        Self {
            // Even without a moon, airglow and starlight leave a trace.
            sun_illuminance_lux: FULL_MOON_LUX * illuminated.clamp(0.0, 1.0).max(0.02),
            sun_angular_radius: 0.004_52,
            exposure: Exposure::Manual { ev100: -2.5 },
            star_luminance: 0.12,
            ..Self::earth(moon_direction)
        }
    }

    pub fn validate(&self) -> Result<(), MeshError> {
        self.model.validate()?;
        let [x, y, z] = self.sun_direction;
        let ev_ok = match self.exposure {
            Exposure::Manual { ev100 } => EV100_RANGE.contains(&ev100),
            Exposure::Auto { compensation } => (-8.0..=8.0).contains(&compensation),
        };
        if !(0.999..=1.001).contains(&(x * x + y * y + z * z))
            || !(0.0..=200_000.0).contains(&self.sun_illuminance_lux)
            || !(0.0005..=0.05).contains(&self.sun_angular_radius)
            || !(0.0..=50_000.0).contains(&self.origin_altitude_m)
            || !(1e-3..=1e3).contains(&self.metres_per_unit)
            || !(0.1..=200.0).contains(&self.aerial_range_km)
            || !(0.0..=1.0e4).contains(&self.star_luminance)
            || !ev_ok
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(())
    }

    /// Radius of the eye in kilometres, kept inside the medium.
    pub fn eye_radius_km(&self, eye_y: f32) -> f32 {
        let m = &self.model;
        let altitude = (self.origin_altitude_m + eye_y * self.metres_per_unit) * 1e-3;
        (m.bottom_radius_km + altitude).clamp(m.bottom_radius_km + 1e-3, m.top_radius_km - 1e-3)
    }

    /// Photometric state at one eye height: sun transmittance, horizontal
    /// illuminance and the exposure used for every pre-exposed value.
    pub fn evaluate(&self, eye_y: f32) -> Result<SkyState, MeshError> {
        self.validate()?;
        self.evaluate_with(&reference::Tables::coarse(&self.model), eye_y)
    }

    /// Same as [`Self::evaluate`] with tables already built for this model.
    pub fn evaluate_with(
        &self,
        tables: &reference::Tables,
        eye_y: f32,
    ) -> Result<SkyState, MeshError> {
        if !eye_y.is_finite() || tables.model != self.model {
            return Err(MeshError::InvalidMatrix);
        }
        let r = self.eye_radius_km(eye_y);
        let mu = self.sun_direction[1];
        let sun_transmittance = if reference::hits_ground(&self.model, r, mu) {
            [0.0; 3]
        } else {
            reference::transmittance_direct(&self.model, r, mu, 64)
        };
        let direct = sun_transmittance.map(|t| t * self.sun_illuminance_lux * mu.max(0.0));
        // Cosine-weighted upper hemisphere: E = ∫ L cosθ dω.
        let mut sky = [0.0f32; 3];
        let (rings, sectors) = (8, 12);
        for i in 0..rings {
            let sin2 = (i as f32 + 0.5) / rings as f32;
            let elevation = (1.0 - sin2).sqrt().acos();
            let elevation = std::f32::consts::FRAC_PI_2 - elevation;
            for j in 0..sectors {
                let azimuth = std::f32::consts::PI * (j as f32 + 0.5) / sectors as f32;
                let l = tables.radiance(r, mu, elevation, azimuth, 1.0, 16);
                for c in 0..3 {
                    // Equal-area rings in sin²θ: weight π / (rings·sectors).
                    sky[c] += l[c] * std::f32::consts::PI / (rings * sectors) as f32;
                }
            }
        }
        let sky = sky.map(|e| e * self.sun_illuminance_lux);
        // Incident metering: a mid-grey card facing the sun under the sky.
        let incident = luminance(sun_transmittance) * self.sun_illuminance_lux + luminance(sky);
        let ev100 = match self.exposure {
            Exposure::Manual { ev100 } => ev100,
            Exposure::Auto { compensation } => {
                (ev100_from_luminance(0.18 * incident / std::f32::consts::PI) - compensation)
                    .clamp(*EV100_RANGE.start(), *EV100_RANGE.end())
            }
        };
        Ok(SkyState {
            ev100,
            exposure: exposure_from_ev100(ev100),
            sun_transmittance,
            direct_illuminance: direct,
            sky_illuminance: sky,
        })
    }
}

pub(crate) fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Derived photometric quantities. Illuminances are in lux on a horizontal
/// plane at the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyState {
    pub ev100: f32,
    pub exposure: f32,
    pub sun_transmittance: [f32; 3],
    pub direct_illuminance: [f32; 3],
    pub sky_illuminance: [f32; 3],
}

impl SkyState {
    /// Pre-exposed sun light and sky ambient for surfaces. The sun follows
    /// the sky direction; the ambient term is the mean sky radiance E/π.
    pub fn light(&self, sky: &PhysicalSky, base: MeshLight) -> MeshLight {
        let t = self.sun_transmittance;
        let peak = t[0].max(t[1]).max(t[2]);
        let color = if peak > 0.0 {
            t.map(|c| (c / peak).clamp(0.0, 1.0))
        } else {
            [1.0; 3]
        };
        let intensity =
            (sky.sun_illuminance_lux * peak * self.exposure).clamp(0.0, crate::MAX_LIGHT_INTENSITY);
        let ambient = (luminance(self.sky_illuminance) / std::f32::consts::PI * self.exposure)
            .clamp(0.0, 1.0);
        MeshLight {
            direction_to_light: sky.sun_direction,
            color,
            intensity,
            ambient,
            specular_intensity: base.specular_intensity,
        }
    }

    /// Uniform block shared by the table passes and the mesh shader.
    pub(crate) fn uniforms(&self, sky: &PhysicalSky, eye_y: f32) -> [f32; 36] {
        let m = &sky.model;
        let e = sky.sun_illuminance_lux * self.exposure;
        let [sx, sy, sz] = sky.sun_direction;
        let [r0, r1, r2] = m.rayleigh_scattering;
        let [o0, o1, o2] = m.ozone_absorption;
        let [a0, a1, a2] = m.ground_albedo;
        let [t0, t1, t2] = self.sun_transmittance;
        [
            m.bottom_radius_km,
            m.top_radius_km,
            sky.eye_radius_km(eye_y),
            1.0,
            r0,
            r1,
            r2,
            m.rayleigh_scale_height_km,
            m.mie_scattering,
            m.mie_absorption,
            m.mie_scale_height_km,
            m.mie_anisotropy,
            o0,
            o1,
            o2,
            m.ozone_center_km,
            a0,
            a1,
            a2,
            m.ozone_half_width_km,
            sx,
            sy,
            sz,
            sky.sun_angular_radius,
            e,
            e,
            e,
            self.exposure,
            t0,
            t1,
            t2,
            sky.aerial_range_km,
            sky.metres_per_unit * 1e-3,
            0.0,
            sky.star_luminance * self.exposure,
            0.0,
        ]
    }
}

#[cfg(test)]
mod tests;
