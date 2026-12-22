//! Fingerprints of what a saved state does not contain: the shapes, masses, materials and
//! joint geometry a world was built with. Values are compared by their exact bits.

use super::joint::{Constraint, ConstraintKind};
use super::math::Mat3;
use super::shape::Shape;
use super::{Body, MotionQuality, MotionType};
use extrem_math::{Quat, Vec3};

/// Order-sensitive 64-bit hash. It detects mistakes, not deliberate collisions.
pub(crate) struct Fingerprint(u64);

impl Fingerprint {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn finish(self) -> u64 {
        self.0
    }

    pub fn word(&mut self, v: u64) {
        let mixed = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }

    fn f32(&mut self, v: f32) {
        self.word(u64::from(v.to_bits()));
    }

    fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }

    fn quat(&mut self, q: Quat) {
        self.vec3(Vec3::new(q.x, q.y, q.z));
        self.f32(q.w);
    }

    fn mat3(&mut self, m: &Mat3) {
        for c in m.cols {
            self.vec3(c);
        }
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Sphere { radius } => {
                self.word(0);
                self.f32(*radius);
            }
            Shape::Box {
                half_extents,
                convex_radius,
            } => {
                self.word(1);
                self.vec3(*half_extents);
                self.f32(*convex_radius);
            }
            Shape::Capsule {
                half_height,
                radius,
            } => {
                self.word(2);
                self.f32(*half_height);
                self.f32(*radius);
            }
            Shape::ConvexHull(hull) => {
                self.word(3);
                self.word(hull.points().len() as u64);
                hull.points().iter().for_each(|&p| self.vec3(p));
            }
            Shape::Triangle { vertices } => {
                self.word(4);
                vertices.iter().for_each(|&p| self.vec3(p));
            }
            Shape::Mesh(mesh) => {
                self.word(5);
                self.word(mesh.positions().len() as u64);
                mesh.positions().iter().for_each(|&p| self.vec3(p));
                self.word(mesh.triangles().len() as u64);
                for t in mesh.triangles() {
                    t.iter().for_each(|&i| self.word(u64::from(i)));
                }
            }
            Shape::HeightField(field) => {
                self.word(6);
                self.word(u64::from(field.columns()));
                self.word(u64::from(field.rows()));
                self.f32(field.spacing());
                field.heights().iter().for_each(|&h| self.f32(h));
                field.holes().iter().for_each(|&h| self.word(u64::from(h)));
            }
            Shape::Compound(compound) => {
                self.word(7);
                self.word(compound.children().len() as u64);
                for child in compound.children() {
                    self.shape(&child.shape);
                    self.vec3(child.position);
                    self.quat(child.rotation);
                }
            }
        }
    }
}

pub(crate) fn of_shape(shape: &Shape) -> u64 {
    let mut f = Fingerprint::new();
    f.shape(shape);
    f.finish()
}

/// Everything about a body that steps read but never change, apart from its handle.
pub(crate) fn of_body(b: &Body) -> u64 {
    let mut f = Fingerprint::new();
    f.word(b.shape_fingerprint);
    f.word(match b.motion_type {
        MotionType::Static => 0,
        MotionType::Kinematic => 1,
        MotionType::Dynamic => 2,
    });
    f.word(match b.motion_quality {
        MotionQuality::Discrete => 0,
        MotionQuality::LinearCast => 1,
    });
    f.vec3(b.com_local);
    f.mat3(&b.inv_inertia_local);
    for v in [
        b.inv_mass,
        b.friction,
        b.restitution,
        b.linear_damping,
        b.angular_damping,
        b.gravity_factor,
        b.max_linear_velocity,
        b.max_angular_velocity,
    ] {
        f.f32(v);
    }
    f.word(u64::from(b.layer.0));
    f.word(u64::from(b.allow_sleeping));
    f.word(u64::from(b.is_sensor));
    f.finish()
}

/// Bodies, geometry and limits of a constraint. Its motor is part of the saved state.
pub(crate) fn of_constraint(c: &Constraint) -> u64 {
    let mut f = Fingerprint::new();
    for id in [c.inner_a, c.inner_b] {
        f.word(id.map_or(u64::MAX, |id| {
            u64::from(id.index) << 32 | u64::from(id.generation)
        }));
    }
    f.vec3(c.anchor_a);
    f.vec3(c.anchor_b);
    f.quat(c.frame_a);
    f.quat(c.frame_b);
    f.f32(c.min_distance);
    f.f32(c.max_distance);
    f.word(u64::from(c.settings.collide_connected));
    let mut optional = |tag: u64, values: Option<&[f32]>| {
        f.word(tag);
        f.word(u64::from(values.is_some()));
        values.into_iter().flatten().for_each(|&v| f.f32(v));
    };
    optional(
        0,
        c.settings.break_impulse.as_ref().map(std::slice::from_ref),
    );
    match c.settings.kind {
        ConstraintKind::Fixed { .. } => optional(1, None),
        ConstraintKind::Point { .. } => optional(2, None),
        ConstraintKind::Distance { spring, .. } => {
            optional(3, Some(&[spring.frequency, spring.damping]))
        }
        ConstraintKind::Hinge { limits, .. } => {
            optional(4, limits.map(|(lo, hi)| [lo, hi]).as_ref().map(|l| &l[..]))
        }
        ConstraintKind::Slider { limits, .. } => {
            optional(5, limits.map(|(lo, hi)| [lo, hi]).as_ref().map(|l| &l[..]))
        }
        ConstraintKind::Cone { half_angle, .. } => optional(6, Some(&[half_angle])),
        ConstraintKind::SwingTwist {
            swing_half_angle,
            twist_min,
            twist_max,
            ..
        } => optional(7, Some(&[swing_half_angle, twist_min, twist_max])),
    }
    f.finish()
}
