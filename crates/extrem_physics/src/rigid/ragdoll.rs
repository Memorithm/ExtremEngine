//! Ragdolls: articulated sets of dynamic bodies.
//!
//! A [`RagdollSettings`] lists parts (shape, pose, mass) and the joint tying each part to
//! its parent. [`Ragdoll::spawn`] creates the bodies and constraints; a ragdoll can then
//! fall freely, be posed instantly, or be driven towards an animated pose through
//! velocities so that it still reacts to collisions.

use extrem_math::{Quat, Vec3};

use super::{
    BodyId, BodySettings, CollisionLayer, ConstraintId, ConstraintKind, ConstraintSettings, Motor,
    RigidError, RigidWorld, Shape,
};

/// Joint between a part and its parent, in the ragdoll frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RagdollJoint {
    /// Shoulder, hip, neck or spine: a swing cone around `twist_axis` and a twist range.
    SwingTwist {
        pivot: Vec3,
        twist_axis: Vec3,
        normal: Vec3,
        swing_half_angle: f32,
        twist_min: f32,
        twist_max: f32,
    },
    /// Elbow or knee.
    Hinge {
        pivot: Vec3,
        axis: Vec3,
        normal: Vec3,
        min: f32,
        max: f32,
    },
    /// Rigid attachment.
    Fixed { pivot: Vec3 },
}

/// One body of a ragdoll, posed in the ragdoll frame.
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollPart {
    pub name: String,
    pub shape: Shape,
    pub position: Vec3,
    pub rotation: Quat,
    pub mass: f32,
    /// Index of an earlier part, `None` for the root.
    pub parent: Option<usize>,
    /// Required when `parent` is set.
    pub joint: Option<RagdollJoint>,
}

/// Parts of a ragdoll and their shared body settings.
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollSettings {
    pub parts: Vec<RagdollPart>,
    pub layer: CollisionLayer,
    pub friction: f32,
}

impl RagdollSettings {
    pub fn new(parts: Vec<RagdollPart>) -> Self {
        Self {
            parts,
            layer: CollisionLayer::default(),
            friction: 0.6,
        }
    }

    /// Eleven-part humanoid standing on its origin in a T pose, facing +Z, scaled to
    /// `height` metres and `mass` kilograms. Parts are named pelvis, chest, head,
    /// upper_arm_l/r, forearm_l/r, thigh_l/r, shin_l/r (left is +X).
    pub fn humanoid(height: f32, mass: f32) -> Result<Self, RigidError> {
        if !height.is_finite() || height <= 0.0 || !mass.is_finite() || mass <= 0.0 {
            return Err(RigidError::InvalidSettings);
        }
        let s = height / 1.8;
        let v = |x: f32, y: f32, z: f32| Vec3::new(x * s, y * s, z * s);
        let lying = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let mut parts = Vec::new();
        let mut add = |name: &str,
                       shape: Shape,
                       position: Vec3,
                       rotation: Quat,
                       share: f32,
                       parent: Option<usize>,
                       joint: Option<RagdollJoint>| {
            parts.push(RagdollPart {
                name: name.to_string(),
                shape,
                position,
                rotation,
                mass: share,
                parent,
                joint,
            });
        };
        let swing = |pivot: Vec3, axis: Vec3, normal: Vec3, cone: f32, twist: f32| {
            Some(RagdollJoint::SwingTwist {
                pivot,
                twist_axis: axis,
                normal,
                swing_half_angle: cone,
                twist_min: -twist,
                twist_max: twist,
            })
        };
        add(
            "pelvis",
            Shape::cuboid(v(0.15, 0.1, 0.1))?,
            v(0.0, 1.0, 0.0),
            Quat::IDENTITY,
            0.15,
            None,
            None,
        );
        add(
            "chest",
            Shape::cuboid(v(0.18, 0.18, 0.1))?,
            v(0.0, 1.3, 0.0),
            Quat::IDENTITY,
            0.25,
            Some(0),
            swing(v(0.0, 1.11, 0.0), Vec3::Y, Vec3::Z, 0.5, 0.4),
        );
        add(
            "head",
            Shape::sphere(0.11 * s)?,
            v(0.0, 1.64, 0.0),
            Quat::IDENTITY,
            0.08,
            Some(1),
            swing(v(0.0, 1.5, 0.0), Vec3::Y, Vec3::Z, 0.6, 0.8),
        );
        for (k, (side, sign)) in [("l", 1.0_f32), ("r", -1.0)].into_iter().enumerate() {
            let upper = 3 + 4 * k;
            let thigh = upper + 2;
            let out = Vec3::X * sign;
            add(
                &format!("upper_arm_{side}"),
                Shape::capsule(0.12 * s, 0.05 * s)?,
                v(0.36 * sign, 1.42, 0.0),
                lying,
                0.03,
                Some(1),
                swing(v(0.185 * sign, 1.42, 0.0), out, Vec3::Z, 1.4, 0.8),
            );
            add(
                &format!("forearm_{side}"),
                Shape::capsule(0.11 * s, 0.045 * s)?,
                v(0.71 * sign, 1.42, 0.0),
                lying,
                0.025,
                Some(upper),
                Some(RagdollJoint::Hinge {
                    pivot: v(0.54 * sign, 1.42, 0.0),
                    axis: Vec3::Y * -sign,
                    normal: out,
                    min: -0.05,
                    max: 2.4,
                }),
            );
            add(
                &format!("thigh_{side}"),
                Shape::capsule(0.17 * s, 0.07 * s)?,
                v(0.1 * sign, 0.65, 0.0),
                Quat::IDENTITY,
                0.1,
                Some(0),
                swing(v(0.1 * sign, 0.9, 0.0), Vec3::Y * -1.0, Vec3::Z, 1.0, 0.5),
            );
            add(
                &format!("shin_{side}"),
                Shape::capsule(0.14 * s, 0.06 * s)?,
                v(0.1 * sign, 0.2, 0.0),
                Quat::IDENTITY,
                0.06,
                Some(thigh),
                Some(RagdollJoint::Hinge {
                    pivot: v(0.1 * sign, 0.405, 0.0),
                    axis: Vec3::X,
                    normal: Vec3::Y * -1.0,
                    min: -0.05,
                    max: 2.4,
                }),
            );
        }
        let total: f32 = parts.iter().map(|p| p.mass).sum();
        for part in &mut parts {
            part.mass *= mass / total;
        }
        Ok(Self::new(parts))
    }

