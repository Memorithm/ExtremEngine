//! Rigid bodies and their creation settings.

use super::RigidError;
use super::math::Mat3;
use super::shape::{MassProperties, Shape};
use extrem_math::{Quat, Vec3};

/// Stable handle to a body. A removed body's handle never aliases a later body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl BodyId {
    pub fn index(self) -> u32 {
        self.index
    }
}

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionType {
    /// Never moves; infinite mass.
    Static,
    /// Moved by its velocity only; pushes dynamic bodies, is not pushed back.
    Kinematic,
    /// Fully simulated.
    Dynamic,
}

/// How collisions are detected for a moving body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionQuality {
    /// Contacts are found at the poses of each step; very fast thin bodies may tunnel.
    #[default]
    Discrete,
    /// Fast moves are swept against the other bodies so the body stops at the first impact.
    LinearCast,
}

/// One of 32 collision layers. Which layers collide is set on the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollisionLayer(pub u8);

impl CollisionLayer {
    pub const COUNT: usize = 32;

    pub fn bit(self) -> u32 {
        1u32 << (self.0 as u32 % Self::COUNT as u32)
    }
}

/// Everything needed to create a body.
#[derive(Clone, Debug, PartialEq)]
pub struct BodySettings {
    pub shape: Shape,
    pub motion_type: MotionType,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    /// Density in kg/m³ used when `mass` is `None`.
    pub density: f32,
    /// Overrides the mass computed from the density; the inertia is scaled accordingly.
    pub mass: Option<f32>,
    pub friction: f32,
    pub restitution: f32,
    /// Per-second linear damping.
    pub linear_damping: f32,
    /// Per-second angular damping.
    pub angular_damping: f32,
    pub gravity_factor: f32,
    pub layer: CollisionLayer,
    pub allow_sleeping: bool,
    pub max_linear_velocity: f32,
    pub max_angular_velocity: f32,
    /// Free value for the game, returned in queries.
    pub user_data: u64,
    /// A sensor reports overlaps in the contact events but never pushes or is pushed.
    pub is_sensor: bool,
    pub motion_quality: MotionQuality,
    /// Keeps a dynamic body upright: contacts and constraints never rotate it.
    pub lock_rotation: bool,
}

impl BodySettings {
    pub fn new(shape: Shape, motion_type: MotionType) -> Self {
        Self {
            shape,
            motion_type,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            density: 1000.0,
            mass: None,
            friction: 0.2,
            restitution: 0.0,
            linear_damping: 0.05,
            angular_damping: 0.05,
            gravity_factor: 1.0,
            layer: CollisionLayer::default(),
            allow_sleeping: true,
            max_linear_velocity: 500.0,
            max_angular_velocity: 0.25 * std::f32::consts::PI * 60.0,
            user_data: 0,
            is_sensor: false,
            motion_quality: MotionQuality::Discrete,
            lock_rotation: false,
        }
    }

    pub fn dynamic(shape: Shape) -> Self {
        Self::new(shape, MotionType::Dynamic)
    }

    pub fn fixed(shape: Shape) -> Self {
        Self::new(shape, MotionType::Static)
    }

    pub fn kinematic(shape: Shape) -> Self {
        Self::new(shape, MotionType::Kinematic)
    }

    pub fn with_position(mut self, position: Vec3) -> Self {
        self.position = position;
        self
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_linear_velocity(mut self, velocity: Vec3) -> Self {
        self.linear_velocity = velocity;
        self
    }

    pub fn with_angular_velocity(mut self, velocity: Vec3) -> Self {
        self.angular_velocity = velocity;
        self
    }

    pub fn with_mass(mut self, mass: f32) -> Self {
        self.mass = Some(mass);
        self
    }

    pub fn with_friction(mut self, friction: f32) -> Self {
        self.friction = friction;
        self
    }

    pub fn with_restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution;
        self
    }

    pub fn with_layer(mut self, layer: CollisionLayer) -> Self {
        self.layer = layer;
        self
    }

    pub fn with_user_data(mut self, user_data: u64) -> Self {
        self.user_data = user_data;
        self
    }

    pub fn with_sensor(mut self, is_sensor: bool) -> Self {
        self.is_sensor = is_sensor;
        self
    }

    pub fn with_rotation_locked(mut self, locked: bool) -> Self {
        self.lock_rotation = locked;
        self
    }

    pub fn with_motion_quality(mut self, quality: MotionQuality) -> Self {
        self.motion_quality = quality;
        self
    }

