//! Physical presence of characters driven by a crowd.
//!
//! [`NpcBodies`] sits between [`NpcMovers`], which decides where characters go, and a
//! [`RigidWorld`]. The navigation mesh already accounts for fixed geometry, so only
//! moving bodies are considered here: they stop a character, who pushes the light ones
//! and walks around the others. A hard hit turns the character into a ragdoll. Once
//! it has come to rest they get up, following [`GetUp`], and return to the crowd.
//!
//! Each fixed step, call [`NpcMovers::update`], [`NpcBodies::update`], then
//! [`RigidWorld::step`].

use crate::get_up::{GetUp, Rise};
use crate::navigation::{NpcMoveError, NpcMovers};
use extrem_math::{Quat, Vec3};
use extrem_nav::{AgentParams, MoveState};
use extrem_physics::rigid::{
    Body, BodyId, BodySettings, CollisionLayer, MotionType, Ragdoll, RagdollSettings, RigidError,
    RigidWorld, Shape,
};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// Gap kept between a character and the bodies they touch.
const SKIN: f32 = 0.02;
/// A hit is felt from this distance, so that it is seen before it is resolved.
const REACH: f32 = 0.12;
const SLIDES: usize = 4;
/// Below this share of the wanted progress a character counts as blocked.
const PROGRESS: f32 = 0.3;
/// Seconds blocked before walking around, and spent doing so on each side.
const PATIENCE: f32 = 0.4;
const DETOUR: f32 = 1.5;
/// Speed under which a fallen character is at rest.
const REST_SPEED: f32 = 0.4;
/// Seconds between two attempts to stand up.
const RETRY: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NpcPhysicsSettings {
    /// Layer of standing characters. Bodies that must not be stopped by them, such as
    /// vehicles, should not collide with it; their hits are felt all the same.
    pub layer: CollisionLayer,
    /// Layers that stop a character. Its own layer is always left out.
    pub mask: u32,
    /// Mass of a character, in kilograms.
    pub mass: f32,
    /// Largest force put into pushing a body, in newtons.
    pub push_force: f32,
    /// Speed of a hit, in metres per second, that knocks a character down.
    pub knock_speed: f32,
    /// Lightest body able to knock a character down, in kilograms.
    pub knock_mass: f32,
    /// Shortest time spent on the ground, in seconds.
    pub down_time: f32,
    /// Time taken to get up, in seconds.
    pub rise_time: f32,
}

impl Default for NpcPhysicsSettings {
    fn default() -> Self {
        Self {
            layer: CollisionLayer(3),
            mask: u32::MAX,
            mass: 70.,
            push_force: 400.,
            knock_speed: 2.5,
            knock_mass: 5.,
            down_time: 3.,
            rise_time: 2.6,
        }
    }
}

impl NpcPhysicsSettings {
    fn is_valid(&self) -> bool {
        let positive = [self.mass, self.knock_speed]
            .iter()
            .all(|v| v.is_finite() && *v > 0.);
        let non_negative = [
            self.push_force,
            self.knock_mass,
            self.down_time,
            self.rise_time,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.);
        positive && non_negative
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NpcPhysicsError {
    /// Settings, height or position out of range.
    Invalid,
    /// The actor was never added, or was removed.
    UnknownActor,
    /// The actor already has a body.
    DuplicateActor,
    Rigid(RigidError),
    Move(NpcMoveError),
}

impl fmt::Display for NpcPhysicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("character settings out of range"),
            Self::UnknownActor => f.write_str("unknown actor"),
            Self::DuplicateActor => f.write_str("actor already has a body"),
            Self::Rigid(error) => write!(f, "physics: {error}"),
            Self::Move(error) => write!(f, "movement: {error}"),
        }
    }
}

impl std::error::Error for NpcPhysicsError {}

impl From<RigidError> for NpcPhysicsError {
    fn from(error: RigidError) -> Self {
        Self::Rigid(error)
    }
}

