use super::*;
use extrem_physics::climate::{Calendar, Front, Ground, Regime, Season};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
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
    Regime(Regime),
}

pub(crate) struct Sky {
    pub open: bool,
    pub enabled: bool,
    pub clock: Calendar,
    pub regime: Regime,
    pub ground: Ground,
    pub fog: i32,
    pub shafts: bool,
    pub lightning: bool,
    age: u64,
    anchor: Vec3,
}

impl Sky {
    pub fn new(anchor: Vec3) -> Self {
        Self {
            open: false,
            enabled: false,
            clock: Calendar::default(),
            regime: Regime::Local,
            ground: Ground::default(),
            fog: 2,
            shafts: true,
            lightning: false,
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
            Control::Time(d) => self.clock.set_minutes(self.clock.minutes() as i32 + d),
            Control::SetHour(h) => self.clock.set_minutes(h * 60),
            Control::Season(s) => self.clock.season = s,
            Control::Clock => self.clock.running = !self.clock.running,
            Control::Year => self.clock.seasons = !self.clock.seasons,
            Control::Fog(d) => self.fog = (self.fog + d).clamp(0, 5),
            Control::Shafts => self.shafts = !self.shafts,
            Control::Lightning => self.lightning = !self.lightning,
            Control::Regime(mode) => {
                if mode != self.regime {
                    self.age = 0;
                    self.regime = mode;
                }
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
            self.clock.step();
        }
    }
    pub fn freezing(&self) -> bool {
        self.enabled && self.clock.season == Season::Winter && self.regime != Regime::Drought
    }
    pub fn atmosphere(&self, f: Front) -> Option<extrem_gpu::Atmosphere> {
        self.enabled.then(|| extrem_gpu::Atmosphere {
            sun: xyz(self.clock.sun()),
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
            light.direction_to_light = sun * -1.;
            light.color = [0.35, 0.53, 1.];
            light.intensity *= 0.105 * (-sun.y * 4.).min(1.);
        }
        light.ambient = (light.ambient * (0.14 + 0.86 * day) + 0.23 * f.flash).min(1.);
        light
    }
}
