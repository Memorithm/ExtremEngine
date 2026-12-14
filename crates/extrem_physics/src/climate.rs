//! Accelerated weather for interactive worlds. Distances are in metres.
//! A year is four representative days. These are artistic parameters.
use super::environment::STEP;
use extrem_math::Vec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Regime {
    #[default]
    Local,
    Storm,
    Cyclone,
    Drought,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Season {
    #[default]
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub fn next(self) -> Self {
        match self {
            Self::Spring => Self::Summer,
            Self::Summer => Self::Autumn,
            Self::Autumn => Self::Winter,
            Self::Winter => Self::Spring,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calendar {
    seconds: u32,
    pub season: Season,
    pub running: bool,
    pub seasons: bool,
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            seconds: 17 * 3600,
            season: Season::Spring,
            running: true,
            seasons: true,
        }
    }
}
impl Calendar {
    pub fn minutes(self) -> u32 {
        self.seconds / 60
    }
    pub fn set_minutes(&mut self, minutes: i32) {
        self.seconds = minutes.rem_euclid(1440) as u32 * 60;
    }
    /// At 120 Hz a full day takes exactly two simulation minutes.
    pub fn step(&mut self) {
        if self.running {
            self.seconds += 6;
            if self.seconds >= 86400 {
                self.seconds -= 86400;
                if self.seasons {
                    self.season = self.season.next();
                }
            }
        }
    }
    /// Stylised night arc for the stage. Phase changes the lit area,
    /// independently of the position, so shots can be compared at fixed time.
    pub fn moon(self) -> Vec3 {
        let angle = (self.seconds as f32 / 3600. - 18.) * std::f32::consts::PI / 12.;
        let (s, c) = angle.sin_cos();
        Vec3::new(0.35 * c - 0.09 * s, 0.65 * s, -0.94 * c - 0.31 * s).normalized()
    }

    /// Artistic solar arc. Summer and winter extend or shorten daylight.
    pub fn sun(self) -> Vec3 {
        let hour = self.seconds as f32 / 3600.;
        let angle = (hour - 12.) * std::f32::consts::PI / 12.;
        let (s, c) = angle.sin_cos();
        let offset = [0., 0.26, 0., -0.26][self.season as usize];
        Vec3::new(0.39 * s - 0.48 * c, 0.84 * c + offset, -0.92 * s - 0.21 * c).normalized()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Front {
    pub regime: Regime,
    pub eye: Vec3,
    pub prevailing: Vec3,
    pub precipitation: u8,
    pub flash: f32,
}
impl Front {
    /// A translating core, gusts or background wind. Time is counted from
    /// entry into the regime, independently of solar clock adjustments.
    pub fn new(regime: Regime, tick: u64, anchor: Vec3, wind: f32, rain: u8) -> Option<Self> {
        if !anchor.is_finite() || !(-6.0..=6.).contains(&wind) || rain > 3 {
            return None;
        }
        let phase = (tick % 3840) as f32 * std::f32::consts::TAU / 3840.;
        let eye = anchor + Vec3::new(-12. * phase.cos(), 0., 1.5 * (2. * phase).sin());
        let prevailing = match regime {
            Regime::Storm => Vec3::new(
                (10. + 4. * (phase * 17.).sin()) * wind.signum(),
                0.,
                5. * (phase * 9.).cos(),
            ),
            Regime::Cyclone => Vec3::ZERO,
            _ => Vec3::X * wind,
        };
        let precipitation = match regime {
            Regime::Local => rain,
            Regime::Drought => 0,
            _ => 3,
        };
        let age = (tick % 960) as f32 * STEP;
        let flash =
            if matches!(regime, Regime::Storm | Regime::Cyclone) && (1.0..1.6).contains(&age) {
                ((age - 1.) * std::f32::consts::PI / 0.6)
                    .sin()
                    .max(0.)
                    .powi(2)
            } else {
                0.
            };
        Some(Self {
            regime,
            eye,
            prevailing,
            precipitation,
            flash,
        })
    }
    /// Tangential speed grows linearly to 16 m/s at radius 4 m,
    /// then decreases as 1/r. A smaller inward component feeds the core.
    pub fn wind_at(self, p: Vec3) -> Vec3 {
        if self.regime != Regime::Cyclone {
            return self.prevailing;
        }
        let d = p - self.eye;
        let r2 = d.x * d.x + d.z * d.z;
        Vec3::new(-d.z - 0.14 * d.x, 0., d.x - 0.14 * d.z) * (64. / r2.max(16.))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub moisture: f32,
    /// Snow water equivalent, capped at 1 mm in this accelerated model.
    pub snow: f32,
}
impl Default for Ground {
    fn default() -> Self {
        Self {
            moisture: 0.72,
            snow: 0.,
        }
    }
}
impl Ground {
    /// Return the liquid input to the film in fractions of the maximum rain
    /// rate. Stored snow melts only into unused liquid capacity.
    pub fn step(&mut self, front: Front, season: Season) -> f32 {
        let drought = front.regime == Regime::Drought;
        let freezing = season == Season::Winter && !drought;
        let rate = front.precipitation as f32 / 3.;
        let mut liquid = if freezing { 0. } else { rate };
        let unit = 0.38 * STEP;
        if freezing {
            self.snow = (self.snow + rate * unit).min(1.);
        } else {
            let melt = self
                .snow
                .min(unit * (1. - liquid) * if drought { 1. } else { 0.6 });
            self.snow -= melt;
            liquid = (liquid + melt / unit).min(1.);
        }
        let loss = if drought {
            0.155
        } else {
            [0.006, 0.021, 0.009, 0.002][season as usize]
        };
        self.moisture = (self.moisture + (liquid * 0.19 - loss) * STEP).clamp(0., 1.);
        liquid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lunar_arc_is_continuous_across_midnight() {
        let mut clock = Calendar::default();
        for m in 0..1440 {
            clock.set_minutes(m);
            let dir = clock.moon();
            assert!((dir.length() - 1.).abs() < 1e-5);
            if m != 360 && m != 1080 {
                assert_eq!(dir.y > 0., !(360..1080).contains(&m));
            }
            clock.set_minutes(m + 1);
            assert!((clock.moon() - dir).length() < 0.02);
        }
    }
    #[test]
    fn year_rolls_exactly_and_manual_time_does_not_change_season() {
        let mut c = Calendar::default();
        c.set_minutes(-1);
        assert_eq!(c.minutes(), 1439);
        let start = c;
        for _ in 0..57600 {
            assert!((c.sun().length() - 1.).abs() < 1e-5);
            c.step();
        }
        assert_eq!(c, start);
        c.seasons = false;
        for _ in 0..10 {
            c.step();
        }
        assert_eq!(c.minutes(), 0);
        assert_eq!(c.season, Season::Spring);
        c.set_minutes(18 * 60);
        c.season = Season::Winter;
        assert!(c.sun().y < 0.);
        c.season = Season::Summer;
        assert!(c.sun().y > 0.);
    }
    #[test]
    fn moving_eye_has_calm_core_and_reverses_the_flow() {
        let f = Front::new(Regime::Cyclone, 960, Vec3::ZERO, 0., 0).unwrap();
        assert_eq!(f.wind_at(f.eye), Vec3::ZERO);
        let a = f.wind_at(f.eye + Vec3::X * 4.);
        assert_eq!(a.z, 16.);
        assert_eq!(f.wind_at(f.eye + Vec3::X * 8.).z, 8.);
        assert_eq!(a + f.wind_at(f.eye - Vec3::X * 4.), Vec3::ZERO);
        let sample = |tick| {
            Front::new(Regime::Cyclone, tick, Vec3::ZERO, 0., 0)
                .unwrap()
                .wind_at(Vec3::ZERO)
        };
        assert!(sample(0).z * sample(1920).z < 0.);
        assert!(Front::new(Regime::Local, 0, Vec3::ZERO, f32::NAN, 0).is_none());
    }
    #[test]
    fn drought_then_snow_then_thaw() {
        let mut g = Ground::default();
        let dry = Front::new(Regime::Drought, 0, Vec3::ZERO, 1., 3).unwrap();
        let rain = Front::new(Regime::Local, 0, Vec3::ZERO, 1., 3).unwrap();
        for _ in 0..720 {
            assert_eq!(g.step(dry, Season::Summer), 0.);
        }
        assert_eq!(g.moisture, 0.);
        for _ in 0..360 {
            assert_eq!(g.step(rain, Season::Winter), 0.);
        }
        assert_eq!(g.snow, 1.);
        let mut total = 0.;
        for _ in 0..600 {
            total += g.step(
                Front {
                    precipitation: 0,
                    ..rain
                },
                Season::Spring,
            ) * STEP
                * 0.38;
        }
        assert!((total - 1.).abs() < 0.0001 && g.snow == 0. && g.moisture > 0.4);
    }
    #[test]
    fn one_lightning_pulse_per_period() {
        let flash = |tick| {
            Front::new(Regime::Storm, tick, Vec3::ZERO, 2., 0)
                .unwrap()
                .flash
        };
        assert_eq!(flash(0), 0.);
        assert!(flash(156) > 0.99);
        assert_eq!(flash(156), flash(1116));
        assert!((0..960).filter(|&t| flash(t) > 0.5).count().abs_diff(36) <= 1);
    }
}
