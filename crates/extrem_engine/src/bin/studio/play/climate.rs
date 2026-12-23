use super::*;
use extrem_engine::MeshVertex;
use extrem_gpu::{Particle, ParticleKind, Weather};
use extrem_physics::bark::{Backend, CONTACT, Olive, Tissue, Trial};
use extrem_physics::climate::{Front, Regime};
use extrem_physics::environment::{COLS, Parcel, ROWS, Water};
use extrem_physics::rain::{INTERVAL, RainFilm};
use extrem_physics::reactive::{Gas, GroundPulse};

#[derive(Clone)]
pub(crate) struct Pool {
    pub center: Vec3,
    pub size: Vec3,
    pub field: Water,
}
impl Pool {
    pub fn coords(&self, p: Vec3) -> Option<(f32, f32)> {
        let u = (p.x - self.center.x) / self.size.x + 0.5;
        let v = (p.z - self.center.z) / self.size.z + 0.5;
        ((0.0..=1.).contains(&u) && (0.0..=1.).contains(&v)).then_some((u, v))
    }
    pub fn mesh() -> Result<Arc<MeshData>> {
        let mut v = Vec::with_capacity(COLS * ROWS);
        let mut ix = Vec::new();
        for z in 0..ROWS {
            for x in 0..COLS {
                let u = x as f32 / (COLS - 1) as f32;
                let b = z as f32 / (ROWS - 1) as f32;
                v.push(MeshVertex {
                    position: [u - 0.5, 0., b - 0.5],
                    color: [1.; 3],
                });
                if x > 0 && z > 0 {
                    let i = (z * COLS + x) as u32;
                    let j = i - COLS as u32;
                    ix.extend([j - 1, i - 1, i, j - 1, i, j]);
                }
            }
        }
        Ok(MeshData::new(v, ix)?)
    }
}
#[derive(Clone, Copy)]
struct Puff {
    condensate: f32,
    body: Parcel,
    age: f32,
    life: f32,
    radius: f32,
    phase: f32,
    kind: ParticleKind,
}
// The interval is closed at both ends to catch a crossing on the very
// first integration step. The first intersecting surface is the highest.
pub(super) fn rain_surface(cover: &[Bounds], p: Vec3, last: f32) -> f32 {
    let start = cover.partition_point(|b| b.top > last);
    for b in &cover[start..] {
        if b.top < p.y || b.top <= 0. {
            break;
        }
        if b.contains(p) {
            return b.top;
        }
    }
    0.
}
#[derive(Clone)]
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Wood {
    Session(Olive),
    Study(Trial),
}

impl std::ops::Deref for Wood {
    type Target = Olive;

