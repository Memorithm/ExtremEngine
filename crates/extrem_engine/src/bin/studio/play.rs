//! A disposable preview. Keep the actual authoring World (including entity
//! generations) untouched and share immutable meshes through Arc.
use super::*;
use extrem_engine::{BoxCollider, Gravity, PhysicsStats, RigidBody, Time, Velocity};
use extrem_gpu::{PbrMaterial, SurfacePattern};
use extrem_physics::environment::{STEP, Water, buoyancy};
use extrem_physics::impact::Material;
pub(crate) mod airborne;
mod avatar;
mod checkpoint;
mod climate;
mod column;
mod physical_props;
pub(super) use checkpoint::Slot;
mod citizens;
pub(crate) mod impacts;
#[cfg(test)]
mod linked_character_tests;
mod mechanisms;
pub(crate) mod sky;
pub(crate) mod studies;
mod tracks;
mod viewpoint;
use climate::{Climate, Pool};

const HALF: f32 = 0.86;
fn xyz(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}
fn vec([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}
fn prop(w: &mut World, mesh: &Arc<MeshData>, p: Vec3, size: Vec3, color: u32) -> Result<Entity> {
    let id = w.try_spawn(Transform {
        translation: p,
        scale: size,
        ..Transform::IDENTITY
    })?;
    let [_, r, g, b] = color.to_be_bytes();
    let [r, g, b] = [r, g, b].map(|n| (f32::from(n) / 255.).powf(2.2));
    w.insert(
        id,
        MeshInstance {
            geometry: mesh.clone(),
            color: [r, g, b, 1.],
            shininess: 0.,
        },
    )?;
    w.insert(
        id,
        PbrMaterial {
            pattern: SurfacePattern::Plain,
            roughness: 0.36,
            metallic: 0.14,
            repeat: 1.,
        },
    )?;
    Ok(id)
}

#[derive(Clone, Copy)]
struct Bounds {
    center: Vec3,
    half: Vec3,
    top: f32,
}
impl Bounds {
    fn contains(self, p: Vec3) -> bool {
        (p.x - self.center.x).abs() <= self.half.x && (p.z - self.center.z).abs() <= self.half.z
    }
    fn clip(self, origin: Vec3, ray: Vec3, mut max: f32) -> f32 {
        let mut min: f32 = 0.;
        let delta = self.center - origin;
        for axis in AXIS {
            let d = ray.dot(axis);
            let x = delta.dot(axis);
            let r = self.half.dot(axis) + 0.09;
            if d.abs() < 1e-6 {
                if x.abs() > r {
                    return f32::INFINITY;
                }
            } else {
                let a = (x - r) / d;
                let b = (x + r) / d;
                min = min.max(a.min(b));
                max = max.min(a.max(b));
                if max < min {
                    return f32::INFINITY;
                }
            }
        }
        min
    }
}
fn bounds(t: Transform) -> Result<Bounds> {
    let b = extrem_gpu::transform_aabb(
        &t.to_mat4().data,
        extrem_gpu::Aabb::from_min_max([-0.5; 3], [0.5; 3])?,
    )?;
    let s = (vec(b.max) - vec(b.min)) * 0.5;
    let half = Vec3::new(s.x.max(0.012), s.y.max(0.012), s.z.max(0.012));
    Ok(Bounds {
        center: t.translation,
        half,
        top: t.translation.y + half.y,
    })
}
/// Top of a solid above or below a point, for resting an object on it.
pub(super) fn footing(t: Transform, x: f32, z: f32) -> Option<f32> {
    let b = bounds(t).ok()?;
    b.contains(Vec3::new(x, 0., z)).then_some(b.top)
}
// Outer radius 0.30 m and 0.11 m high. Each band has independent
// vertices to keep the colour boundary sharp without hardening the normals.
fn buoy_mesh() -> Result<Arc<MeshData>> {
    use extrem_engine::MeshVertex;
    let (mut vertices, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    let turn = std::f32::consts::TAU;
    for k in 0..64 {
        let color = if k % 16 < 4 {
            [0.98, 0.96, 0.82]
        } else {
            [1., 0.105, 0.008]
        };
        let base = vertices.len() as u32;
        for i in [k, k + 1] {
            let (s, c) = (turn * i as f32 / 64.).sin_cos();
            let axis = Vec3::new(s, 0., c);
            for j in 0..16 {
                let (y, r) = (turn * j as f32 / 16.).sin_cos();
                let n = axis * r + Vec3::Y * y;
                vertices.push(MeshVertex {
                    position: xyz(axis * 0.245 + n * 0.055),
                    color,
                });
                normals.push(xyz(n));
            }
        }
        for j in 0..16 {
            let a = base + j;
            let b = base + (j + 1) % 16;
            indices.extend([a, a + 16, b, b, a + 16, b + 16]);
        }
    }
    Ok(MeshData::new_with_normals(vertices, normals, indices)?)
}
fn body(w: &mut World, id: Entity, half: Vec3) -> Result<()> {
    w.insert(id, BoxCollider { half_extents: half })?;
    w.insert(id, RigidBody::default())?;
    w.insert(id, Velocity::default())?;
    Ok(())
}
#[derive(Clone)]
struct Immersion {
    rest: Quat,
    tilt: Vec3,
    id: Entity,
    density: f32,
    wet: bool,
    material: Material,
    half: Vec3,
    incoming: f32,
    origin: Option<Vec3>,
}
impl Immersion {
    fn new(
        w: &mut World,
        id: Entity,
        half: Vec3,
        material: Material,
        density: f32,
        origin: Option<Vec3>,
    ) -> Result<Self> {
        body(w, id, half)?;
        w.insert(id, material)?;
        let volume = 8. * half.x * half.y * half.z;
        w.get_mut::<RigidBody>(id).unwrap().mass = volume * density * 1000.;
        Ok(Self {
            id,
            rest: w.get::<Transform>(id).unwrap().rotation,
            tilt: Vec3::ZERO,
            half,
            density,
            material,
            origin,
            wet: false,
            incoming: 0.,
        })
    }
}
#[derive(Clone)]
pub(super) struct Session {
    identity: Arc<()>,
    pub paused: bool,
    pub tick: u64,
    pub gravity: usize,
    pub climate: Climate,
    stem: Option<Entity>,
    published_gap: [u8; 32],
    pub impacts: impacts::Impacts,
    pub airborne: airborne::Airborne,
    pub contact: PhysicsStats,
    goal: Option<Vec3>,
    citizens: Option<citizens::Preview>,
    pub npc_fault: bool,
    pub goal_reached: bool,
    pub grounded: bool,
    pub swimming: bool,
    pub diving: bool,
    pub depth: f32,
    exiting: bool,
    pub speed: f32,
    pub height: f32,
    pub missed: u64,
    pub photo: bool,
    close: bool,
    view: viewpoint::Mode,
    pub panel: bool,
    pub skeleton: bool,
    pub navigation_overlay: bool,
    pub bounce: bool,
    pub sway: bool,
    tracks: tracks::Tracks,
    pub hide_prints: bool,
    player: Entity,
    avatar: avatar::Pilot,
    props: Vec<Immersion>,
    physical: Option<physical_props::Props>,
    mechanisms: mechanisms::Mechanisms,
    pub mechanism_fault: bool,
    cover: Vec<Bounds>,
    camera: Entity,
    sky: Entity,
    sun: Entity,
    original_light: DirectionalLight,
    yaw: f32,
    pitch: f32,
    distance: f32,
    accumulator: f32,
    jump: bool,
}
pub(super) const GRAVITIES: [f32; 4] = [1.62, 3.71, 9.81, 24.79];

fn reached_goal(player: Vec3, goal: Vec3) -> bool {
    let d = player - goal;
    d.x * d.x + d.z * d.z <= 0.95 * 0.95 && d.y.abs() <= 1.2
}

pub(super) fn session_action(input: &Input, click: Option<Action>) -> Action {
    input
        .keys
        .first_just_pressed(&[(KeyCode::P, Action::Pause), (KeyCode::V, Action::View)])
        .or(click)
        .unwrap_or(Action::Idle)
}

impl Session {
    #[cfg(test)]
    pub(super) fn test_position(&self, world: &World) -> Vec3 {
        world.get::<Transform>(self.player).unwrap().translation
    }

    pub(crate) fn has_navigation(&self) -> bool {
        self.citizens.is_some()
    }

    pub(crate) fn navigation_lines(&self, world: &World, size: Vec3) -> Vec<(Vec3, Vec3, u32)> {
        let mut result = Vec::new();
        if !self.navigation_overlay {
            return result;
        }
        let (Some(nav), Some(camera), Some(eye)) = (
            self.citizens.as_ref(),
            world.get::<Camera>(self.camera),
            world.get::<Transform>(self.camera),
        ) else {
            return result;
        };
        let Projection::Perspective {
            fov_y_radians,
            near,
            far,
        } = camera.projection
        else {
            return result;
        };
        let focal = 0.5 * size.y / (0.5 * fov_y_radians).tan();
        let inverse = eye.rotation.inverse();
        let project = |at: Vec3| {
            let d = inverse.rotate_vec3(at - eye.translation);
            let depth = -d.z;
            if !(near..=far).contains(&depth) {
                return None;
            }
            let p = Vec3::new(
                size.x * 0.5 + d.x * focal / depth,
                size.y * 0.5 - d.y * focal / depth,
                0.,
            );
            (p.x >= 0. && p.y >= 0. && p.x < size.x && p.y < size.y).then_some(p)
        };
        nav.for_debug_line(|a, b, color| {
            if let (Some(a), Some(b)) = (project(a), project(b)) {
                if (a - b).length() > 0.7 && result.len() < 2048 {
                    result.push((a, b, color));
                }
            }
        });
        result
    }

    pub(super) fn physical_hint(&self) -> Option<&'static str> {
        if self.mechanism_fault {
            return Some("OBJET ANIMÉ : MOUVEMENT ARRÊTÉ");
        }
        let props = self.physical.as_ref()?;
        if props.fault {
            Some("OBJETS RIGIDES : SIMULATION ARRÊTÉE")
        } else if props.driver.is_some() {
            Some("FLÈCHES : CONDUIRE / ESPACE : FREIN / Q : SORTIR")
        } else if props.vehicle_count() > 0 {
            Some("APPROCHEZ D’UN VÉHICULE / Q : MONTER")
        } else {
            None
        }
    }

    pub fn has_goal(&self) -> bool {
        self.goal.is_some()
    }

    pub fn start(studio: &Studio, original: &World) -> Result<(Self, World)> {
        let mut scene = World::new();
        let w = &mut scene;
        let mut cover = Vec::new();
        let mut props = Vec::new();
        let mut soils = Vec::new();
        let mut pool = None;
        let mut hearth = None;
        let mut trees = Vec::new();
        let mut start = None;
        let mut goal = None;
        let mut npc_spawns = Vec::new();
        let mut npc_skins = Vec::new();
        let mut character_meshes =
            std::collections::BTreeMap::<CharacterLink, Arc<rig_preview::PlaySkin>>::new();
        let mut npc_goal = None;
        let mut npc_patrol = None;
        let mut physical_markers = Vec::new();
        let mut mechanisms = mechanisms::Mechanisms::default();
        let bevel = avatar::bevel(0.07)?;
        for &source in &studio.scene.roots {
            if !visible(original, source) || original.get::<lighting::Lamp>(source).is_some() {
                continue;
            }
            let mut t = *original
                .get::<Transform>(source)
                .ok_or("transformation absente")?;
            let role = *original.get::<BodyRole>(source).ok_or("rôle absent")?;
            if role == BodyRole::Start {
                if start.replace(t.translation).is_some() {
                    return Err("plusieurs départs visibles".into());
                }
                continue;
            }
            let mut mesh = original
                .get::<MeshInstance>(source)
                .ok_or("maillage absent")?
                .clone();
            let mut mat = *original
                .get::<PbrMaterial>(source)
                .ok_or("matériau absent")?;
            let mut b = bounds(t)?;
            let mut olive_base = None;
            // Keep the path under an upright crown open, even when re-tinted.
            if role == BodyRole::Fixed
                && Arc::ptr_eq(&mesh.geometry, &studio.olive)
                && t.rotation.rotate_vec3(Vec3::Y).y > 0.9999
            {
                if (0.5..=12.).contains(&t.scale.y) {
                    olive_base = Some(t.translation - Vec3::Y * t.scale.y * 0.5);
                }
                let radius = t.scale.x.max(t.scale.z) * 0.05;
                b.half.x = radius;
                b.half.z = radius;
            }
            if mat.pattern == SurfacePattern::Water
                && pool.is_none()
                && role == BodyRole::Fixed
                && Arc::ptr_eq(&mesh.geometry, &studio.cube)
                && t.rotation == Quat::IDENTITY
            {
                if let Some(field) = Water::new(t.scale.x, t.scale.z) {
                    t.translation.y = b.top;
                    pool = Some(Pool {
                        center: t.translation,
                        size: t.scale,
                        field,
                    });
                    mesh.geometry = Pool::mesh()?;
                    t.scale.y = 1.;
                    mat.pattern = SurfacePattern::Pool;
                }
            }
            if matches!(role, BodyRole::Heavy | BodyRole::Floating | BodyRole::Crate)
                && Arc::ptr_eq(&mesh.geometry, &studio.cube)
            {
                mesh.geometry = bevel.clone();
            }
            let character = if let Some(link) = original
                .get::<CharacterLink>(source)
                .filter(|_| role == BodyRole::Npc)
            {
                if let Some(skin) = character_meshes.get(link) {
                    Some(Arc::clone(skin))
                } else {
                    if character_meshes.len() >= 4 {
                        return Err(
                            "Au maximum quatre personnages exportés distincts par session".into(),
                        );
                    }
                    let skin = Arc::new(
                        rig_preview::play_skin(&studio.dir, *link)
                            .map_err(|error| format!("PNJ Export-{:03} : {error}", link.slot()))?,
                    );
                    character_meshes.insert(*link, Arc::clone(&skin));
                    Some(skin)
                }
            } else {
                None
            };
            if let Some(skin) = &character {
                mesh.geometry = Arc::clone(&skin.rest);
                mesh.color = [1., 1., 1., 1.];
                mat = PbrMaterial {
                    pattern: SurfacePattern::Plain,
                    roughness: 0.85,
                    metallic: 0.,
                    repeat: 1.,
                };
                t.scale = Vec3::ONE * (2. * b.half.y);
                let heading = t.rotation.rotate_vec3(Vec3::Z);
                t.rotation = Quat::from_axis_angle(Vec3::Y, heading.x.atan2(heading.z));
            }
            let id = w.try_spawn(t)?;
            if let Some(base) = olive_base {
                trees.push((base, t.scale.y, id));
            }
            w.insert(id, mesh)?;
            if character.is_none() {
                assets::copy_materials(original, source, w, id)?;
            }
            w.insert(id, mat)?;
            if role == BodyRole::Crate {
                let name = original
                    .get::<Name>(source)
                    .map_or("", |name| name.0.as_str());
                w.insert(id, impacts::material(mat, name))?;
            }
            if matches!(
                role,
                BodyRole::Vehicle | BodyRole::Ragdoll | BodyRole::Crate
            ) {
                physical_markers.push((id, role, t));
                continue;
            }
            if role == BodyRole::Npc {
                npc_spawns.push((id, t.translation - Vec3::Y * b.half.y, b.half.y));
                if let Some(skin) = character {
                    npc_skins.push((id, skin));
                }
                continue;
            }
            if matches!(role, BodyRole::NpcGoal | BodyRole::NpcPatrol) {
                let slot = if role == BodyRole::NpcGoal {
                    &mut npc_goal
                } else {
                    &mut npc_patrol
                };
                if slot.replace(t.translation - Vec3::Y * b.half.y).is_some() {
                    return Err(if role == BodyRole::NpcGoal {
                        "plusieurs buts de PNJ visibles"
                    } else {
                        "plusieurs retours de patrouille visibles"
                    }
                    .into());
                }
                continue;
            }
            if role == BodyRole::Goal {
                if goal.replace(t.translation).is_some() {
                    return Err("plusieurs arrivées visibles".into());
                }
                continue;
            }
            let name = original
                .get::<Name>(source)
                .map_or("", |name| name.0.as_str());
            let material = impacts::material(mat, name);
            if matches!(role, BodyRole::Fixed | BodyRole::Decoration) && name.starts_with('@') {
                if let Some(object) = studio.catalog.find(name)?.object() {
                    let solid = (role == BodyRole::Fixed).then_some(material);
                    if let Some(still) = mechanisms.add(w, id, object, t, solid)? {
                        cover.extend(still);
                        continue;
                    }
                }
            }
            if role == BodyRole::Decoration || mat.pattern == SurfacePattern::Pool {
                continue;
            }
            if matches!(role, BodyRole::Heavy | BodyRole::Floating) {
                let density = material.density(role == BodyRole::Floating);
                props.push(Immersion::new(
                    w,
                    id,
                    b.half,
                    material,
                    density,
                    Some(t.translation),
                )?);
            } else {
                if role == BodyRole::Fixed && material == Material::Soil {
                    soils.push(b);
                }
                w.insert(id, material)?;
                w.insert(
                    id,
                    BoxCollider {
                        half_extents: b.half,
                    },
                )?;
                cover.push(b);
                if role == BodyRole::Hearth
                    && hearth.replace(b.center + Vec3::Y * b.half.y).is_some()
                {
                    return Err("plusieurs foyers visibles".into());
                }
            }
        }
        // A visible demo brazier only on the sample terrace. An authored hearth takes precedence.
        let round = avatar::rounded()?;
        let fire = if let Some(location) = hearth {
            location
        } else {
            let seat = pool.as_ref().map_or(Vec3::new(3.55, 0., 2.55), |p| {
                p.center + Vec3::X * (p.size.x * 0.5 + 0.82)
            });
            let y = cover
                .iter()
                .filter(|b| b.contains(seat))
                .map(|b| b.top)
                .fold(0., f32::max);
            let base = Vec3::new(seat.x, y + 0.12, seat.z);
            let pit = prop(w, &round, base, Vec3::new(0.83, 0.25, 0.83), 0x293541)?;
            let b = bounds(*w.get::<Transform>(pit).unwrap())?;
            cover.push(b);
            w.insert(
                pit,
                BoxCollider {
                    half_extents: b.half,
                },
            )?;
            prop(
                w,
                &round,
                base + Vec3::Y * 0.115,
                Vec3::new(0.69, 0.06, 0.69),
                0xbb4e22,
            )?;
            for angle in [-0.5, 0.5] {
                let log = prop(
                    w,
                    &round,
                    base + Vec3::Y * 0.18,
                    Vec3::new(0.65, 0.12, 0.143),
                    0x66371f,
                )?;
                w.get_mut::<Transform>(log).unwrap().rotation =
                    Quat::from_axis_angle(Vec3::Y, angle);
            }
            base + Vec3::Y * 0.195
        };
        // A small floating sample makes the water response observable on launch.
        if let Some(p) = &pool {
            if p.size.x > 1.3 && p.size.z > 0.65 && !props.iter().any(|body| body.density < 1.) {
                let buoy = prop(
                    w,
                    &buoy_mesh()?,
                    p.center + Vec3::new(-0.23 * p.size.x, 0.52, 0.),
                    Vec3::ONE,
                    0xffffff,
                )?;
                props.push(Immersion::new(
                    w,
                    buoy,
                    Vec3::new(0.30, 0.055, 0.30),
                    Material::Wood,
                    0.36,
                    None,
                )?);
            }
        }
        let mut pos = start.unwrap_or(Vec3::new(-0.35, 0., 4.18));
        let clearance = cover
            .iter()
            .filter(|b| {
                (b.center.x - pos.x).abs() < b.half.x + 0.26
                    && (b.center.z - pos.z).abs() < b.half.z + 0.26
            })
            .map(|b| b.top)
            .fold(0., f32::max);
        pos.y = pos.y.max(clearance) + HALF + 0.001;
        let player = w.try_spawn(Transform::from_translation(pos))?;
        body(w, player, Vec3::new(0.25, HALF, 0.25))?;
        let avatar = avatar::Pilot::spawn(w, &round)?;
        let camera = w.try_spawn(Transform::IDENTITY)?;
        w.insert(
            camera,
            Camera {
                projection: Projection::Perspective {
                    fov_y_radians: 54_f32.to_radians(),
                    near: 0.045,
                    far: 900.,
                },
                ..Default::default()
            },
        )?;
        let original_light = *original
            .get::<DirectionalLight>(studio.sun)
            .ok_or("soleil absent")?;
        let sun = w.try_spawn(original_light)?;
        let sky = prop(w, &studio.cube, pos, Vec3::ONE * 800., 0xffffff)?;
        w.get_mut::<PbrMaterial>(sky).unwrap().pattern = SurfacePattern::Sky;
        // Descending heights let every droplet skip unrelated roofs.
        cover.sort_by(|a, b| b.top.total_cmp(&a.top));
        let mut citizens = citizens::Preview::start(&cover, &npc_spawns, npc_goal, npc_patrol)?;
        if let Some(citizens) = &mut citizens {
            for (id, skin) in npc_skins {
                citizens.attach_skin(id, skin)?;
            }
        }
        let mut physical =
            physical_props::Props::spawn(w, &cover, &physical_markers, &studio.cube, &round)?;
        if let (Some(citizens), Some(physics)) = (
            &mut citizens,
            physical.as_mut().and_then(physical_props::Props::rigid),
        ) {
            citizens.join_physics(physics, &studio.cube, &round)?;
        }
        let mut climate = Climate::new(pool, fire, &cover, pos)?;
        let selected = trees
            .into_iter()
            .filter(|(p, _, _)| (*p - fire).length() < 0.65)
            .min_by(|a, b| (a.0 - fire).length().total_cmp(&(b.0 - fire).length()));
        climate.tree = selected.map(|(base, h, _)| (base, h));
        Ok((
            Self {
                identity: Arc::new(()),
                paused: false,
                tick: 0,
                gravity: 2,
                climate,
                stem: selected.map(|(_, _, id)| id),
                published_gap: [0; 32],
                impacts: impacts::Impacts::default(),
                airborne: airborne::Airborne::new(&cover, &soils),
                contact: PhysicsStats::default(),
                goal,
                citizens,
                npc_fault: false,
                goal_reached: false,
                grounded: false,
                swimming: false,
                diving: false,
                depth: 0.,
                exiting: false,
                speed: 0.,
                height: pos.y - HALF,
                missed: 0,
                photo: false,
                close: false,
                view: viewpoint::Mode::Follow,
                panel: true,
                skeleton: false,
                navigation_overlay: false,
                bounce: true,
                sway: true,
                tracks: tracks::Tracks::default(),
                hide_prints: false,
                player,
                avatar,
                props,
                physical,
                mechanisms,
                mechanism_fault: false,
                cover,
                camera,
                sky,
                sun,
                original_light,
                yaw: if goal.is_some() { 0. } else { -0.32 },
                pitch: 0.31,
                distance: 5.85,
                accumulator: 0.,
                jump: false,
            },
            scene,
        ))
    }

    pub fn extract_wood(&mut self, w: &mut World, rest: &MeshData) -> Result<()> {
        if let Some(id) = self.stem {
            let gap = self.climate.opening();
            if gap != self.published_gap {
                let yaw = w.get::<Transform>(id).ok_or("missing olive pose")?.rotation;
                let mesh = w.get_mut::<MeshInstance>(id).ok_or("missing olive")?;
                mesh.geometry = olive::cleave(rest, &gap, yaw)?;
                self.published_gap = gap;
            }
        }
        Ok(())
    }

    pub fn workshop(&mut self) {
        self.yaw = 0.;
        self.pitch = 0.285;
        self.distance = 3.35;
        self.climate.rain = 0;
        self.climate.wind = 10;
        self.climate.sky.enabled = true;
        self.climate.sky.clock.set_minutes(16 * 60 + 38);
        self.climate.sky.clock.running = false;
        self.climate.sky.ground.moisture = 0.12;
        self.climate.sky.fog = 1;
    }

    /// Reset authored drop positions only. Surface wear, water, climate,
    /// the moving player and any auto-generated buoy stay in the session.
    pub fn drop_again(&mut self, w: &mut World) {
        for prop in &mut self.props {
            if let Some(origin) = prop.origin {
                w.get_mut::<Transform>(prop.id).unwrap().translation = origin;
                w.get_mut::<Velocity>(prop.id).unwrap().0 = Vec3::ZERO;
                prop.wet = false;
                prop.incoming = 0.;
                prop.tilt = Vec3::ZERO;
                w.get_mut::<Transform>(prop.id).unwrap().rotation = prop.rest;
            }
        }
        if let Some(physical) = &mut self.physical {
            physical.drop_again(w);
        }
    }

    pub fn moonlit(&mut self) {
        self.twilight();
        self.climate.sky.control(sky::Control::SetHour(20));
        self.climate.sky.fog = 1;
        self.climate.sky.clock.running = false;
        self.distance = 3.35;
        self.pitch = 0.01;
        self.yaw = -0.08;
    }
    pub fn courtyard(&mut self) {
        self.climate.rain = 2;
        self.yaw = 0.035;
        self.pitch = 0.248;
        self.distance = 4.7;
    }

    pub fn twilight(&mut self) {
        self.courtyard();
        self.climate.sky.open = true;
        self.climate.sky.enabled = true;
        self.climate.rain = 0;
        self.yaw = -0.12;
        self.pitch = 0.052;
        self.distance = 5.1;
    }
    pub fn control(&mut self, action: Action) {
        match action {
            Action::Skeleton => self.skeleton = !self.skeleton,
            Action::NavigationOverlay if self.citizens.is_some() => {
                self.navigation_overlay = !self.navigation_overlay;
            }
            Action::View => {
                self.view = self.view.next();
                self.photo = false;
                self.close = false;
            }
            Action::Pause => {
                self.paused = !self.paused;
                self.jump = false;
            }
            Action::Sky(sky::Control::Panel) => {
                if self.panel {
                    self.climate.sky.control(sky::Control::Panel);
                } else {
                    self.climate.sky.open = true;
                }
                self.panel = true;
            }
            Action::Sky(c) => self.climate.sky.control(c),
            Action::Weather(i, d) => {
                if matches!(i, 1 | 2) && self.climate.sky.enabled {
                    self.climate
                        .sky
                        .control(sky::Control::Regime(extrem_physics::climate::Regime::Local));
                }
                match i {
                    0 => self.gravity = (self.gravity as i32 + d).clamp(0, 3) as usize,
                    1 => self.climate.rain = (self.climate.rain + d).clamp(0, 3),
                    2 => self.climate.wind = (self.climate.wind + d).clamp(-12, 12),
                    3 => self.climate.fire = !self.climate.fire,
                    4 => self.climate.gas = !self.climate.gas,
                    5 => self.panel = !self.panel,
                    6 => self.climate.reflections = !self.climate.reflections,
                    7 => self.climate.volumetric = !self.climate.volumetric,
                    8 => self.climate.refraction = !self.climate.refraction,
                    11 => self.bounce = !self.bounce,
                    12 => self.sway = !self.sway,
                    13 => self.climate.show_film = !self.climate.show_film,
                    9 => self.climate.foam = !self.climate.foam,
                    10 => self.climate.turbidity = (self.climate.turbidity + d * 10).clamp(0, 100),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, w: &mut World, input: &Input) {
        let physics = self
            .physical
            .as_mut()
            .and_then(physical_props::Props::rigid);
        if !self.npc_fault
            && self
                .citizens
                .as_mut()
                .is_some_and(|p| p.step(w, physics).is_err())
        {
            self.npc_fault = true;
        }
        let g = GRAVITIES[self.gravity];
        w.insert_resource(Gravity(Vec3::Y * (-g)));
        let neutral = Input::default();
        let driving = self.physical.as_ref().is_some_and(|p| p.driver.is_some());
        let keys = if driving { &neutral.keys } else { &input.keys };
        let axis = |a, b| i32::from(keys.pressed(a) || keys.pressed(b)) as f32;
        use KeyCode::*;
        let wish = Vec3::new(
            axis(D, ArrowRight) - axis(A, ArrowLeft),
            0.,
            axis(S, ArrowDown) - axis(W, ArrowUp),
        )
        .normalized();
        let heading = Quat::from_axis_angle(Vec3::Y, self.yaw).rotate_vec3(wish);
        let pos = w.get::<Transform>(self.player).unwrap().translation;
        if let Some(physical) = &mut self.physical {
            physical.step(w, input, g, pos, heading);
        }
        let level = self.climate.pool.as_ref().and_then(|pool| {
            let (x, z) = pool.coords(pos)?;
            Some(pool.center.y + pool.field.height(x, z)?)
        });
        if !self.mechanism_fault {
            let feet = Vec3::Y * HALF;
            let mut visitors = vec![pos - feet];
            if let Some(citizens) = &self.citizens {
                visitors.extend(citizens.poses(w));
            }
            self.mechanism_fault = self.mechanisms.step(w, &visitors, pos).is_err();
        }
        let depth = level.map_or(-HALF, |h| h - pos.y);
        let speed = if self.swimming {
            if keys.pressed(Shift) { 2.4 } else { 1.5 }
        } else if keys.pressed(Shift) {
            5.6
        } else {
            3.1
        };
        let target = heading * speed;
        let v = &mut w.get_mut::<Velocity>(self.player).unwrap().0;
        v.x = target.x;
        v.z = target.z;
        if depth < 0. || v.y <= 0. {
            self.exiting = false;
        }
        // Hysteresis keeps surface waves from flipping locomotion modes.
        self.swimming = !self.exiting && depth > if self.swimming { 0.06 } else { 0.19 };
        if self.swimming {
            if self.jump && depth < 0.69 {
                // Reach over the rim even when the feet start below the surface.
                v.y = (2. * g * (depth + HALF + 0.65)).sqrt();
                self.swimming = false;
                self.exiting = true;
            } else {
                let target_y = if keys.pressed(Control) {
                    -1.65
                } else if keys.pressed(Space) && depth > 0.52 {
                    2.15
                } else {
                    ((depth - 0.44) * 4.).clamp(-1.5, 1.9)
                };
                // Counteract gravity before the shared contact solver integrates it.
                v.y += STEP * (g + 9. * (target_y - v.y));
            }
        } else if self.jump && self.grounded {
            v.y = 4.75
        }
        let down = -v.y;
        let was_grounded = self.grounded;
        self.jump = false;
        let front = self.climate.front();
        self.impacts
            .advance(g, &self.cover, self.climate.pool.as_mut(), front);
        if let Some(pool) = &mut self.climate.pool {
            for prop in &mut self.props {
                let id = prop.id;
                prop.incoming = 0.;
                let p = w.get::<Transform>(id).unwrap().translation;
                let half = w.get::<BoxCollider>(id).unwrap().half_extents.y;
                if let Some((u, v)) = pool.coords(p) {
                    let surface = pool.center.y + pool.field.height(u, v).unwrap();
                    let immersed = ((surface - p.y + half) / (2. * half)).clamp(0., 1.);
                    let vel = &mut w.get_mut::<Velocity>(id).unwrap().0;
                    if prop.density < 1. {
                        let (sx, sz) = pool.field.slopes(u, v, prop.half.x, prop.half.z).unwrap();
                        let waterline = (immersed / prop.density).min(1.);
                        let slope = Vec3::new(sx.clamp(-0.36, 0.36), 0., sz.clamp(-0.36, 0.36));
                        let drift = front.wind_at(p) * (0.043 * (1. - immersed));
                        let target = drift - slope * 1.6;
                        let drag = 1. - (-2.6 * waterline * STEP).exp();
                        vel.x += (target.x - vel.x) * drag;
                        vel.z += (target.z - vel.z) * drag;
                        prop.tilt += (slope * waterline - prop.tilt) * 0.12;
                    }
                    prop.incoming = -vel.y;
                    vel.y += STEP * buoyancy(immersed, prop.density, g, vel.y).unwrap_or(0.);
                    if prop.density < 1. {
                        // Only the rendered attitude follows the mean slope. The
                        // collision box and displaced volume remain axis-aligned.
                        w.get_mut::<Transform>(id).unwrap().rotation =
                            Quat::from_euler(-prop.tilt.z, 0., prop.tilt.x) * prop.rest;
                    }
                }
            }
        }
        extrem_physics::step_physics_with_landings(
            w,
            Time {
                fixed_delta_seconds: STEP,
                ..Time::default()
            },
            &mut self.impacts.events,
        );
        if let Some(pool) = &mut self.climate.pool {
            for prop in &mut self.props {
                self.impacts.enter(pool, prop, w);
            }
        }
        self.impacts.land(w, &mut self.climate);
        self.contact = *w.get_resource::<PhysicsStats>().unwrap();
        let p = w.get::<Transform>(self.player).unwrap().translation;
        let mut v = w.get::<Velocity>(self.player).unwrap().0;
        self.grounded = v.y == 0.
            && w.iter::<BoxCollider>().any(|(id, b)| {
                if id == self.player {
                    return false;
                }
                let d = p - w.get::<Transform>(id).unwrap().translation;
                (d.y - HALF - b.half_extents.y).abs() < 0.002
                    && d.x.abs() < 0.25 + b.half_extents.x
                    && d.z.abs() < 0.25 + b.half_extents.z
            });
        self.grounded |= v.y == 0. && p.y <= HALF + 0.001;
        self.height = p.y - HALF;
        self.goal_reached |= self.goal.is_some_and(|goal| reached_goal(p, goal));
        let vertical_speed = v.y;
        v.y = 0.;
        self.speed = v.length();
        // Follow actual travel after collision, including a blocked input.
        let travel = Vec3::new(p.x - pos.x, 0., p.z - pos.z);
        self.avatar
            .advance(travel / STEP, vertical_speed, self.grounded, self.swimming);
        self.depth = level.map_or(0., |h| (h - p.y).max(0.));
        self.diving = self.swimming && self.depth > if self.diving { 0.67 } else { 0.84 };
        self.footfalls(pos, p, was_grounded, down);
        self.tick += 1;
        self.climate.step(self.tick, g, &self.cover, p);
        self.airborne.step(w, &self.climate, p, self.tick);
    }

    pub fn closeup(&mut self, w: &mut World) {
        self.close = !self.close;
        self.photo = self.close;
        self.avatar.show(w, self.show_pilot());
        if self.close {
            self.drop_again(w);
        }
    }

    pub fn update(&mut self, w: &mut World, input: &Input, dt: f32, single: bool) {
        if input.keys.just_pressed(KeyCode::R) {
            self.close = false;
            self.photo = !self.photo;
        }
        if !self.paused {
            if input.keys.just_pressed(KeyCode::Q) {
                let player = w.get_mut::<Transform>(self.player).unwrap();
                if let Some(props) = &mut self.physical {
                    if let Some(exit) = props.switch_driver(player.translation, &self.cover) {
                        player.translation = exit;
                        w.get_mut::<Velocity>(self.player).unwrap().0 = Vec3::ZERO;
                    }
                    if props.driver.is_some() {
                        self.view = viewpoint::Mode::Follow;
                        self.close = false;
                        self.photo = false;
                    }
                }
            }
            if input.mouse_buttons.pressed(MouseButton::Right) {
                self.yaw -= input.mouse.delta.0 * 0.005;
                if self.view != viewpoint::Mode::Survey || self.diving {
                    self.pitch =
                        (self.pitch + input.mouse.delta.1 * 0.004).clamp(self.pitch_min(), 1.2);
                }
            }
            self.distance = (self.distance - input.mouse.wheel * 0.43).clamp(2., 11.);
            self.jump |= input.keys.just_pressed(KeyCode::Space)
                && self.physical.as_ref().is_none_or(|p| p.driver.is_none());
            self.accumulator += dt.clamp(0., 0.1);
            let mut n = 0;
            while self.accumulator >= STEP && n < 12 {
                self.accumulator -= STEP;
                self.step(w, input);
                n += 1;
            }
            if dt > 0.1 {
                self.missed += 1;
            }
        } else if single {
            self.jump = input.keys.just_pressed(KeyCode::Space);
            self.step(w, input);
        }
        let p = w.get::<Transform>(self.player).unwrap().translation;
        self.avatar.pose(w, p);
        if let Some((seat, yaw, speed)) =
            self.physical.as_ref().and_then(physical_props::Props::seat)
        {
            self.avatar.show(w, false);
            self.yaw = yaw;
            self.diving = false;
            self.speed = speed;
            self.update_camera(w, seat + Vec3::Y * 0.45);
        } else {
            self.avatar.show(w, self.show_pilot());
            self.update_camera(w, p);
        }
        let sun = w.get_mut::<DirectionalLight>(self.sun).unwrap();
        *sun = self
            .climate
            .sky
            .light(self.original_light, self.climate.front());
    }
    pub fn weather(&mut self, w: &World) -> extrem_gpu::Weather {
        let eye = w.get::<Transform>(self.camera).unwrap().translation;
        let weather = self.climate.render(self.tick);
        let sprites = &mut self.climate.sprites;
        sprites.extend(self.impacts.particles());
        sprites.extend(self.airborne.particles());
        sprites.truncate(4096);
        sprites.sort_unstable_by(|a, b| {
            let depth = |s: &extrem_gpu::Particle| (vec(s.position) - eye).length_squared();
            depth(b).total_cmp(&depth(a))
        });
        weather
    }
    pub fn surface_marks(&self) -> Vec<extrem_gpu::SurfaceMark> {
        let mut marks = self.airborne.marks(&self.climate, &self.impacts);
        if let Some(tree) = self.climate.tree_mark() {
            marks.truncate(47);
            marks.insert(0, tree);
        }
        marks
    }
}

pub(super) fn verify_citizen_scene(dir: PathBuf) -> Result<()> {
    // Never use an existing project as an installation-test fixture.
    std::fs::create_dir(&dir)?;
    let mut world = World::new();
    let mut scene = Scene::new("Studio 1");
    for (name, pos, scale, role) in [
        (
            "Béton sol",
            Vec3::new(0., -0.25, 0.),
            Vec3::new(14., 0.5, 14.),
            BodyRole::Fixed,
        ),
        (
            "Bois PNJ",
            Vec3::new(-4., 0.55, 0.),
            Vec3::new(0.6, 1.1, 0.6),
            BodyRole::Npc,
        ),
        (
            "Verre but",
            Vec3::new(4., 0.1, 0.),
            Vec3::new(0.3, 0.2, 0.3),
            BodyRole::NpcGoal,
        ),
    ] {
        let id = scene.spawn_entity(
            &mut world,
            name,
            Transform {
                translation: pos,
                scale,
                ..Transform::IDENTITY
            },
        )?;
        world.insert(id, role)?;
    }
    let studio = Studio::install(&mut world, scene, dir.clone())?;
    let revision = model::save(&studio, &world)?;
    let source_path = dir.join(revision);
    let source = std::fs::read(&source_path)?;
    drop(studio);
    drop(world);
    let (mut original, scene) = model::latest(&dir)?;
    let actor = *scene
        .roots
        .iter()
        .find(|&&id| original.get::<BodyRole>(id) == Some(&BodyRole::Npc))
        .ok_or("rôle PNJ perdu au rechargement")?;
    let before = *original.get::<Transform>(actor).unwrap();
    let restored = Studio::install(&mut original, scene, dir)?;
    restored.sync_lighting(&mut original)?;
    let (mut run, mut play_world) = Session::start(&restored, &original)?;
    let size = Vec3::new(1440., 900., 48.);
    let original_camera = *play_world.get::<Transform>(run.camera).unwrap();
    *play_world.get_mut::<Transform>(run.camera).unwrap() = Transform {
        translation: Vec3::Y * 22.,
        rotation: Quat::from_axis_angle(Vec3::X, -std::f32::consts::FRAC_PI_2),
        ..Transform::IDENTITY
    };
    let mut ui = ui::Ui::new();
    ui.simulation(&run, &play_world, size, Vec3::ZERO, &Slot::default());
    let command = ui
        .hit(Vec3::new(866., 80., 0.))
        .ok_or("bouton navigation absent")?;
    assert_eq!(command, Action::NavigationOverlay);
    assert!(run.navigation_lines(&play_world, size).is_empty());
    run.control(command);
    let lines = run.navigation_lines(&play_world, size);
    assert!(lines.iter().any(|line| line.2 == 0xffae5a));
    assert!(lines.iter().any(|line| line.2 == 0x72bcff));
    assert_eq!(run.tick, 0);
    run.control(command);
    assert!(run.navigation_lines(&play_world, size).is_empty());
    *play_world.get_mut::<Transform>(run.camera).unwrap() = original_camera;
    let input = Input::default();
    for _ in 0..18 {
        run.step(&mut play_world, &input);
    }
    run.control(Action::Pause);
    let mut checkpoint = Slot::default();
    checkpoint.command(Action::SavePoint, &mut run, &mut play_world);
    assert!(checkpoint.available());
    let finish = |run: &mut Session, world: &mut World| {
        run.control(Action::Pause);
        for _ in 0..600 {
            run.step(world, &input);
            if run.citizens.as_ref().unwrap().completed() > 0 {
                break;
            }
        }
        assert!(!run.npc_fault);
        assert!(run.citizens.as_ref().unwrap().completed() > 0);
        let residents = run.citizens.as_ref().unwrap();
        residents.poses(world)
    };
    let ending = finish(&mut run, &mut play_world);
    run.control(Action::Pause);
    checkpoint.command(Action::RestorePoint, &mut run, &mut play_world);
    assert_eq!(run.citizens.as_ref().unwrap().completed(), 0);
    assert_eq!(finish(&mut run, &mut play_world), ending);
    assert_eq!(*original.get::<Transform>(actor).unwrap(), before);
    assert_eq!(std::fs::read(source_path)?, source);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn sample() -> Result<(Session, World)> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let studio = Studio::install(
            &mut world,
            scene,
            std::env::temp_dir().join("preview-test").join("Scenes"),
        )?;
        studio.sync_lighting(&mut world)?;
        Session::start(&studio, &world)
    }
    #[test]
    fn saved_scene_runs_authored_npc_without_moving_editor_objects() -> Result<()> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "studio-citizen-roundtrip-{}-{stamp}",
            std::process::id()
        ));
        verify_citizen_scene(dir.clone())?;
        let versions = model::versions::list(&dir)?;
        assert_eq!(versions.len(), 1);
        assert!(verify_citizen_scene(dir.clone()).is_err());
        assert_eq!(model::versions::list(&dir)?, versions);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn authored_patrol_menu_saves_round_trip_and_runs_two_cycles() -> Result<()> {
        let dir = std::env::temp_dir()
            .join("studio-patrol-test")
            .join("Scenes");
        let mut world = World::new();
        let mut scene = Scene::new("Studio 1");
        let mut spawn = |name, pos, scale, role| -> Result<Entity> {
            let id = scene.spawn_entity(
                &mut world,
                name,
                Transform {
                    translation: pos,
                    scale,
                    ..Transform::IDENTITY
                },
            )?;
            world.insert(id, role)?;
            Ok(id)
        };
        spawn(
            "Sol",
            Vec3::new(0., -0.25, 0.),
            Vec3::new(14., 0.5, 14.),
            BodyRole::Fixed,
        )?;
        spawn(
            "PNJ",
            Vec3::new(0., 0.55, -3.),
            Vec3::new(0.6, 1.1, 0.6),
            BodyRole::Npc,
        )?;
        spawn(
            "But",
            Vec3::new(4., 0.1, -3.),
            Vec3::new(0.3, 0.2, 0.3),
            BodyRole::NpcGoal,
        )?;
        let marker = spawn(
            "Retour",
            Vec3::new(-4., 0.1, -3.),
            Vec3::new(0.3, 0.2, 0.3),
            BodyRole::Fixed,
        )?;
        let mut studio = Studio::install(&mut world, scene, dir.clone())?;
        studio.editor.selection = Some(marker);
        use crate::workbench::{Command, Menu, Panel};
        let mut ui = ui::Ui::new();
        ui.workbench(
            &studio,
            Vec3::new(1180., 730., 1.),
            Panel::Menu(Menu::Characters),
        );
        let click = ui.hit(Vec3::new(663., 137., 0.));
        let mut router = crate::workbench::Workbench::default();
        router.route(
            Some(Action::Workbench(Command::Menu(Menu::Characters))),
            false,
            studio.view_preferences(),
        );
        let mark = router.route(click, false, studio.view_preferences()).action;
        assert_eq!(mark, Some(Action::MarkNpcPatrol));
        studio.action(&mut world, mark.unwrap())?;
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(world.get::<BodyRole>(marker), Some(&BodyRole::Fixed));
        studio.action(&mut world, Action::Redo)?;
        assert_eq!(world.get::<BodyRole>(marker), Some(&BodyRole::NpcPatrol));
        let source = lighting::encode(&studio, &world)?;
        let (mut original, scene) = model::decode_revision(&dir, &source)?;
        let marker = *scene
            .roots
            .iter()
            .find(|&&id| original.get::<BodyRole>(id) == Some(&BodyRole::NpcPatrol))
            .ok_or("retour de patrouille non persisté")?;
        assert_eq!(
            original.get::<Transform>(marker).unwrap().translation.x,
            -4.
        );
        let studio = Studio::install(&mut original, scene, dir)?;
        studio.sync_lighting(&mut original)?;
        let (mut run, mut play_world) = Session::start(&studio, &original)?;
        let mut directions = Vec::new();
        let input = Input::default();
        for _ in 0..1800 {
            run.step(&mut play_world, &input);
            assert!(!run.npc_fault);
            let residents = run.citizens.as_ref().unwrap();
            if residents.completed() as usize > directions.len() {
                let x = residents.poses(&play_world)[0].x;
                assert!(x.abs() >= 3.4);
                directions.push(x.signum() as i32);
            }
            if directions.len() == 4 {
                break;
            }
        }
        assert_eq!(directions, [1, -1, 1, -1]);
        Ok(())
    }

    #[test]
    fn lens_restores_camera_without_advancing_time() -> Result<()> {
        let (mut run, mut w) = sample()?;
        let input = Input::default();
        run.update(&mut w, &input, 0., false);
        let pose = *w.get::<Transform>(run.camera).unwrap();
        let projection = w.get::<Camera>(run.camera).unwrap().projection;
        run.closeup(&mut w);
        run.update(&mut w, &input, 0., false);
        assert!(run.photo);
        assert_eq!(
            *w.get::<Transform>(run.camera).unwrap(),
            lens::camera([0.; 2])
        );
        run.closeup(&mut w);
        run.update(&mut w, &input, 0., false);
        assert!(!run.photo);
        assert_eq!(w.get::<Camera>(run.camera).unwrap().projection, projection);
        assert_eq!(*w.get::<Transform>(run.camera).unwrap(), pose);
        assert_eq!(run.tick, 0);
        Ok(())
    }

    #[test]
    fn seasonal_precipitation_pause_and_manual_override() -> Result<()> {
        use extrem_physics::climate::{Regime, Season};
        use sky::Control as C;
        let (mut run, mut world) = sample()?;
        run.twilight();
        run.control(Action::Sky(C::Season(Season::Winter)));
        run.control(Action::Sky(C::Regime(Regime::Storm)));
        for _ in 0..156 {
            run.update(&mut world, &Input::default(), STEP, false);
        }
        run.weather(&world);
        assert_eq!(run.climate.front().flash, 0.);
        assert!(run.climate.sky.ground.snow > 0.45);
        assert_eq!(
            run.climate
                .sprites
                .iter()
                .filter(|p| matches!(p.kind, extrem_gpu::ParticleKind::Snow))
                .count(),
            1800
        );
        run.control(Action::Pause);
        run.control(Action::Sky(C::Lightning));
        let clock = run.climate.sky.clock;
        run.update(&mut world, &Input::default(), 0.1, false);
        assert_eq!(clock, run.climate.sky.clock);
        assert!(run.climate.front().flash > 0.99);
        run.control(Action::Sky(C::Regime(Regime::Drought)));
        run.update(&mut world, &Input::default(), 0., true);
        assert_eq!(run.climate.drops, 0);
        assert_eq!(run.climate.front().flash, 0.);
        run.control(Action::Weather(1, 1));
        assert_eq!(run.climate.front().regime, Regime::Local);
        assert_eq!(run.climate.front().precipitation, 1);
        Ok(())
    }
    #[test]
    fn fixed_steps_match_across_frame_rates_and_pause() -> Result<()> {
        let (mut a, mut w) = sample()?;
        let (mut b, mut v) = sample()?;
        let mut input = Input::default();
        input.keys.press(KeyCode::W);
        for _ in 0..60 {
            a.update(&mut w, &input, 1. / 60., false)
        }
        for _ in 0..120 {
            b.update(&mut v, &input, STEP, false)
        }
        assert_eq!(a.tick, b.tick);
        assert_eq!(w.get::<Transform>(a.player), v.get::<Transform>(b.player));
        assert_eq!(a.avatar.motion, b.avatar.motion);
        assert_eq!(a.avatar.transforms(&w), b.avatar.transforms(&v));
        assert_eq!(a.climate.hits, b.climate.hits);
        a.weather(&w);
        b.weather(&v);
        assert_eq!(a.climate.surface_map, b.climate.surface_map);
        assert!(a.grounded && a.contact.rejected_bodies == 0);
        a.control(Action::Pause);
        let frozen = a.avatar.transforms(&w);
        let clock = a.avatar.motion.clone();
        a.update(&mut w, &input, 5., false);
        assert_eq!(a.avatar.transforms(&w), frozen);
        assert_eq!(a.avatar.motion, clock);
        assert_eq!(a.tick, 120);
        a.update(&mut w, &input, 5., true);
        assert_eq!(a.tick, 121);
        a.control(Action::Pause);
        a.update(&mut w, &input, 5., false);
        assert!(a.tick <= 133 && a.missed == 1);
        Ok(())
    }
    #[test]
    fn lagoon_enters_dives_resurfaces_and_jumps() -> Result<()> {
        let mut w = World::new();
        let scene = model::lagoon(&mut w)?;
        let studio = Studio::install(&mut w, scene, PathBuf::new())?;
        studio.sync_lighting(&mut w)?;
        let (mut run, mut w) = Session::start(&studio, &w)?;
        let mut keys = Input::default();
        keys.keys.press(KeyCode::W);
        for _ in 0..52 {
            run.update(&mut w, &keys, STEP, false);
        }
        let mut dive = Input::default();
        dive.keys.press(KeyCode::Control);
        for _ in 0..185 {
            run.update(&mut w, &dive, STEP, false);
        }
        assert!(
            run.swimming && run.diving && run.depth > 1.3,
            "depth={}",
            run.depth
        );
        let before = run.depth;
        run.control(Action::Pause);
        run.update(&mut w, &Input::default(), 1.0, false);
        assert_eq!(before, run.depth);
        run.control(Action::Pause);
        for _ in 0..240 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert!(run.swimming && !run.diving && (run.depth - 0.44).abs() < 0.1);
        let mut leap = Input::default();
        leap.keys.press(KeyCode::Space);
        run.update(&mut w, &leap, STEP, false);
        for _ in 0..66 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert!(!run.swimming && run.height > 2.72);
        Ok(())
    }
    #[test]
    fn wall_stops_motion_and_jump_requires_support() -> Result<()> {
        let (mut run, mut w) = sample()?;
        let mut input = Input::default();
        run.yaw = 0.;
        let wall = w.try_spawn(Transform::from_translation(Vec3::new(0., 2., 3.4)))?;
        w.insert(
            wall,
            BoxCollider {
                half_extents: Vec3::new(2., 2., 0.06),
            },
        )?;
        input.keys.press(KeyCode::ArrowUp);
        // Allow time to drop 30 cm from the coping and land on the pool floor.
        for _ in 0..80 {
            run.update(&mut w, &input, STEP, false)
        }
        assert!(run.grounded);
        assert!(
            (run.height - 0.02).abs() < 0.002,
            "feet at {} m",
            run.height
        );
        assert!((w.get::<Transform>(run.player).unwrap().translation.z - 3.71).abs() < 0.001);
        input.keys.press(KeyCode::Space);
        run.update(&mut w, &input, STEP, false);
        let y = w.get::<Velocity>(run.player).unwrap().0.y;
        assert!(y > 4.);
        run.update(&mut w, &input, STEP, false);
        assert!(w.get::<Velocity>(run.player).unwrap().0.y < y);
        Ok(())
    }
    #[test]
    fn optical_controls_do_not_mutate_physics() -> Result<()> {
        let (mut run, mut w) = sample()?;
        run.update(&mut w, &Input::default(), 1. / 60., false);
        run.weather(&w);
        let field = run.climate.field.clone();
        let tick = run.tick;
        run.control(Action::Pause);
        run.control(Action::Weather(8, 1));
        run.control(Action::Weather(9, 1));
        for _ in 0..15 {
            run.control(Action::Weather(10, 1));
        }
        assert!(!run.climate.foam && !run.climate.refraction);
        assert_eq!(run.climate.turbidity, 100);
        for _ in 0..15 {
            run.control(Action::Weather(10, -1));
        }
        assert_eq!(run.climate.turbidity, 0);
        run.update(&mut w, &Input::default(), 1., false);
        run.weather(&w);
        assert_eq!(run.climate.field, field);
        assert_eq!(run.tick, tick);
        Ok(())
    }
    #[test]
    fn buoy_clears_the_bottom_and_stays_partly_submerged() -> Result<()> {
        let (mut run, mut w) = sample()?;
        run.climate.rain = 0;
        run.climate.wind = 0; // Hydrostatic test in still water.
        for _ in 0..330 {
            run.update(&mut w, &Input::default(), STEP, false)
        }
        let id = run.props[0].id;
        let y = w.get::<Transform>(id).unwrap().translation.y;
        let bottom = y - w.get::<BoxCollider>(id).unwrap().half_extents.y;
        let water = run.climate.pool.as_ref().unwrap().center.y;
        assert!(
            bottom > 0.224 && bottom < water && y > water,
            "bottom={bottom}, center={y}"
        );
        // A deeper basin must allow the buoy to reach hydrostatic equilibrium
        // without ever relying on the floor as a support.
        for _ in 330..720 {
            run.update(&mut w, &Input::default(), STEP, false)
        }
        let center = w.get::<Transform>(id).unwrap().translation.y;
        let fraction = (water - center + 0.055) / 0.11;
        assert!(
            (fraction - run.props[0].density).abs() < 0.01,
            "fraction={fraction}"
        );
        assert!(w.get::<Velocity>(id).unwrap().0.y.abs() < 0.01);
        Ok(())
    }
    #[test]
    fn rain_wets_then_drains_and_pause_preserves_volume() -> Result<()> {
        let (mut run, mut w) = sample()?;
        let input = Input::default();
        for _ in 0..80 {
            run.update(&mut w, &input, STEP, false)
        }
        let wet = run.climate.wetness;
        assert!(wet > 0.1);
        run.weather(&w);
        let map = run.climate.surface_map.clone();
        assert_eq!(map.len(), 128 * 128 * 4);
        assert!(run.climate.underfoot > 0.);
        assert_eq!(run.climate.film.sample([0., 0.52, 0.65]), Some(0.));
        assert!(
            run.climate
                .film
                .sample([0., 2.98 + 0.32 / 2., 0.65])
                .unwrap()
                > 0.
        );
        let field = run.climate.gas_field.clone();
        assert_eq!(field.len(), 96 * 80 * 64 * 2);
        run.control(Action::Pause);
        run.control(Action::Weather(1, -1));
        run.update(&mut w, &input, 0.5, false);
        run.weather(&w);
        assert_eq!(field, run.climate.gas_field);
        assert_eq!(wet, run.climate.wetness);
        assert_eq!(map, run.climate.surface_map);
        run.control(Action::Weather(13, 1));
        run.weather(&w);
        assert!(run.climate.surface_map.is_empty());
        run.control(Action::Weather(13, 1));
        run.weather(&w);
        assert_eq!(map, run.climate.surface_map);
        run.control(Action::Weather(7, 1));
        run.weather(&w);
        assert!(run.climate.gas_field.is_empty());
        run.control(Action::Pause);
        run.update(&mut w, &input, STEP, false);
        assert!(run.climate.wetness > 0. && run.climate.wetness < wet);
        Ok(())
    }

    #[test]
    fn storm_quenches_uncovered_flame_and_density_is_bounded() -> Result<()> {
        let (mut run, mut w) = sample()?;
        run.control(Action::Weather(1, 2));
        for _ in 0..200 {
            run.update(&mut w, &Input::default(), STEP, false)
        }
        run.weather(&w);
        assert!(run.climate.hits > 0 && run.climate.heat < 0.05);
        assert_eq!(run.climate.drops, 1800);
        assert!(run.climate.sprites.len() < 4096);
        Ok(())
    }
}
