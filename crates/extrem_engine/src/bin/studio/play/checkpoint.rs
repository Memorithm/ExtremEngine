//! One in-memory checkpoint per play session. No renderer, editor, file or input
//! queue is part of the slot. The next view re-extracts the restored world.
use super::*;
use extrem_engine::{GlobalTransform, TransformPropagationStats};
use extrem_physics::PhysicsFault;

struct Point {
    run: Session,
    world: World,
}

#[derive(Default)]
pub(crate) struct Slot {
    saved: Option<Box<Point>>,
    error: Option<&'static str>,
}

impl Point {
    fn capture(s: &Session, world: &World) -> std::result::Result<Box<Self>, &'static str> {
        if !s.paused
            || s.gravity >= GRAVITIES.len()
            || !s.accumulator.is_finite()
            || !(0.0..STEP).contains(&s.accumulator)
            || ![s.pitch, s.yaw, s.distance, s.speed, s.height, s.depth]
                .into_iter()
                .all(f32::is_finite)
        {
            return Err("Horloge ou caméra invalide");
        }
        let body = |id| {
            world.get::<Transform>(id).is_some()
                && world.get::<Velocity>(id).is_some()
                && world.get::<BoxCollider>(id).is_some()
                && world.get::<RigidBody>(id).is_some()
        };
        if !body(s.player)
            || !s.avatar.intact(world)
            || s.props.iter().any(|prop| !body(prop.id))
            || world.get::<Camera>(s.camera).is_none()
            || world.get::<Transform>(s.camera).is_none()
            || world.get::<Transform>(s.sky).is_none()
            || world.get::<DirectionalLight>(s.sun).is_none()
            || s.stem
                .is_some_and(|id| world.get::<MeshInstance>(id).is_none())
            || world
                .iter::<MeshInstance>()
                .any(|(id, _)| world.get::<Transform>(id).is_none())
        {
            return Err("Scène incomplète");
        }
        if world.iter::<Transform>().any(|(_, t)| !t.is_valid())
            || world.iter::<Velocity>().any(|(_, v)| !v.0.is_finite())
            || world
                .iter::<BoxCollider>()
                .any(|(_, c)| c.validate().is_err())
            || world
                .iter::<RigidBody>()
                .any(|(_, b)| b.validate().is_err())
            || world
                .get_resource::<PhysicsFault>()
                .is_some_and(|f| f.0.is_some())
            || s.contact.rejected_bodies != 0
        {
            return Err("État physique invalide");
        }
        let world = world
            .snapshot()
            .component::<Transform>()
            .component::<GlobalTransform>()
            .component::<Visibility>()
            .component::<MeshInstance>()
            .component::<assets::NativeMaterials>()
            .component::<extrem_engine::ImportedMeshProxy>()
            .component::<PbrMaterial>()
            .component::<Material>()
            .component::<BoxCollider>()
            .component::<RigidBody>()
            .component::<Velocity>()
            .component::<Camera>()
            .component::<DirectionalLight>()
            .resource::<Gravity>()
            .resource::<PhysicsStats>()
            .resource::<PhysicsFault>()
            .resource::<TransformPropagationStats>()
            .resource::<Time>()
            .resource::<Input>()
            .finish()
            .map_err(|_| "Type de simulation inconnu")?;
        Ok(Box::new(Self {
            world,
            run: s.clone(),
        }))
    }
}

impl Slot {
    pub fn available(&self) -> bool {
        self.saved.is_some()
    }

    pub fn label(&self) -> (String, bool) {
        if let Some(message) = self.error {
            return (message.into(), true);
        }
        match &self.saved {
            Some(p) => (format!("Point en mémoire   /   pas {}", p.run.tick), false),
            None => ("Aucun point en mémoire".into(), false),
        }
    }

    pub fn command(&mut self, action: Action, run: &mut Session, world: &mut World) {
        self.error = self.apply(action, run, world).err();
    }

