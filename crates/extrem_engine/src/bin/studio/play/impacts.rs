//! Transient impact particles and bounded, session-local surface history.
use super::*;
use extrem_gpu::{Particle, ParticleKind};
use extrem_physics::climate::Front;
use extrem_physics::impact::{Landing, Material, Response, Strike};

const MAX_MARKS: usize = 32;
const MAX_DEBRIS: usize = 300;

pub(super) fn material(mat: PbrMaterial, name: &str) -> Material {
    match mat.pattern {
        SurfacePattern::Wood | SurfacePattern::Foliage => Material::Wood,
        SurfacePattern::Stone if name.starts_with("Terre") || name.starts_with("Végétation") => {
            Material::Soil
        }
        _ if mat.metallic >= 0.55 => Material::Steel,
        _ if name.starts_with("Verre") => Material::Glass,
        _ => Material::Masonry,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub center: Vec3,
    pub radius: f32,
    pub strength: f32,
    pub kind: u8,
}

#[derive(Clone)]
struct Debris {
    pos: Vec3,
    velocity: Vec3,
    floor: f32,
    radius: f32,
    kind: ParticleKind,
    age: f32,
    life: f32,
    phase: f32,
}

// Six short-lived, depth-tested water sheets. Each wedge is an instance
// in the existing particle pass and shares both edges with its neighbours.
#[derive(Clone)]
struct Crown {
    center: Vec3,
    radius: f32,
    strength: f32,
    age: f32,
}
const SECTORS: usize = 128;

#[derive(Clone, Default)]
pub struct Impacts {
    pub marks: Vec<Mark>,
    pub landed: u64,
    pub water: u64,
    debris: Vec<Debris>,
    crowns: Vec<Crown>,
    pub secondary: u64,
    pub hide_sheets: bool,
    pub(super) events: Vec<Landing>,
    seed: u32,
}

impl Impacts {
    fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }

    fn mark(&mut self, new: Mark) {
        if let Some(old) = self.marks.iter_mut().find(|old| {
            old.kind == new.kind
                && (old.center.y - new.center.y).abs() < 0.01
                && (old.center - new.center).length() < old.radius * 0.35
        }) {
            // Repeated strikes accumulate without erasing old damage.
            old.strength += (1. - old.strength) * new.strength;
            old.radius = old.radius.max(new.radius);
        } else {
            if self.marks.len() == MAX_MARKS {
                // Temporary splashes should never evict a permanent mark.
                match self.marks.iter().position(|m| m.kind == 4) {
                    Some(i) => self.marks.remove(i),
                    None if new.kind == 4 => return,
                    None => self.marks.remove(0),
                };
            }
            self.marks.push(new);
        }
    }

    pub(super) fn kick(&mut self, at: Vec3, kind: ParticleKind, strength: f32) {
        let n = self.debris.len();
        self.burst(
            at,
            Response {
                radius: 0.105,
                speed: 0.,
                strength,
            },
            kind,
        );
        for p in &mut self.debris[n..] {
            p.velocity *= 0.47;
            p.radius *= 0.66;
        }
    }
    fn burst(&mut self, center: Vec3, response: Response, kind: ParticleKind) {
        let liquid = matches!(kind, ParticleKind::Splash);
        let dust = matches!(kind, ParticleKind::Dust);
        let amount = if liquid { 114. } else { 24. };
        let count = (8 + (amount * response.strength) as usize).min(MAX_DEBRIS - self.debris.len());
        let force = if liquid {
            1.5 + 3.1 * response.strength
        } else {
            0.65 + 2.3 * response.strength
        };
        for i in 0..count {
            let angle = std::f32::consts::TAU * (i as f32 + self.random()) / count as f32;
            let (s, c) = angle.sin_cos();
            let radial = Vec3::new(s, 0., c);
            let phase = self.random();
            let spread = 0.28 + 0.65 * self.random();
            let lift = force * (0.47 + 0.63 * self.random());
            let start = if liquid { 0.86 } else { 0.50 };
            let pos = center + radial * (start * response.radius) + Vec3::Y * 0.02;
            let velocity = radial * (spread * force * 0.72) + Vec3::Y * lift;
            let radius = if dust {
                0.048 + phase * 0.11
            } else if liquid {
                0.008 + phase * 0.019
            } else {
                0.006 + phase * 0.011
            };
            self.debris.push(Debris {
                pos,
                velocity,
                floor: center.y,
                radius,
                kind,
                age: 0.,
                life: 0.47 + phase * 0.65,
                phase,
            });
        }
    }

    pub(super) fn advance(
        &mut self,
        gravity: f32,
        cover: &[Bounds],
        mut pool: Option<&mut Pool>,
        front: Front,
    ) {
        self.crowns.retain_mut(|c| {
            c.age += STEP * (gravity / 9.81).sqrt() / (0.31 + 0.26 * c.strength);
            c.age < 1.
        });
        let mut splats = Vec::new();
        self.debris.retain_mut(|p| {
            p.age += STEP;
            let dust = matches!(p.kind, ParticleKind::Dust);
            p.velocity.y -= STEP * gravity * if dust { 0.22 } else { 1. };
            if dust {
                p.velocity += (front.wind_at(p.pos) * 0.82 - p.velocity) * 0.036;
            } else {
                let wind = front.wind_at(p.pos);
                let coupling = if matches!(p.kind, ParticleKind::Splash) {
                    0.22
                } else {
                    0.65
                };
                p.velocity.x += (wind.x - p.velocity.x) * STEP * coupling;
                p.velocity.z += (wind.z - p.velocity.z) * STEP * coupling;
            }
            let previous = p.pos.y;
            p.pos += p.velocity * STEP;
            if matches!(p.kind, ParticleKind::Splash) && p.velocity.y < 0. {
                let top = climate::rain_surface(cover, p.pos, previous);
                if let Some(basin) = pool.as_deref_mut() {
                    if let Some((u, v)) = basin.coords(p.pos) {
                        let level = basin.center.y + basin.field.height(u, v).unwrap();
                        if top < level {
                            if p.pos.y <= level {
                                let dv = (-p.velocity.y * p.radius * 3.).clamp(0.025, 0.48);
                                basin.field.impact(u, v, dv);
                                self.secondary = self.secondary.saturating_add(1);
                                return false;
                            }
                            // The trough may be lower than the original launch plane.
                            return p.age < p.life;
                        }
                    }
                }
                if p.pos.y <= top {
                    splats.push(Mark {
                        center: Vec3::new(p.pos.x, top, p.pos.z),
                        radius: p.radius * 4.5,
                        strength: 0.48 + 0.38 * p.phase,
                        kind: 4,
                    });
                    return false;
                }
            }
            p.age < p.life && p.pos.y >= p.floor
        });
        self.marks.retain_mut(|m| {
            if m.kind == 4 {
                m.strength -= STEP * 0.28;
            }
            m.strength > 0.
        });
        for splat in splats {
            self.mark(splat);
        }
    }

    pub fn particles(&self) -> impl Iterator<Item = Particle> + '_ {
        self.crowns
            .iter()
            .filter(|_| !self.hide_sheets)
            .flat_map(|c| {
                (0..SECTORS).map(move |i| Particle {
                    position: xyz(c.center),
                    radius: c.radius,
                    kind: ParticleKind::Crown,
                    age: c.age,
                    phase: i as f32 / SECTORS as f32,
                    opacity: c.strength,
                })
            })
            .chain(self.debris.iter().map(|d| {
                let age = d.age / d.life;
                let dust = matches!(d.kind, ParticleKind::Dust);
                Particle {
                    position: xyz(d.pos),
                    kind: d.kind,
                    age,
                    phase: d.phase,
                    opacity: if dust {
                        0.39 * (1. - age).powi(2)
                    } else {
                        0.96 * (1. - age)
                    },
                    radius: d.radius * if dust { 1. + age * 2.7 } else { 1. - age * 0.5 },
                }
            }))
    }

    pub(super) fn land(&mut self, w: &mut World, climate: &mut Climate) {
        for i in 0..self.events.len() {
            let hit = self.events[i];
            let center = hit.center;
            // Keep the basin floor solid but do not eject airborne dust
            // or bounce into the liquid after striking the submerged bed.
            if climate
                .pool
                .as_ref()
                .is_some_and(|p| p.coords(center).is_some() && center.y < p.center.y)
            {
                continue;
            }
            let film = climate.film.sample(xyz(center)).unwrap_or(0.);
            let Some(response) = hit.strike.solid(hit.receiver, film) else {
                continue;
            };
            self.landed = self.landed.saturating_add(1);
            let v = &mut w.get_mut::<Velocity>(hit.body).unwrap().0;
            v.y = response.speed;
            let kind = match hit.receiver {
                Material::Masonry | Material::Glass if response.strength >= 0.32 => 2,
                Material::Soil | Material::Wood => 1,
                _ => 0,
            };
            self.mark(Mark {
                center,
                radius: response.radius,
                strength: response.strength,
                kind,
            });
            let debris = match hit.receiver {
                _ if film > 0.08 => ParticleKind::Splash,
                Material::Wood | Material::Soil => ParticleKind::Sand,
                Material::Steel if hit.strike.material == Material::Steel => ParticleKind::Ember,
                _ => ParticleKind::Dust,
            };
            if film > 0.08 {
                climate.film.impact(xyz(center));
                self.mark(Mark {
                    center,
                    radius: response.radius * 1.35,
                    strength: film,
                    kind: 4,
                });
            }
            self.burst(center, response, debris);
        }
    }

    pub(super) fn enter(&mut self, pool: &mut Pool, prop: &mut Immersion, w: &World) {
        let pos = w.get::<Transform>(prop.id).unwrap().translation;
        let Some((u, v)) = pool.coords(pos) else {
            prop.wet = false;
            return;
        };
        let surface = pool.center.y + pool.field.height(u, v).unwrap();
        let bottom = pos.y - prop.half.y;
        // A small hysteresis prevents small ripples from rearming
        // contact while an object rides the same wave.
        if bottom > surface + 0.025 {
            prop.wet = false;
        }
        if bottom >= surface || prop.wet {
            return;
        }
        prop.wet = true;
        if prop.incoming < 0.7 {
            return;
        }
        let strike = Strike {
            half: prop.half,
            material: prop.material,
            mass: w.get::<RigidBody>(prop.id).unwrap().mass,
            normal_speed: prop.incoming,
        };
        let Some(response) = strike.water() else {
            return;
        };
        pool.field
            .impact_disk(u, v, response.radius, response.speed);
        self.water = self.water.saturating_add(1);
        self.splash(Vec3::new(pos.x, surface, pos.z), response);
    }

    pub(super) fn splash(&mut self, center: Vec3, response: Response) {
        if response.strength > 0.08 && self.crowns.len() < 6 {
            self.crowns.push(Crown {
                center,
                radius: response.radius,
                strength: response.strength,
                age: 0.,
            });
        }
        self.burst(center, response, ParticleKind::Splash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn calm() -> Front {
        Front::new(extrem_physics::climate::Regime::Local, 0, Vec3::ZERO, 0., 0).unwrap()
    }
    #[test]
    fn spray_returns_once_and_crown_expires() {
        let mut impacts = Impacts::default();
        let mut basin = Pool {
            center: Vec3::Y,
            size: Vec3::new(12., 1., 12.),
            field: Water::new(12., 12.).unwrap(),
        };
        impacts.splash(
            Vec3::Y,
            Response {
                speed: 1.,
                strength: 0.75,
                radius: 0.3,
            },
        );
        let count = impacts.debris.len() as u64;
        assert_eq!(impacts.particles().count(), count as usize + SECTORS);
        for _ in 0..180 {
            impacts.advance(9.81, &[], Some(&mut basin), calm());
        }
        assert!(impacts.secondary > 0 && impacts.secondary <= count);
        assert!(impacts.crowns.is_empty() && impacts.debris.is_empty());
        basin.field.advance(9.81);
        let mut rgba = vec![];
        basin.field.encode(&mut rgba);
        assert!(rgba.chunks_exact(4).any(|p| p[3] > 0));
    }
    #[test]
    fn one_water_entry_one_soft_landing_then_replay_accumulates_wear() -> Result<()> {
        let mut world = World::new();
        let mut scene = Scene::new("One shot");
        for (name, origin, scale, role) in [
            (
                "Eau 01",
                Vec3::new(-1.5, 0.78, 0.),
                Vec3::new(2., 0.04, 2.),
                BodyRole::Fixed,
            ),
            (
                "Terre 02",
                Vec3::new(1.5, 0.1, 0.),
                Vec3::new(2., 0.2, 2.),
                BodyRole::Fixed,
            ),
            (
                "Acier 03",
                Vec3::new(1.5, 1.6, 0.),
                Vec3::ONE * 0.4,
                BodyRole::Heavy,
            ),
            (
                "Bois 04",
                Vec3::new(-1.5, 2., 0.),
                Vec3::ONE * 0.4,
                BodyRole::Floating,
            ),
        ] {
            let id = scene.spawn_entity(
                &mut world,
                name,
                Transform {
                    translation: origin,
                    scale,
                    ..Transform::IDENTITY
                },
            )?;
            world.insert(id, role)?;
        }
        let studio = Studio::install(&mut world, scene, PathBuf::new())?;
        studio.sync_lighting(&mut world)?;
        let (mut run, mut world) = Session::start(&studio, &world)?;
        run.workshop();
        let mut previous = 0.;
        for n in 1..=2 {
            for _ in 0..76 {
                run.update(&mut world, &Input::default(), STEP, false);
            }
            assert_eq!(run.impacts.water, n);
            assert_eq!(run.impacts.landed, n);
            assert_eq!(run.impacts.marks.len(), 1);
            let mark = run.impacts.marks[0];
            assert_eq!(mark.kind, 1);
            assert!((mark.center.y - 0.2).abs() < 0.001);
            assert!(mark.strength > previous);
            previous = mark.strength;
            assert!(
                run.impacts
                    .particles()
                    .any(|p| matches!(p.kind, ParticleKind::Splash))
            );
            let water = &run.climate.pool.as_ref().unwrap().field;
            assert!(water.height(0.5, 0.5).unwrap().abs() > 1e-6);
            run.drop_again(&mut world);
            assert_eq!(run.impacts.marks[0], mark);
        }
        Ok(())
    }

    #[test]
    fn descending_splash_leaves_a_temporary_wet_spot_on_a_ledge() {
        let mut impacts = Impacts::default();
        let ledge = Bounds {
            center: Vec3::new(1., 0.5, 0.),
            half: Vec3::new(0.5, 0.5, 0.5),
            top: 1.,
        };
        let mut basin = Pool {
            center: Vec3::new(0., 0.97, 0.),
            size: Vec3::ONE,
            field: Water::new(1., 1.).unwrap(),
        };
        impacts.debris.push(Debris {
            pos: Vec3::new(1., 1.005, 0.),
            velocity: Vec3::Y * -2.,
            floor: 0.97,
            radius: 0.03,
            kind: ParticleKind::Splash,
            age: 0.,
            life: 1.,
            phase: 0.4,
        });
        impacts.advance(9.81, &[ledge], Some(&mut basin), calm());
        assert_eq!(impacts.particles().count(), 0);
        assert_eq!(impacts.marks.len(), 1);
        let spot = impacts.marks[0];
        assert_eq!(spot.kind, 4);
        assert_eq!(spot.center, Vec3::new(1., 1., 0.));
        assert!((0.0..=1.).contains(&spot.strength));
        for _ in 0..440 {
            impacts.advance(9.81, &[ledge], Some(&mut basin), calm());
        }
        assert!(impacts.marks.is_empty());
    }
    #[test]
    fn bounded_history_and_ballistic_lifetime() {
        let mut impacts = Impacts::default();
        for i in 0..100 {
            let p = Vec3::X * i as f32;
            impacts.mark(Mark {
                center: p,
                kind: 0,
                strength: 0.8,
                radius: 0.3,
            });
            impacts.burst(
                p,
                Response {
                    speed: 2.,
                    strength: 1.,
                    radius: 0.2,
                },
                ParticleKind::Splash,
            );
        }
        assert_eq!(impacts.marks.len(), MAX_MARKS);
        assert_eq!(impacts.particles().count(), MAX_DEBRIS);
        for _ in 0..180 {
            impacts.advance(9.81, &[], None, calm())
        }
        assert_eq!(impacts.particles().count(), 0);
        assert_eq!(impacts.marks.len(), MAX_MARKS);
    }
}
