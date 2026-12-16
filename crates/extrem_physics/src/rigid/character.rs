//! Virtual character controller.
//!
//! A [`Character`] is not a body of the world: it moves a convex shape with shape casts
//! (collide-and-slide), climbs steps, refuses slopes steeper than its limit, rides moving
//! platforms and pushes dynamic bodies with impulses. Call [`Character::update`] once per
//! frame, before [`RigidWorld::step`], after setting the desired velocity.

use extrem_math::{Quat, Vec3};

use super::shape::Placed;
use super::{Body, BodyId, MotionType, RigidError, RigidWorld, Shape};

/// Configuration of a [`Character`].
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterSettings {
    /// Convex shape of the character, usually a capsule standing on its origin's axis.
    pub shape: Shape,
    /// Unit up direction.
    pub up: Vec3,
    /// Steepest walkable slope, in radians from horizontal.
    pub max_slope: f32,
    /// Highest step climbed without jumping.
    pub step_height: f32,
    /// Gap kept between the shape and the surfaces it touches.
    pub skin: f32,
    /// Distance below the shape searched for ground.
    pub ground_probe: f32,
    /// Collision layers the character collides with.
    pub layer_mask: u32,
    /// Mass used to push dynamic bodies.
    pub mass: f32,
    /// Largest force applied to a dynamic body that is pushed.
    pub max_push_force: f32,
    /// Collide-and-slide iterations per update.
    pub max_iterations: u32,
}

impl CharacterSettings {
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            up: Vec3::Y,
            max_slope: 50.0_f32.to_radians(),
            step_height: 0.3,
            skin: 0.02,
            ground_probe: 0.1,
            layer_mask: u32::MAX,
            mass: 80.0,
            max_push_force: 200.0,
            max_iterations: 5,
        }
    }

    fn validate(&self) -> Result<(), RigidError> {
        self.shape.validate()?;
        let finite = [
            self.max_slope,
            self.step_height,
            self.skin,
            self.ground_probe,
            self.mass,
            self.max_push_force,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !self.shape.is_convex()
            || !finite
            || !self.up.is_finite()
            || (self.up.length() - 1.0).abs() > 1.0e-3
            || !(0.0..std::f32::consts::FRAC_PI_2).contains(&self.max_slope)
            || self.step_height < 0.0
            || self.skin <= 0.0
            || self.ground_probe < 0.0
            || self.mass <= 0.0
            || self.max_push_force < 0.0
            || self.max_iterations == 0
        {
            return Err(RigidError::InvalidSettings);
        }
        Ok(())
    }
}

/// What the character stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundState {
    /// On a walkable surface.
    OnGround,
    /// Touching a surface steeper than the slope limit: the character slides down.
    OnSteepGround,
    /// Nothing below within the probe distance.
    InAir,
}

/// Ground found below the character after an update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundInfo {
    pub state: GroundState,
    /// Surface normal, `up` when in the air.
    pub normal: Vec3,
    /// Contact point on the ground.
    pub point: Vec3,
    pub body: Option<BodyId>,
    /// Velocity of the ground at the contact point.
    pub velocity: Vec3,
}

impl GroundInfo {
    fn air(up: Vec3) -> Self {
        Self {
            state: GroundState::InAir,
            normal: up,
            point: Vec3::ZERO,
            body: None,
            velocity: Vec3::ZERO,
        }
    }
}

/// Kinematic character moved by shape casts.
#[derive(Clone, Debug)]
pub struct Character {
    settings: CharacterSettings,
    position: Vec3,
    rotation: Quat,
    velocity: Vec3,
    ground: GroundInfo,
}

struct Hit {
    body: BodyId,
    fraction: f32,
    point: Vec3,
    normal: Vec3,
}

