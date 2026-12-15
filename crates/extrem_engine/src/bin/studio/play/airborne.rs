//! A bounded visual model of saltation and suspended dust above exposed soil.
use super::*;
use extrem_gpu::{Particle, ParticleKind, SurfaceMark};

const LIMIT: usize = 520;
const DEPOSITS: usize = 12;
#[derive(Clone)]
struct Grain {
    pos: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    phase: f32,
    coarse: bool,
    bounced: bool,
}

#[derive(Clone)]
pub struct Airborne {
    cover: Vec<Bounds>,
    soils: Vec<Bounds>,
    grains: Vec<Grain>,
    deposits: Vec<SurfaceMark>,
    seed: u32,
    heat_dose: f32,
    pub show_wear: bool,
    pub show_wind: bool,
}
fn random(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 8) as f32 / 16777216.
}
fn source_strength(speed: f32, moisture: f32, film: f32) -> f32 {
    let dry = (1. - moisture).clamp(0., 1.);
    let mobility = ((speed - 1.6 - 3.1 * moisture) / 3.2).clamp(0., 1.);
    dry * mobility * (1. - film * 25.).clamp(0., 1.)
}
fn on_water(c: &Climate, p: Vec3) -> bool {
    c.pool
        .as_ref()
        .is_some_and(|pool| p.y <= pool.center.y + 0.006 && pool.coords(p).is_some())
}

