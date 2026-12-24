//! Imported objects that move during play: doors, mills, machines. The pose
//! follows the simulation clock, so pausing or restoring a session holds or
//! rewinds them with everything else.
use super::*;
use assets::{Articulated, NativeMaterials};
use extrem_engine::animated_object::{ObjectBehavior, ObjectTrigger};
use extrem_math::Mat4;

#[derive(Clone)]
struct Panel {
    id: Entity,
    joint: usize,
    center: Vec3,
    half: Vec3,
    moving: bool,
}

#[derive(Clone)]
struct Mechanism {
    id: Entity,
    object: Arc<Articulated>,
    behavior: ObjectBehavior,
    place: Mat4,
    center: Vec3,
    time: f32,
    panels: Vec<Panel>,
}

#[derive(Clone, Default)]
pub(super) struct Mechanisms(Vec<Mechanism>);

impl Panel {
    fn world(&self, place: Mat4, pose: &[Transform]) -> Result<Bounds> {
        let model = place.multiply(pose[self.joint].to_mat4());
        let (c, h) = (self.center, self.half);
        let b = extrem_gpu::transform_aabb(
            &model.data,
            extrem_gpu::Aabb::from_min_max(xyz(c - h), xyz(c + h))?,
        )?;
        let (low, high) = (vec(b.min), vec(b.max));
        let half = (high - low) * 0.5;
        Ok(Bounds {
            center: (low + high) * 0.5,
            half: Vec3::new(half.x.max(0.012), half.y.max(0.012), half.z.max(0.012)),
            top: high.y,
        })
    }
}

impl Mechanisms {
    /// Registers an object placed in the scene. Returns its still collision
    /// boxes, or `None` when the caller must keep one box around the object.
    pub(super) fn add(
        &mut self,
        w: &mut World,
        id: Entity,
        object: &Articulated,
        t: Transform,
        solid: Option<Material>,
    ) -> Result<Option<Vec<Bounds>>> {
        let model = &object.model;
        let mut behavior = model.behavior().clone();
        if !model.is_described() && !model.asset().clips.is_empty() {
            // An animated file made by hand plays its first clip.
            behavior.trigger = ObjectTrigger::Loop;
            behavior.clip = Some(0);
        }
        if behavior.trigger == ObjectTrigger::Loop {
            behavior.clip = behavior.clip.or(Some(0));
        }
        let place = t.to_mat4().multiply(object.normalize);
        let mut panels = Vec::new();
        let mut still = Vec::new();
        if let Some(material) = solid {
            for s in &behavior.solids {
                let mut panel = Panel {
                    id,
                    joint: s.joint.0,
                    center: s.center,
                    half: s.half,
                    moving: model.asset().is_moving(s.joint),
                };
                // Parts of a machine in perpetual motion let bodies through.
                if panel.moving && behavior.trigger == ObjectTrigger::Loop {
                    continue;
                }
                let b = panel.world(place, model.rest())?;
                panel.id = w.try_spawn(Transform::from_translation(b.center))?;
                w.insert(panel.id, material)?;
                w.insert(
                    panel.id,
                    BoxCollider {
                        half_extents: b.half,
                    },
                )?;
                if panel.moving {
                    panels.push(panel);
                } else {
                    still.push(b);
                }
            }
        }
        let boxed = solid.is_some() && !model.is_described();
        if behavior.clip.is_some() {
            self.0.push(Mechanism {
                id,
                object: Arc::new(object.clone()),
                behavior,
                place,
                center: t.translation - Vec3::Y * bounds(t)?.half.y,
                time: 0.,
                panels,
            });
        }
        Ok((!boxed).then_some(still))
    }