    fn apply(
        &mut self,
        action: Action,
        run: &mut Session,
        world: &mut World,
    ) -> std::result::Result<(), &'static str> {
        if !run.paused {
            return Err("Mettre le jeu en pause");
        }
        match action {
            Action::SavePoint => {
                let ready = Point::capture(run, world)?;
                self.saved = Some(ready);
            }
            Action::RestorePoint => {
                let saved = self.saved.as_ref().ok_or("Point absent")?;
                if !Arc::ptr_eq(&run.identity, &saved.run.identity) {
                    return Err("Autre session");
                }
                // Validate both halves before the first live write. The saved
                // point remains untouched, so it can be restored repeatedly.
                let ready = Point::capture(&saved.run, &saved.world)?;
                (*run, *world) = (ready.run, ready.world);
            }
            _ => return Err("Commande inconnue"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;
    use extrem_physics::bark::Trial;

    fn segment(run: &mut Session, world: &mut World) {
        run.control(Action::Pause);
        let mut input = Input::default();
        input.keys.press(KeyCode::ArrowUp);
        input.mouse_buttons.press(MouseButton::Right);
        input.mouse.delta = (2., -1.);
        for _ in 0..16 {
            run.update(world, &input, STEP * 2., false);
        }
        run.control(Action::Pause);
        run.weather(world);
    }

    fn particles(s: &Session) -> Vec<[u32; 8]> {
        s.climate
            .sprites
            .iter()
            .map(|p| {
                let [x, y, z] = p.position.map(f32::to_bits);
                [
                    x,
                    y,
                    z,
                    p.radius.to_bits(),
                    p.kind as u32,
                    p.age.to_bits(),
                    p.phase.to_bits(),
                    p.opacity.to_bits(),
                ]
            })
            .collect()
    }

    #[test]
    fn replay_twice_preserves_motion_water_particles_and_material_clock() -> Result<()> {
        let (mut run, mut world) = sample()?;
        run.climate.tree = Some((Vec3::ZERO, 4.65));
        run.climate.study = Some(Box::new(Trial::bridge(Material::Steel, true).unwrap()));
        run.climate.strike(Vec3::ZERO);
        run.climate.rain = 3;
        let idle = Input::default();
        for _ in 0..121 {
            run.update(&mut world, &idle, STEP * 2., false);
        }
        run.update(&mut world, &idle, STEP * 0.5, false);
        run.control(Action::Pause);
        run.weather(&world);
        assert!(run.accumulator > 0. && run.climate.hits > 0);
        let mut slot = Slot::default();
        slot.apply(Action::SavePoint, &mut run, &mut world)?;
        let start = run.tick;
        let remainder = run.accumulator.to_bits();
        let initial_trial = run.climate.trial().unwrap().clone();
        segment(&mut run, &mut world);
        assert_eq!(run.tick, start + 32);
        assert_ne!(run.climate.trial().unwrap(), &initial_trial);
        assert!(!run.climate.sprites.is_empty() && !run.climate.field.is_empty());
        let target = Point::capture(&run, &world)?;
        for _ in 0..2 {
            slot.apply(Action::RestorePoint, &mut run, &mut world)?;
            assert!(run.paused);
            assert_eq!(run.tick, start);
            assert_eq!(run.accumulator.to_bits(), remainder);
            assert_eq!(run.climate.trial(), Some(&initial_trial));
            segment(&mut run, &mut world);
            let expected = &target.run;
            assert_eq!(run.tick, expected.tick);
            assert_eq!(run.avatar.motion, expected.avatar.motion);
            assert_eq!(run.avatar.facing, expected.avatar.facing);
            assert_eq!(run.accumulator.to_bits(), expected.accumulator.to_bits());
            assert_eq!(run.climate.trial(), expected.climate.trial());
            assert_eq!(run.climate.hits, expected.climate.hits);
            assert!(run.climate.field == expected.climate.field);
            assert!(run.climate.gas_field == expected.climate.gas_field);
            assert!(run.climate.surface_map == expected.climate.surface_map);
            assert!(particles(&run) == particles(expected));
            assert_eq!(run.contacts(&world), expected.contacts(&target.world));
            for (id, t) in target.world.iter::<Transform>() {
                assert_eq!(world.get::<Transform>(id), Some(t));
                assert_eq!(world.get::<Velocity>(id), target.world.get::<Velocity>(id));
            }
        }
        Ok(())
    }

    #[test]
    fn failed_save_keeps_previous_point_and_new_save_replaces_it() -> Result<()> {
        let (mut run, mut world) = sample()?;
        let mut slot = Slot::default();
        slot.command(Action::SavePoint, &mut run, &mut world);
        assert!(!slot.available() && slot.label().1);
        run.control(Action::Pause);
        assert!(
            slot.apply(Action::RestorePoint, &mut run, &mut world)
                .is_err()
        );
        slot.apply(Action::SavePoint, &mut run, &mut world)?;
        run.update(&mut world, &Input::default(), 0., true);
        world.insert_resource(3_u8);
        assert!(slot.apply(Action::SavePoint, &mut run, &mut world).is_err());
        assert_eq!(world.remove_resource::<u8>(), Some(3));
        slot.apply(Action::RestorePoint, &mut run, &mut world)?;
        assert_eq!(run.tick, 0);
        run.update(&mut world, &Input::default(), 0., true);
        slot.command(Action::SavePoint, &mut run, &mut world);
        assert!(!slot.label().1);
        run.update(&mut world, &Input::default(), 0., true);
        slot.apply(Action::RestorePoint, &mut run, &mut world)?;
        assert_eq!(run.tick, 1);
        Ok(())
    }

    #[test]
    fn foreign_or_damaged_point_cannot_partially_replace_the_live_scene() -> Result<()> {
        let (mut run, mut world) = sample()?;
        run.control(Action::Pause);
        let mut slot = Slot::default();
        slot.apply(Action::SavePoint, &mut run, &mut world)?;
        let (mut other, mut scene) = sample()?;
        other.control(Action::Pause);
        assert_eq!(run.camera, other.camera);
        assert_eq!(
            slot.apply(Action::RestorePoint, &mut other, &mut scene),
            Err("Autre session")
        );
        run.update(&mut world, &Input::default(), 0., true);
        let pose = *world.get::<Transform>(run.camera).unwrap();
        let point = slot.saved.as_mut().unwrap();
        point
            .world
            .get_mut::<Transform>(run.camera)
            .unwrap()
            .translation
            .x = f32::NAN;
        slot.command(Action::RestorePoint, &mut run, &mut world);
        assert!(slot.label().1);
        assert_eq!(run.tick, 1);
        assert_eq!(world.get::<Transform>(run.camera), Some(&pose));
        Ok(())
    }
}