    fn validate(&self) -> Result<(), RigidError> {
        self.shape.validate()?;
        let finite_vecs = [self.position, self.linear_velocity, self.angular_velocity];
        if finite_vecs.iter().any(|v| !v.is_finite())
            || !self.rotation.is_finite()
            || self.rotation.length_squared() <= 1.0e-12
        {
            return Err(RigidError::InvalidTransform);
        }
        let non_negative = [
            self.friction,
            self.restitution,
            self.linear_damping,
            self.angular_damping,
            self.max_linear_velocity,
            self.max_angular_velocity,
        ];
        if non_negative.iter().any(|v| !v.is_finite() || *v < 0.0)
            || !self.gravity_factor.is_finite()
            || self.restitution > 1.0
            || self.layer.0 as usize >= CollisionLayer::COUNT
        {
            return Err(RigidError::InvalidMaterial);
        }
        if self.motion_type == MotionType::Dynamic && !self.shape.can_be_dynamic() {
            return Err(RigidError::InvalidMass);
        }
        if self.motion_type == MotionType::Dynamic {
            let ok_density = self.density.is_finite() && self.density > 0.0;
            match self.mass {
                Some(m) if !m.is_finite() || m <= 0.0 => return Err(RigidError::InvalidMass),
                None if !ok_density => return Err(RigidError::InvalidMass),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Simulated body. Read it through the world; change it through world methods.
#[derive(Clone, Debug)]
pub struct Body {
    pub(crate) id: BodyId,
    pub(crate) shape: Shape,
    /// Kept up to date with `shape`, so that saving a state does not read terrain again.
    pub(crate) shape_fingerprint: u64,
    pub(crate) motion_type: MotionType,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) com_local: Vec3,
    pub(crate) linear_velocity: Vec3,
    pub(crate) angular_velocity: Vec3,
    pub(crate) inv_mass: f32,
    pub(crate) inv_inertia_local: Mat3,
    pub(crate) mass: MassProperties,
    pub(crate) friction: f32,
    pub(crate) restitution: f32,
    pub(crate) linear_damping: f32,
    pub(crate) angular_damping: f32,
    pub(crate) gravity_factor: f32,
    pub(crate) layer: CollisionLayer,
    pub(crate) allow_sleeping: bool,
    pub(crate) max_linear_velocity: f32,
    pub(crate) max_angular_velocity: f32,
    pub(crate) sleeping: bool,
    pub(crate) sleep_timer: f32,
    pub(crate) force: Vec3,
    pub(crate) torque: Vec3,
    pub(crate) user_data: u64,
    pub(crate) is_sensor: bool,
    pub(crate) motion_quality: MotionQuality,
}

impl Body {
    pub(crate) fn from_settings(id: BodyId, settings: BodySettings) -> Result<Self, RigidError> {
        settings.validate()?;
        let density_props = settings.shape.mass_properties(if settings.density > 0.0 {
            settings.density
        } else {
            1.0
        });
        let mass = match settings.mass {
            Some(m) => density_props.with_mass(m),
            None => density_props,
        };
        let (inv_mass, inv_inertia_local) = if settings.motion_type == MotionType::Dynamic {
            let inv = mass.inertia.inverse().ok_or(RigidError::InvalidMass)?;
            let inv = if settings.lock_rotation {
                Mat3::ZERO
            } else {
                inv
            };
            (1.0 / mass.mass, inv)
        } else {
            (0.0, Mat3::ZERO)
        };
        let is_static = settings.motion_type == MotionType::Static;
        Ok(Self {
            id,
            com_local: mass.center_of_mass,
            shape_fingerprint: super::fingerprint::of_shape(&settings.shape),
            shape: settings.shape,
            motion_type: settings.motion_type,
            position: settings.position,
            rotation: settings.rotation.normalized(),
            linear_velocity: if is_static {
                Vec3::ZERO
            } else {
                settings.linear_velocity
            },
            angular_velocity: if is_static {
                Vec3::ZERO
            } else {
                settings.angular_velocity
            },
            inv_mass,
            inv_inertia_local,
            mass,
            friction: settings.friction,
            restitution: settings.restitution,
            linear_damping: settings.linear_damping,
            angular_damping: settings.angular_damping,
            gravity_factor: settings.gravity_factor,
            layer: settings.layer,
            allow_sleeping: settings.allow_sleeping,
            max_linear_velocity: settings.max_linear_velocity,
            max_angular_velocity: settings.max_angular_velocity,
            sleeping: false,
            sleep_timer: 0.0,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            user_data: settings.user_data,
            is_sensor: settings.is_sensor,
            motion_quality: settings.motion_quality,
        })
    }

    pub fn id(&self) -> BodyId {
        self.id
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn motion_type(&self) -> MotionType {
        self.motion_type
    }

    /// Origin of the shape space in the world.
    pub fn position(&self) -> Vec3 {
        self.position
    }

    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    pub fn center_of_mass(&self) -> Vec3 {
        self.position + self.rotation.rotate_vec3(self.com_local)
    }

    pub fn linear_velocity(&self) -> Vec3 {
        self.linear_velocity
    }

    pub fn angular_velocity(&self) -> Vec3 {
        self.angular_velocity
    }

    pub fn mass_properties(&self) -> MassProperties {
        self.mass
    }

    pub fn layer(&self) -> CollisionLayer {
        self.layer
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub fn user_data(&self) -> u64 {
        self.user_data
    }

    pub fn is_sensor(&self) -> bool {
        self.is_sensor
    }

    pub fn motion_quality(&self) -> MotionQuality {
        self.motion_quality
    }

    pub(crate) fn is_dynamic(&self) -> bool {
        self.motion_type == MotionType::Dynamic
    }

    /// Whether the body takes part in this step's simulation.
    pub(crate) fn is_active(&self) -> bool {
        self.motion_type != MotionType::Static && !self.sleeping
    }

    pub(crate) fn inv_inertia_world(&self) -> Mat3 {
        if self.inv_mass == 0.0 {
            return Mat3::ZERO;
        }
        self.inv_inertia_local
            .rotated(&Mat3::from_quat(self.rotation))
    }

    /// Velocity of a world point attached to the body, `r` measured from the centre of mass.
    pub fn point_velocity(&self, r: Vec3) -> Vec3 {
        self.linear_velocity + self.angular_velocity.cross(r)
    }
}
