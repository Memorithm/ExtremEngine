//! Rigid bodies attached to entities.
//!
//! [`RigidScenePlugin`] steps a [`RigidWorld`] during the fixed update and keeps it in step
//! with the entities carrying a [`RigidActor`]. Games describe bodies on entities, move them
//! through [`Transform`] and [`Velocity`], and read contacts as entity pairs. Constraints,
//! vehicles, ragdolls and queries go through [`RigidScene::world_mut`].
//!
//! The plugin is separate from the simpler box solver of the parent module. An entity uses
//! one or the other: a [`RigidActor`] on an entity that also has a
//! [`RigidBody`](crate::RigidBody) is rejected.

use super::{
    BodyId, BodySettings, ContactEventKind, MotionType, RigidError, RigidWorld, StepStats,
};
use crate::Gravity;
use extrem_app::{App, Plugin, Stage, Time};
use extrem_ecs::{Entity, World};
use extrem_math::Transform;
use extrem_scene::{Parent, Velocity};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Gives an entity a rigid body.
///
/// The entity's [`Transform`] replaces the pose in the settings; its scale is left alone and
/// does not resize the shape. Inserting a new actor on the entity rebuilds the body, which
/// loses the constraints attached to it.
#[derive(Clone, Debug)]
pub struct RigidActor(Arc<BodySettings>);

impl RigidActor {
    pub fn new(settings: BodySettings) -> Self {
        Self(Arc::new(settings))
    }

    pub fn settings(&self) -> &BodySettings {
        &self.0
    }
}

/// Change in the contact between two entities during the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityContact {
    pub kind: ContactEventKind,
    pub a: Entity,
    pub b: Entity,
    /// One of the bodies is a sensor.
    pub is_sensor: bool,
}

/// What the last fixed update did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RigidSceneStats {
    /// Entities with a live body.
    pub bodies: usize,
    /// Actors that could not be simulated: invalid settings, transform or velocity, a parent,
    /// or a body of the other solver. An actor that becomes invalid loses its body, and gets a
    /// new one once repaired.
    pub rejected: usize,
    pub step: StepStats,
    /// Why the last step did not run.
    pub fault: Option<RigidError>,
}

#[derive(Clone, Debug)]
struct Link {
    body: BodyId,
    settings: Arc<BodySettings>,
    /// Pose and velocity last written to the entity, to notice changes made by the game.
    transform: Transform,
    velocity: Option<Velocity>,
    /// The kinematic body is moving because its entity was moved.
    carried: bool,
}

/// Rigid world bound to the entities, stored as a resource.
#[derive(Clone, Debug, Default)]
pub struct RigidScene {
    world: RigidWorld,
    links: BTreeMap<Entity, Link>,
    entities: BTreeMap<BodyId, Entity>,
    contacts: Vec<EntityContact>,
    stats: RigidSceneStats,
}

impl RigidScene {
    /// Binds entities to an existing world, which may already hold bodies without entities.
    pub fn new(world: RigidWorld) -> Self {
        Self {
            world,
            ..Self::default()
        }
    }

    pub fn world(&self) -> &RigidWorld {
        &self.world
    }

    /// Direct access, to add constraints, forces, vehicles or bodies without entities.
    pub fn world_mut(&mut self) -> &mut RigidWorld {
        &mut self.world
    }

    /// Body of an entity, available after the fixed update that follows its creation.
    pub fn body_of(&self, entity: Entity) -> Option<BodyId> {
        self.links.get(&entity).map(|link| link.body)
    }

    pub fn entity_of(&self, body: BodyId) -> Option<Entity> {
        self.entities.get(&body).copied()
    }

    /// Contact changes of the last step between bodies that both belong to entities. A
    /// contact ended by the removal of an entity is still reported once.
    pub fn contacts(&self) -> &[EntityContact] {
        &self.contacts
    }

    pub fn stats(&self) -> RigidSceneStats {
        self.stats
    }

    fn unlink(&mut self, entity: Entity) {
        if let Some(link) = self.links.remove(&entity) {
            self.world.remove_body(link.body);
        }
    }

    /// Creates the body of `entity` or brings it to the state the game asked for.
    fn pull(
        &mut self,
        entity: Entity,
        settings: &Arc<BodySettings>,
        transform: Transform,
        velocity: Option<Velocity>,
        dt: f32,
    ) -> Result<(), RigidError> {
        if !transform.is_valid() || velocity.is_some_and(|v| !v.0.is_finite()) {
            return Err(RigidError::InvalidTransform);
        }
        let current = self.links.get(&entity).is_some_and(|l| {
            Arc::ptr_eq(&l.settings, settings) && self.world.body(l.body).is_some()
        });
        if !current {
            self.unlink(entity);
            let mut wanted = BodySettings::clone(settings);
            wanted.position = transform.translation;
            wanted.rotation = transform.rotation;
            if let Some(v) = velocity {
                wanted.linear_velocity = v.0;
            }
            let body = self.world.add_body(wanted)?;
            self.entities.insert(body, entity);
            self.links.insert(
                entity,
                Link {
                    body,
                    settings: Arc::clone(settings),
                    transform,
                    velocity,
                    carried: false,
                },
            );
            return Ok(());
        }
        let Some(link) = self.links.get_mut(&entity) else {
            return Ok(());
        };
        let moved = transform.translation != link.transform.translation
            || transform.rotation != link.transform.rotation;
        let (position, rotation) = (transform.translation, transform.rotation);
        if settings.motion_type == MotionType::Kinematic {
            if moved {
                self.world
                    .move_kinematic(link.body, position, rotation, dt)?;
                link.carried = true;
            } else if link.carried {
                self.world
                    .set_linear_velocity(link.body, extrem_math::Vec3::ZERO)?;
                self.world
                    .set_angular_velocity(link.body, extrem_math::Vec3::ZERO)?;
                link.carried = false;
            }
        } else if moved {
            self.world.set_transform(link.body, position, rotation)?;
        }
        if let Some(v) = velocity {
            if !link.carried && link.velocity.is_none_or(|known| known != v) {
                self.world.set_linear_velocity(link.body, v.0)?;
            }
        }
        link.transform = transform;
        link.velocity = velocity;
        Ok(())
    }

