//! Deterministic rigid-body dynamics.
//!
//! Bodies carry convex shapes (sphere, rounded box, capsule, convex hull). Each step runs a
//! sorted-sweep broad phase, a distance / expanding-polytope narrow phase that builds clipped
//! contact manifolds of up to four points, a warm-started sequential-impulse velocity solver
//! with friction and restitution, a position correction pass, then island-based sleeping.
//! Everything runs in a fixed order on one thread, so a replay is bit-identical.
//! The staged plan for the remaining capabilities is in `docs/CORPS_RIGIDES.md`.

mod body;
mod collide;
mod math;
mod shape;
mod world;

pub use body::{Body, BodyId, BodySettings, CollisionLayer, MotionType};
pub use collide::{ContactManifold, ContactPoint};
pub use math::{Aabb, Mat3};
pub use shape::{
    ConvexHull, DEFAULT_BOX_CONVEX_RADIUS, HullFace, MAX_HULL_POINTS, MassProperties, Shape,
};
pub use world::{CollisionLayers, Contact, RayHit, RigidWorld, StepStats, WorldSettings};

use std::fmt;

/// Rejected input of the rigid-body module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigidError {
    InvalidShape,
    InvalidMass,
    InvalidMaterial,
    InvalidTransform,
    InvalidSettings,
    InvalidTimeStep,
    UnknownBody,
    WrongMotionType,
    TooManyBodies,
}

impl fmt::Display for RigidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::InvalidShape => "shape dimensions must be finite and positive",
            Self::InvalidMass => {
                "dynamic bodies need a finite positive mass and invertible inertia"
            }
            Self::InvalidMaterial => "material, damping or layer values are out of range",
            Self::InvalidTransform => "position, rotation, velocity or force is not finite",
            Self::InvalidSettings => "world settings are out of range",
            Self::InvalidTimeStep => "time step must be finite and positive",
            Self::UnknownBody => "body handle does not refer to a live body",
            Self::WrongMotionType => "operation does not apply to this motion type",
            Self::TooManyBodies => "body storage is full",
        };
        f.write_str(text)
    }
}

impl std::error::Error for RigidError {}

#[cfg(test)]
mod tests;