impl From<NpcMoveError> for NpcPhysicsError {
    fn from(error: NpcMoveError) -> Self {
        Self::Move(error)
    }
}

/// Change of posture during the last update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcPosture {
    Fell,
    /// Standing again, and back in the crowd.
    Rose,
}

#[derive(Clone, Debug)]
enum State {
    Standing {
        blocked: f32,
        /// Time left walking around an obstacle.
        detour: f32,
        /// Side taken, 1 or -1.
        side: f32,
    },
    Down {
        ragdoll: Ragdoll,
        time: f32,
    },
    Rising {
        rise: Rise,
        time: f32,
    },
}

const STANDING: State = State::Standing {
    blocked: 0.,
    detour: 0.,
    side: 1.,
};

#[derive(Clone, Debug)]
struct NpcBody {
    /// Capsule from above low obstacles to the head.
    shape: Shape,
    /// The same, reaching a little further, to feel hits.
    feeler: Shape,
    /// Height of the capsule's centre above the feet.
    lift: f32,
    proxy: BodyId,
    fall: Arc<RagdollSettings>,
    get_up: Arc<GetUp>,
    params: AgentParams,
    feet: Vec3,
    yaw: f32,
    velocity: Vec3,
    state: State,
}

/// Bodies of the characters of a crowd.
#[derive(Clone, Debug)]
pub struct NpcBodies<Actor> {
    settings: NpcPhysicsSettings,
    bodies: BTreeMap<Actor, NpcBody>,
    changes: Vec<(Actor, NpcPosture)>,
}