impl Character {
    pub fn new(settings: CharacterSettings, position: Vec3) -> Result<Self, RigidError> {
        settings.validate()?;
        if !position.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let up = settings.up;
        Ok(Self {
            settings,
            position,
            rotation: Quat::IDENTITY,
            velocity: Vec3::ZERO,
            ground: GroundInfo::air(up),
        })
    }

    pub fn settings(&self) -> &CharacterSettings {
        &self.settings
    }

    pub fn position(&self) -> Vec3 {
        self.position
    }

    /// Teleports the character; the ground is searched again at the next update.
    pub fn set_position(&mut self, position: Vec3) -> Result<(), RigidError> {
        if !position.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        self.position = position;
        self.ground = GroundInfo::air(self.settings.up);
        Ok(())
    }

    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    /// Orientation of the shape. Only rotations about `up` keep a capsule upright.
    pub fn set_rotation(&mut self, rotation: Quat) -> Result<(), RigidError> {
        if !rotation.is_finite() || rotation.length() < 1.0e-6 {
            return Err(RigidError::InvalidTransform);
        }
        self.rotation = rotation.normalized();
        Ok(())
    }

    /// Velocity relative to the ground the character stands on.
    pub fn velocity(&self) -> Vec3 {
        self.velocity
    }

    pub fn set_velocity(&mut self, velocity: Vec3) -> Result<(), RigidError> {
        if !velocity.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        self.velocity = velocity;
        Ok(())
    }

    pub fn ground(&self) -> &GroundInfo {
        &self.ground
    }

    pub fn is_on_ground(&self) -> bool {
        self.ground.state == GroundState::OnGround
    }

    /// Moves the character by its velocity (plus the ground's) over `dt`, applying the
    /// world's gravity while it is not on walkable ground.
    pub fn update(&mut self, world: &mut RigidWorld, dt: f32) -> Result<(), RigidError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        let up = self.settings.up;
        let was_on_ground = self.is_on_ground();
        if !was_on_ground {
            self.velocity += world.settings().gravity * dt;
        }
        let ground_velocity = self.ground_velocity(world);
        self.depenetrate(world)?;

        let displacement = (self.velocity + ground_velocity) * dt;
        let mut pushes = Vec::new();
        self.slide(world, displacement, was_on_ground, dt, &mut pushes)?;
        for (body, impulse, point) in pushes {
            world.add_impulse_at(body, impulse, point)?;
        }

