use super::*;
use extrem_physics::climate::{Calendar, Front, Ground, Regime, Season};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Phase(i32),
    LunarCycle,
    Glints,
    Stars,
    Panel,
    Enable,
    Time(i32),
    SetHour(i32),
    Clock,
    Year,
    Season(Season),
    Fog(i32),
    Shafts,
    Lightning,
    Physical,
    Regime(Regime),
}

#[derive(Clone)]
pub(crate) struct Sky {
    pub phase: u8,
    pub lunar_cycle: bool,
    pub glints: bool,
    pub stars: bool,
    pub open: bool,
    pub enabled: bool,
    pub clock: Calendar,
    pub regime: Regime,
    pub ground: Ground,
    pub fog: i32,
    pub shafts: bool,
    pub lightning: bool,
    /// Opt-in physical atmosphere in place of the authored sky.
    pub physical: bool,
    age: u64,
    anchor: Vec3,
}

impl Sky {
    pub fn new(anchor: Vec3) -> Self {
        Self {
            phase: 4,
            lunar_cycle: true,
            glints: true,
            stars: true,
            open: false,
            enabled: false,
            clock: Calendar::default(),
            regime: Regime::Local,
            ground: Ground::default(),
            fog: 2,
            shafts: true,
            lightning: false,
            physical: false,
            age: 0,
            anchor,
        }
    }
    pub fn control(&mut self, c: Control) {
        if c == Control::Panel {
            self.open = !self.open;
            return;
        }
        if c == Control::Enable {
            self.enabled = !self.enabled;
            return;
        }
        self.enabled = true;
        match c {
            Control::Phase(d) => self.phase = (self.phase as i32 + d).rem_euclid(8) as u8,
            Control::LunarCycle => self.lunar_cycle = !self.lunar_cycle,
            Control::Glints => self.glints = !self.glints,
            Control::Stars => self.stars = !self.stars,
            Control::Time(d) => self.clock.set_minutes(self.clock.minutes() as i32 + d),
            Control::SetHour(h) => self.clock.set_minutes(h * 60),
            Control::Season(s) => self.clock.season = s,
            Control::Clock => self.clock.running = !self.clock.running,
            Control::Year => self.clock.seasons = !self.clock.seasons,
            Control::Fog(d) => self.fog = (self.fog + d).clamp(0, 5),
            Control::Shafts => self.shafts = !self.shafts,
            Control::Lightning => self.lightning = !self.lightning,
            Control::Physical => self.physical = !self.physical,
            Control::Regime(mode) if mode != self.regime => {
                self.age = 0;
                self.regime = mode;
            }
            _ => {}
        }
    }
    pub fn front(&self, wind: i32, rain: i32) -> Front {
        let mode = if self.enabled {
            self.regime
        } else {
            Regime::Local
        };
        let mut f = Front::new(mode, self.age, self.anchor, wind as f32 * 0.5, rain as u8)
            .expect("bounded weather controls");
        if !self.lightning {
            f.flash = 0.;
        }
        f
    }
    pub fn step(&mut self) {
        if self.enabled {
            self.age = self.age.wrapping_add(1);
            let before = self.clock.minutes();
            self.clock.step();
            if self.lunar_cycle && before == 719 && self.clock.minutes() == 720 {
                self.phase = (self.phase + 1) % 8;
            }
        }
    }
    pub fn fraction(&self) -> f32 {
        0.5 - 0.5 * (self.phase as f32 * std::f32::consts::FRAC_PI_4).cos()
    }
    pub fn freezing(&self) -> bool {
        self.enabled && self.clock.season == Season::Winter && self.regime != Regime::Drought
    }
    pub fn atmosphere(&self, f: Front) -> Option<extrem_gpu::Atmosphere> {
        self.enabled.then(|| extrem_gpu::Atmosphere {
            sun: xyz(self.clock.sun()),
            moon: xyz(self.clock.moon()),
            phase: self.phase,
            glints: self.glints,
            stars: self.stars,
            fog: self.fog as f32 / 5.,
            shafts: self.shafts,
            storm: matches!(f.regime, Regime::Storm | Regime::Cyclone),
            flash: f.flash,
            eye: (f.regime == Regime::Cyclone).then_some([f.eye.x, f.eye.z]),
            wind_z: f.prevailing.z,
            season: self.clock.season as u8,
            moisture: self.ground.moisture,
            snow: self.ground.snow,
            drought: f.regime == Regime::Drought,
        })
    }
    /// Physical sky following the calendar sun. Mist raises the aerosol load.
    pub fn physical(&self) -> Option<extrem_gpu::PhysicalSky> {
        (self.enabled && self.physical).then(|| {
            let mut sky = extrem_gpu::PhysicalSky::earth(xyz(self.clock.sun()));
            sky.model = sky.model.with_turbidity(1. + 0.6 * self.fog as f32);
            sky
        })
    }
    pub fn light(&self, mut light: DirectionalLight, f: Front) -> DirectionalLight {
        light.intensity *= 1. - f.precipitation as f32 * 0.205;
        if !self.enabled {
            return light;
        }
        let sun = self.clock.sun();
        let k = (sun.y / 0.4).clamp(0., 1.);
        let day = ((sun.y + 0.16) / 0.55).clamp(0., 1.);
        // At the horizon sunlight reaches zero before the moon takes over.
        if sun.y >= 0. {
            light.direction_to_light = sun;
            light.color = [1., 0.36 + 0.59 * k, 0.12 + 0.76 * k];
            light.intensity *= (sun.y * 5.).clamp(0., 1.).sqrt();
        } else {
            let moon = self.clock.moon();
            light.direction_to_light = moon;
            light.color = [0.48, 0.69, 1.];
            light.intensity *=
                0.19 * self.fraction() * (moon.y * 5.).clamp(0., 1.) * (-sun.y * 8.).min(1.);
        }
        let lunar = self.fraction() * (self.clock.moon().y * 5.).clamp(0., 1.);
        light.ambient = (light.ambient * (0.055 + 0.945 * day + 0.12 * lunar * (1. - day))
            + 0.23 * f.flash)
            .min(1.);
        light
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phase_changes_at_noon_and_can_be_locked() {
        let mut a = Sky::new(Vec3::ZERO);
        a.control(Control::SetHour(0));
        assert_eq!(a.fraction(), 1.);
        a.control(Control::Phase(4));
        assert_eq!(a.fraction(), 0.);
        a.control(Control::Phase(-1));
        assert_eq!(a.phase, 7);
        a.clock.set_minutes(719);
        for _ in 0..10 {
            a.step();
        }
        assert_eq!(a.phase, 0);
        a.control(Control::LunarCycle);
        for _ in 0..14400 {
            a.step();
        }
        assert_eq!(a.phase, 0);
    }

    #[test]
    fn physical_sky_is_opt_in_and_valid_all_day() {
        let mut a = Sky::new(Vec3::ZERO);
        assert!(a.physical().is_none());
        a.control(Control::Physical);
        for hour in 0..24 {
            a.control(Control::SetHour(hour));
            for fog in 0..=5 {
                a.fog = fog;
                a.physical().unwrap().validate().unwrap();
            }
        }
        a.control(Control::Enable);
        assert!(a.physical().is_none());
    }
}