    fn validate(&self) -> Result<(), RigidError> {
        if self.parts.is_empty() || !self.friction.is_finite() || self.friction < 0.0 {
            return Err(RigidError::InvalidSettings);
        }
        for (i, part) in self.parts.iter().enumerate() {
            part.shape.validate()?;
            if !part.position.is_finite()
                || !part.rotation.is_finite()
                || part.rotation.length() < 1.0e-6
                || !part.mass.is_finite()
                || part.mass <= 0.0
                || part.parent.is_some_and(|p| p >= i)
                || part.parent.is_some() != part.joint.is_some()
            {
                return Err(RigidError::InvalidSettings);
            }
        }
        Ok(())
    }
}

/// A spawned ragdoll.
#[derive(Clone, Debug)]
pub struct Ragdoll {
    names: Vec<String>,
    bodies: Vec<BodyId>,
    constraints: Vec<Option<ConstraintId>>,
}

fn transform(rotation: Quat, position: Vec3, point: Vec3) -> Vec3 {
    position + rotation.rotate_vec3(point)
}

impl Ragdoll {
    /// Creates the bodies and joints with the ragdoll frame placed at `position`,
    /// `rotation`. Nothing is created if a part is invalid.
    pub fn spawn(
        world: &mut RigidWorld,
        settings: &RagdollSettings,
        position: Vec3,
        rotation: Quat,
    ) -> Result<Self, RigidError> {
        settings.validate()?;
        if !position.is_finite() || !rotation.is_finite() || rotation.length() < 1.0e-6 {
            return Err(RigidError::InvalidTransform);
        }
        let rotation = rotation.normalized();
        let mut bodies: Vec<BodyId> = Vec::with_capacity(settings.parts.len());
        let mut constraints = Vec::with_capacity(settings.parts.len());
        let result = (|| {
            for part in &settings.parts {
                let id = world.add_body(
                    BodySettings::dynamic(part.shape.clone())
                        .with_position(transform(rotation, position, part.position))
                        .with_rotation(rotation * part.rotation.normalized())
                        .with_mass(part.mass)
                        .with_friction(settings.friction)
                        .with_layer(settings.layer),
                )?;
                bodies.push(id);
            }
            for (i, part) in settings.parts.iter().enumerate() {
                let (Some(parent), Some(joint)) = (part.parent, part.joint) else {
                    constraints.push(None);
                    continue;
                };
                let p = |v: Vec3| transform(rotation, position, v);
                let d = |v: Vec3| rotation.rotate_vec3(v);
                let kind = match joint {
                    RagdollJoint::SwingTwist {
                        pivot,
                        twist_axis,
                        normal,
                        swing_half_angle,
                        twist_min,
                        twist_max,
                    } => ConstraintKind::SwingTwist {
                        point: p(pivot),
                        twist_axis: d(twist_axis),
                        normal: d(normal),
                        swing_half_angle,
                        twist_min,
                        twist_max,
                    },
                    RagdollJoint::Hinge {
                        pivot,
                        axis,
                        normal,
                        min,
                        max,
                    } => ConstraintKind::Hinge {
                        point: p(pivot),
                        axis: d(axis),
                        normal: d(normal),
                        limits: Some((min, max)),
                        motor: Motor::default(),
                    },
                    RagdollJoint::Fixed { pivot } => ConstraintKind::Fixed { point: p(pivot) },
                };
                let id = world.add_constraint(ConstraintSettings::new(
                    bodies[parent],
                    Some(bodies[i]),
                    kind,
                ))?;
                constraints.push(Some(id));
            }
            Ok(())
        })();
        if let Err(error) = result {
            for id in bodies {
                world.remove_body(id);
            }
            return Err(error);
        }
        Ok(Self {
            names: settings.parts.iter().map(|p| p.name.clone()).collect(),
            bodies,
            constraints,
        })
    }

