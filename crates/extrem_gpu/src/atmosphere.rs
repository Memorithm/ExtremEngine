//! Optional linear-light atmosphere, independent of Studio's calendar.
use crate::MeshError;

#[derive(Clone, Copy, Debug, Default)]
pub struct Atmosphere {
    pub sun: [f32; 3],
    pub moon: [f32; 3],
    pub phase: u8,
    pub glints: bool,
    pub stars: bool,
    pub fog: f32,
    pub shafts: bool,
    pub storm: bool,
    pub flash: f32,
    pub eye: Option<[f32; 2]>,
    pub wind_z: f32,
    pub season: u8,
    pub moisture: f32,
    pub snow: f32,
    pub drought: bool,
}
impl Atmosphere {
    pub(crate) fn packed(self) -> Result<[f32; 24], MeshError> {
        let [x, y, z] = self.sun;
        let [mx, my, mz] = self.moon;
        let [ex, ez] = self.eye.unwrap_or_default();
        if !(0.999..=1.001).contains(&(x * x + y * y + z * z))
            || [self.fog, self.flash, self.snow, self.moisture]
                .iter()
                .any(|v| !(0.0..=1.).contains(v))
            || !(-50.0..=50.).contains(&self.wind_z)
            || !(0.999..=1.001).contains(&(mx * mx + my * my + mz * mz))
            || self.phase > 7
            || self.season > 3
            || [ex, ez].iter().any(|n| !n.is_finite() || n.abs() > 1e5)
        {
            return Err(MeshError::InvalidColor);
        }
        let flag = |b| if b { 1. } else { 0. };
        Ok([
            x,
            y,
            z,
            1.,
            self.fog,
            flag(self.shafts),
            flag(self.storm),
            self.flash,
            ex,
            ez,
            flag(self.eye.is_some()),
            self.wind_z,
            self.season as f32,
            self.moisture,
            self.snow,
            flag(self.drought),
            mx,
            my,
            mz,
            self.phase as f32,
            flag(self.glints),
            flag(self.stars),
            0.,
            0.,
        ])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_sky_data() {
        let a = Atmosphere {
            sun: [0., 1., 0.],
            moon: [0., -1., 0.],
            ..Default::default()
        };
        assert_eq!(a.packed().unwrap()[3], 1.);
        for bad in [
            Atmosphere::default(),
            Atmosphere {
                eye: Some([0., f32::NAN]),
                ..a
            },
            Atmosphere {
                flash: f32::INFINITY,
                ..a
            },
            Atmosphere { fog: -0.01, ..a },
            Atmosphere { season: 4, ..a },
            Atmosphere { moon: [0.; 3], ..a },
            Atmosphere { phase: 8, ..a },
        ] {
            assert!(bad.packed().is_err());
        }
    }
}