impl Airborne {
    pub(super) fn new(cover: &[Bounds], soils: &[Bounds]) -> Self {
        Self {
            cover: cover.to_vec(),
            soils: soils.to_vec(),
            grains: Vec::new(),
            deposits: Vec::new(),
            seed: 0x154ad3,
            heat_dose: 0.,
            show_wear: true,
            show_wind: true,
        }
    }
    pub(super) fn is_soil(&self, p: Vec3) -> bool {
        self.soils
            .iter()
            .any(|b| b.contains(p) && (b.top - p.y).abs() < 0.008)
    }
    pub fn count(&self) -> usize {
        self.grains.len()
    }
    pub(super) fn step(&mut self, w: &World, c: &Climate, player: Vec3, tick: u64) {
        let front = c.front();
        self.heat_dose = (self.heat_dose + c.heat * c.heat * STEP * 0.18).min(1.);
        if self.soils.is_empty() {
            return;
        }
        let moisture = if c.sky.enabled {
            c.sky.ground.moisture.max(c.sky.ground.snow)
        } else {
            0.12
        };
        let mut settled = Vec::new();
        let g = w.get_resource::<Gravity>().map_or(9.81, |g| g.0.y.abs());
        self.grains.retain_mut(|p| {
            p.age += STEP;
            if p.age >= p.life || (player - p.pos).length_squared() > 28. * 28. {
                return false;
            }
            let wind = front.wind_at(p.pos);
            let drag = if p.coarse { 2.8 } else { 4. };
            let velocity = wind * if p.coarse { 0.55 } else { 0.87 };
            p.velocity.x += (velocity.x - p.velocity.x) * drag * STEP;
            p.velocity.z += (velocity.z - p.velocity.z) * drag * STEP;
            if p.coarse {
                p.velocity.y -= g * STEP;
            } else {
                let eddy = (p.age * 6. + p.phase * 17.).sin() * 0.72;
                p.velocity.y += (eddy - 0.18 - p.velocity.y) * 1.3 * STEP;
                if front.precipitation > 0 {
                    p.velocity.y -= g * STEP * 0.6;
                }
            }
            let previous = p.pos.y;
            p.pos += p.velocity * STEP;
            if on_water(c, p.pos) || p.pos.y < 0. {
                return false;
            }
            // The cover list is ordered from the highest top down.
            if let Some(b) = self.cover.iter().find(|b| {
                b.contains(p.pos) && p.pos.y <= b.top && previous >= b.center.y - b.half.y
            }) {
                if previous < b.top {
                    return false;
                }
                p.pos.y = b.top;
                if p.coarse && !p.bounced && p.velocity.y < -0.5 && front.precipitation == 0 {
                    p.velocity.y *= -0.36;
                    p.bounced = true;
                    return true;
                }
                if p.coarse
                    && front.precipitation == 0
                    && c.film.sample(xyz(p.pos)).unwrap_or(0.) < 0.02
                {
                    settled.push(p.pos);
                }
                return false;
            }
            true
        });
        for p in settled {
            if let Some(m) = self.deposits.iter_mut().find(|m| {
                let d = vec(m.center) - p;
                d.y.abs() < 0.015 && d.length_squared() < 0.42
            }) {
                m.strength = (m.strength + 0.038).min(0.82);
            } else if self.deposits.len() < DEPOSITS {
                self.deposits.push(SurfaceMark {
                    center: xyz(p),
                    kind: 5,
                    strength: 0.11,
                    radius: 0.68,
                });
            }
        }
        for mark in &mut self.deposits {
            let water = c.film.sample(mark.center).unwrap_or(0.);
            mark.strength -= STEP * (water * 2. + 0.022);
        }
        self.deposits.retain(|m| m.strength > 0.);
        if front.precipitation != 0 || moisture >= 0.95 {
            return;
        }
        let seed = &mut self.seed;
        for _ in 0..7 {
            if self.grains.len() >= LIMIT {
                break;
            }
            let b = self.soils[(random(seed) * self.soils.len() as f32) as usize];
            let p = Vec3::new(
                b.center.x + (random(seed) * 2. - 1.) * b.half.x,
                b.top,
                b.center.z + (random(seed) * 2. - 1.) * b.half.z,
            );
            if (player - p).length_squared() > 18. * 18.
                || on_water(c, p)
                || self
                    .cover
                    .iter()
                    .any(|o| o.top > p.y + 0.001 && o.contains(p))
            {
                continue;
            }
            let wind = front.wind_at(p);
            let gust = 0.93 + 0.16 * (tick as f32 * 0.021 + 0.83 * p.z).sin();
            let strength = source_strength(
                wind.length() * gust,
                moisture,
                c.film.sample(xyz(p)).unwrap_or(0.),
            );
            if random(seed) >= strength {
                continue;
            }
            let coarse = random(seed) < 0.74;
            let phase = random(seed);
            let vertical = if coarse {
                0.72 + 1.78 * phase
            } else {
                0.65 + phase * 1.52
            };
            let velocity = wind * (0.25 + random(seed) * 0.46) + Vec3::Y * vertical;
            self.grains.push(Grain {
                pos: p + Vec3::Y * 0.015,
                velocity,
                age: 0.,
                life: if coarse {
                    1.25
                } else {
                    1.15 + 1.35 * random(seed)
                },
                phase,
                coarse,
                bounced: false,
            });
        }
    }
    pub fn particles(&self) -> impl Iterator<Item = Particle> + '_ {
        self.grains.iter().filter(|_| self.show_wind).map(|p| {
            let age = (p.age / p.life).clamp(0., 1.);
            let fade = (age * 9.).min(1.) * (1. - age);
            Particle {
                position: xyz(p.pos),
                age,
                phase: p.phase,
                kind: if p.coarse {
                    ParticleKind::Sand
                } else {
                    ParticleKind::Dust
                },
                radius: if p.coarse {
                    0.007 + 0.009 * p.phase
                } else {
                    0.17 + age * 0.61 + p.phase * 0.21
                },
                opacity: fade * if p.coarse { 0.89 } else { 0.25 },
            }
        })
    }
    pub(super) fn marks(&self, c: &Climate, impacts: &impacts::Impacts) -> Vec<SurfaceMark> {
        if !self.show_wear {
            return vec![];
        }
        let mut marks = self.deposits.clone();
        marks.extend(impacts.marks.iter().map(|m| SurfaceMark {
            center: xyz(m.center),
            radius: m.radius,
            strength: m.strength,
            kind: m.kind,
        }));
        if self.heat_dose > 0. {
            marks.push(SurfaceMark {
                center: xyz(c.hearth),
                radius: 0.96,
                strength: self.heat_dose,
                kind: 3,
            });
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grains_follow_the_wind_respect_shelter_and_stop_in_rain() -> Result<()> {
        let w = World::new();
        let soil = Bounds {
            center: Vec3::ZERO,
            half: Vec3::new(9., 0.1, 9.),
            top: 0.1,
        };
        let roof = Bounds {
            center: Vec3::Y * 3.,
            top: 3.1,
            ..soil
        };
        let mut c = Climate::new(None, Vec3::ZERO, &[soil], Vec3::ZERO)?;
        c.rain = 0;
        c.wind = -12;
        let mut dust = Airborne::new(&[soil], &[soil]);
        let mut sheltered = Airborne::new(&[roof, soil], &[soil]);
        for tick in 0..120 {
            dust.step(&w, &c, Vec3::ZERO, tick);
            sheltered.step(&w, &c, Vec3::ZERO, tick);
        }
        assert_eq!(sheltered.count(), 0);
        assert!(dust.count() > 60 && dust.count() <= LIMIT);
        assert!(dust.grains.iter().all(|p| p.velocity.x < 0.));
        assert!(dust.grains.iter().any(|p| p.bounced));
        assert!(dust.grains.iter().any(|p| !p.coarse && p.pos.y > 0.35));
        assert!(!dust.deposits.is_empty());
        c.rain = 2;
        for tick in 120..500 {
            dust.step(&w, &c, Vec3::ZERO, tick);
        }
        assert_eq!(dust.count(), 0);
        Ok(())
    }
    #[test]
    fn wind_threshold_and_wet_sand() {
        assert_eq!(source_strength(1., 0., 0.), 0.);
        assert!(source_strength(5., 0., 0.) > source_strength(5., 0.6, 0.));
        assert_eq!(source_strength(16., 1., 0.), 0.);
        assert_eq!(source_strength(16., 0., 0.08), 0.);
    }
}
