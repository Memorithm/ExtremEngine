//! Deterministic rigid-body dynamics.
//!
//! Bodies carry convex shapes (sphere, rounded box, capsule, convex hull), compounds of them,
//! or static triangle geometry (triangles, indexed meshes, height fields). Each step runs a
//! sorted-sweep broad phase, a distance / expanding-polytope narrow phase that builds clipped
//! contact manifolds of up to four points, a warm-started sequential-impulse velocity solver
//! with friction and restitution that also drives the constraints (joints, limits, motors,
//! springs), a position correction pass, then island-based sleeping.
//! Work may be spread over several threads, but results are always combined in a fixed
//! order, so a replay is bit-identical whatever the number of threads. The moving state can
//! be saved to bytes and restored.
//! [`RigidScenePlugin`] binds a world to the entities of an application.
//! The staged plan for the remaining capabilities is in `docs/CORPS_RIGIDES.md`.

mod body;
mod character;
mod collide;
mod fingerprint;
mod heightfield;
mod joint;
mod math;
mod mesh;
mod ragdoll;
mod scene;
mod shape;
mod soft;
mod vehicle;
mod world;

pub use body::{Body, BodyId, BodySettings, CollisionLayer, MotionQuality, MotionType};
pub use character::{Character, CharacterSettings, GroundInfo, GroundState};
pub use collide::{ContactManifold, ContactPoint};
pub use heightfield::HeightField;
pub use joint::{
    Constraint, ConstraintId, ConstraintKind, ConstraintSettings, Motor, MotorMode, Spring,
};
pub use math::{Aabb, Mat3};
pub use mesh::TriangleMesh;
pub use ragdoll::{Ragdoll, RagdollJoint, RagdollPart, RagdollSettings};
pub use scene::{
    EntityContact, RigidActor, RigidScene, RigidScenePlugin, RigidSceneStats, step_rigid_scene,
};
pub use shape::{
    Compound, CompoundChild, ConvexHull, DEFAULT_BOX_CONVEX_RADIUS, HullFace,
    MAX_COMPOUND_CHILDREN, MAX_HULL_POINTS, MassProperties, Shape,
};
pub use soft::{SoftBody, SoftBodySettings};
pub use vehicle::{Vehicle, VehicleInput, VehicleSettings, WheelSettings, WheelState};
pub use world::{
    CollisionLayers, Contact, ContactEvent, ContactEventKind, RayHit, RigidWorld, ShapeCastHit,
    ShapeContact, StepStats, WorldSettings,
};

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
    UnknownConstraint,
    InvalidConstraint,
    WrongMotionType,
    TooManyBodies,
    InvalidState,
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
            Self::UnknownConstraint => "constraint handle does not refer to a live constraint",
            Self::InvalidConstraint => {
                "constraint bodies, anchors, axes, limits or motor are invalid"
            }
            Self::WrongMotionType => "operation does not apply to this motion type",
            Self::TooManyBodies => "body storage is full",
            Self::InvalidState => "saved state is damaged or belongs to another world",
        };
        f.write_str(text)
    }
}

impl std::error::Error for RigidError {}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_character;
#[cfg(test)]
mod tests_joints;
#[cfg(test)]
mod tests_queries;
#[cfg(test)]
mod tests_scene;
#[cfg(test)]
mod tests_soft;
#[cfg(test)]
mod tests_state;
#[cfg(test)]
mod tests_terrain;
#[cfg(test)]
mod tests_vehicle;
