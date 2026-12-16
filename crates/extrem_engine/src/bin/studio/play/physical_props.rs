//! Native rigid vehicles and articulated mannequins in the disposable preview.
//! The existing walking/water solver is not replaced; fixed scene collision
//! boxes are mirrored into the native rigid world.
use super::*;
use extrem_physics::rigid::{
    BodyId, BodySettings, Ragdoll, RagdollSettings, RigidWorld, Shape, Vehicle, VehicleInput,
    VehicleSettings, WorldSettings,
};

const MAX_PROPS: usize = 8;
const MAX_FIXED: usize = 512;

#[derive(Clone)]
struct Car {
    chassis: Entity,
    wheel_meshes: [Entity; 4],
    native: Vehicle,
}
#[derive(Clone)]
pub(super) struct Props {
    physics: RigidWorld,
    cars: Vec<Car>,
    parts: Vec<(Entity, BodyId)>,
    pub(super) driver: Option<usize>,
    pub(super) fault: bool,
}

impl Props {
    pub fn spawn(
        w: &mut World,
        cover: &[Bounds],
        markers: &[(Entity, BodyRole, Transform)],
        cube: &Arc<MeshData>,
        rounded: &Arc<MeshData>,
    ) -> Result<Option<Self>> {
        if markers.is_empty() {
            return Ok(None);
        }
        if markers.len() > MAX_PROPS || cover.len() > MAX_FIXED {
            return Err(
                "Simulation véhicules/mannequins : 8 objets et 512 obstacles fixes au maximum"
                    .into(),
            );
        }
        let mut physics = RigidWorld::new(WorldSettings::default())?;
        // Same datum as the walking solver's implicit ground plane.
        physics.add_body(
            BodySettings::fixed(Shape::cuboid(Vec3::new(120., 0.5, 120.))?)
                .with_position(Vec3::new(0., -0.5, 0.)),
        )?;
        for b in cover {
            physics
                .add_body(BodySettings::fixed(Shape::cuboid(b.half)?).with_position(b.center))?;
        }
        let mut cars = Vec::new();
        let mut parts = Vec::new();
        for &(id, role, t) in markers {
            let origin = t.translation - Vec3::Y * t.scale.y * 0.5;
            if role == BodyRole::Vehicle {
                let position = origin + Vec3::Y * 0.82;
                let chassis = physics.add_body(
                    BodySettings::dynamic(Shape::cuboid(Vec3::new(0.9, 0.3, 2.0))?)
                        .with_position(position)
                        .with_rotation(t.rotation)
                        .with_mass(1200.),
                )?;
                let native = Vehicle::new(
                    &physics,
                    chassis,
                    VehicleSettings::four_wheels(0.8, 1.4, -0.1),
                )?;
                *w.get_mut::<Transform>(id).ok_or("Châssis absent")? = Transform {
                    translation: position,
                    scale: Vec3::new(1.8, 0.6, 4.),
                    ..t
                };
                let mut wheels = [id; 4];
                for wheel in &mut wheels {
                    *wheel = prop(w, rounded, position, Vec3::new(0.28, 0.7, 0.7), 0x242a34)?;
                }
                cars.push(Car {
                    chassis: id,
                    wheel_meshes: wheels,
                    native,
                });
            } else {
                w.insert(id, Visibility(false))?;
                let settings = RagdollSettings::humanoid(1.8, 70.)?;
                let tilt = t.rotation * Quat::from_axis_angle(Vec3::X, 0.18);
                let body = Ragdoll::spawn(&mut physics, &settings, origin + Vec3::Y * 0.1, tilt)?;
                for (part, &body) in settings.parts.iter().zip(body.bodies()) {
                    let (shape, scale) = match &part.shape {
                        Shape::Sphere { radius } => (rounded, Vec3::ONE * (*radius * 2.)),
                        Shape::Capsule {
                            half_height,
                            radius,
                        } => (
                            rounded,
                            Vec3::new(*radius, half_height + radius, *radius) * 2.,
                        ),
                        Shape::Box { half_extents, .. } => (cube, *half_extents * 2.),
                        _ => return Err("Forme de mannequin inconnue".into()),
                    };
                    let entity = prop(w, shape, origin, scale, 0xe59a50)?;
                    parts.push((entity, body));
                }
            }
        }
        let result = Self {
            physics,
            cars,
            parts,
            driver: None,
            fault: false,
        };
        result.sync(w)?;
        Ok(Some(result))
    }