        let probe = if was_on_ground && self.velocity.dot(up) <= 1.0e-4 {
            self.settings.ground_probe.max(self.settings.step_height)
        } else {
            self.settings.ground_probe
        };
        self.find_ground(world, probe, was_on_ground)?;
        if self.ground.state == GroundState::OnGround {
            let vertical = self.velocity.dot(up);
            if vertical < 0.0 {
                self.velocity -= up * vertical;
            }
        }
        Ok(())
    }

    fn accepts(&self, body: &Body) -> bool {
        !body.is_sensor() && body.layer().bit() & self.settings.layer_mask != 0
    }

    fn cast(
        &self,
        world: &RigidWorld,
        from: Vec3,
        motion: Vec3,
    ) -> Result<Option<Hit>, RigidError> {
        let hit = world.cast_shape_filtered(
            &self.settings.shape,
            from,
            self.rotation,
            motion,
            &|body| self.accepts(body),
        )?;
        Ok(hit.map(|h| Hit {
            body: h.body,
            fraction: h.fraction,
            point: h.point,
            normal: h.normal,
        }))
    }

    fn walkable(&self, normal: Vec3) -> bool {
        normal.dot(self.settings.up) >= self.settings.max_slope.cos()
    }

    fn ground_velocity(&self, world: &RigidWorld) -> Vec3 {
        if self.ground.state == GroundState::InAir {
            return Vec3::ZERO;
        }
        self.ground
            .body
            .and_then(|id| world.body(id))
            .filter(|b| b.motion_type() != MotionType::Static)
            .map_or(Vec3::ZERO, |b| {
                b.point_velocity(self.position - b.center_of_mass())
            })
    }

    /// Pushes the shape out of anything it overlaps.
    fn depenetrate(&mut self, world: &RigidWorld) -> Result<(), RigidError> {
        for _ in 0..4 {
            let contacts = world.collide_shape(
                &self.settings.shape,
                self.position,
                self.rotation,
                &|body| self.accepts(body),
            )?;
            let deepest = contacts
                .iter()
                .copied()
                .max_by(|a, b| a.depth.total_cmp(&b.depth));
            match deepest {
                Some(c) => self.position += c.normal * (c.depth + self.settings.skin * 0.5),
                None => break,
            }
        }
        Ok(())
    }

    fn slide(
        &mut self,
        world: &RigidWorld,
        displacement: Vec3,
        was_on_ground: bool,
        dt: f32,
        pushes: &mut Vec<(BodyId, Vec3, Vec3)>,
    ) -> Result<(), RigidError> {
        let up = self.settings.up;
        let skin = self.settings.skin;
        let mut remaining = displacement;
        let mut previous: Option<Vec3> = None;
        let mut stepped = false;
        for _ in 0..self.settings.max_iterations {
            let length = remaining.length();
            if length < 1.0e-6 {
                break;
            }
            let Some(hit) = self.cast(world, self.position, remaining)? else {
                self.position += remaining;
                break;
            };
            let dir = remaining / length;
            if hit.fraction <= 0.0 && remaining.dot(hit.normal) >= 0.0 {
                self.position += remaining;
                break;
            }
            let travel = (length * hit.fraction - skin).max(0.0);
            self.position += dir * travel;
            let mut left = remaining - dir * travel;

            if let Some(body) = world.body(hit.body) {
                if body.motion_type() == MotionType::Dynamic {
                    let into = -self.velocity.dot(hit.normal);
                    if into > 0.0 {
                        let limit = self.settings.max_push_force * dt;
                        let magnitude = (into * self.settings.mass).min(limit);
                        pushes.push((hit.body, hit.normal * -magnitude, hit.point));
                    }
                }
            }

            let mut normal = hit.normal;
            if !self.walkable(normal) {
                let horizontal = left - up * left.dot(up);
                if was_on_ground && !stepped && self.settings.step_height > 0.0 {
                    if let Some(position) = self.try_step(world, horizontal)? {
                        self.position = position;
                        stepped = true;
                        remaining = up * left.dot(up).min(0.0);
                        previous = None;
                        continue;
                    }
                }
                // Steep surfaces act as walls: sliding along them never lifts the character.
                let projected = left - normal * left.dot(normal).min(0.0);
                let flat = normal - up * normal.dot(up);
                if projected.dot(up) > 1.0e-6 && left.dot(up) <= 0.0 && flat.length() > 1.0e-4 {
                    normal = flat.normalized();
                }
            }

            left = left - normal * left.dot(normal).min(0.0);
            if let Some(prev) = previous {
                if left.dot(prev) < 0.0 {
                    let crease = prev.cross(normal).normalized();
                    left = crease * left.dot(crease);
                }
            }
            if self.walkable(normal) {
                let vertical = self.velocity.dot(up);
                if vertical < 0.0 {
                    self.velocity -= up * vertical;
                }
            } else {
                let into = self.velocity.dot(normal);
                if into < 0.0 {
                    self.velocity -= normal * into;
                }
            }
            previous = Some(normal);
            remaining = left;
        }
        Ok(())
    }

    /// Climbs a step: up by the step height, along the horizontal motion, then down onto
    /// walkable ground.
    fn try_step(&self, world: &RigidWorld, horizontal: Vec3) -> Result<Option<Vec3>, RigidError> {
        let up = self.settings.up;
        let skin = self.settings.skin;
        let length = horizontal.length();
        if length < 1.0e-4 {
            return Ok(None);
        }
        let rise = up * self.settings.step_height;
        let lifted = match self.cast(world, self.position, rise)? {
            Some(hit) => {
                self.position + up * (self.settings.step_height * hit.fraction - skin).max(0.0)
            }
            None => self.position + rise,
        };
        let height = (lifted - self.position).dot(up);
        if height <= skin {
            return Ok(None);
        }
        // Step a little further than the motion so that the edge is cleared.
        let forward = horizontal / length * (length.max(skin * 2.0));
        let moved = match self.cast(world, lifted, forward)? {
            Some(hit) => {
                let travel = (forward.length() * hit.fraction - skin).max(0.0);
                lifted + forward / forward.length() * travel
            }
            None => lifted + forward,
        };
        if (moved - lifted).length() < skin {
            return Ok(None);
        }
        let drop = up * -(height + skin);
        let Some(hit) = self.cast(world, moved, drop)? else {
            return Ok(None);
        };
        let foot = self.position - up * self.foot_depth();
        if !self.walkable(hit.normal)
            || (hit.point - foot).dot(up) > self.settings.step_height + skin
        {
            return Ok(None);
        }
        let landed = moved + drop * hit.fraction + up * skin;
        if (landed - self.position).dot(up) <= skin * 0.5 {
            return Ok(None);
        }
        Ok(Some(landed))
    }

    /// Distance from the origin down to the lowest point of the shape.
    fn foot_depth(&self) -> f32 {
        let up = self.settings.up;
        let placed = Placed::new(&self.settings.shape, Vec3::ZERO, self.rotation);
        -placed.support(up * -1.0).dot(up)
    }

    /// Normal of the surface under a contact. A rounded shape touching an edge reports a
    /// tilted contact normal; the face beside the edge, away from the character, is the
    /// one it stands on.
    fn surface_normal(&self, world: &RigidWorld, hit: &Hit) -> Vec3 {
        let up = self.settings.up;
        if self.walkable(hit.normal) {
            return hit.normal;
        }
        let offset = hit.point - self.position;
        let outward = (offset - up * offset.dot(up)).normalized();
        let origin = hit.point + outward * 0.01 + up * 0.05;
        match world.cast_ray(origin, up * -1.0, 0.1, self.settings.layer_mask) {
            Some(ray)
                if ray.body == hit.body
                    && ray.distance > 1.0e-3
                    && (ray.point - hit.point).length() < 0.1
                    && self.walkable(ray.normal) =>
            {
                ray.normal
            }
            _ => hit.normal,
        }
    }

    fn find_ground(
        &mut self,
        world: &RigidWorld,
        probe: f32,
        was_on_ground: bool,
    ) -> Result<(), RigidError> {
        let up = self.settings.up;
        let skin = self.settings.skin;
        let distance = probe + skin * 2.0;
        let Some(hit) = self.cast(world, self.position, up * -distance)? else {
            self.ground = GroundInfo::air(up);
            return Ok(());
        };
        let gap = distance * hit.fraction;
        let normal = self.surface_normal(world, &hit);
        let walkable = self.walkable(normal);
        // Without snapping, a character is only grounded when it touches the surface.
        let snap = walkable && was_on_ground && self.velocity.dot(up) <= 1.0e-4;
        if !snap && gap > skin * 2.0 + 1.0e-3 {
            self.ground = GroundInfo::air(up);
            return Ok(());
        }
        if snap {
            self.position -= up * (gap - skin).max(0.0);
        }
        let velocity = world
            .body(hit.body)
            .filter(|b| b.motion_type() != MotionType::Static)
            .map_or(Vec3::ZERO, |b| {
                b.point_velocity(hit.point - b.center_of_mass())
            });
        self.ground = GroundInfo {
            state: if walkable {
                GroundState::OnGround
            } else {
                GroundState::OnSteepGround
            },
            normal,
            point: hit.point,
            body: Some(hit.body),
            velocity,
        };
        Ok(())
    }
}
