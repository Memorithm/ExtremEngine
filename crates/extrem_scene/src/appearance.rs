//! Authoring components. Integer controls make history and serialization exact.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finish {
    pub rgb: [u8; 3],
    pub roughness: u8,
    pub metallic: u8,
    pub pattern: u8,
    pub repeat: u8,
}

pub const PROCEDURAL_PATTERN_BASE: u8 = 6;
pub const PROCEDURAL_SLOTS: usize = 8;

impl Finish {
    pub fn procedural_slot(self) -> Option<usize> {
        self.pattern
            .checked_sub(PROCEDURAL_PATTERN_BASE)
            .map(usize::from)
            .filter(|&slot| slot < PROCEDURAL_SLOTS)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Sun {
    pub azimuth: i16,
    pub elevation: u8,
    pub intensity: u8,
    pub ambient: u8,
    pub shadows: bool,
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            azimuth: -46,
            elevation: 48,
            intensity: 34,
            ambient: 36,
            shadows: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Surface(Finish),
    Light(Sun),
}
impl Appearance {
    pub fn valid(self) -> bool {
        match self {
            Self::Surface(f) => {
                (8..=100).contains(&f.roughness)
                    && f.metallic <= 100
                    && (f.pattern < PROCEDURAL_PATTERN_BASE || f.procedural_slot().is_some())
                    && (1..=120).contains(&f.repeat)
            }
            Self::Light(s) => {
                (-180..=180).contains(&s.azimuth)
                    && (5..=90).contains(&s.elevation)
                    && s.intensity <= 100
                    && s.ambient <= 100
            }
        }
    }
}
