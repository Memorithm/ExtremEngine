//! Wheeled vehicles.
//!
//! A [`Vehicle`] drives an existing dynamic chassis body. Each wheel casts a ray along its
//! suspension, pushes the chassis with a spring and damper, and grips the ground with a
//! friction impulse limited by the suspension load. The engine feeds the driven wheels
//! through an automatic gearbox. Call [`Vehicle::update`] once per frame before
//! [`RigidWorld::step`].

use extrem_math::{Quat, Vec3};

use super::{BodyId, MotionType, RigidError, RigidWorld};

/// One wheel, in the chassis frame (forward is +Z, up is +Y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelSettings {
    /// Top of the suspension travel, relative to the chassis origin.
    pub position: Vec3,
    /// Unit direction in which the suspension extends, usually `-Y`.
    pub suspension_direction: Vec3,
    /// Shortest and longest suspension length.
    pub suspension_min: f32,
    pub suspension_max: f32,
    /// Spring stiffness (N/m) and damping (N·s/m).
    pub stiffness: f32,
    pub damping: f32,
    pub radius: f32,
    /// Moment of inertia about the axle (kg·m²).
    pub inertia: f32,
    /// Grip coefficients along and across the wheel.
    pub longitudinal_friction: f32,
    pub lateral_friction: f32,
    /// Whether the wheel turns with the steering, receives engine torque, and is held by
    /// the handbrake.
    pub steering: bool,
    pub driven: bool,
    pub handbrake: bool,
    pub max_brake_torque: f32,
    pub max_handbrake_torque: f32,
}

impl WheelSettings {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            suspension_direction: Vec3::new(0.0, -1.0, 0.0),
            suspension_min: 0.05,
            suspension_max: 0.4,
            stiffness: 40_000.0,
            damping: 4_000.0,
            radius: 0.35,
            inertia: 1.2,
            longitudinal_friction: 1.2,
            lateral_friction: 1.2,
            steering: false,
            driven: false,
            handbrake: false,
            max_brake_torque: 2_500.0,
            max_handbrake_torque: 4_000.0,
        }
    }

    pub fn steering(mut self, on: bool) -> Self {
        self.steering = on;
        self
    }

    pub fn driven(mut self, on: bool) -> Self {
        self.driven = on;
        self
    }

    pub fn handbrake(mut self, on: bool) -> Self {
        self.handbrake = on;
        self
    }

    fn validate(&self) -> Result<(), RigidError> {
        let values = [
            self.suspension_min,
            self.suspension_max,
            self.stiffness,
            self.damping,
            self.radius,
            self.inertia,
            self.longitudinal_friction,
            self.lateral_friction,
            self.max_brake_torque,
            self.max_handbrake_torque,
        ];
        if !self.position.is_finite()
            || !self.suspension_direction.is_finite()
            || (self.suspension_direction.length() - 1.0).abs() > 1.0e-3
            || values.iter().any(|v| !v.is_finite() || *v < 0.0)
            || self.suspension_max < self.suspension_min
            || self.radius <= 0.0
            || self.inertia <= 0.0
            || self.stiffness <= 0.0
        {
            return Err(RigidError::InvalidSettings);
        }
        Ok(())
    }
}

/// Engine, gearbox and steering of a [`Vehicle`].
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleSettings {
    pub wheels: Vec<WheelSettings>,
    /// Engine torque at full throttle (N·m), cut above `max_rpm`.
    pub max_engine_torque: f32,
    pub max_rpm: f32,
    /// Forward gear ratios, first gear first.
    pub gear_ratios: Vec<f32>,
    pub reverse_ratio: f32,
    pub final_drive: f32,
    /// Upshift and downshift thresholds as fractions of `max_rpm`.
    pub upshift_rpm: f32,
    pub downshift_rpm: f32,
    /// Largest steering angle of the steering wheels (radians).
    pub max_steer_angle: f32,
    /// Layers the wheels stand on.
    pub layer_mask: u32,
}