fn vec(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn xyz(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}

impl<Actor: Copy + Ord> NpcBodies<Actor> {
    pub fn new(settings: NpcPhysicsSettings) -> Result<Self, NpcPhysicsError> {
        if !settings.is_valid() {
            return Err(NpcPhysicsError::Invalid);
        }
        Ok(Self {
            settings,
            bodies: BTreeMap::new(),
            changes: Vec::new(),
        })
    }

    /// Gives a body to an actor of `movers`. `height` is the size of the character and
    /// `fall` the ragdoll, standing on its origin and facing +Z, that replaces them when
    /// they are knocked down, and `get_up` the way back on their feet.
    pub fn add(
        &mut self,
        world: &mut RigidWorld,
        movers: &NpcMovers<'_, Actor>,
        actor: Actor,
        height: f32,
        fall: Arc<RagdollSettings>,
        get_up: Arc<GetUp>,
    ) -> Result<(), NpcPhysicsError> {
        if self.bodies.contains_key(&actor) {
            return Err(NpcPhysicsError::DuplicateActor);
        }
        if !height.is_finite() || height <= 0. {
            return Err(NpcPhysicsError::Invalid);
        }
        let agent = movers
            .agent(actor)
            .and_then(|id| movers.crowd().agent(id))
            .ok_or(NpcPhysicsError::UnknownActor)?;
        let feet = vec(agent.position());
        // Low things are stepped over.
        let clearance = (0.2 * height).min(0.3);
        let radius = (0.2 * height).min(0.25);
        let half = 0.5 * (height - clearance) - radius;
        let shape = Shape::capsule(half, radius)?;
        let feeler = Shape::capsule(half, radius + REACH)?;
        let lift = 0.5 * (height + clearance);
        let proxy = world.add_body(
            BodySettings::kinematic(shape.clone())
                .with_position(feet + Vec3::Y * lift)
                .with_layer(self.settings.layer),
        )?;
        let body = NpcBody {
            shape,
            feeler,
            lift,
            proxy,
            fall,
            get_up,
            params: agent.params().clone(),
            feet,
            yaw: 0.,
            velocity: Vec3::ZERO,
            state: STANDING,
        };
        self.bodies.insert(actor, body);
        Ok(())
    }

    /// Takes the body away. An actor who is down is not returned to the crowd.
    pub fn remove(&mut self, world: &mut RigidWorld, actor: Actor) -> Result<(), NpcPhysicsError> {
        let body = self
            .bodies
            .remove(&actor)
            .ok_or(NpcPhysicsError::UnknownActor)?;
        match body.state {
            State::Standing { .. } | State::Rising { .. } => {
                world.remove_body(body.proxy);
            }
            State::Down { ragdoll, .. } => ragdoll.remove(world),
        }
        Ok(())
    }

    /// Point under the character: their feet, or their pelvis when they are down.
    pub fn position(&self, actor: Actor) -> Option<Vec3> {
        self.bodies.get(&actor).map(|b| b.feet)
    }

    /// Heading of a character, around +Y from +Z.
    pub fn yaw(&self, actor: Actor) -> Option<f32> {
        self.bodies.get(&actor).map(|b| b.yaw)
    }

    /// Ragdoll of a character who is down. They are not in the crowd until they stand.
    pub fn ragdoll(&self, actor: Actor) -> Option<&Ragdoll> {
        match &self.bodies.get(&actor)?.state {
            State::Down { ragdoll, .. } => Some(ragdoll),
            State::Standing { .. } | State::Rising { .. } => None,
        }
    }

    pub fn is_rising(&self, actor: Actor) -> bool {
        self.bodies
            .get(&actor)
            .is_some_and(|b| matches!(b.state, State::Rising { .. }))
    }

    /// World poses of the parts of a character who is down or getting up, in the order of
    /// their ragdoll. `None` when they stand.
    pub fn pose(
        &self,
        world: &RigidWorld,
        actor: Actor,
    ) -> Result<Option<Vec<(Vec3, Quat)>>, NpcPhysicsError> {
        let body = self
            .bodies
            .get(&actor)
            .ok_or(NpcPhysicsError::UnknownActor)?;
        Ok(match &body.state {
            State::Standing { .. } => None,
            State::Down { ragdoll, .. } => Some(ragdoll.pose(world)?),
            State::Rising { rise, time } => {
                Some(body.get_up.pose(rise, time / self.settings.rise_time))
            }
        })
    }

    /// Who fell or rose during the last update, in actor order.
    pub fn changes(&self) -> &[(Actor, NpcPosture)] {
        &self.changes
    }

    /// Knocks a character down, thrown at `velocity`. Does nothing if they are down.
    pub fn knock_down(
        &mut self,
        world: &mut RigidWorld,
        movers: &mut NpcMovers<'_, Actor>,
        actor: Actor,
        velocity: Vec3,
    ) -> Result<(), NpcPhysicsError> {
        let body = self
            .bodies
            .get_mut(&actor)
            .ok_or(NpcPhysicsError::UnknownActor)?;
        if matches!(body.state, State::Down { .. }) {
            return Ok(());
        }
        if !velocity.is_finite() {
            return Err(NpcPhysicsError::Invalid);
        }
        let ragdoll = Ragdoll::spawn(
            world,
            &body.fall,
            body.feet + Vec3::Y * SKIN,
            Quat::from_axis_angle(Vec3::Y, body.yaw),
        )?;
        let rising = match &body.state {
            State::Rising { rise, time } => {
                Some(body.get_up.pose(rise, time / self.settings.rise_time))
            }
            _ => None,
        };
        if let Some(pose) = &rising {
            // Fall back from the pose they had reached.
            for (&id, &(position, rotation)) in ragdoll.bodies().iter().zip(pose) {
                world.set_transform(id, position, rotation)?;
            }
        }
        for &id in ragdoll.bodies() {
            world.set_linear_velocity(id, velocity)?;
        }
        world.remove_body(body.proxy);
        body.state = State::Down { ragdoll, time: 0. };
        if rising.is_none() {
            movers.remove(actor)?;
        }
        self.changes.push((actor, NpcPosture::Fell));
        Ok(())
    }

    /// Corrects the crowd's last move against the moving bodies of `world`, pushes them,
    /// and handles falls and recoveries.
    pub fn update(
        &mut self,
        world: &mut RigidWorld,
        movers: &mut NpcMovers<'_, Actor>,
        dt: f32,
    ) -> Result<(), NpcPhysicsError> {
        if !dt.is_finite() || dt <= 0. {
            return Err(NpcPhysicsError::Rigid(RigidError::InvalidTimeStep));
        }
        self.changes.clear();
        let mut hits = Vec::new();
        for (&actor, body) in &mut self.bodies {
            if matches!(body.state, State::Down { .. }) {
                body.recover(world, movers, actor, &self.settings, dt)?;
                continue;
            }
            if let Some(velocity) = body.struck(world, &self.settings)? {
                hits.push((actor, velocity));
                continue;
            }
            if matches!(body.state, State::Rising { .. }) {
                if body.rise(movers, actor, &self.settings, dt)? {
                    self.changes.push((actor, NpcPosture::Rose));
                }
                continue;
            }
            body.walk(world, movers, actor, &self.settings, dt)?;
        }
        for (actor, velocity) in hits {
            self.knock_down(world, movers, actor, velocity)?;
        }
        self.changes.sort_unstable_by_key(|(actor, _)| *actor);
        Ok(())
    }
}

impl NpcBody {
    fn stops(&self, body: &Body, settings: &NpcPhysicsSettings) -> bool {
        body.motion_type() != MotionType::Static
            && !body.is_sensor()
            && body.layer() != settings.layer
            && body.layer().bit() & settings.mask != 0
    }

    fn centre(&self) -> Vec3 {
        self.feet + Vec3::Y * self.lift
    }

    /// Velocity given to the character by the hardest hit, if one is hard enough.
    fn struck(
        &self,
        world: &RigidWorld,
        settings: &NpcPhysicsSettings,
    ) -> Result<Option<Vec3>, RigidError> {
        let touching =
            world.collide_shape(&self.feeler, self.centre(), Quat::IDENTITY, &|body| {
                body.motion_type() == MotionType::Dynamic
                    && !body.is_sleeping()
                    && self.stops(body, settings)
            })?;
        let mut hardest: Option<(f32, Vec3)> = None;
        for contact in touching {
            let Some(body) = world.body(contact.body) else {
                continue;
            };
            let mass = body.mass_properties().mass;
            let velocity = body.point_velocity(contact.point - body.center_of_mass());
            let speed = (velocity - self.velocity).dot(contact.normal);
            // What the character is pushing moves away and does not count.
            let into = velocity.dot(contact.normal);
            if mass >= settings.knock_mass
                && speed >= settings.knock_speed
                && into >= 0.5 * settings.knock_speed
                && hardest.is_none_or(|(s, _)| speed > s)
            {
                let share = mass / (mass + settings.mass);
                hardest = Some((speed, self.velocity + (velocity - self.velocity) * share));
            }
        }
        Ok(hardest.map(|(_, velocity)| velocity))
    }

    fn walk<Actor: Copy + Ord>(
        &mut self,
        world: &mut RigidWorld,
        movers: &mut NpcMovers<'_, Actor>,
        actor: Actor,
        settings: &NpcPhysicsSettings,
        dt: f32,
    ) -> Result<(), NpcPhysicsError> {
        let agent = movers
            .agent(actor)
            .and_then(|id| movers.crowd().agent(id))
            .ok_or(NpcPhysicsError::UnknownActor)?;
        let wanted = vec(agent.position());
        let crossing = agent.state() == MoveState::OffMesh;
        let start = self.feet;
        if crossing {
            // Jumps and ladders follow their link.
            self.feet = wanted;
        } else {
            let step = flat(wanted - start);
            let motion = self.around(step, dt);
            // The mesh gives the height.
            self.feet.y = wanted.y;
            self.slide(world, motion, settings, dt)?;
            self.give_way(world, settings)?;
            self.feet = vec(movers.displace(actor, xyz(self.feet))?);
            self.judge(step, flat(self.feet - start), dt);
        }
        let moved = flat(self.feet - start);
        self.velocity = moved * (1. / dt);
        if self.velocity.length() > 0.2 {
            self.yaw = moved.x.atan2(moved.z);
        }
        world.move_kinematic(self.proxy, self.centre(), Quat::IDENTITY, dt)?;
        Ok(())
    }

    /// The step to try: the wanted one, or mostly sideways during a detour.
    fn around(&mut self, step: Vec3, dt: f32) -> Vec3 {
        let State::Standing { detour, side, .. } = &mut self.state else {
            return step;
        };
        if *detour <= 0. {
            return step;
        }
        *detour -= dt;
        let across = Vec3::Y.cross(step) * *side;
        across * 0.95 + step * 0.3
    }

    /// Notices a character who does not get where they want.
    fn judge(&mut self, step: Vec3, moved: Vec3, dt: f32) {
        let State::Standing {
            blocked,
            detour,
            side,
        } = &mut self.state
        else {
            return;
        };
        let length = step.length();
        if length < 0.1 * dt {
            *blocked = 0.;
        } else if moved.dot(step) / length < PROGRESS * length {
            *blocked += dt;
        } else {
            // The way is open again.
            *blocked = (*blocked - 2. * dt).max(0.);
        }
        if *blocked > PATIENCE && *detour <= 0. {
            *blocked = 0.;
            *detour = DETOUR;
            *side = -*side;
        }
    }

    /// Moves by `motion` along the bodies in the way, pushing them.
    fn slide(
        &mut self,
        world: &mut RigidWorld,
        motion: Vec3,
        settings: &NpcPhysicsSettings,
        dt: f32,
    ) -> Result<(), RigidError> {
        let mut left = motion;
        for _ in 0..SLIDES {
            let length = left.length();
            if length < 1e-6 {
                break;
            }
            let direction = left * (1. / length);
            // Look a skin ahead, to stop at that distance.
            let hit = world.cast_shape_filtered(
                &self.shape,
                self.centre(),
                Quat::IDENTITY,
                direction * (length + SKIN),
                &|body| self.stops(body, settings),
            )?;
            let Some(hit) = hit else {
                self.feet += left;
                break;
            };
            let normal = flat(hit.normal);
            if normal.length() < 1e-3 || direction.dot(normal) >= 0. {
                // Overhead or behind: not an obstacle.
                self.feet += left;
                break;
            }
            let normal = normal.normalized();
            let travel = ((length + SKIN) * hit.fraction - SKIN).clamp(0., length);
            self.feet += direction * travel;
            left -= direction * travel;
            if let Some(body) = world.body(hit.body) {
                // A person leans on things at about their own pace, no faster.
                let pace = length / dt;
                let slower = pace + body.linear_velocity().dot(normal) > 0.;
                if body.motion_type() == MotionType::Dynamic && slower {
                    let impulse = normal * (-settings.push_force * dt * -direction.dot(normal));
                    let point = body.center_of_mass();
                    world.add_impulse_at(hit.body, impulse, point)?;
                }
            }
            left -= normal * left.dot(normal).min(0.);
        }
        Ok(())
    }

    /// Steps back from bodies that moved into the character.
    fn give_way(
        &mut self,
        world: &RigidWorld,
        settings: &NpcPhysicsSettings,
    ) -> Result<(), RigidError> {
        for _ in 0..SLIDES {
            let deepest = world
                .collide_shape(&self.shape, self.centre(), Quat::IDENTITY, &|body| {
                    self.stops(body, settings)
                })?
                .into_iter()
                .filter(|c| flat(c.normal).length() > 0.1)
                .max_by(|a, b| a.depth.total_cmp(&b.depth));
            let Some(contact) = deepest else { break };
            self.feet += flat(contact.normal).normalized() * (contact.depth + 0.5 * SKIN);
        }
        Ok(())
    }

    /// First free place among `wanted` and those around the character, within reach on the mesh, where they do
    /// not stand inside another body. Leaves their agent there.
    fn standing_place<Actor: Copy + Ord>(
        &self,
        world: &RigidWorld,
        movers: &mut NpcMovers<'_, Actor>,
        actor: Actor,
        settings: &NpcPhysicsSettings,
        own: &[BodyId],
        wanted: Vec3,
    ) -> Result<Option<Vec3>, NpcPhysicsError> {
        let here = vec(movers
            .position(actor)
            .ok_or(NpcPhysicsError::UnknownActor)?);
        let around = [0.5, 1.].into_iter().flat_map(|distance| {
            (0..8).map(move |k| {
                let turn = std::f32::consts::FRAC_PI_4 * k as f32;
                Vec3::new(turn.sin(), 0., turn.cos()) * distance
            })
        });
        for offset in [flat(wanted - here), Vec3::ZERO].into_iter().chain(around) {
            movers.displace(actor, xyz(here))?;
            let place = vec(movers.displace(actor, xyz(here + offset))?);
            let centre = place + Vec3::Y * self.lift;
            let free = world
                .collide_shape(&self.shape, centre, Quat::IDENTITY, &|body| {
                    self.stops(body, settings) && !own.contains(&body.id())
                })?
                .is_empty();
            if free {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }

    /// Follows the ragdoll and starts getting up when it is at rest and there is room.
    fn recover<Actor: Copy + Ord>(
        &mut self,
        world: &mut RigidWorld,
        movers: &mut NpcMovers<'_, Actor>,
        actor: Actor,
        settings: &NpcPhysicsSettings,
        dt: f32,
    ) -> Result<(), NpcPhysicsError> {
        let State::Down { ragdoll, time } = &mut self.state else {
            return Ok(());
        };
        *time += dt;
        let root = *ragdoll.bodies().first().ok_or(NpcPhysicsError::Invalid)?;
        let body = world.body(root).ok_or(RigidError::UnknownBody)?;
        self.feet = body.position();
        if *time < settings.down_time || body.linear_velocity().length() > REST_SPEED {
            return Ok(());
        }
        // Off the mesh or hemmed in, wait a little: something may give them room.
        *time -= RETRY;
        let own = ragdoll.bodies().to_vec();
        let mut rise = self
            .get_up
            .begin(&ragdoll.pose(world)?)
            .ok_or(NpcPhysicsError::Invalid)?;
        if movers
            .add(actor, xyz(self.feet), self.params.clone())
            .is_err()
        {
            return Ok(());
        }
        let place = self.standing_place(world, movers, actor, settings, &own, rise.place())?;
        // They only join the crowd again once they can walk.
        movers.remove(actor)?;
        let Some(place) = place else {
            return Ok(());
        };
        self.proxy = world.add_body(
            BodySettings::kinematic(self.shape.clone())
                .with_position(place + Vec3::Y * self.lift)
                .with_layer(settings.layer),
        )?;
        rise.set_place(place);
        self.yaw = rise.yaw();
        self.feet = place;
        self.velocity = Vec3::ZERO;
        let rising = State::Rising { rise, time: 0. };
        if let State::Down { ragdoll, .. } = std::mem::replace(&mut self.state, rising) {
            ragdoll.remove(world);
        }
        Ok(())
    }

    /// Goes on getting up; true once standing in the crowd.
    fn rise<Actor: Copy + Ord>(
        &mut self,
        movers: &mut NpcMovers<'_, Actor>,
        actor: Actor,
        settings: &NpcPhysicsSettings,
        dt: f32,
    ) -> Result<bool, NpcPhysicsError> {
        let State::Rising { time, .. } = &mut self.state else {
            return Ok(false);
        };
        *time += dt;
        if *time < settings.rise_time {
            return Ok(false);
        }
        // The mesh may have changed meanwhile: wait for it to be back.
        if movers
            .add(actor, xyz(self.feet), self.params.clone())
            .is_err()
        {
            return Ok(false);
        }
        self.state = STANDING;
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
