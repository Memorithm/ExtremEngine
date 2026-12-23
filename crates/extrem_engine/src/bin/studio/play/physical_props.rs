//! Native rigid vehicles, articulated mannequins and loose crates in the
//! disposable preview. The existing walking/water solver is not replaced; fixed
//! scene collision boxes are mirrored into the native rigid world. The other way
//! round, crates block the walker through upright boxes, and the walker is a
//! moving capsule in the rigid world. PNJ join it too, see `citizens`.
use super::*;
use extrem_physics::rigid::{
    BodyId, BodySettings, CollisionLayer, Ragdoll, RagdollSettings, RigidWorld, Shape, Vehicle,
    VehicleInput, VehicleSettings, WorldSettings,
};

const MAX_PROPS: usize = 8;
const MAX_CRATES: usize = 64;
const MAX_FIXED: usize = 512;
/// A crate is a hollow box: share of its volume filled by its material.
const CRATE_FILL: f32 = 0.1;
/// Steady push of a walker, in newtons, and the speed at which it stops helping.
const PUSH: f32 = 500.;
const PUSH_SPEED: f32 = 1.6;
const VEHICLE_LAYER: CollisionLayer = CollisionLayer(1);
const WALKER_LAYER: CollisionLayer = CollisionLayer(2);
pub(super) const NPC_LAYER: CollisionLayer = CollisionLayer(3);
/// Fallen characters. The bones of one body overlap, so they ignore each other.
pub(super) const LIMP_LAYER: CollisionLayer = CollisionLayer(4);
/// Where the walker's capsule waits while they drive.
const PARKED: Vec3 = Vec3::new(0., -50., 0.);