impl VehicleSettings {
    pub fn new(wheels: Vec<WheelSettings>) -> Self {
        Self {
            wheels,
            max_engine_torque: 400.0,
            max_rpm: 6_000.0,
            gear_ratios: vec![3.5, 2.2, 1.5, 1.1, 0.9],
            reverse_ratio: 3.3,
            final_drive: 3.4,
            upshift_rpm: 0.85,
            downshift_rpm: 0.35,
            max_steer_angle: 0.6,
            layer_mask: u32::MAX,
        }
    }

    /// Four wheels at the corners of a `half_width` × `half_length` rectangle, `height`
    /// below the chassis origin's level; front steering, rear drive and handbrake.
    pub fn four_wheels(half_width: f32, half_length: f32, height: f32) -> Self {
        let wheel = |x: f32, z: f32| WheelSettings::new(Vec3::new(x, height, z));
        Self::new(vec![
            wheel(-half_width, half_length).steering(true),
            wheel(half_width, half_length).steering(true),
            wheel(-half_width, -half_length)
                .driven(true)
                .handbrake(true),
            wheel(half_width, -half_length).driven(true).handbrake(true),
        ])
    }

    fn validate(&self) -> Result<(), RigidError> {
        for wheel in &self.wheels {
            wheel.validate()?;
        }
        let values = [
            self.max_engine_torque,
            self.max_rpm,
            self.reverse_ratio,
            self.final_drive,
            self.upshift_rpm,
            self.downshift_rpm,
            self.max_steer_angle,
        ];
        if self.wheels.is_empty()
            || self.gear_ratios.is_empty()
            || self.gear_ratios.iter().any(|g| !g.is_finite() || *g <= 0.0)
            || values.iter().any(|v| !v.is_finite() || *v < 0.0)
            || self.max_rpm <= 0.0
            || self.final_drive <= 0.0
            || self.reverse_ratio <= 0.0
            || self.downshift_rpm >= self.upshift_rpm
            || self.max_steer_angle >= std::f32::consts::FRAC_PI_2
        {
            return Err(RigidError::InvalidSettings);
        }
        Ok(())
    }
}

/// Driver controls, clamped when applied.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VehicleInput {
    /// `1` full throttle forward, `-1` full throttle in reverse. Asking for the opposite
    /// direction while moving brakes first.
    pub throttle: f32,
    /// `0..=1`.
    pub brake: f32,
    /// `0..=1`.
    pub handbrake: f32,
    /// `-1..=1`; positive turns towards the chassis' +X side.
    pub steering: f32,
}

/// State of one wheel after the last update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelState {
    pub in_contact: bool,
    pub contact_point: Vec3,
    pub contact_normal: Vec3,
    pub contact_body: Option<BodyId>,
    pub suspension_length: f32,
    /// Spin about the axle (rad/s) and accumulated angle, for drawing.
    pub angular_velocity: f32,
    pub rotation_angle: f32,
    pub steer_angle: f32,
    /// Load carried by the suspension (N).
    pub load: f32,
}

/// A chassis body driven by ray-cast wheels.
#[derive(Clone, Debug)]
pub struct Vehicle {
    chassis: BodyId,
    settings: VehicleSettings,
    input: VehicleInput,
    wheels: Vec<WheelState>,
    gear: i32,
    rpm: f32,
}

impl Vehicle {
    /// Drives `chassis`, which must be a dynamic body of `world`.
    pub fn new(
        world: &RigidWorld,
        chassis: BodyId,
        settings: VehicleSettings,
    ) -> Result<Self, RigidError> {
        settings.validate()?;
        let body = world.body(chassis).ok_or(RigidError::UnknownBody)?;
        if body.motion_type() != MotionType::Dynamic {
            return Err(RigidError::WrongMotionType);
        }
        let wheels = settings
            .wheels
            .iter()
            .map(|w| WheelState {
                in_contact: false,
                contact_point: Vec3::ZERO,
                contact_normal: Vec3::Y,
                contact_body: None,
                suspension_length: w.suspension_max,
                angular_velocity: 0.0,
                rotation_angle: 0.0,
                steer_angle: 0.0,
                load: 0.0,
            })
            .collect();
        Ok(Self {
            chassis,
            settings,
            input: VehicleInput::default(),
            wheels,
            gear: 1,
            rpm: 0.0,
        })
    }

    pub fn chassis(&self) -> BodyId {
        self.chassis
    }