    fn deref(&self) -> &Olive {
        match self {
            Self::Session(tree) => tree,
            Self::Study(trial) => trial.tree(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Climate {
    pub sky: sky::Sky,
    pub pool: Option<Pool>,
    pub hearth: Vec3,
    pub rain: i32,
    pub wind: i32,
    pub fire: bool,
    pub gas: bool,
    pub heat: f32,
    pub thermal: bool,
    reactor: Gas,
    pub diagnostic: bool,
    discharge: GroundPulse,
    strike: Vec3,
    floor: f32,
    age: f32,
    last_flash: f32,
    fuel: Fuel,
    bark: Option<Wood>,
    pub(super) study: Option<Box<Trial>>,
    pub(super) impulse: u8,
    pub(super) hide_flash: bool,
    flood_pending: bool,
    pub(crate) strike_tissue: Option<Tissue>,
    pub(crate) continuing: u8,
    column: super::column::Column,
    open_hearth: bool,
    pub tree: Option<(Vec3, f32)>,
    pub refraction: bool,
    pub foam: bool,
    pub turbidity: i32,
    pub reflections: bool,
    pub volumetric: bool,
    pub wetness: f32,
    pub film: RainFilm,
    pub surface_map: Vec<u8>,
    pub show_film: bool,
    pub underfoot: f32,
    pub sheltered: bool,
    plume: extrem_physics::environment::Plume,
    pub gas_field: Vec<u8>,
    pub hits: u64,
    pub drops: usize,
    pub gas_count: usize,
    seed: Noise,
    flame_seed: Noise,
    clouds: Vec<Puff>,
    splashes: Vec<Puff>,
    falling: Vec<(Vec3, f32)>,
    pub field: Vec<u8>,
    pub sprites: Vec<Particle>,
}
// Accelerated scene response. Moisture dries slowly, cumulative damage never heals.
#[derive(Clone, Default)]
struct Fuel {
    water: f32,
    film: f32,
    evaporation: f32,
    damage: f32,
    afterglow: f32,
}
impl Fuel {
    fn advance(&mut self, heat: f32, lit: bool, rain: f32, submerged: bool, tree: bool) -> f32 {
        if submerged {
            self.afterglow = 0.;
            self.film = (self.film + 0.018).min(1.);
            self.water += 0.008 * (1. - self.water);
            self.evaporation = 0.;
            return 0.;
        }
        // A wet surface can cool while the bulk of the log is still dry.
        // Rates are normalized for the accelerated Studio sequence.
        let available = self.film + rain * 0.026;
        let evaporated = available.min(0.0105 * self.afterglow.max(heat));
        let absorbed = (available - evaporated).min(0.019 * (1. - self.water));
        self.film = (available - evaporated - absorbed).min(1.);
        self.water = (self.water + absorbed) * (1. - 0.002 * (1. - rain));
        self.evaporation += (evaporated / 0.0105 - self.evaporation) * 0.072;
        let dry = (1. - self.water * 0.86 - self.film * 0.61).max(0.);
        let remaining = if tree {
            ((1. - self.damage) * 7.).clamp(0., 1.)
        } else {
            1.
        };
        let target = if lit { dry * remaining } else { 0. };
        let q = heat + (target - heat) * (0.016 + 0.013 * self.film);
        if tree {
            self.damage = (self.damage + q * STEP * 0.164).min(1.);
        }
        self.afterglow = q.max(self.afterglow * (0.997 - 0.0015 * self.film));
        q
    }
}
// Short finite exposures for a 20 fps capture. Only the first pulse forks.
fn stroke(age: f32) -> f32 {
    [(0., 1.), (0.108, 0.54), (0.253, 0.33)]
        .into_iter()
        .map(|(start, peak)| {
            let t = age - start;
            if !(0.0..0.095).contains(&t) {
                0.
            } else {
                peak * (-(t - 0.0501).max(0.) * 71.).exp()
            }
        })
        .fold(0., f32::max)
}
impl Climate {
    fn exposed(&self, cover: &[Bounds]) -> bool {
        // The olive collider is part of the cover array for foot traffic.
        // Exclude only the trunk itself from the rain test, never a roof above it.
        cover.iter().all(|b| {
            let trunk = self.tree.is_some_and(|(base, h)| {
                (base + Vec3::Y * (0.5 * h) - b.center).length() < 0.001
                    && (b.top - base.y - h).abs() < 0.001
            });
            trunk || !b.contains(self.hearth) || b.top <= self.hearth.y + 0.1
        })
    }
    pub(super) fn trial(&self) -> Option<&Trial> {
        match &self.bark {
            Some(Wood::Study(trial)) => Some(trial),
            _ => None,
        }
    }

    pub fn strike(&mut self, ground: Vec3) {
        self.strike = ground;
        self.floor = ground.y;
        self.discharge = GroundPulse::default();
        self.age = 0.;
        if let Some((base, h)) = self.tree {
            self.strike = base + Vec3::Y * (h * CONTACT as f32 / 31.);
            self.floor = base.y;
            // Do not ignite the separate hearth or emit incandescent particles on contact.
            // Soil moisture is not the initial water content of the wood.
            if self.bark.is_none() {
                self.bark = match self.study.take() {
                    Some(trial) => Some(Wood::Study(*trial)),
                    None => Olive::new(self.strike_tissue.unwrap_or_default()).map(Wood::Session),
                };
            }
            if let Some(Wood::Session(bark)) = &mut self.bark {
                bark.strike(self.impulse, self.continuing);
            }
        } else if self.film.sample(xyz(ground)).unwrap_or(0.) > 0.01 {
            // Short ballistic spray on wet contact, with an independent seed.
            let mut rng = Noise(6491);
            for _ in 0..96.min(260usize.saturating_sub(self.splashes.len())) {
                let t = rng.next() * std::f32::consts::TAU;
                let v = 0.4 + 1.6 * rng.next();
                let up = 0.52 + 1.86 * rng.next();
                self.splashes.push(Puff {
                    condensate: 0.,
                    body: Parcel {
                        position: ground + Vec3::Y * 0.015,
                        velocity: Vec3::new(t.cos() * v, up, t.sin() * v),
                        heat: 0.,
                    },
                    age: 0.,
                    life: up * 0.196,
                    radius: 0.009 + rng.next() * 0.02,
                    phase: rng.next(),
                    kind: ParticleKind::Splash,
                });
            }
        }
    }
    pub(super) fn opening(&self) -> [u8; 32] {
        self.bark.as_ref().map_or([0; 32], |b| *b.opening())
    }

    pub fn upload(&self, gpu: &mut extrem_gpu::MeshRenderer) -> Result<()> {
        let f = if self.hide_flash {
            0.
        } else {
            stroke(self.age)
        };
        gpu.set_reactive_scene(
            self.volumetric.then(|| self.reactor.rgba()),
            [self.strike.x, self.strike.y, self.strike.z, f],
            self.floor,
            self.age,
            self.thermal,
            if self.diagnostic {
                self.discharge.bytes()
            } else {
                &[0; 1024]
            },
        )?;
        gpu.set_bark_profile(self.bark.as_ref().and_then(|b| {
            self.tree.map(|_| {
                let y = b.source_position()[1].clamp(0, 3100);
                (b.stem().response().charred, ((y + 50) / 100) as u8)
            })
        }))?;
        Ok(())
    }
    fn surface_step(&mut self) {
        if self.age >= 8. {
            return;
        }
        let mut wet = [0.; 1024];
        for (i, w) in wet.iter_mut().enumerate() {
            let x = self.strike.x + (i % 32) as f32 * 0.16 - 2.56;
            let z = self.strike.z + (i / 32) as f32 * 0.16 - 2.56;
            *w = (self.film.sample([x, self.floor, z]).unwrap_or(0.) * 2.).min(1.);
        }
        self.discharge.step(&wet, stroke(self.age) > 0.21);
    }

    pub fn drains(&mut self) {
        for (p, r) in [
            ([-1.12, 6.26], [0.83, 1.04]),
            ([1.51, 7.36], [1.23, 0.64]),
            ([-0.38, 8.35], [0.51, 1.09]),
        ] {
            self.film.drain_patch(p, r, 0.14);
        }
    }
    pub fn afterglow(&self) -> f32 {
        self.fuel.afterglow
    }
    pub fn flame_column(&self) -> &[[f32; 4]; 16] {
        &self.column.0
    }
    pub fn tree_mark(&self) -> Option<extrem_gpu::SurfaceMark> {
        self.tree.map(|(base, height)| extrem_gpu::SurfaceMark {
            center: xyz(base),
            radius: height,
            strength: self.fuel.damage,
            kind: 7,
        })
    }
    pub(super) fn new(
        pool: Option<Pool>,
        hearth: Vec3,
        cover: &[Bounds],
        anchor: Vec3,
    ) -> Result<Self> {
        // Keep the map anchored to the scene when the camera or player moves.
        let mut lo = [hearth.x, hearth.z];
        let mut hi = lo;
        let mut roofs = Vec::with_capacity(cover.len());
        for b in cover {
            let a = b.center - b.half;
            let c = b.center + b.half;
            lo = [lo[0].min(a.x), lo[1].min(a.z)];
            hi = [hi[0].max(c.x), hi[1].max(c.z)];
            roofs.push([a.x, a.z, c.x, c.z, b.top]);
        }
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(15.) + 1.;
        let origin = std::array::from_fn(|i| (lo[i] + hi[i] - span) * 0.5);
        let film = RainFilm::new(origin, span, &roofs).ok_or("surface de pluie invalide")?;
        Ok(Self {
            sky: sky::Sky::new(anchor),
            film,
            surface_map: Vec::new(),
            show_film: true,
            underfoot: 0.,
            sheltered: false,
            pool,
            hearth,
            rain: 1,
            wind: 2,
            fire: true,
            gas: true,
            heat: 1.,
            thermal: false,
            reactor: Gas::default(),
            diagnostic: true,
            discharge: GroundPulse::default(),
            strike: Vec3::ZERO,
            floor: 0.,
            age: 100.,
            last_flash: 0.,
            fuel: Fuel::default(),
            bark: None,
            study: None,
            impulse: 128,
            hide_flash: false,
            flood_pending: false,
            strike_tissue: None,
            continuing: 0,
            column: Default::default(),
            open_hearth: false,
            tree: None,
            refraction: true,
            foam: true,
            turbidity: 20,
            reflections: true,
            volumetric: true,
            wetness: 0.,
            plume: Default::default(),
            gas_field: Vec::new(),
            hits: 0,
            drops: 0,
            gas_count: 0,
            seed: Noise(5977),
            flame_seed: Noise(9449),
            falling: Vec::new(),
            clouds: Vec::new(),
            splashes: Vec::new(),
            sprites: Vec::new(),
            field: Vec::new(),
        })
    }
    pub fn front(&self) -> Front {
        self.sky.front(self.wind, self.rain)
    }
    // Static rain cover, including roofs. Downwind precipitation uses the
    // column at the new position. No per-triangle precipitation tests.
    pub(super) fn step(&mut self, tick: u64, g: f32, cover: &[Bounds], player: Vec3) {
        self.sky.step(self.rain);
        let front = self.front();
        self.age = (self.age + STEP).min(100.);
        if front.flash > 0.5 && self.last_flash <= 0.5 {
            let mut spot = self.hearth + Vec3::X * 1.6;
            spot.y = 0.;
            spot.y = rain_surface(cover, spot, f32::INFINITY);
            self.strike(spot);
        }
        self.last_flash = front.flash;
        self.surface_step();
        let snow = self.sky.freezing();
        let drought = front.regime == Regime::Drought;
        let drying = if drought { 6. } else { 1. };
        let rain = if self.sky.enabled {
            self.sky.ground.step(front, self.sky.clock.season)
        } else {
            self.rain as f32 / 3.
        };
        let rng = &mut self.seed;
        let wind = front.wind_at(player).length();
        let count = [0, 420, 970, 1800][front.precipitation as usize];
        self.falling.truncate(count);
        while self.falling.len() < count {
            let mut at = player
                + Vec3::new(
                    rng.next() * 16. - 8.,
                    rng.next() * 9.,
                    rng.next() * 16. - 8.,
                );
            let level = rain_surface(cover, at, f32::INFINITY).max(
                self.pool
                    .as_ref()
                    .filter(|p| p.coords(at).is_some())
                    .map_or(0., |p| p.center.y),
            );
            if at.y <= level {
                at.y = level + 0.1 + rng.next() * 7.;
            }
            self.falling.push((at, -5. - rng.next() * 4.));
        }
        self.drops = self.falling.len();
        // Saturation is gradual. Clearing the sky leaves a wet terrace.

        let rate = rain * (1. - self.wetness) * 0.82
            - (1. - rain) * (0.03 + wind.abs() * 0.012) * self.wetness * drying;
        self.wetness = (self.wetness + STEP * rate).clamp(0., 1.);
        if tick.is_multiple_of(INTERVAL) {
            self.film.advance_with_drying(rain, wind, drying);
        }
        let feet = player - Vec3::Y * HALF;
        self.underfoot = self.film.sample(xyz(feet)).unwrap_or(0.);
        self.sheltered = cover
            .iter()
            .any(|b| b.contains(player) && b.center.y - b.half.y >= player.y + HALF - 0.002);
        self.splashes.retain_mut(|f| {
            f.age += STEP;
            f.body.velocity.y -= STEP * g;
            f.body.position += f.body.velocity * STEP;
            f.age < f.life
        });
        for (p, speed) in &mut self.falling {
            let last = p.y;
            *speed = if snow {
                -1.35
            } else {
                (*speed - STEP * g).max(-12.)
            };
            let drift = front.wind_at(*p);
            *p += drift * STEP * if snow { 0.32 } else { 1. };
            p.y += STEP * *speed;
            let mut level = rain_surface(cover, *p, last);
            if let Some(pool) = &mut self.pool {
                if pool.center.y > level && pool.center.y <= last && p.y <= pool.center.y {
                    if let Some((u, v)) = pool.coords(*p) {
                        if !snow {
                            pool.field.impact(u, v, 0.46 + rng.next() * 0.57);
                        }
                        self.hits += 1;
                        level = pool.center.y;
                    }
                }
            }
            if p.y <= level {
                if !snow {
                    self.film.impact([p.x, level, p.z]);
                }
                if !snow && self.splashes.len() < 260 && rng.next() < 0.36 {
                    self.splashes.push(Puff {
                        condensate: 0.,
                        body: Parcel {
                            position: Vec3::new(p.x, level + 0.012, p.z),
                            velocity: Vec3::new(0.18, 0.68 + rng.next() * 0.45, 0.09),
                            heat: 0.,
                        },
                        age: 0.,
                        life: 0.13,
                        radius: 0.014,
                        phase: 0.,
                        kind: ParticleKind::Splash,
                    });
                }
                *p = player
                    + Vec3::new(
                        rng.next() * 16. - 8. - front.prevailing.x * 0.6,
                        7. + rng.next() * 2.,
                        rng.next() * 16. - 8. - front.prevailing.z * 0.6,
                    );
                // Do not spawn a new drop inside a tall roof or below the pool.
                let roof = rain_surface(cover, *p, f32::INFINITY);
                let water = self
                    .pool
                    .as_ref()
                    .filter(|pool| pool.coords(*p).is_some())
                    .map_or(0., |pool| pool.center.y);
                p.y = p.y.max(roof.max(water) + 0.1);
                *speed = -5. - rng.next() * 4.;
            }
        }
        if let Some(pool) = &mut self.pool {
            if matches!(front.regime, Regime::Storm | Regime::Cyclone) && tick.is_multiple_of(4) {
                let v = front.wind_at(pool.center);
                let u = if v.x > 0. { 0.1 } else { 0.9 };
                let z = if v.z > 0. { 0.12 } else { 0.88 };
                let phase = (tick % 240) as f32 * std::f32::consts::TAU / 240.;
                pool.field
                    .impact(u, 0.5 + 0.39 * phase.sin(), v.x.abs() * 0.11);
                pool.field
                    .impact(0.5 + 0.39 * phase.cos(), z, v.z.abs() * 0.11);
            }
            let wind = front.wind_at(pool.center);
            pool.field.wind(wind.x, wind.z, tick);
            pool.field.advance(g)
        }
        let exposed = self.exposed(cover);
        let submerged = self.pool.as_ref().is_some_and(|pool| {
            pool.coords(self.hearth).is_some_and(|(u, v)| {
                pool.center.y + pool.field.height(u, v).unwrap_or_default() > self.hearth.y
            })
        });
        self.open_hearth = exposed;
        let shower = if exposed {
            front.precipitation as f32 / 3.
        } else {
            0.
        };
        let mut lift = 0.;
        let mut emission = 0.;
        if let (Some((_, height)), Some(b)) = (self.tree, &mut self.bark) {
            // Latch even a short immersion, without speeding up the crack clock.
            self.flood_pending |= submerged;
            if tick.is_multiple_of(4) {
                let flood = std::mem::take(&mut self.flood_pending);
                match b {
                    Wood::Session(tree) => {
                        let wind = front.wind_at(self.hearth).length();
                        tree.tick(
                            (shower * 255.) as u8,
                            (wind * 20.) as u8,
                            flood,
                            Backend::Native,
                        );
                    }
                    Wood::Study(trial) => assert!(trial.advance(Backend::Native)),
                }
            }
            let r = b.response();
            lift = height * (b.source_position()[1].max(0) as f32 / 3100.);
            self.heat = 0.;
            if !self.flood_pending {
                emission = f32::from(r.smoke) / 255.;
                self.heat = f32::from(r.flame) / 255. * 0.42;
            }
            self.fuel.afterglow = emission * 0.52;
            self.fuel.evaporation = f32::from(r.vapour) / 255.;
        } else {
            self.heat =
                self.fuel
                    .advance(self.heat, self.fire, shower, submerged, self.tree.is_some());
            if let Some((_, height)) = self.tree {
                lift = height * self.fuel.damage * 0.68;
            }
        }
        if submerged || !self.volumetric {
            self.reactor.clear();
        } else if tick.is_multiple_of(4) {
            let elevation = if self.bark.is_some() {
                (lift / 4.7).clamp(0., 1.)
            } else {
                self.fuel.damage * 0.72
            };
            self.reactor.step(
                front.wind_at(self.hearth),
                self.heat.max(emission * 0.09),
                shower,
                elevation,
            );
        }
        let seconds = (tick as f32 * STEP) % 65536.;
        self.column
            .step(front.wind_at(self.hearth), self.heat, submerged, seconds);
        let eddy = Vec3::new(
            0.38 * (seconds * 4.9).sin(),
            0.,
            0.22 * (seconds * 6.2).cos(),
        );
        self.clouds.retain_mut(|f| {
            f.age += STEP;
            let smoke = matches!(f.kind, ParticleKind::Smoke);
            if f.age >= f.life || (submerged && !smoke) {
                return false;
            }
            let drift = if smoke { 0.84 } else { 0.55 };
            let air = Vec3::new(
                0.29 * (f.phase * 23. + f.age * 5.).sin(),
                0.,
                0.23 * (f.phase * 31. + f.age * 6.).cos(),
            );
            f.body
                .advance(eddy + air + front.wind_at(f.body.position) * drift, g)
        });
        // The flame itself is a continuous emitting volume on the GPU.
        // Its independent parcel stream must never disturb rain trajectories.
        let rng = &mut self.flame_seed;
        let q = self.heat;
        let canopy = self
            .tree
            .filter(|_| self.bark.is_none())
            .map_or(0., |(_, h)| h * 0.18 * (self.fuel.damage * 2.).min(1.));
        let source = Vec3::new(self.column.0[6][0], 0., self.column.0[6][1]);
        if q > 0.045 && tick.is_multiple_of(3) && rng.next() < q * 0.68 {
            let phase = rng.next();
            let start = Vec3::new((rng.next() - 0.5) * 0.46, 0.06, (rng.next() - 0.5) * 0.46);
            self.clouds.push(Puff {
                condensate: 0.,
                body: Parcel {
                    position: self.hearth
                        + start
                        + Vec3::Y * lift
                        + Vec3::new((phase * 47.).cos(), 0., (phase * 47.).sin()) * canopy * phase
                        + source * 0.4,
                    velocity: Vec3::new(
                        (rng.next() - 0.5) * 1.2,
                        1.3 + 1.6 * phase,
                        (rng.next() - 0.5) * 1.2,
                    ),
                    heat: q,
                },
                age: 0.,
                life: 0.43 + 0.69 * rng.next(),
                radius: 0.003 + 0.006 * rng.next(),
                phase,
                kind: ParticleKind::Ember,
            });
        }
        // Condensing vapour is carried separately from soot. It can outlast the flame.
        if self.gas && !submerged && self.fuel.evaporation > 0.015 && tick.is_multiple_of(3) {
            let phase = rng.next();
            self.clouds.push(Puff {
                condensate: self.fuel.evaporation,
                body: Parcel {
                    position: self.hearth
                        + Vec3::new(
                            (phase - 0.5) * 0.55,
                            0.045 + lift,
                            (rng.next() - 0.5) * 0.44,
                        ),
                    velocity: Vec3::new(
                        (phase - 0.5) * 0.84,
                        0.48 + 0.68 * rng.next(),
                        (rng.next() - 0.5) * 0.7,
                    ),
                    heat: 0.36 + 0.17 * q,
                },
                age: 0.,
                life: 1.55 + 0.42 * phase,
                radius: 0.16 + 0.09 * rng.next(),
                phase,
                kind: ParticleKind::Smoke,
            });
        }
        if self.gas
            && !submerged
            && (q > 0.02 || self.fuel.afterglow > 0.06 || emission > 0.)
            && tick.is_multiple_of(3)
            && (self.bark.is_none() || rng.next() < emission * 0.45)
        {
            let phase = rng.next();
            let start = Vec3::new(
                (rng.next() - 0.5) * 0.27,
                0.48 * q,
                (rng.next() - 0.5) * 0.27,
            );
            self.clouds.push(Puff {
                condensate: 0.,
                body: Parcel {
                    position: self.hearth
                        + start
                        + Vec3::Y * lift
                        + Vec3::new((phase * 47.).cos(), 0., (phase * 47.).sin()) * canopy * phase
                        + source * 0.4,
                    velocity: Vec3::new(
                        (rng.next() - 0.5) * 0.63,
                        0.60 + 0.91 * q + 0.43 * phase + canopy * 1.68,
                        (rng.next() - 0.5) * 0.63,
                    ),
                    heat: 0.35 + 0.65 * q,
                },
                age: 0.,
                life: 2.9,
                radius: if self.bark.is_some() {
                    0.10 + 0.05 * phase
                } else {
                    0.21 + 0.09 * phase + 0.41 * canopy
                },
                phase,
                kind: ParticleKind::Smoke,
            });
        }
        self.gas_count = self
            .clouds
            .iter()
            .filter(|p| matches!(p.kind, ParticleKind::Smoke))
            .count();
    }

    pub fn render(&mut self, tick: u64) -> Weather {
        let seconds = tick as f32 * STEP;
        if let Some(pool) = &self.pool {
            pool.field.encode_foam(&mut self.field)
        }
        if self.show_film || self.sky.enabled {
            self.film.encode(&mut self.surface_map);
        } else {
            self.surface_map.clear();
        }
        self.sprites.clear();
        self.gas_field.clear();
        if self.volumetric {
            self.plume.clear();
            for f in &self.clouds {
                if !matches!(f.kind, ParticleKind::Smoke) {
                    continue;
                }
                let t = f.age / f.life;
                let mut local = f.body.position - self.hearth;
                // The canopy pass spans nine vertical metres instead of five.
                if self.tree.is_some() {
                    local.y *= 5. / 9.;
                }
                let density = (1. - t).powi(2)
                    * (t * 12.).min(1.)
                    * (0.13 + 0.28 * f.phase)
                    * (0.35 + 0.65 * self.fuel.afterglow);
                // G carries a density-weighted optical tracer. Hot soot uses
                // the lower range, condensed droplets the upper range.
                let (amount, tracer) = if f.condensate > 0. {
                    (
                        0.85 * f.condensate * (1. - t).powi(2) * (t * 14.).min(1.),
                        1.,
                    )
                } else {
                    (density, 0.36 * f.body.heat)
                };
                self.plume
                    .deposit(local, f.radius * (0.83 + 2.35 * t), amount, tracer);
            }
            self.plume.encode(&mut self.gas_field);
        }
        let front = self.front();
        let snow = self.sky.freezing();
        // Resolve fine rain in the exposed hearth neighbourhood with a
        // separate deterministic stream. These optical samples add no water.
        if self.open_hearth && !snow && front.precipitation > 0 {
            let mut rng = Noise(1731);
            let wind = front.wind_at(self.hearth);
            for _ in 0..(front.precipitation as usize * 245) {
                let speed = 7. + rng.next() * 4.;
                let age = (rng.next() + seconds * speed / 3.).fract();
                let p = self.hearth
                    + Vec3::new(
                        4. * rng.next() - 2.,
                        3. * (1. - age),
                        3. * rng.next() - 1.85,
                    )
                    + wind * ((age - 0.7) * 3. / speed);
                let radius = 0.041 + 0.045 * rng.next();
                self.sprites.push(Particle {
                    position: xyz(p),
                    kind: ParticleKind::Drop,
                    radius,
                    phase: 0.,
                    age,
                    opacity: 0.71,
                });
                if age > 0.88
                    && (p.x - self.hearth.x).abs() < 0.45
                    && (p.z - self.hearth.z).abs() < 0.45
                {
                    let t = (age - 0.88) / 0.12;
                    self.sprites.push(Particle {
                        position: xyz(Vec3::new(
                            p.x,
                            self.hearth.y + 0.092 + 0.18 * t * (1. - t),
                            p.z,
                        )),
                        kind: ParticleKind::Splash,
                        radius: 0.017,
                        phase: age,
                        age: t,
                        opacity: 0.8 * (1. - t),
                    });
                }
            }
        }
        for (p, speed) in &self.falling {
            self.sprites.push(Particle {
                position: xyz(*p),
                radius: if snow { 0.021 } else { -*speed * 0.010 },
                kind: if snow {
                    ParticleKind::Snow
                } else {
                    ParticleKind::Drop
                },
                age: 0.,
                phase: 0.,
                opacity: if snow { 0.91 } else { 0.37 },
            });
        }
        for f in self.clouds.iter().chain(&self.splashes) {
            let t = f.age / f.life;
            if self.volumetric && matches!(f.kind, ParticleKind::Smoke) {
                continue;
            }
            let (radius, opacity) = match f.kind {
                ParticleKind::Smoke => (
                    f.radius * (0.55 + 1.94 * t),
                    (0.45 + 0.44 * f.phase) * (1. - t) * (t * 7.).min(1.),
                ),
                ParticleKind::Ember => (f.radius * (1. - 0.42 * t), 1. - t * t),
                _ => (f.radius, 1. - t),
            };
            self.sprites.push(Particle {
                position: xyz(f.body.position),
                radius,
                kind: f.kind,
                age: t,
                phase: f.phase,
                opacity,
            });
        }
        let mut origin = self.hearth;
        if let (Some((_, height)), Some(b)) = (self.tree, &self.bark) {
            let [x, _, z] = b.source_position();
            origin += Vec3::new(x as f32, 0., z as f32) * (height / 3100.);
        }
        Weather {
            seconds: seconds % 65536.,
            wind: front.prevailing.x,
            rain: front.precipitation as f32 / 3.,
            flame: xyz(origin),
            intensity: self.heat
                * (0.87 + 0.07 * (seconds * 8.3).sin() + 0.045 * (seconds * 17.8).sin()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trunk_does_not_block_its_own_rain() -> Result<()> {
        let mut c = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
        c.tree = Some((Vec3::ZERO, 4.));
        let trunk = Bounds {
            center: Vec3::Y * 2.,
            half: Vec3::new(0.17, 2., 0.17),
            top: 4.,
        };
        let roof = Bounds {
            center: Vec3::Y * 5.,
            half: Vec3::new(1., 0.1, 1.),
            top: 5.1,
        };
        assert!(c.exposed(&[trunk]));
        assert!(!c.exposed(&[roof, trunk]));
        Ok(())
    }
    #[test]
    fn study_and_reference_publish_the_same_material_steps() -> Result<()> {
        use extrem_physics::bark::Case;
        use extrem_physics::impact::Material;
        let bridges = [
            (Material::Steel, false),
            (Material::Steel, true),
            (Material::Glass, false),
            (Material::Glass, true),
            (Material::Masonry, false),
            (Material::Masonry, true),
            (Material::Soil, false),
            (Material::Soil, true),
        ]
        .map(|(material, connected)| Trial::bridge(material, connected).unwrap());
        for mut expected in Case::ALL.map(Trial::new).into_iter().chain(bridges) {
            let mut c = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
            c.tree = Some((Vec3::ZERO, 4.65));
            c.study = Some(Box::new(expected.clone()));
            assert!(c.trial().is_none());
            c.strike(Vec3::ZERO);
            assert!(c.study.is_none());
            for tick in 1..=768 {
                c.step(tick, 9.81, &[], Vec3::ZERO);
                if tick.is_multiple_of(4) {
                    assert!(expected.advance(Backend::Portable));
                }
                assert_eq!(c.trial(), Some(&expected));
            }
        }
        Ok(())
    }

    #[test]
    fn strike_does_not_command_whole_tree_ignition() -> Result<()> {
        let mut c = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
        c.fire = false;
        c.heat = 0.;
        c.tree = Some((Vec3::ZERO, 4.));
        c.strike(Vec3::ZERO);
        assert!(c.clouds.is_empty() && !c.fire);
        for i in 1..=240 {
            c.step(i, 9.81, &[], Vec3::ZERO);
            assert_eq!(c.heat, 0.);
        }
        assert_eq!(c.tree_mark().unwrap().strength, 0.);
        assert!(c.bark.as_ref().unwrap().struck());
        assert!(
            !c.clouds
                .iter()
                .any(|f| matches!(f.kind, ParticleKind::Ember))
        );
        Ok(())
    }
    #[test]
    fn short_immersion_cools_without_advancing_the_crack_clock() -> Result<()> {
        let water = Pool {
            center: Vec3::Y,
            size: Vec3::new(4., 1., 4.),
            field: Water::new(4., 4.).unwrap(),
        };
        let mut c = Climate::new(Some(water), Vec3::ZERO, &[], Vec3::ZERO)?;
        c.tree = Some((Vec3::ZERO, 4.8));
        c.impulse = 255;
        c.strike(Vec3::ZERO);
        c.step(1, 9.81, &[], Vec3::ZERO);
        c.pool = None;
        for tick in 2..=3 {
            c.step(tick, 9.81, &[], Vec3::ZERO);
            assert_eq!(c.opening(), [0; 32]);
        }
        c.step(4, 9.81, &[], Vec3::ZERO);
        assert_eq!(c.opening()[6], 100);
        assert_eq!(c.bark.as_ref().unwrap().heat(), 0);
        Ok(())
    }

    #[test]
    fn flash_visibility_and_capture_do_not_drive_fracture_or_fire() -> Result<()> {
        let mut a = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
        let mut b = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
        b.hide_flash = true;
        b.sky.ground.moisture = 1.;
        a.sky.ground.moisture = 0.;
        for c in [&mut a, &mut b] {
            c.tree = Some((Vec3::ZERO, 4.8));
            c.fire = false;
            c.heat = 0.;
            c.impulse = 255;
            c.strike(Vec3::ZERO);
        }
        for tick in 1..=240 {
            a.step(tick, 9.81, &[], Vec3::ZERO);
            b.step(tick, 9.81, &[], Vec3::ZERO);
            if tick % 6 == 0 {
                a.render(tick);
            }
            assert_eq!(a.bark, b.bark);
            assert_eq!((a.heat, b.heat), (0., 0.));
        }
        assert_eq!(a.opening()[6], 255);
        Ok(())
    }

    #[test]
    fn spray_needs_water_and_does_not_depend_on_diagnostic_colors() -> Result<()> {
        let mut c = Climate::new(None, Vec3::ZERO, &[], Vec3::ZERO)?;
        c.strike(Vec3::ZERO);
        assert!(c.splashes.is_empty());
        for _ in 0..40 {
            c.film.advance(1., 0.).unwrap();
        }
        c.diagnostic = false;
        c.strike(Vec3::ZERO);
        assert_eq!(c.splashes.len(), 96);
        c.surface_step();
        assert!(c.discharge.bytes().iter().any(|v| *v > 0));
        c.strike(Vec3::ZERO);
        c.strike(Vec3::ZERO);
        assert_eq!(c.splashes.len(), 260);
        Ok(())
    }
    #[test]
    fn separated_strokes_share_one_event() {
        let samples: Vec<_> = (1..=12).map(|i| stroke(i as f32 / 20.)).collect();
        assert_eq!(samples.iter().filter(|v| **v > 0.2).count(), 3);
        assert!(samples[0] > samples[2] && samples[2] > samples[5]);
        assert_eq!(samples[1], 0.);
        assert_eq!(stroke(100.), 0.);
    }
    #[test]
    fn cooling_leaves_hot_wet_wood_then_mist_decays() {
        let mut f = Fuel::default();
        let mut q = 1.;
        for _ in 0..180 {
            q = f.advance(q, true, 1., false, false);
        }
        assert!(f.film > 0. && f.evaporation > 0.1 && f.afterglow > q);
        for _ in 0..1200 {
            q = f.advance(q, true, 1., false, false);
        }
        assert!(q < 0.001 && f.evaporation < 0.01);
        let mut cold = Fuel::default();
        cold.advance(0., false, 1., false, false);
        assert_eq!(cold.evaporation, 0.);
    }
    #[test]
    fn rain_soaks_fuel_then_dries_gradually() {
        let mut f = Fuel::default();
        let mut q = 1.;
        for _ in 0..300 {
            q = f.advance(q, true, 1., false, false);
        }
        assert!(q < 0.01 && f.water > 0.9);
        for _ in 0..60 {
            q = f.advance(q, true, 0., false, false);
        }
        assert!(q < 0.01);
        for _ in 0..1600 {
            q = f.advance(q, true, 0., false, false);
        }
        assert!(q > 0.9);
    }
    #[test]
    fn tree_exhausts_fuel_without_regrowing() {
        let mut f = Fuel::default();
        let mut q = 1.;
        for _ in 0..1320 {
            let old = f.damage;
            q = f.advance(q, true, 0., false, true);
            assert!((old..=1.).contains(&f.damage));
        }
        assert!(q < 0.01 && f.damage > 0.99);
        f.advance(q, false, 1., true, true);
        assert!(f.damage > 0.99);
    }
    #[test]
    fn submerged_hearth_extinguishes_and_rekindles_in_air() -> Result<()> {
        let pool = Pool {
            center: Vec3::Y,
            size: Vec3::new(4., 1., 4.),
            field: Water::new(4., 4.).unwrap(),
        };
        let mut c = Climate::new(Some(pool), Vec3::ZERO, &[], Vec3::ZERO)?;
        c.rain = 0;
        for tick in 1..=12 {
            c.step(tick, 9.81, &[], Vec3::ZERO);
        }
        assert_eq!(c.render(12).intensity, 0.);
        assert!(c.clouds.is_empty());
        c.hearth = Vec3::Y * 2.;
        for tick in 13..=180 {
            c.step(tick, 9.81, &[], Vec3::ZERO);
        }
        let lit = c.render(180);
        assert!(lit.intensity > 0.65 && lit.intensity <= 1.);
        assert!(
            c.sprites
                .iter()
                .any(|p| matches!(p.kind, ParticleKind::Ember))
        );
        c.hearth = Vec3::ZERO;
        c.step(181, 9.81, &[], Vec3::ZERO);
        assert_eq!(c.render(181).intensity, 0.);
        assert!(
            !c.sprites
                .iter()
                .any(|p| matches!(p.kind, ParticleKind::Ember))
        );
        Ok(())
    }

    #[test]
    fn roof_keeps_fire_hot_without_disturbing_precipitation() -> Result<()> {
        let roofs = [Bounds {
            center: Vec3::Y * 3.,
            half: Vec3::ONE,
            top: 4.,
        }];
        let mut a = Climate::new(None, Vec3::ZERO, &roofs, Vec3::ZERO)?;
        let mut b = Climate::new(None, Vec3::ZERO, &roofs, Vec3::ZERO)?;
        a.rain = 3;
        b.rain = 3;
        b.fire = false;
        b.gas = false;
        for tick in 1..=200 {
            a.step(tick, 9.81, &roofs, Vec3::ZERO);
            b.step(tick, 9.81, &roofs, Vec3::ZERO);
        }
        assert_eq!(a.heat, 1.);
        assert!(b.heat < 0.05);
        assert_eq!(a.falling, b.falling);
        Ok(())
    }

    #[test]
    fn swept_rain_chooses_first_intersected_roof() {
        let slab = |top| Bounds {
            center: Vec3::Y * top,
            half: Vec3::ONE,
            top,
        };
        let roofs = [slab(3.), slab(2.8), slab(1.)];
        assert_eq!(rain_surface(&roofs, Vec3::Y * 2.7, 3.01), 3.);
        assert_eq!(rain_surface(&roofs, Vec3::Y * 2.7, 2.95), 2.8);
        assert_eq!(rain_surface(&roofs, Vec3::Y * 3., 3.), 3.);
        assert_eq!(rain_surface(&roofs, Vec3::X * 2., 3.1), 0.);
    }
}