#[derive(Clone)]
struct Car {
    chassis: Entity,
    wheel_meshes: [Entity; 4],
    native: Vehicle,
}
#[derive(Clone)]
struct Crate {
    entity: Entity,
    body: BodyId,
    origin: Transform,
}
#[derive(Clone)]
pub(super) struct Props {
    physics: RigidWorld,
    cars: Vec<Car>,
    parts: Vec<(Entity, BodyId)>,
    crates: Vec<Crate>,
    walker: BodyId,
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
        let loose = markers
            .iter()
            .filter(|(_, role, _)| *role == BodyRole::Crate)
            .count();
        if loose > MAX_CRATES || markers.len() - loose > MAX_PROPS || cover.len() > MAX_FIXED {
            return Err(
                "Objets physiques : 8 véhicules ou mannequins, 64 caisses et 512 obstacles fixes au maximum"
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
        // The walker cannot shove a vehicle around.
        physics
            .layers_mut()
            .set_collides(VEHICLE_LAYER, WALKER_LAYER, false);
        // A vehicle runs PNJ over instead of stopping dead against them.
        physics
            .layers_mut()
            .set_collides(VEHICLE_LAYER, NPC_LAYER, false);
        physics
            .layers_mut()
            .set_collides(LIMP_LAYER, LIMP_LAYER, false);
        let walker = physics.add_body(
            BodySettings::kinematic(Shape::capsule(HALF - 0.25, 0.25)?)
                .with_position(PARKED)
                .with_layer(WALKER_LAYER),
        )?;
        let mut cars = Vec::new();
        let mut parts = Vec::new();
        let mut crates = Vec::new();
        for &(id, role, t) in markers {
            let origin = t.translation - Vec3::Y * t.scale.y * 0.5;
            if role == BodyRole::Vehicle {
                let position = origin + Vec3::Y * 0.82;
                let chassis = physics.add_body(
                    BodySettings::dynamic(Shape::cuboid(Vec3::new(0.9, 0.3, 2.0))?)
                        .with_position(position)
                        .with_rotation(t.rotation)
                        .with_mass(1200.)
                        .with_layer(VEHICLE_LAYER),
                )?;
                let mut settings = VehicleSettings::four_wheels(0.8, 1.4, -0.1);
                // Suspension rays do not follow the layer matrix.
                settings.layer_mask &= !(WALKER_LAYER.bit() | NPC_LAYER.bit());
                let native = Vehicle::new(&physics, chassis, settings)?;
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
            } else if role == BodyRole::Crate {
                let half = Vec3::new(
                    t.scale.x.max(0.024),
                    t.scale.y.max(0.024),
                    t.scale.z.max(0.024),
                ) * 0.5;
                let density = w
                    .get::<Material>(id)
                    .ok_or("Matériau absent")?
                    .density(false);
                let volume = 8. * half.x * half.y * half.z;
                let body = physics.add_body(
                    BodySettings::dynamic(Shape::cuboid(half)?)
                        .with_position(t.translation)
                        .with_rotation(t.rotation)
                        .with_mass(volume * density * 1000. * CRATE_FILL)
                        .with_friction(0.5),
                )?;
                crates.push(Crate {
                    entity: id,
                    body,
                    origin: t,
                });
                w.insert(
                    id,
                    BoxCollider {
                        half_extents: bounds(t)?.half,
                    },
                )?;
            } else {
                w.insert(id, Visibility(false))?;
                let settings = RagdollSettings::humanoid(1.8, 70.)?;
                let tilt = t.rotation * Quat::from_axis_angle(Vec3::X, 0.18);
                let body = Ragdoll::spawn(&mut physics, &settings, origin + Vec3::Y * 0.1, tilt)?;
                parts.extend(limbs(w, cube, rounded, &settings, &body)?);
            }
        }
        let result = Self {
            physics,
            cars,
            parts,
            crates,
            walker,
            driver: None,
            fault: false,
        };
        result.sync(w)?;
        Ok(Some(result))
    }

    /// The rigid world, unless its simulation has stopped.
    pub(super) fn rigid(&mut self) -> Option<&mut RigidWorld> {
        (!self.fault).then_some(&mut self.physics)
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

    /// `player` is the centre of the walker and `heading` the direction they want to go.
    pub(super) fn step(
        &mut self,
        w: &mut World,
        input: &Input,
        gravity: f32,
        player: Vec3,
        heading: Vec3,
    ) {
        if self.fault {
            return;
        }
        if self.advance(w, input, gravity, player, heading).is_err() {
            self.fault = true;
        }
    }

    /// Puts the crates back where they were authored.
    pub(super) fn drop_again(&mut self, w: &mut World) {
        if self.fault {
            return;
        }
        if self.reset_crates(w).is_err() {
            self.fault = true;
        }
    }

    fn reset_crates(&mut self, w: &mut World) -> Result<()> {
        for c in &self.crates {
            self.physics
                .set_transform(c.body, c.origin.translation, c.origin.rotation)?;
            self.physics.set_linear_velocity(c.body, Vec3::ZERO)?;
            self.physics.set_angular_velocity(c.body, Vec3::ZERO)?;
        }
        self.sync(w)
    }

    /// Moves the walker's capsule and leans on the crates they walk into.
    fn walk(&mut self, player: Vec3, heading: Vec3) -> Result<()> {
        let target = if self.driver.is_some() {
            PARKED
        } else {
            player
        };
        let from = self
            .physics
            .body(self.walker)
            .ok_or("Marcheur absent")?
            .position();
        if (target - from).length() > 0.5 {
            // Entering or leaving a vehicle is not a movement.
            self.physics
                .set_transform(self.walker, target, Quat::IDENTITY)?;
            self.physics.set_linear_velocity(self.walker, Vec3::ZERO)?;
        } else {
            self.physics
                .move_kinematic(self.walker, target, Quat::IDENTITY, STEP)?;
        }
        if self.driver.is_some() || heading == Vec3::ZERO {
            return Ok(());
        }
        for c in &self.crates {
            let body = self.physics.body(c.body).ok_or("Caisse absente")?;
            let b = bounds(Transform {
                translation: body.position(),
                rotation: body.rotation(),
                scale: c.origin.scale,
            })?;
            let d = b.center - player;
            // Gaps between the two upright boxes. Standing on a crate does not push it.
            let gap = Vec3::new(
                d.x.abs() - b.half.x - 0.25,
                d.y.abs() - b.half.y - HALF,
                d.z.abs() - b.half.z - 0.25,
            );
            if gap.y > -0.05 {
                continue;
            }
            let axis = if gap.x > gap.z {
                Vec3::X * d.x.signum()
            } else {
                Vec3::Z * d.z.signum()
            };
            let effort = heading.dot(axis);
            if gap.x.max(gap.z) < 0.04
                && effort > 0.1
                && body.linear_velocity().dot(axis) < PUSH_SPEED
            {
                self.physics.add_force(c.body, axis * (PUSH * effort))?;
            }
        }
        Ok(())
    }

    fn advance(
        &mut self,
        w: &mut World,
        input: &Input,
        gravity: f32,
        player: Vec3,
        heading: Vec3,
    ) -> Result<()> {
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
        self.walk(player, heading)?;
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
        for c in &self.crates {
            let body = self.physics.body(c.body).ok_or("Caisse absente")?;
            sync_pose(w, c.entity, body.position(), body.rotation())?;
            let pose = *w.get::<Transform>(c.entity).ok_or("Caisse absente")?;
            w.get_mut::<BoxCollider>(c.entity)
                .ok_or("Caisse absente")?
                .half_extents = bounds(pose)?.half;
        }
        Ok(())
    }
}

/// One visible object per part of a ragdoll.
pub(super) fn limbs(
    w: &mut World,
    cube: &Arc<MeshData>,
    rounded: &Arc<MeshData>,
    settings: &RagdollSettings,
    ragdoll: &Ragdoll,
) -> Result<Vec<(Entity, BodyId)>> {
    let mut parts = Vec::with_capacity(settings.parts.len());
    for (part, &body) in settings.parts.iter().zip(ragdoll.bodies()) {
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
        parts.push((prop(w, shape, Vec3::ZERO, scale, 0xe59a50)?, body));
    }
    Ok(parts)
}

pub(super) fn sync_pose(w: &mut World, id: Entity, p: Vec3, rotation: Quat) -> Result<()> {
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

    /// Ground, a wall at z = -6 and crates, all authored through the pointer.
    fn crate_yard(spots: &[Vec3]) -> Result<(Studio, World, Vec<Entity>)> {
        let mut w = World::new();
        let mut scene = Scene::new("Studio 1");
        for (name, translation, scale) in [
            (
                "Béton sol",
                Vec3::new(0., -0.5, 0.),
                Vec3::new(75., 1., 75.),
            ),
            (
                "Béton mur",
                Vec3::new(0., 1.5, -6.5),
                Vec3::new(20., 3., 1.),
            ),
        ] {
            scene.spawn_entity(
                &mut w,
                name,
                Transform {
                    translation,
                    scale,
                    ..Transform::IDENTITY
                },
            )?;
        }
        let start = scene.spawn_entity(
            &mut w,
            "Départ",
            Transform::from_translation(Vec3::new(0., 0., 3.)),
        )?;
        w.insert(start, BodyRole::Start)?;
        let mut studio = Studio::install(&mut w, scene, PathBuf::new())?;
        let screen = Vec3::new(1440., 900., 48.);
        let mut ids = Vec::new();
        for &spot in spots {
            studio.action(&mut w, Action::PlacePhysical(BodyRole::Crate))?;
            let p = studio
                .orbit
                .project(Vec3::ZERO, screen)
                .ok_or("projection")?;
            let mode = pointer::Mode::Physical(BodyRole::Crate);
            studio.pointer_click(&mut w, mode, p, screen, true)?;
            let id = studio.editor.selection.ok_or("sélection")?;
            assert_eq!(w.get::<BodyRole>(id), Some(&BodyRole::Crate));
            w.get_mut::<Transform>(id).unwrap().translation = spot;
            ids.push(id);
        }
        Ok((studio, w, ids))
    }

    fn crate_positions(play: &Session, sim: &World) -> Vec<Vec3> {
        let crates = &play.physical.as_ref().unwrap().crates;
        crates
            .iter()
            .map(|c| sim.get::<Transform>(c.entity).unwrap().translation)
            .collect()
    }

    #[test]
    fn crates_stack_are_pushed_and_hold_the_walker() -> Result<()> {
        let (studio, authored, _) = crate_yard(&[
            Vec3::new(0., 0.4, 1.),
            Vec3::new(5., 0.4, 0.),
            Vec3::new(5., 1.6, 0.),
        ])?;
        let bytes = lighting::encode(&studio, &authored)?;
        let mut reopened = World::new();
        let path = PathBuf::new();
        let scene = lighting::decode(&mut reopened, &bytes, Default::default(), &path)?;
        let studio = Studio::install(&mut reopened, scene, path)?;
        studio.sync_lighting(&mut reopened)?;
        let (mut play, mut sim) = Session::start(&studio, &reopened)?;
        play.yaw = 0.;
        let mut input = Input::default();
        for _ in 0..120 {
            play.update(&mut sim, &input, STEP, false);
        }
        let rest = crate_positions(&play, &sim);
        assert!(
            (rest[0] - Vec3::new(0., 0.4, 1.)).length() < 0.03,
            "{rest:?}"
        );
        assert!((rest[2].y - 1.2).abs() < 0.03, "{rest:?}");

        // Walking forward pushes the crate, then the wall stops both.
        input.keys.press(KeyCode::W);
        for _ in 0..180 {
            play.update(&mut sim, &input, STEP, false);
        }
        let pushed = crate_positions(&play, &sim)[0];
        assert!(pushed.z < 0.5, "{pushed:?}");
        for _ in 0..1200 {
            play.update(&mut sim, &input, STEP, false);
        }
        let blocked = crate_positions(&play, &sim)[0];
        let player = sim.get::<Transform>(play.player).unwrap().translation;
        assert!(blocked.z > -5.7 && blocked.z < -5.3, "{blocked:?}");
        assert!(player.z > blocked.z + 0.5, "{player:?} {blocked:?}");
        assert!(!play.physical.as_ref().unwrap().fault);

        // The crates go back to where they were authored.
        input.keys.release(KeyCode::W);
        play.drop_again(&mut sim);
        let back = crate_positions(&play, &sim);
        assert!((back[0] - Vec3::new(0., 0.4, 1.)).length() < 1e-4);
        assert!((back[2].y - 1.6).abs() < 1e-4);

        // A walker dropped on a crate stands on it without moving it.
        sim.get_mut::<Transform>(play.player).unwrap().translation = Vec3::new(0., 2.2, 1.);
        for _ in 0..120 {
            play.update(&mut sim, &input, STEP, false);
        }
        let player = sim.get::<Transform>(play.player).unwrap().translation;
        assert!((player.y - 0.8 - HALF).abs() < 0.03, "{player:?}");
        assert!(play.grounded);
        let held = crate_positions(&play, &sim)[0];
        assert!((held - Vec3::new(0., 0.4, 1.)).length() < 0.03, "{held:?}");
        assert_eq!(lighting::encode(&studio, &reopened)?, bytes);
        Ok(())
    }

    #[test]
    fn a_walker_inside_a_vehicle_does_not_disturb_it() -> Result<()> {
        // Rest pose of the chassis with a walker standing at `player`.
        let settle = |player: Vec3| -> Result<(Vec3, Quat)> {
            let (studio, _, _) = crate_yard(&[])?;
            let mut w = World::new();
            let marker = Transform {
                translation: Vec3::Y * 0.75,
                scale: Vec3::new(1.8, 1.5, 4.),
                ..Transform::IDENTITY
            };
            let id = w.try_spawn(marker)?;
            let markers = [(id, BodyRole::Vehicle, marker)];
            let mut props = Props::spawn(&mut w, &[], &markers, &studio.cube, &studio.cube)?
                .ok_or("véhicule absent")?;
            for _ in 0..240 {
                props.step(&mut w, &Input::default(), 9.81, player, Vec3::ZERO);
            }
            assert!(!props.fault);
            let pose = w.get::<Transform>(id).ok_or("châssis")?;
            Ok((pose.translation, pose.rotation))
        };
        let away = settle(Vec3::new(10., HALF, 0.))?;
        assert_eq!(settle(Vec3::new(0.8, HALF, 1.4))?, away);
        Ok(())
    }

    #[test]
    fn crates_have_their_own_limit() -> Result<()> {
        let spot = |i: usize| Vec3::new((i % 10) as f32, 0.4, (i / 10) as f32);
        let spots: Vec<Vec3> = (0..MAX_CRATES).map(spot).collect();
        let (studio, mut authored, ids) = crate_yard(&spots)?;
        studio.sync_lighting(&mut authored)?;
        let (_, sim) = Session::start(&studio, &authored)?;
        assert!(sim.iter::<BoxCollider>().count() >= ids.len());
        let markers: Vec<_> = ids
            .iter()
            .chain(&ids[..1])
            .map(|&id| (id, BodyRole::Crate, Transform::IDENTITY))
            .collect();
        let mut w = World::new();
        assert!(Props::spawn(&mut w, &[], &markers, &studio.cube, &studio.cube).is_err());
        Ok(())
    }

    /// A PNJ walking from x = -5 to x = 5 along z = 0, among the crates of the yard.
    fn npc_yard(spots: &[Vec3]) -> Result<(Session, World, Entity)> {
        let (mut studio, mut w, _) = crate_yard(spots)?;
        for (name, x, height, role) in [
            ("Bois PNJ", -5., 1.8, BodyRole::Npc),
            ("Verre but", 5., 0.2, BodyRole::NpcGoal),
        ] {
            let id = studio.scene.spawn_entity(
                &mut w,
                name,
                Transform {
                    translation: Vec3::new(x, 0.5 * height, 0.),
                    scale: Vec3::new(0.5, height, 0.5),
                    ..Transform::IDENTITY
                },
            )?;
            model::mesh(&mut w, id, &studio.cube, 0xd98036)?;
            w.insert(id, role)?;
        }
        studio.sync_lighting(&mut w)?;
        let (play, sim) = Session::start(&studio, &w)?;
        let npc = sim
            .iter::<Transform>()
            .find(|(_, t)| t.scale == Vec3::new(0.5, 1.8, 0.5))
            .ok_or("PNJ absent")?
            .0;
        Ok((play, sim, npc))
    }

    #[test]
    fn a_pnj_pushes_a_crate_out_of_the_way() -> Result<()> {
        let spot = Vec3::new(0., 0.4, 0.);
        let (mut play, mut sim, npc) = npc_yard(&[spot])?;
        for _ in 0..1200 {
            play.update(&mut sim, &Input::default(), STEP, false);
        }
        assert!(!play.npc_fault);
        let moved = crate_positions(&play, &sim)[0] - spot;
        assert!(moved.length() > 0.3, "{moved:?}");
        let at = sim.get::<Transform>(npc).unwrap().translation;
        assert!((at.x - 5.).abs() < 0.8, "{at:?}");
        Ok(())
    }

    #[test]
    fn a_pnj_hit_by_a_crate_falls_and_gets_up() -> Result<()> {
        let (mut play, mut sim, npc) = npc_yard(&[Vec3::new(-3.6, 1.2, -1.5)])?;
        let shown = |sim: &World| sim.iter::<MeshInstance>().count();
        let before = shown(&sim);
        let props = play.physical.as_mut().unwrap();
        let body = props.crates[0].body;
        props
            .physics
            .set_linear_velocity(body, Vec3::new(-2., 1.5, 7.))?;
        let mut down = 0;
        for _ in 0..2400 {
            play.update(&mut sim, &Input::default(), STEP, false);
            let limbs = shown(&sim) - before;
            let hidden = sim.get::<Visibility>(npc) == Some(&Visibility(false));
            assert_eq!(limbs, if hidden { 11 } else { 0 });
            down += usize::from(hidden);
        }
        assert!(!play.npc_fault && !play.physical.as_ref().unwrap().fault);
        // On the ground for a few seconds, then back to walking.
        assert!((300..1500).contains(&down), "{down}");
        let at = sim.get::<Transform>(npc).unwrap().translation;
        assert!((at.x - 5.).abs() < 0.8, "{at:?}");
        Ok(())
    }
}