    pub fn settings(&self) -> &VehicleSettings {
        &self.settings
    }

    pub fn input(&self) -> VehicleInput {
        self.input
    }

    pub fn set_input(&mut self, input: VehicleInput) {
        let clean = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 1.0) } else { 0.0 };
        self.input = VehicleInput {
            throttle: clean(input.throttle, -1.0),
            brake: clean(input.brake, 0.0),
            handbrake: clean(input.handbrake, 0.0),
            steering: clean(input.steering, -1.0),
        };
    }

    pub fn wheels(&self) -> &[WheelState] {
        &self.wheels
    }

    /// Current gear: `-1` reverse, `1..` forward gears.
    pub fn gear(&self) -> i32 {
        self.gear
    }

    pub fn rpm(&self) -> f32 {
        self.rpm
    }

    /// Chassis speed along its forward axis.
    pub fn forward_speed(&self, world: &RigidWorld) -> f32 {
        world.body(self.chassis).map_or(0.0, |b| {
            b.linear_velocity().dot(b.rotation().rotate_vec3(Vec3::Z))
        })
    }

    fn gear_ratio(&self) -> f32 {
        if self.gear < 0 {
            -self.settings.reverse_ratio
        } else {
            let index = (self.gear.max(1) as usize - 1).min(self.settings.gear_ratios.len() - 1);
            self.settings.gear_ratios[index]
        }
    }

    /// Applies suspension, tyre and engine forces for a step of `dt`.
    pub fn update(&mut self, world: &mut RigidWorld, dt: f32) -> Result<(), RigidError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        let (position, rotation, mass) = {
            let body = world.body(self.chassis).ok_or(RigidError::UnknownBody)?;
            (
                body.position(),
                body.rotation(),
                body.mass_properties().mass,
            )
        };
        let speed = self.forward_speed(world);

        // Throttle against the motion brakes; at low speed it selects the direction.
        let mut throttle = self.input.throttle;
        let mut brake = self.input.brake;
        if throttle < 0.0 && self.gear > 0 {
            if speed > 1.0 {
                brake = brake.max(-throttle);
                throttle = 0.0;
            } else {
                self.gear = -1;
            }
        } else if throttle > 0.0 && self.gear < 0 {
            if speed < -1.0 {
                brake = brake.max(throttle);
                throttle = 0.0;
            } else {
                self.gear = 1;
            }
        }

        // Engine speed from the driven wheels.
        let driven: Vec<usize> = (0..self.wheels.len())
            .filter(|&i| self.settings.wheels[i].driven)
            .collect();
        let wheel_spin = if driven.is_empty() {
            0.0
        } else {
            driven
                .iter()
                .map(|&i| self.wheels[i].angular_velocity)
                .sum::<f32>()
                / driven.len() as f32
        };
        let ratio = self.gear_ratio() * self.settings.final_drive;
        self.rpm = (wheel_spin * ratio).abs() * 60.0 / std::f32::consts::TAU;
        if self.gear > 0 {
            let max = self.settings.max_rpm;
            if self.rpm > self.settings.upshift_rpm * max
                && (self.gear as usize) < self.settings.gear_ratios.len()
            {
                self.gear += 1;
            } else if self.rpm < self.settings.downshift_rpm * max && self.gear > 1 {
                self.gear -= 1;
            }
        }
        let ratio = self.gear_ratio() * self.settings.final_drive;
        let engine = if self.rpm >= self.settings.max_rpm {
            0.0
        } else {
            throttle.abs() * self.settings.max_engine_torque
        };
        let wheel_torque = if driven.is_empty() {
            0.0
        } else {
            engine * ratio / driven.len() as f32
        };

        // Suspension casts.
        let steer = self.input.steering * self.settings.max_steer_angle;
        let mut grounded = 0usize;
        let mut casts = Vec::with_capacity(self.wheels.len());
        for (i, w) in self.settings.wheels.iter().enumerate() {
            let origin = position + rotation.rotate_vec3(w.position);
            let dir = rotation.rotate_vec3(w.suspension_direction);
            let reach = w.suspension_max + w.radius;
            let hit = world
                .cast_ray_all(origin, dir, reach, self.settings.layer_mask)
                .into_iter()
                .find(|h| {
                    h.body != self.chassis && world.body(h.body).is_some_and(|b| !b.is_sensor())
                });
            if hit.is_some() {
                grounded += 1;
            }
            self.wheels[i].steer_angle = if w.steering { steer } else { 0.0 };
            casts.push((origin, dir, hit));
        }
        let share = mass / grounded.max(1) as f32;

        let mut impulses: Vec<(BodyId, Vec3, Vec3)> = Vec::new();
        for (i, (origin, dir, hit)) in casts.into_iter().enumerate() {
            let w = self.settings.wheels[i];
            let state = &mut self.wheels[i];
            // Spin from the engine and the brakes.
            if w.driven {
                state.angular_velocity += wheel_torque * dt / w.inertia;
            }
            let mut brake_torque = brake * w.max_brake_torque;
            if w.handbrake {
                brake_torque += self.input.handbrake * w.max_handbrake_torque;
            }
            let slow = brake_torque * dt / w.inertia;
            if state.angular_velocity.abs() <= slow {
                state.angular_velocity = 0.0;
            } else {
                state.angular_velocity -= slow * state.angular_velocity.signum();
            }

            let Some(hit) = hit else {
                state.in_contact = false;
                state.contact_body = None;
                state.suspension_length = w.suspension_max;
                state.load = 0.0;
                state.rotation_angle += state.angular_velocity * dt;
                continue;
            };
            let length = (hit.distance - w.radius).clamp(w.suspension_min, w.suspension_max);
            let point = hit.point;
            let normal = hit.normal;
            let chassis = world.body(self.chassis).ok_or(RigidError::UnknownBody)?;
            let mut relative = chassis.point_velocity(point - chassis.center_of_mass());
            let ground = world
                .body(hit.body)
                .filter(|b| b.motion_type() != MotionType::Static);
            if let Some(g) = ground {
                relative -= g.point_velocity(point - g.center_of_mass());
            }

            // Spring and damper along the suspension.
            let compression = w.suspension_max - length;
            let rate = relative.dot(dir);
            let mut load = (w.stiffness * compression + w.damping * rate).max(0.0);
            if hit.distance - w.radius < w.suspension_min {
                // Bottomed out: stop the chassis moving further into the ground.
                load = load.max(rate.max(0.0) * share / dt);
            }
            let support = dir * -(load * dt);
            impulses.push((self.chassis, support, origin));

            // Tyre frame on the contact plane.
            let steer_rot = Quat::from_axis_angle(Vec3::Y, state.steer_angle);
            let heading = rotation.rotate_vec3(steer_rot.rotate_vec3(Vec3::Z));
            let forward = (heading - normal * heading.dot(normal)).normalized();
            let side = normal.cross(forward).normalized();
            let vx = relative.dot(forward);
            let vy = relative.dot(side);

            let slip = state.angular_velocity * w.radius - vx;
            let effective = 1.0 / (1.0 / share + w.radius * w.radius / w.inertia);
            let mut jx = slip * effective;
            let mut jy = -vy * share;
            let max_x = w.longitudinal_friction * load * dt;
            let max_y = w.lateral_friction * load * dt;
            if max_x <= 0.0 || max_y <= 0.0 {
                jx = 0.0;
                jy = 0.0;
            } else {
                let usage = (jx / max_x).powi(2) + (jy / max_y).powi(2);
                if usage > 1.0 {
                    let scale = 1.0 / usage.sqrt();
                    jx *= scale;
                    jy *= scale;
                }
            }
            state.angular_velocity -= jx * w.radius / w.inertia;
            let grip = forward * jx + side * jy;
            impulses.push((self.chassis, grip, point));
            if let Some(g) = ground {
                if g.motion_type() == MotionType::Dynamic {
                    impulses.push((hit.body, (support + grip) * -1.0, point));
                }
            }

            state.in_contact = true;
            state.contact_point = point;
            state.contact_normal = normal;
            state.contact_body = Some(hit.body);
            state.suspension_length = length;
            state.load = load;
            state.rotation_angle += state.angular_velocity * dt;
        }
        for (body, impulse, point) in impulses {
            world.add_impulse_at(body, impulse, point)?;
        }
        Ok(())
    }
}