    /// Writes simulated poses and velocities back to the entities.
    fn push(&mut self, world: &mut World) {
        for (&entity, link) in &mut self.links {
            let Some(body) = self.world.body(link.body) else {
                continue;
            };
            if body.motion_type() == MotionType::Static {
                continue;
            }
            if let Some(t) = world.get_mut::<Transform>(entity) {
                t.translation = body.position();
                t.rotation = body.rotation();
                link.transform = *t;
            }
            if let Some(v) = world.get_mut::<Velocity>(entity) {
                *v = Velocity(body.linear_velocity());
                link.velocity = Some(*v);
            }
        }
    }

    fn update(&mut self, world: &mut World, dt: f32) {
        self.contacts.clear();
        self.stats = RigidSceneStats::default();
        if !dt.is_finite() || dt <= 0.0 {
            self.stats.fault = Some(RigidError::InvalidTimeStep);
            return;
        }
        if let Some(gravity) = world.get_resource::<Gravity>() {
            let mut settings = *self.world.settings();
            if settings.gravity != gravity.0 {
                settings.gravity = gravity.0;
                if let Err(error) = self.world.set_settings(settings) {
                    self.stats.fault = Some(error);
                    return;
                }
            }
        }

        let gone: Vec<Entity> = self
            .links
            .keys()
            .copied()
            .filter(|&e| !eligible(world, e))
            .collect();
        for entity in gone {
            self.unlink(entity);
        }
        // Storage order is arbitrary: body handles must follow the entity order.
        let mut actors: Vec<(Entity, Arc<BodySettings>)> = world
            .iter::<RigidActor>()
            .map(|(entity, actor)| (entity, Arc::clone(&actor.0)))
            .collect();
        actors.sort_unstable_by_key(|(entity, _)| *entity);
        for (entity, settings) in &actors {
            let transform = world
                .get::<Transform>(*entity)
                .copied()
                .filter(|_| eligible(world, *entity));
            let velocity = world.get::<Velocity>(*entity).copied();
            let accepted =
                transform.is_some_and(|t| self.pull(*entity, settings, t, velocity, dt).is_ok());
            if !accepted {
                // Its body, if it had one, must not go on without it.
                self.unlink(*entity);
                self.stats.rejected += 1;
            }
        }

        match self.world.step(dt) {
            Ok(step) => self.stats.step = step,
            Err(error) => {
                self.stats.fault = Some(error);
                return;
            }
        }
        self.push(world);
        for event in self.world.contact_events() {
            if let (Some(a), Some(b)) = (self.entity_of(event.body_a), self.entity_of(event.body_b))
            {
                self.contacts.push(EntityContact {
                    kind: event.kind,
                    a,
                    b,
                    is_sensor: event.is_sensor,
                });
            }
        }
        // Removed bodies were kept until now to name them in the events above.
        let rigid = &self.world;
        self.entities.retain(|&body, _| rigid.body(body).is_some());
        self.stats.bodies = self.links.len();
    }
}

fn eligible(world: &World, entity: Entity) -> bool {
    world.get::<RigidActor>(entity).is_some()
        && world.get::<Transform>(entity).is_some()
        && world.get::<Parent>(entity).is_none()
        && world.get::<crate::RigidBody>(entity).is_none()
}

/// Advances the [`RigidScene`] resource by one fixed step.
pub fn step_rigid_scene(world: &mut World, time: Time) {
    // Taken out while it runs, since it reads and writes the rest of the world.
    if let Some(mut scene) = world.remove_resource::<RigidScene>() {
        scene.update(world, time.fixed_delta_seconds);
        world.insert_resource(scene);
    }
}

/// Adds a [`RigidScene`] and steps it during the fixed update.
#[derive(Clone, Copy, Debug, Default)]
pub struct RigidScenePlugin {
    /// Threads used by a step, see [`RigidWorld::set_threads`]. `None` keeps one thread.
    pub threads: Option<usize>,
}

impl Plugin for RigidScenePlugin {
    fn build(&self, app: &mut App) {
        let mut scene = app
            .world
            .remove_resource::<RigidScene>()
            .unwrap_or_default();
        if let Some(threads) = self.threads {
            scene.world.set_threads(threads);
        }
        app.world.insert_resource(scene);
        app.add_systems(Stage::FixedUpdate, step_rigid_scene);
    }
}