    /// One simulation step. `visitors` are the feet of the player and of the
    /// characters; `player` keeps a closing panel from catching the player.
    pub(super) fn step(&mut self, w: &mut World, visitors: &[Vec3], player: Vec3) -> Result<()> {
        for m in &mut self.0 {
            let model = &m.object.model;
            let Some(clip) = m.behavior.clip else {
                continue;
            };
            let end = model.asset().clips[clip].duration;
            let near = visitors.iter().any(|&v| model.is_near(m.center, v));
            let time = match m.behavior.trigger {
                ObjectTrigger::Loop if end > 0. => (m.time + STEP) % end,
                ObjectTrigger::Loop => 0.,
                _ => model.advance(m.time, STEP, near),
            };
            let still = time == m.time;
            // Panels stop bodies only when they rest, open or closed: a box
            // aligned with the axes cannot follow a turning leaf.
            let solid = still && (time <= 0. || time >= end);
            let settled = m
                .panels
                .iter()
                .all(|p| w.get::<BoxCollider>(p.id).is_some() == solid);
            if still && settled {
                continue;
            }
            let pose = model.pose(clip, time, false)?;
            for p in &m.panels {
                // A panel at rest keeps the collider it already has.
                if still && solid && w.get::<BoxCollider>(p.id).is_some() {
                    continue;
                }
                let b = p.world(m.place, &pose)?;
                let d = b.center - player;
                let clear = d.x.abs() > b.half.x + 0.25
                    || d.z.abs() > b.half.z + 0.25
                    || d.y.abs() > b.half.y + HALF;
                w.get_mut::<Transform>(p.id)
                    .ok_or("Panneau absent")?
                    .translation = b.center;
                if solid && clear {
                    let half_extents = b.half;
                    w.insert(p.id, BoxCollider { half_extents })?;
                } else {
                    w.remove::<BoxCollider>(p.id)?;
                }
            }
            if !still {
                w.insert(m.id, NativeMaterials::posed(&m.object, &pose))?;
                m.time = time;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn times(&self) -> Vec<f32> {
        self.0.iter().map(|m| m.time).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exported by the forge from `forge/exemples/porte.json`.
    const DOOR: &[u8] = include_bytes!("../../../../tests/data/porte.glb");

    fn door_scene() -> Result<(Session, World, World, Studio)> {
        let dir = std::env::temp_dir().join(format!(
            "extrem-mechanism-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("Assets"))?;
        std::fs::write(dir.join("Assets/Porte.glb"), DOOR)?;
        let mut world = World::new();
        let mut scene = Scene::new("Studio 1");
        for (name, at, size, role) in [
            (
                "Béton sol",
                Vec3::new(0., -0.5, 0.),
                Vec3::new(20., 1., 20.),
                BodyRole::Fixed,
            ),
            (
                "Acier départ",
                Vec3::new(0., 0.06, 5.),
                Vec3::new(0.4, 0.1, 0.4),
                BodyRole::Start,
            ),
        ] {
            let id = scene.spawn_entity(
                &mut world,
                name,
                Transform {
                    translation: at,
                    scale: size,
                    ..Transform::IDENTITY
                },
            )?;
            world.insert(id, role)?;
        }
        let mut studio = Studio::install(&mut world, scene, dir.join("Scenes"))?;
        std::fs::remove_dir_all(&dir)?;
        let index = studio
            .catalog
            .items
            .iter()
            .position(|a| assets::label(&a.key) == "Porte.glb")
            .ok_or("porte refusée")?;
        let scale = studio.catalog.items[index].dimensions;
        assert!((scale.y - 2.24).abs() < 0.01, "real size: {scale:?}");
        studio.place(
            &mut world,
            index,
            Transform {
                translation: Vec3::new(0., scale.y * 0.5, 0.),
                scale,
                ..Transform::IDENTITY
            },
        )?;
        studio.sync_lighting(&mut world)?;
        let (mut session, play) = Session::start(&studio, &world)?;
        session.yaw = 0.;
        Ok((session, play, world, studio))
    }

    #[test]
    fn a_door_blocks_opens_for_the_player_and_closes_behind() -> Result<()> {
        let (mut run, mut w, _, _) = door_scene()?;
        let idle = Input::default();
        for _ in 0..60 {
            run.update(&mut w, &idle, STEP, false);
        }
        assert_eq!(run.mechanisms.times(), [0.]);
        let leaf = run.mechanisms.0[0].panels[0].id;
        assert!(w.get::<BoxCollider>(leaf).is_some(), "closed and solid");

        let mut forward = Input::default();
        forward.keys.press(KeyCode::ArrowUp);
        while run.mechanisms.times()[0] == 0. {
            assert!(run.test_position(&w).z > 0.3, "opens ahead of the player");
            run.update(&mut w, &forward, STEP, false);
        }
        for _ in 0..200 {
            run.update(&mut w, &idle, STEP, false);
        }
        assert!(run.mechanisms.times()[0] >= 1.19);
        assert!(w.get::<BoxCollider>(leaf).is_some(), "rests open");
        for _ in 0..600 {
            run.update(&mut w, &forward, STEP, false);
        }
        let p = run.test_position(&w);
        assert!(p.z < -2., "the player walked through: {p:?}");
        assert!(p.x.abs() < 0.3);
        for _ in 0..240 {
            run.update(&mut w, &idle, STEP, false);
        }
        assert_eq!(run.mechanisms.times(), [0.]);
        assert!(w.get::<BoxCollider>(leaf).is_some(), "closed again");
        Ok(())
    }

    #[test]
    fn a_panel_left_open_for_the_player_becomes_solid_once_they_leave() -> Result<()> {
        let (mut run, mut w, _, _) = door_scene()?;
        let idle = Input::default();
        let y = run.test_position(&w).y;
        // Inside the path of the leaf's free edge, clear of its hinge straps.
        for _ in 0..200 {
            w.get_mut::<Transform>(run.player).unwrap().translation = Vec3::new(-0.44, y, -0.87);
            run.update(&mut w, &idle, STEP, false);
        }
        assert!(run.mechanisms.times()[0] >= 1.19);
        let solid = |run: &Session, w: &World| {
            let panels = &run.mechanisms.0[0].panels;
            let count = panels
                .iter()
                .filter(|p| w.get::<BoxCollider>(p.id).is_some())
                .count();
            (count, panels.len())
        };
        assert_eq!(solid(&run, &w), (2, 3), "only the leaf waits");
        w.get_mut::<Transform>(run.player).unwrap().translation = Vec3::new(0.8, y, 1.);
        run.update(&mut w, &idle, STEP, false);
        assert_eq!(solid(&run, &w), (3, 3));
        Ok(())
    }

    #[test]
    fn the_frame_still_stops_the_player_beside_the_opening() -> Result<()> {
        let (mut run, mut w, _, _) = door_scene()?;
        w.get_mut::<Transform>(run.player).unwrap().translation.x = 0.55;
        let mut forward = Input::default();
        forward.keys.press(KeyCode::ArrowUp);
        for _ in 0..600 {
            run.update(&mut w, &forward, STEP, false);
        }
        assert!(run.test_position(&w).z > 0.2);
        Ok(())
    }

    #[test]
    fn a_checkpoint_rewinds_the_door() -> Result<()> {
        let (mut run, mut w, _, _) = door_scene()?;
        let mut slot = Slot::default();
        run.control(Action::Pause);
        slot.command(Action::SavePoint, &mut run, &mut w);
        assert!(slot.available(), "{:?}", slot.label());
        run.control(Action::Pause);
        w.get_mut::<Transform>(run.player).unwrap().translation.z = 1.;
        for _ in 0..60 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert!(run.mechanisms.times()[0] > 0.3);
        run.control(Action::Pause);
        slot.command(Action::RestorePoint, &mut run, &mut w);
        assert_eq!(run.mechanisms.times(), [0.]);
        Ok(())
    }
}