    pub fn bodies(&self) -> &[BodyId] {
        &self.bodies
    }

    /// Joint of each part to its parent (`None` for the root).
    pub fn constraints(&self) -> &[Option<ConstraintId>] {
        &self.constraints
    }

    pub fn part(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    pub fn body(&self, name: &str) -> Option<BodyId> {
        self.part(name).map(|i| self.bodies[i])
    }

    /// World pose of every part.
    pub fn pose(&self, world: &RigidWorld) -> Result<Vec<(Vec3, Quat)>, RigidError> {
        self.bodies
            .iter()
            .map(|&id| {
                world
                    .body(id)
                    .map(|b| (b.position(), b.rotation()))
                    .ok_or(RigidError::UnknownBody)
            })
            .collect()
    }

    fn check_pose(&self, pose: &[(Vec3, Quat)]) -> Result<(), RigidError> {
        if pose.len() != self.bodies.len()
            || pose
                .iter()
                .any(|(p, q)| !p.is_finite() || !q.is_finite() || q.length() < 1.0e-6)
        {
            return Err(RigidError::InvalidTransform);
        }
        Ok(())
    }

    /// Teleports every part and stops it.
    pub fn set_pose(
        &self,
        world: &mut RigidWorld,
        pose: &[(Vec3, Quat)],
    ) -> Result<(), RigidError> {
        self.check_pose(pose)?;
        for (&id, &(position, rotation)) in self.bodies.iter().zip(pose) {
            world.set_transform(id, position, rotation)?;
            world.set_linear_velocity(id, Vec3::ZERO)?;
            world.set_angular_velocity(id, Vec3::ZERO)?;
        }
        Ok(())
    }

    /// Sets velocities that carry each part a fraction `strength` (0..=1) of the way to
    /// `pose` over the next step of `dt`. Contacts and joints still act, so a driven
    /// ragdoll follows an animation while reacting to hits.
    pub fn drive_to_pose(
        &self,
        world: &mut RigidWorld,
        pose: &[(Vec3, Quat)],
        dt: f32,
        strength: f32,
    ) -> Result<(), RigidError> {
        self.check_pose(pose)?;
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
            return Err(RigidError::InvalidSettings);
        }
        for (&id, &(target_position, target_rotation)) in self.bodies.iter().zip(pose) {
            let body = world.body(id).ok_or(RigidError::UnknownBody)?;
            let rotation = body.rotation();
            let com_offset = rotation
                .conjugate()
                .rotate_vec3(body.center_of_mass() - body.position());
            let target_com = target_position + target_rotation.rotate_vec3(com_offset);
            let linear = (target_com - body.center_of_mass()) * (strength / dt);
            let mut delta = (target_rotation.normalized() * rotation.conjugate()).normalized();
            if delta.w < 0.0 {
                delta = Quat::new(-delta.x, -delta.y, -delta.z, -delta.w);
            }
            let axis = Vec3::new(delta.x, delta.y, delta.z);
            let sin = axis.length();
            let angular = if sin <= 1.0e-7 {
                Vec3::ZERO
            } else {
                let angle = 2.0 * sin.atan2(delta.w);
                axis * (angle / sin * strength / dt)
            };
            world.set_linear_velocity(id, linear)?;
            world.set_angular_velocity(id, angular)?;
        }
        Ok(())
    }

    /// Removes the ragdoll's bodies and joints.
    pub fn remove(self, world: &mut RigidWorld) {
        for id in self.bodies {
            world.remove_body(id);
        }
    }
}