    pub(super) fn vehicle_count(&self) -> usize {
        self.cars.len()
    }

    pub(super) fn seat(&self) -> Option<(Vec3, f32, f32)> {
        let car = self.cars.get(self.driver?)?;
        let body = self.physics.body(car.native.chassis())?;
        let heading = body.rotation().rotate_vec3(Vec3::Z);
        Some((
            body.position(),
            heading.x.atan2(heading.z) + std::f32::consts::PI,
            car.native.forward_speed(&self.physics).abs(),
        ))
    }

    pub(super) fn switch_driver(&mut self, player: Vec3, cover: &[Bounds]) -> Option<Vec3> {
        if let Some((position, _, _)) = self.seat() {
            let car = &self.cars[self.driver?];
            let right = self
                .physics
                .body(car.native.chassis())?
                .rotation()
                .rotate_vec3(Vec3::X);
            let exit = [position + right * 1.85, position - right * 1.85]
                .into_iter()
                .find_map(|p| {
                    let top = cover
                        .iter()
                        .filter(|b| b.contains(p) && b.top <= p.y + 0.3)
                        .map(|b| b.top)
                        .fold(0., f32::max);
                    let pos = Vec3::new(p.x, top + HALF + 0.005, p.z);
                    (!cover.iter().any(|b| {
                        let d = pos - b.center;
                        d.y.abs() < b.half.y + HALF
                            && d.x.abs() < b.half.x + 0.25
                            && d.z.abs() < b.half.z + 0.25
                    }))
                    .then_some(pos)
                })?;
            self.driver = None;
            return Some(exit);
        }
        self.driver = self
            .cars
            .iter()
            .enumerate()
            .filter_map(|(i, car)| {
                let distance =
                    (self.physics.body(car.native.chassis())?.position() - player).length();
                (distance <= 3.2).then_some((i, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        None
    }

    pub(super) fn step(&mut self, w: &mut World, input: &Input, gravity: f32) {
        if self.fault {
            return;
        }
        if self.advance(w, input, gravity).is_err() {
            self.fault = true;
        }
    }

    fn advance(&mut self, w: &mut World, input: &Input, gravity: f32) -> Result<()> {
        let mut settings = *self.physics.settings();
        let g = Vec3::Y * -gravity;
        if settings.gravity != g {
            settings.gravity = g;
            self.physics.set_settings(settings)?;
        }
        use KeyCode::*;
        let keys = &input.keys;
        let axis = |a, b| i32::from(keys.pressed(a) || keys.pressed(b)) as f32;
        let controls = VehicleInput {
            throttle: axis(W, ArrowUp) - axis(S, ArrowDown),
            steering: axis(D, ArrowRight) - axis(A, ArrowLeft),
            brake: i32::from(keys.pressed(Space)) as f32,
            ..VehicleInput::default()
        };
        for (i, car) in self.cars.iter_mut().enumerate() {
            car.native.set_input(if self.driver == Some(i) {
                controls
            } else {
                VehicleInput {
                    brake: 1.,
                    ..VehicleInput::default()
                }
            });
            car.native.update(&mut self.physics, STEP)?;
        }
        self.physics.step(STEP)?;
        self.sync(w)
    }

    fn sync(&self, w: &mut World) -> Result<()> {
        for car in &self.cars {
            let chassis = self
                .physics
                .body(car.native.chassis())
                .ok_or("Châssis absent")?;
            sync_pose(w, car.chassis, chassis.position(), chassis.rotation())?;
            for ((&id, cfg), state) in car
                .wheel_meshes
                .iter()
                .zip(&car.native.settings().wheels)
                .zip(car.native.wheels())
            {
                let offset = cfg.position + cfg.suspension_direction * state.suspension_length;
                let rotation = chassis.rotation()
                    * Quat::from_axis_angle(Vec3::Y, state.steer_angle)
                    * Quat::from_axis_angle(Vec3::X, state.rotation_angle);
                sync_pose(
                    w,
                    id,
                    chassis.position() + chassis.rotation().rotate_vec3(offset),
                    rotation,
                )?;
            }
        }
        for &(id, body) in &self.parts {
            let body = self.physics.body(body).ok_or("Membre articulé absent")?;
            sync_pose(w, id, body.position(), body.rotation())?;
        }
        Ok(())
    }
}

fn sync_pose(w: &mut World, id: Entity, p: Vec3, rotation: Quat) -> Result<()> {
    let pose = w.get_mut::<Transform>(id).ok_or("Objet physique absent")?;
    pose.translation = p;
    pose.rotation = rotation;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn studio_physical_objects_place_save_reopen_and_simulate_without_editing_source() -> Result<()>
    {
        let path = PathBuf::new();
        let mut authored = World::new();
        let mut scene = Scene::new("Studio 1");
        scene.spawn_entity(
            &mut authored,
            "Bois 01",
            Transform {
                translation: Vec3::new(0., -0.5, 0.),
                scale: Vec3::new(75., 1., 75.),
                ..Transform::IDENTITY
            },
        )?;
        let mut studio = Studio::install(&mut authored, scene, path.clone())?;
        let screen = Vec3::new(1440., 900., 48.);
        for (role, ground) in [
            (BodyRole::Vehicle, Vec3::new(0., 0., 3.)),
            (BodyRole::Ragdoll, Vec3::new(6., 0., 2.)),
        ] {
            studio.action(&mut authored, Action::PlacePhysical(role))?;
            let p = studio.orbit.project(ground, screen).ok_or("projection")?;
            studio.pointer_click(
                &mut authored,
                pointer::Mode::Physical(role),
                p,
                screen,
                true,
            )?;
            let id = studio.editor.selection.ok_or("sélection")?;
            assert_eq!(authored.get::<BodyRole>(id), Some(&role));
            assert!(studio.pending.is_none());
        }
        let bytes = lighting::encode(&studio, &authored)?;
        let mut reopened = World::new();
        let scene = lighting::decode(&mut reopened, &bytes, Default::default(), &path)?;
        let studio = Studio::install(&mut reopened, scene, path)?;
        studio.sync_lighting(&mut reopened)?;
        let (mut play, mut sim) = Session::start(&studio, &reopened)?;
        let mut input = Input::default();
        for _ in 0..120 {
            play.update(&mut sim, &input, STEP, false);
        }
        let props = play.physical.as_ref().unwrap();
        assert_eq!(props.parts.len(), 11);
        assert!(
            props.parts.iter().any(
                |&(entity, _)| sim.get::<Transform>(entity).unwrap().rotation != Quat::IDENTITY
            )
        );
        assert!(
            props.cars[0]
                .native
                .wheels()
                .iter()
                .all(|wheel| wheel.in_contact)
        );
        assert!(props.driver.is_none());
        input.keys.press(KeyCode::Q);
        play.update(&mut sim, &input, STEP, false);
        input.keys.release(KeyCode::Q);
        input.end_frame();
        let original = play
            .physical
            .as_ref()
            .and_then(Props::seat)
            .ok_or("montée à bord")?
            .0;
        input.keys.press(KeyCode::ArrowUp);
        for _ in 0..180 {
            play.update(&mut sim, &input, STEP, false);
        }
        input.keys.release(KeyCode::ArrowUp);
        input.keys.press(KeyCode::Space);
        let (moved, _, speed) = play.physical.as_ref().and_then(Props::seat).unwrap();
        assert!(
            moved.z > original.z + 1. && speed > 1.,
            "{original:?} {moved:?} {speed}"
        );
        for _ in 0..180 {
            play.update(&mut sim, &input, STEP, false);
        }
        assert!(play.physical.as_ref().and_then(Props::seat).unwrap().2 < speed);
        input.end_frame();
        input.keys.press(KeyCode::Q);
        play.update(&mut sim, &input, STEP, false);
        assert!(play.physical.as_ref().and_then(Props::seat).is_none());
        assert!(!play.physical.as_ref().unwrap().fault);
        assert_eq!(lighting::encode(&studio, &reopened)?, bytes);
        Ok(())
    }
}
