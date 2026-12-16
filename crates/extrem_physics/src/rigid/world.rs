//! Rigid-body world: storage, broad phase, contact solver, sleeping and queries.

use super::RigidError;
use super::body::{Body, BodyId, BodySettings, CollisionLayer, MotionQuality, MotionType};
use super::collide::{
    ContactManifold, cast_convex, collide_shapes, convex_overlap, for_each_convex,
};
use super::joint::{Constraint, ConstraintId, ConstraintSettings, Motor, Pose, Row, SolverBody};
use super::math::{Aabb, Mat3, integrate_rotation, orthonormal_basis};
use super::shape::{Placed, Shape};
use extrem_math::{Quat, Vec3};
use std::collections::BTreeMap;

/// Global simulation parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldSettings {
    pub gravity: Vec3,
    pub velocity_iterations: u32,
    pub position_iterations: u32,
    /// Fraction of the remaining penetration corrected per position iteration.
    pub baumgarte: f32,
    /// Penetration tolerated without position correction.
    pub penetration_slop: f32,
    /// Largest position correction per iteration.
    pub max_penetration_correction: f32,
    /// Gap below which contacts are created ahead of time.
    pub speculative_distance: f32,
    /// Approach speed above which restitution applies.
    pub restitution_threshold: f32,
    /// Distance under which a new contact point inherits a previous impulse.
    pub contact_match_distance: f32,
    pub warm_starting: bool,
    pub sleep_linear_threshold: f32,
    pub sleep_angular_threshold: f32,
    pub time_before_sleep: f32,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            velocity_iterations: 10,
            position_iterations: 2,
            baumgarte: 0.2,
            penetration_slop: 0.02,
            max_penetration_correction: 0.2,
            speculative_distance: 0.02,
            restitution_threshold: 1.0,
            contact_match_distance: 0.02,
            warm_starting: true,
            sleep_linear_threshold: 0.03,
            sleep_angular_threshold: 0.05,
            time_before_sleep: 0.5,
        }
    }
}

impl WorldSettings {
    fn validate(&self) -> Result<(), RigidError> {
        let values = [
            self.baumgarte,
            self.penetration_slop,
            self.max_penetration_correction,
            self.speculative_distance,
            self.restitution_threshold,
            self.contact_match_distance,
            self.sleep_linear_threshold,
            self.sleep_angular_threshold,
            self.time_before_sleep,
        ];
        if !self.gravity.is_finite()
            || values.iter().any(|v| !v.is_finite() || *v < 0.0)
            || self.baumgarte > 1.0
            || self.velocity_iterations == 0
            || self.velocity_iterations > 255
            || self.position_iterations > 255
        {
            return Err(RigidError::InvalidSettings);
        }
        Ok(())
    }
}

/// Which collision layers interact. By default every layer collides with every layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollisionLayers {
    masks: [u32; CollisionLayer::COUNT],
}

impl Default for CollisionLayers {
    fn default() -> Self {
        Self {
            masks: [u32::MAX; CollisionLayer::COUNT],
        }
    }
}

impl CollisionLayers {
    pub fn set_collides(&mut self, a: CollisionLayer, b: CollisionLayer, collides: bool) {
        let (ia, ib) = (a.0 as usize % 32, b.0 as usize % 32);
        if collides {
            self.masks[ia] |= b.bit();
            self.masks[ib] |= a.bit();
        } else {
            self.masks[ia] &= !b.bit();
            self.masks[ib] &= !a.bit();
        }
    }

    pub fn collides(&self, a: CollisionLayer, b: CollisionLayer) -> bool {
        self.masks[a.0 as usize % 32] & b.bit() != 0
    }

    /// Bit mask of the layers colliding with `layer`, suitable for queries.
    pub fn mask_of(&self, layer: CollisionLayer) -> u32 {
        self.masks[layer.0 as usize % 32]
    }
}

/// Contact between two bodies after the last step.
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub body_a: BodyId,
    pub body_b: BodyId,
    /// Sub-shapes involved: compound child of A in bits 48..64, compound child of B in bits
    /// 32..48, triangle index of a mesh or height field in bits 0..32.
    pub sub_shapes: u64,
    /// One of the bodies is a sensor: the contact was reported but not resolved.
    pub is_sensor: bool,
    pub manifold: ContactManifold,
}

/// Change in the touching state of a body pair during the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactEventKind {
    Added,
    Persisted,
    Removed,
}

/// Contact event between two bodies, reported once per pair whatever its sub-shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactEvent {
    pub kind: ContactEventKind,
    pub body_a: BodyId,
    pub body_b: BodyId,
    pub is_sensor: bool,
}

/// Penetration of a query shape into a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeContact {
    pub body: BodyId,
    /// Unit normal from the body towards the query shape.
    pub normal: Vec3,
    pub depth: f32,
    /// Deepest point on the body's surface.
    pub point: Vec3,
}

/// First hit of a swept shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeCastHit {
    pub body: BodyId,
    /// Fraction of the displacement travelled before the impact.
    pub fraction: f32,
    /// Contact point on the body that was hit.
    pub point: Vec3,
    /// Surface normal of the body that was hit, towards the moving shape.
    pub normal: Vec3,
    pub user_data: u64,
}

type PairKey = (BodyId, BodyId, u64);

/// Closest ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub body: BodyId,
    /// Fraction of `max_distance` along the ray.
    pub fraction: f32,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub user_data: u64,
}

/// Counters of the last step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepStats {
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub broad_pairs: usize,
    pub manifolds: usize,
    pub contact_points: usize,
}

#[derive(Clone, Debug)]
struct Slot {
    generation: u32,
    body: Option<Body>,
}

#[derive(Clone, Copy, Debug)]
struct CachedPoint {
    local_a: Vec3,
    normal_impulse: f32,
    tangent_impulse: [f32; 2],
}

#[derive(Clone, Debug)]
struct ConstraintSlot {
    generation: u32,
    constraint: Option<Constraint>,
}

/// Rows of one constraint for the current step.
struct PreparedJoint {
    index: usize,
    a: Option<usize>,
    b: Option<usize>,
    rows: Vec<Row>,
}

fn with_pair(
    bodies: &mut [SolverBody],
    a: Option<usize>,
    b: Option<usize>,
    f: impl FnOnce(&mut SolverBody, &mut SolverBody),
) {
    let mut sa = a.map_or(SolverBody::WORLD, |i| bodies[i]);
    let mut sb = b.map_or(SolverBody::WORLD, |i| bodies[i]);
    f(&mut sa, &mut sb);
    if let Some(i) = a {
        bodies[i] = sa;
    }
    if let Some(i) = b {
        bodies[i] = sb;
    }
}

#[derive(Clone, Copy, Debug)]
struct SolverPoint {
    r_a: Vec3,
    r_b: Vec3,
    /// Contact points relative to each centre of mass, in body space.
    local_a: Vec3,
    local_b: Vec3,
    normal_mass: f32,
    tangent_mass: [f32; 2],
    target_velocity: f32,
    normal_impulse: f32,
    tangent_impulse: [f32; 2],
}

#[derive(Clone, Debug)]
struct SolverContact {
    a: usize,
    b: usize,
    normal: Vec3,
    tangents: [Vec3; 2],
    friction: f32,
    points: Vec<SolverPoint>,
}

/// Deterministic rigid-body world. Identical inputs and call order produce bit-identical states.
#[derive(Clone, Debug, Default)]
pub struct RigidWorld {
    settings: WorldSettings,
    layers: CollisionLayers,
    slots: Vec<Slot>,
    free: Vec<u32>,
    cache: BTreeMap<PairKey, Vec<CachedPoint>>,
    contacts: Vec<Contact>,
    stats: StepStats,
    joints: Vec<ConstraintSlot>,
    free_joints: Vec<u32>,
    touching: BTreeMap<(BodyId, BodyId), bool>,
    events: Vec<ContactEvent>,
}

impl RigidWorld {
    pub fn new(settings: WorldSettings) -> Result<Self, RigidError> {
        settings.validate()?;
        Ok(Self {
            settings,
            ..Self::default()
        })
    }

    pub fn settings(&self) -> &WorldSettings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: WorldSettings) -> Result<(), RigidError> {
        settings.validate()?;
        self.settings = settings;
        Ok(())
    }

    pub fn layers(&self) -> &CollisionLayers {
        &self.layers
    }

    pub fn layers_mut(&mut self) -> &mut CollisionLayers {
        &mut self.layers
    }

    pub fn stats(&self) -> StepStats {
        self.stats
    }

    pub fn add_body(&mut self, settings: BodySettings) -> Result<BodyId, RigidError> {
        let (index, generation) = match self.free.pop() {
            Some(index) => (index, self.slots[index as usize].generation),
            None => {
                let index =
                    u32::try_from(self.slots.len()).map_err(|_| RigidError::TooManyBodies)?;
                self.slots.push(Slot {
                    generation: 0,
                    body: None,
                });
                (index, 0)
            }
        };
        let id = BodyId { index, generation };
        match Body::from_settings(id, settings) {
            Ok(body) => {
                self.slots[index as usize].body = Some(body);
                Ok(id)
            }
            Err(error) => {
                self.free.push(index);
                Err(error)
            }
        }
    }

    pub fn remove_body(&mut self, id: BodyId) -> Option<Body> {
        let region = self.region_of(id).ok()?;
        let slot = &mut self.slots[id.index as usize];
        let body = slot.body.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(id.index);
        // Constraints on the removed body go with it.
        let attached: Vec<ConstraintId> = self
            .constraints()
            .filter(|c| c.settings.body_a == id || c.settings.body_b == Some(id))
            .map(|c| c.id)
            .collect();
        for c in attached {
            self.remove_constraint(c);
        }
        // Wake whatever rested on the removed body.
        self.forget_contacts(id, &[region]);
        Some(body)
    }

    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.slots
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.body.as_ref())
    }

    fn body_mut(&mut self, id: BodyId) -> Option<&mut Body> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.body.as_mut())
    }

    /// Bodies in storage order.
    pub fn bodies(&self) -> impl Iterator<Item = &Body> {
        self.slots.iter().filter_map(|s| s.body.as_ref())
    }

    pub fn body_count(&self) -> usize {
        self.bodies().count()
    }

    /// Contacts found during the last step, ordered by body pair.
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    /// Wakes a sleeping body.
    pub fn activate(&mut self, id: BodyId) {
        if let Some(body) = self
            .body_mut(id)
            .filter(|b| b.motion_type != MotionType::Static)
        {
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
    }

    pub fn set_linear_velocity(&mut self, id: BodyId, velocity: Vec3) -> Result<(), RigidError> {
        if !velocity.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.motion_type != MotionType::Static {
            body.linear_velocity = velocity;
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        Ok(())
    }

    pub fn set_angular_velocity(&mut self, id: BodyId, velocity: Vec3) -> Result<(), RigidError> {
        if !velocity.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.motion_type != MotionType::Static {
            body.angular_velocity = velocity;
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        Ok(())
    }

    /// Replaces the shape of a static or kinematic body, keeping its handle. Use it to
    /// rebuild terrain pieces after an edit.
    pub fn set_shape(&mut self, id: BodyId, shape: Shape) -> Result<(), RigidError> {
        shape.validate()?;
        let before = self.region_of(id)?;
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.motion_type == MotionType::Dynamic {
            return Err(RigidError::WrongMotionType);
        }
        body.shape = shape;
        let after = self.region_of(id)?;
        self.forget_contacts(id, &[before, after]);
        Ok(())
    }

    /// Rewrites a rectangle of a height-field body in place (see [`crate::rigid::HeightField::update_region`]).
    #[allow(clippy::too_many_arguments)]
    pub fn update_height_field(
        &mut self,
        id: BodyId,
        x0: u32,
        z0: u32,
        width: u32,
        depth: u32,
        heights: &[f32],
        holes: Option<&[bool]>,
    ) -> Result<(), RigidError> {
        let before = self.region_of(id)?;
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        let Shape::HeightField(field) = &mut body.shape else {
            return Err(RigidError::InvalidShape);
        };
        std::sync::Arc::make_mut(field).update_region(x0, z0, width, depth, heights, holes)?;
        let after = self.region_of(id)?;
        self.forget_contacts(id, &[before, after]);
        Ok(())
    }

    fn margin_aabb(&self, body: &Body) -> Aabb {
        body.shape
            .world_aabb(body.position, &Mat3::from_quat(body.rotation))
            .expanded(self.settings.speculative_distance)
    }

    fn region_of(&self, id: BodyId) -> Result<Aabb, RigidError> {
        self.body(id)
            .map(|b| self.margin_aabb(b))
            .ok_or(RigidError::UnknownBody)
    }

    /// Drops cached contacts of a body and wakes the bodies it touched or that lie in
    /// `regions` (sleeping bodies keep no contacts).
    fn forget_contacts(&mut self, id: BodyId, regions: &[Aabb]) {
        let mut sleepers = Vec::new();
        for slot in &self.slots {
            if let Some(b) = &slot.body {
                if b.sleeping && b.id != id {
                    let bounds = self.margin_aabb(b);
                    if regions.iter().any(|r| r.overlaps(&bounds)) {
                        sleepers.push(b.id);
                    }
                }
            }
        }
        for s in sleepers {
            self.activate(s);
        }
        let neighbours: Vec<BodyId> = self
            .cache
            .keys()
            .filter_map(|&(a, b, _)| {
                if a == id {
                    Some(b)
                } else if b == id {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        self.cache.retain(|&(a, b, _), _| a != id && b != id);
        for n in neighbours {
            self.activate(n);
        }
    }

    /// Teleports a body. Contacts are rebuilt at the next step.
    pub fn set_transform(
        &mut self,
        id: BodyId,
        position: Vec3,
        rotation: Quat,
    ) -> Result<(), RigidError> {
        if !position.is_finite() || !rotation.is_finite() || rotation.length_squared() <= 1.0e-12 {
            return Err(RigidError::InvalidTransform);
        }
        let before = self.region_of(id)?;
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        body.position = position;
        body.rotation = rotation.normalized();
        if body.motion_type != MotionType::Static {
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        let after = self.region_of(id)?;
        self.forget_contacts(id, &[before, after]);
        Ok(())
    }

    /// Sets a kinematic body's velocities so that it reaches the target pose after `dt`.
    pub fn move_kinematic(
        &mut self,
        id: BodyId,
        target_position: Vec3,
        target_rotation: Quat,
        dt: f32,
    ) -> Result<(), RigidError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        if !target_position.is_finite() || !target_rotation.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.motion_type != MotionType::Kinematic {
            return Err(RigidError::WrongMotionType);
        }
        let com_now = body.center_of_mass();
        let target = target_rotation.normalized();
        let com_target = target_position + target.rotate_vec3(body.com_local);
        body.linear_velocity = (com_target - com_now) / dt;
        let mut delta = target * body.rotation.inverse();
        if delta.w < 0.0 {
            delta = Quat::new(-delta.x, -delta.y, -delta.z, -delta.w);
        }
        let s = Vec3::new(delta.x, delta.y, delta.z);
        let sin = s.length();
        body.angular_velocity = if sin > 1.0e-9 {
            s / sin * (2.0 * sin.atan2(delta.w) / dt)
        } else {
            Vec3::ZERO
        };
        body.sleeping = false;
        body.sleep_timer = 0.0;
        Ok(())
    }

    /// Accumulates a force at the centre of mass for the next step.
    pub fn add_force(&mut self, id: BodyId, force: Vec3) -> Result<(), RigidError> {
        if !force.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.is_dynamic() {
            body.force += force;
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        Ok(())
    }

    /// Accumulates a torque for the next step.
    pub fn add_torque(&mut self, id: BodyId, torque: Vec3) -> Result<(), RigidError> {
        if !torque.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.is_dynamic() {
            body.torque += torque;
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        Ok(())
    }

    /// Applies an instantaneous impulse at a world point.
    pub fn add_impulse_at(
        &mut self,
        id: BodyId,
        impulse: Vec3,
        point: Vec3,
    ) -> Result<(), RigidError> {
        if !impulse.is_finite() || !point.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        let body = self.body_mut(id).ok_or(RigidError::UnknownBody)?;
        if body.is_dynamic() {
            let r = point - body.center_of_mass();
            let inv_i = body.inv_inertia_world();
            body.linear_velocity += impulse * body.inv_mass;
            body.angular_velocity += inv_i.mul_vec(r.cross(impulse));
            body.sleeping = false;
            body.sleep_timer = 0.0;
        }
        Ok(())
    }

    /// Contact events of the last step, ordered by body pair.
    pub fn contact_events(&self) -> &[ContactEvent] {
        &self.events
    }

    /// Every hit of the ray, nearest first (one per body).
    pub fn cast_ray_all(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        layer_mask: u32,
    ) -> Vec<RayHit> {
        let dir = direction.normalized();
        if !origin.is_finite()
            || dir == Vec3::ZERO
            || !max_distance.is_finite()
            || max_distance <= 0.0
        {
            return Vec::new();
        }
        let ray = dir * max_distance;
        let mut hits = Vec::new();
        for body in self.bodies().filter(|b| b.layer.bit() & layer_mask != 0) {
            let rot = Mat3::from_quat(body.rotation);
            if body
                .shape
                .world_aabb(body.position, &rot)
                .ray_entry(origin, ray, 1.0)
                .is_none()
            {
                continue;
            }
            let rt = rot.transpose();
            if let Some((t, n)) = body
                .shape
                .cast_ray(rt.mul_vec(origin - body.position), rt.mul_vec(ray))
            {
                hits.push(RayHit {
                    body: body.id,
                    fraction: t,
                    distance: t * max_distance,
                    point: origin + ray * t,
                    normal: rot.mul_vec(n),
                    user_data: body.user_data,
                });
            }
        }
        hits.sort_by(|a, b| a.fraction.total_cmp(&b.fraction).then(a.body.cmp(&b.body)));
        hits
    }

    /// First body hit by `shape` (convex or compound) moved from its pose by `displacement`.
    /// Bodies already overlapping at the start are reported at fraction `0`.
    pub fn cast_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        displacement: Vec3,
        layer_mask: u32,
        ignore: Option<BodyId>,
    ) -> Result<Option<ShapeCastHit>, RigidError> {
        self.cast_shape_filtered(shape, position, rotation, displacement, &|body| {
            Some(body.id) != ignore && body.layer.bit() & layer_mask != 0
        })
    }

    /// [`Self::cast_shape`] against the bodies accepted by `filter`.
    pub fn cast_shape_filtered(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        displacement: Vec3,
        filter: &dyn Fn(&Body) -> bool,
    ) -> Result<Option<ShapeCastHit>, RigidError> {
        shape.validate()?;
        if !shape.can_be_dynamic()
            || !position.is_finite()
            || !rotation.is_finite()
            || !displacement.is_finite()
        {
            return Err(RigidError::InvalidShape);
        }
        let rotation = rotation.normalized();
        let mut best: Option<ShapeCastHit> = None;
        let moving = Placed::new(shape, position, rotation);
        let mut pieces: Vec<(Shape, Vec3, Quat)> = Vec::new();
        collect_pieces(&moving, &mut pieces);
        for body in self.bodies() {
            if !filter(body) {
                continue;
            }
            let target = Placed::new(&body.shape, body.position, body.rotation);
            for (piece, p, q) in &pieces {
                let piece_box = piece
                    .world_aabb(*p, &Mat3::from_quat(*q))
                    .swept(displacement);
                for_each_convex(&target, &piece_box.expanded(1.0e-3), &mut |convex, face| {
                    if let Some((t, point, normal)) =
                        cast_convex(piece, *p, *q, displacement, convex, face)
                    {
                        let better = best.is_none_or(|b| {
                            t < b.fraction || (t == b.fraction && body.id < b.body)
                        });
                        if better {
                            best = Some(ShapeCastHit {
                                body: body.id,
                                fraction: t,
                                point,
                                normal,
                                user_data: body.user_data,
                            });
                        }
                    }
                });
            }
        }
        Ok(best)
    }

    /// Penetrating contacts between `shape` (convex or compound) and the bodies accepted by
    /// `filter`, one per body with its deepest point. Normals point from the body towards
    /// the shape.
    pub fn collide_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        filter: &dyn Fn(&Body) -> bool,
    ) -> Result<Vec<ShapeContact>, RigidError> {
        shape.validate()?;
        if !shape.can_be_dynamic() || !position.is_finite() || !rotation.is_finite() {
            return Err(RigidError::InvalidShape);
        }
        let probe = Placed::new(shape, position, rotation.normalized());
        let mut out = Vec::new();
        for body in self.bodies() {
            if !filter(body) {
                continue;
            }
            let target = Placed::new(&body.shape, body.position, body.rotation);
            let mut found = Vec::new();
            collide_shapes(&probe, &target, 0.0, &mut found);
            let mut best: Option<ShapeContact> = None;
            for (_, m) in &found {
                for p in &m.points {
                    if p.depth > 0.0 && best.is_none_or(|b| p.depth > b.depth) {
                        best = Some(ShapeContact {
                            body: body.id,
                            normal: m.normal * -1.0,
                            depth: p.depth,
                            point: p.position_b,
                        });
                    }
                }
            }
            out.extend(best);
        }
        Ok(out)
    }

    /// Bodies overlapping `shape` (convex or compound) at the given pose.
    pub fn overlap_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        layer_mask: u32,
    ) -> Result<Vec<BodyId>, RigidError> {
        shape.validate()?;
        if !shape.can_be_dynamic() || !position.is_finite() || !rotation.is_finite() {
            return Err(RigidError::InvalidShape);
        }
        let probe = Placed::new(shape, position, rotation.normalized());
        let mut pieces: Vec<(Shape, Vec3, Quat)> = Vec::new();
        collect_pieces(&probe, &mut pieces);
        let mut out = Vec::new();
        for body in self.bodies() {
            if body.layer.bit() & layer_mask == 0 {
                continue;
            }
            let target = Placed::new(&body.shape, body.position, body.rotation);
            let mut hit = false;
            for (piece, p, q) in &pieces {
                let placed = Placed::new(piece, *p, *q);
                for_each_convex(&target, &placed.aabb(), &mut |convex, _| {
                    hit = hit || convex_overlap(&placed, convex);
                });
            }
            if hit {
                out.push(body.id);
            }
        }
        Ok(out)
    }

    /// Bodies whose solid volume contains `point`. Triangle geometry has no volume and is
    /// never reported.
    pub fn bodies_at_point(&self, point: Vec3, layer_mask: u32) -> Vec<BodyId> {
        if !point.is_finite() {
            return Vec::new();
        }
        let probe_shape = Shape::Sphere { radius: 0.0 };
        let probe = Placed::new(&probe_shape, point, Quat::IDENTITY);
        let region = Aabb::new(point, point);
        let mut out = Vec::new();
        for body in self.bodies() {
            if body.layer.bit() & layer_mask == 0 || !body.shape.can_be_dynamic() {
                continue;
            }
            let target = Placed::new(&body.shape, body.position, body.rotation);
            let mut inside = false;
            for_each_convex(&target, &region, &mut |convex, _| {
                inside = inside || convex_overlap(&probe, convex);
            });
            if inside {
                out.push(body.id);
            }
        }
        out
    }

    /// Closest hit of the ray `origin + direction * t`, `t` in `[0, max_distance]`, against
    /// bodies whose layer bit is set in `layer_mask`. `direction` need not be normalised.
    pub fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        layer_mask: u32,
    ) -> Option<RayHit> {
        let dir = direction.normalized();
        if !origin.is_finite()
            || dir == Vec3::ZERO
            || !max_distance.is_finite()
            || max_distance <= 0.0
        {
            return None;
        }
        let ray = dir * max_distance;
        let mut best: Option<RayHit> = None;
        for body in self.bodies() {
            if body.layer.bit() & layer_mask == 0 {
                continue;
            }
            let rot = Mat3::from_quat(body.rotation);
            let limit = best.map_or(1.0, |b| b.fraction);
            if body
                .shape
                .world_aabb(body.position, &rot)
                .ray_entry(origin, ray, limit)
                .is_none()
            {
                continue;
            }
            let rt = rot.transpose();
            let local_origin = rt.mul_vec(origin - body.position);
            let local_dir = rt.mul_vec(ray);
            if let Some((t, n)) = body
                .shape
                .cast_ray(local_origin, local_dir)
                .filter(|&(t, _)| t < limit)
            {
                best = Some(RayHit {
                    body: body.id,
                    fraction: t,
                    distance: t * max_distance,
                    point: origin + ray * t,
                    normal: rot.mul_vec(n),
                    user_data: body.user_data,
                });
            }
        }
        best
    }

    /// Adds a constraint and wakes its bodies. Points and axes are read in world space from the
    /// bodies' current poses.
    pub fn add_constraint(
        &mut self,
        settings: ConstraintSettings,
    ) -> Result<ConstraintId, RigidError> {
        let a = self.body(settings.body_a).ok_or(RigidError::UnknownBody)?;
        let pose_a = Pose {
            com: a.center_of_mass(),
            rotation: a.rotation,
        };
        let (pose_b, b_dynamic) = match settings.body_b {
            Some(id) => {
                if id == settings.body_a {
                    return Err(RigidError::InvalidConstraint);
                }
                let b = self.body(id).ok_or(RigidError::UnknownBody)?;
                (
                    Pose {
                        com: b.center_of_mass(),
                        rotation: b.rotation,
                    },
                    b.is_dynamic(),
                )
            }
            None => (
                Pose {
                    com: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                },
                false,
            ),
        };
        if !a.is_dynamic() && !b_dynamic {
            return Err(RigidError::InvalidConstraint);
        }
        let (index, generation) = match self.free_joints.pop() {
            Some(index) => (index, self.joints[index as usize].generation),
            None => {
                let index =
                    u32::try_from(self.joints.len()).map_err(|_| RigidError::TooManyBodies)?;
                self.joints.push(ConstraintSlot {
                    generation: 0,
                    constraint: None,
                });
                (index, 0)
            }
        };
        let id = ConstraintId { index, generation };
        match Constraint::new(id, settings, pose_a, pose_b) {
            Ok(c) => {
                self.joints[index as usize].constraint = Some(c);
                self.activate(settings.body_a);
                if let Some(b) = settings.body_b {
                    self.activate(b);
                }
                Ok(id)
            }
            Err(e) => {
                self.free_joints.push(index);
                Err(e)
            }
        }
    }

    pub fn remove_constraint(&mut self, id: ConstraintId) -> Option<Constraint> {
        let slot = self.joints.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        let c = slot.constraint.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free_joints.push(id.index);
        self.activate(c.settings.body_a);
        if let Some(b) = c.settings.body_b {
            self.activate(b);
        }
        Some(c)
    }

    pub fn constraint(&self, id: ConstraintId) -> Option<&Constraint> {
        self.joints
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.constraint.as_ref())
    }

    fn constraint_mut(&mut self, id: ConstraintId) -> Option<&mut Constraint> {
        self.joints
            .get_mut(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.constraint.as_mut())
    }

    /// Constraints in storage order.
    pub fn constraints(&self) -> impl Iterator<Item = &Constraint> {
        self.joints.iter().filter_map(|s| s.constraint.as_ref())
    }

    pub fn set_constraint_enabled(
        &mut self,
        id: ConstraintId,
        enabled: bool,
    ) -> Result<(), RigidError> {
        let c = self
            .constraint_mut(id)
            .ok_or(RigidError::UnknownConstraint)?;
        c.enabled = enabled;
        c.impulses = Default::default();
        let (a, b) = (c.settings.body_a, c.settings.body_b);
        self.activate(a);
        if let Some(b) = b {
            self.activate(b);
        }
        Ok(())
    }

    /// Replaces the motor of a hinge or slider.
    pub fn set_motor(&mut self, id: ConstraintId, motor: Motor) -> Result<(), RigidError> {
        let c = self
            .constraint_mut(id)
            .ok_or(RigidError::UnknownConstraint)?;
        let mut settings = c.settings;
        match &mut settings.kind {
            super::joint::ConstraintKind::Hinge { motor: m, .. }
            | super::joint::ConstraintKind::Slider { motor: m, .. } => *m = motor,
            _ => return Err(RigidError::InvalidConstraint),
        }
        // Validate through the constructor rules with the current frames kept.
        let probe = Constraint::new(
            c.id,
            settings,
            Pose {
                com: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            },
            Pose {
                com: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            },
        );
        probe?;
        c.settings = settings;
        let (a, b) = (c.settings.body_a, c.settings.body_b);
        self.activate(a);
        if let Some(b) = b {
            self.activate(b);
        }
        Ok(())
    }

    /// Current hinge angle (rad), slider position (m) or distance (m) of a constraint.
    pub fn constraint_value(&self, id: ConstraintId) -> Option<f32> {
        let c = self.constraint(id)?;
        let pose = |id: Option<BodyId>| match id {
            Some(id) => self.solver_pose(Some(id)),
            None => Some(SolverBody::WORLD),
        };
        let (a, b) = (pose(c.inner_a)?, pose(c.inner_b)?);
        c.measure(&a, &b)
    }

    fn solver_pose(&self, id: Option<BodyId>) -> Option<SolverBody> {
        let b = self.body(id?)?;
        Some(SolverBody {
            com: b.center_of_mass(),
            rotation: b.rotation,
            ..SolverBody::WORLD
        })
    }

    fn slot_of(&self, id: BodyId) -> Option<usize> {
        self.body(id).map(|_| id.index as usize)
    }

    /// Wakes sleeping bodies held by a constraint to a moving body.
    fn wake_jointed_bodies(&mut self) {
        let mut wake = Vec::new();
        for c in self.constraints().filter(|c| c.is_active()) {
            let Some(b_id) = c.settings.body_b else {
                continue;
            };
            let (Some(a), Some(b)) = (self.body(c.settings.body_a), self.body(b_id)) else {
                continue;
            };
            if a.sleeping && b.is_active() && b.motion_type != MotionType::Static {
                wake.push(a.id);
            }
            if b.sleeping && a.is_active() && a.motion_type != MotionType::Static {
                wake.push(b.id);
            }
        }
        for id in wake {
            self.activate(id);
        }
    }

    /// Slot pairs that must not collide because a constraint joins them.
    fn jointed_pairs(&self) -> std::collections::BTreeSet<(usize, usize)> {
        self.constraints()
            .filter(|c| c.is_active() && !c.settings.collide_connected)
            .filter_map(|c| {
                let a = self.slot_of(c.settings.body_a)?;
                let b = self.slot_of(c.settings.body_b?)?;
                Some((a.min(b), a.max(b)))
            })
            .collect()
    }

    fn prepare_joints(&self, bodies: &[SolverBody], dt: f32) -> Vec<PreparedJoint> {
        let mut out = Vec::new();
        for (index, slot) in self.joints.iter().enumerate() {
            let Some(c) = slot.constraint.as_ref().filter(|c| c.is_active()) else {
                continue;
            };
            let slot = |id: Option<BodyId>| match id {
                Some(id) => self.slot_of(id).map(Some),
                None => Some(None),
            };
            let (Some(a), Some(b)) = (slot(c.inner_a), slot(c.inner_b)) else {
                continue;
            };
            let active = |i: Option<usize>| {
                i.and_then(|i| self.slots[i].body.as_ref())
                    .is_some_and(|b| b.is_active())
            };
            if !active(a) && !active(b) {
                continue;
            }
            let sa = a.map_or(SolverBody::WORLD, |i| bodies[i]);
            let sb = b.map_or(SolverBody::WORLD, |i| bodies[i]);
            let rows = c.rows(&sa, &sb, dt);
            out.push(PreparedJoint { index, a, b, rows });
        }
        out
    }

    /// Advances the simulation by `dt` seconds.
    pub fn step(&mut self, dt: f32) -> Result<StepStats, RigidError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        let settings = self.settings;
        self.wake_jointed_bodies();
        self.integrate_velocities(dt);
        let pairs = self.broad_phase(dt);
        let (manifolds, sensor_manifolds): (Vec<_>, Vec<_>) = self
            .narrow_phase(&pairs)
            .into_iter()
            .partition(|((a, b, _), _)| {
                !(self.body(*a).is_some_and(|x| x.is_sensor)
                    || self.body(*b).is_some_and(|x| x.is_sensor))
            });

        let mut solver_bodies: Vec<SolverBody> = self
            .slots
            .iter()
            .map(|slot| match &slot.body {
                Some(b) if b.is_active() => SolverBody {
                    v: b.linear_velocity,
                    w: b.angular_velocity,
                    com: b.center_of_mass(),
                    rotation: b.rotation,
                    inv_mass: b.inv_mass,
                    inv_inertia: b.inv_inertia_world(),
                },
                Some(b) => SolverBody {
                    v: Vec3::ZERO,
                    w: Vec3::ZERO,
                    com: b.center_of_mass(),
                    rotation: b.rotation,
                    inv_mass: 0.0,
                    inv_inertia: Mat3::ZERO,
                },
                None => SolverBody {
                    v: Vec3::ZERO,
                    w: Vec3::ZERO,
                    com: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    inv_mass: 0.0,
                    inv_inertia: Mat3::ZERO,
                },
            })
            .collect();

        let mut constraints = self.build_constraints(&manifolds, &solver_bodies, dt);
        let joints = self.prepare_joints(&solver_bodies, dt);
        if settings.warm_starting {
            for j in &joints {
                if let Some(c) = self.joints[j.index].constraint.as_ref() {
                    with_pair(&mut solver_bodies, j.a, j.b, |a, b| {
                        c.warm_start(&j.rows, a, b)
                    });
                }
            }
            for c in &constraints {
                for p in &c.points {
                    let impulse = c.normal * p.normal_impulse
                        + c.tangents[0] * p.tangent_impulse[0]
                        + c.tangents[1] * p.tangent_impulse[1];
                    apply_impulse(&mut solver_bodies, c.a, c.b, p.r_a, p.r_b, impulse);
                }
            }
        }
        for _ in 0..settings.velocity_iterations {
            for j in &joints {
                if let Some(c) = self.joints[j.index].constraint.as_mut() {
                    with_pair(&mut solver_bodies, j.a, j.b, |a, b| {
                        c.solve_velocity(&j.rows, a, b)
                    });
                }
            }
            for c in constraints.iter_mut() {
                solve_velocity(&mut solver_bodies, c);
            }
        }
        for j in &joints {
            if let Some(c) = self.joints[j.index].constraint.as_mut() {
                c.finish_step(&j.rows);
            }
        }

        // Remember impulses for the next step.
        let mut cache = BTreeMap::new();
        for (c, (pair, _)) in constraints.iter().zip(manifolds.iter()) {
            cache.insert(
                *pair,
                c.points
                    .iter()
                    .map(|p| CachedPoint {
                        local_a: p.local_a,
                        normal_impulse: p.normal_impulse,
                        tangent_impulse: p.tangent_impulse,
                    })
                    .collect::<Vec<_>>(),
            );
        }

        // Integrate positions of moving bodies; fast swept bodies stop at their first impact.
        let swept = self.sweep_fast_bodies(&solver_bodies, dt);
        for (i, (slot, sb)) in self.slots.iter().zip(solver_bodies.iter_mut()).enumerate() {
            if slot.body.as_ref().is_some_and(|b| b.is_active()) {
                match swept.iter().find(|s| s.0 == i) {
                    Some(&(_, fraction, normal)) => {
                        sb.com += sb.v * (dt * fraction);
                        let vn = sb.v.dot(normal);
                        if vn < 0.0 {
                            sb.v -= normal * vn;
                        }
                    }
                    None => sb.com += sb.v * dt,
                }
                sb.rotation = integrate_rotation(sb.rotation, sb.w, dt);
            }
        }
        for _ in 0..settings.position_iterations {
            for j in &joints {
                if let Some(c) = self.joints[j.index].constraint.as_ref() {
                    with_pair(&mut solver_bodies, j.a, j.b, |a, b| {
                        c.solve_position(
                            a,
                            b,
                            dt,
                            settings.baumgarte,
                            settings.max_penetration_correction,
                        )
                    });
                }
            }
            for c in &constraints {
                solve_position(&mut solver_bodies, c, &settings);
            }
        }

        // Write back.
        for (slot, sb) in self.slots.iter_mut().zip(solver_bodies.iter()) {
            if let Some(b) = slot.body.as_mut().filter(|b| b.is_active()) {
                b.linear_velocity = sb.v;
                b.angular_velocity = sb.w;
                b.rotation = sb.rotation.normalized();
                b.position = sb.com - b.rotation.rotate_vec3(b.com_local);
            }
        }

        self.update_sleep(&constraints, dt);

        self.cache = cache;
        let mut stats = StepStats {
            broad_pairs: pairs.len(),
            manifolds: manifolds.len(),
            contact_points: manifolds.iter().map(|(_, m)| m.points.len()).sum(),
            ..StepStats::default()
        };
        for b in self.bodies() {
            if b.motion_type != MotionType::Static {
                if b.sleeping {
                    stats.sleeping_bodies += 1;
                } else {
                    stats.active_bodies += 1;
                }
            }
        }
        let mut contacts: Vec<Contact> = manifolds
            .into_iter()
            .map(|((a, b, sub_shapes), manifold)| Contact {
                body_a: a,
                body_b: b,
                sub_shapes,
                is_sensor: false,
                manifold,
            })
            .collect();
        contacts.extend(
            sensor_manifolds
                .into_iter()
                .map(|((a, b, sub_shapes), manifold)| Contact {
                    body_a: a,
                    body_b: b,
                    sub_shapes,
                    is_sensor: true,
                    manifold,
                }),
        );
        contacts.sort_by_key(|c| (c.body_a, c.body_b, c.sub_shapes));
        self.contacts = contacts;
        self.update_events();
        self.stats = stats;
        Ok(stats)
    }

    /// Sweeps linear-cast bodies whose move this step exceeds half their inner radius. Returns
    /// `(slot, allowed fraction, surface normal)` for those that would hit something.
    fn sweep_fast_bodies(&self, bodies: &[SolverBody], dt: f32) -> Vec<(usize, f32, Vec3)> {
        let jointed = self.jointed_pairs();
        let mut out = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(b) = slot.body.as_ref() else {
                continue;
            };
            if !b.is_dynamic()
                || b.sleeping
                || b.is_sensor
                || b.motion_quality != MotionQuality::LinearCast
            {
                continue;
            }
            let displacement = bodies[i].v * dt;
            let travel = displacement.length();
            if travel <= 0.5 * b.shape.inner_radius() {
                continue;
            }
            let mut best: Option<(f32, Vec3)> = None;
            let moving = Placed::new(&b.shape, b.position, b.rotation);
            let mut pieces: Vec<(Shape, Vec3, Quat)> = Vec::new();
            collect_pieces(&moving, &mut pieces);
            for (j, other_slot) in self.slots.iter().enumerate() {
                let Some(o) = other_slot.body.as_ref() else {
                    continue;
                };
                if i == j
                    || o.is_sensor
                    || !self.layers.collides(b.layer, o.layer)
                    || jointed.contains(&(i.min(j), i.max(j)))
                {
                    continue;
                }
                let target = Placed::new(&o.shape, o.position, o.rotation);
                for (piece, p, q) in &pieces {
                    let region = piece
                        .world_aabb(*p, &Mat3::from_quat(*q))
                        .swept(displacement);
                    for_each_convex(&target, &region, &mut |convex, face| {
                        if let Some((t, _, normal)) =
                            cast_convex(piece, *p, *q, displacement, convex, face)
                        {
                            // Already touching: the contact solver handles it.
                            if t > 0.0 && best.is_none_or(|(bt, _)| t < bt) {
                                best = Some((t, normal));
                            }
                        }
                    });
                }
            }
            if let Some((t, normal)) = best {
                let backoff = (self.settings.speculative_distance * 0.5) / travel;
                out.push((i, (t - backoff).max(0.0), normal));
            }
        }
        out
    }

    /// Compares touching pairs with the previous step. Pairs involving a body that fell
    /// asleep keep their state silently.
    fn update_events(&mut self) {
        let mut now: BTreeMap<(BodyId, BodyId), bool> = BTreeMap::new();
        for c in &self.contacts {
            let touching = c.manifold.points.iter().any(|p| p.depth >= 0.0);
            if touching {
                let entry = now.entry((c.body_a, c.body_b)).or_insert(c.is_sensor);
                *entry |= c.is_sensor;
            }
        }
        let mut events = Vec::new();
        for (&(a, b), &sensor) in &now {
            let kind = if self.touching.contains_key(&(a, b)) {
                ContactEventKind::Persisted
            } else {
                ContactEventKind::Added
            };
            events.push(ContactEvent {
                kind,
                body_a: a,
                body_b: b,
                is_sensor: sensor,
            });
        }
        for (&(a, b), &sensor) in &self.touching {
            if now.contains_key(&(a, b)) {
                continue;
            }
            let asleep = |id: BodyId| self.body(id).is_some_and(|x| x.sleeping);
            let alive = self.body(a).is_some() && self.body(b).is_some();
            if alive && (asleep(a) || asleep(b)) {
                now.insert((a, b), sensor);
                continue;
            }
            events.push(ContactEvent {
                kind: ContactEventKind::Removed,
                body_a: a,
                body_b: b,
                is_sensor: sensor,
            });
        }
        events.sort_by_key(|e| (e.body_a, e.body_b));
        self.touching = now;
        self.events = events;
    }

    fn integrate_velocities(&mut self, dt: f32) {
        let gravity = self.settings.gravity;
        for slot in self.slots.iter_mut() {
            let Some(b) = slot.body.as_mut() else {
                continue;
            };
            if !b.is_dynamic() || b.sleeping {
                b.force = Vec3::ZERO;
                b.torque = Vec3::ZERO;
                continue;
            }
            let inv_i = b.inv_inertia_world();
            b.linear_velocity += (gravity * b.gravity_factor + b.force * b.inv_mass) * dt;
            b.angular_velocity += inv_i.mul_vec(b.torque) * dt;
            b.linear_velocity *= (1.0 - b.linear_damping * dt).max(0.0);
            b.angular_velocity *= (1.0 - b.angular_damping * dt).max(0.0);
            let lv = b.linear_velocity.length();
            if lv > b.max_linear_velocity {
                b.linear_velocity *= b.max_linear_velocity / lv;
            }
            let av = b.angular_velocity.length();
            if av > b.max_angular_velocity {
                b.angular_velocity *= b.max_angular_velocity / av;
            }
            b.force = Vec3::ZERO;
            b.torque = Vec3::ZERO;
        }
    }

    /// Sorted sweep along X over swept, margin-expanded bounds. Returns slot pairs `(low, high)`.
    fn broad_phase(&self, dt: f32) -> Vec<(usize, usize)> {
        let margin = self.settings.speculative_distance;
        let mut entries: Vec<(usize, Aabb)> = Vec::with_capacity(self.slots.len());
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(b) = &slot.body else { continue };
            let mut aabb = b
                .shape
                .world_aabb(b.position, &Mat3::from_quat(b.rotation))
                .expanded(margin);
            if b.is_active() {
                aabb = aabb.swept(b.linear_velocity * dt);
            }
            entries.push((i, aabb));
        }
        entries.sort_by(|x, y| x.1.min.x.total_cmp(&y.1.min.x).then(x.0.cmp(&y.0)));
        let jointed = self.jointed_pairs();
        let mut pairs = Vec::new();
        for i in 0..entries.len() {
            let (si, ai) = entries[i];
            for &(sj, aj) in &entries[i + 1..] {
                if aj.min.x > ai.max.x {
                    break;
                }
                if !ai.overlaps(&aj) {
                    continue;
                }
                let (Some(a), Some(b)) = (&self.slots[si].body, &self.slots[sj].body) else {
                    continue;
                };
                if !a.is_dynamic() && !b.is_dynamic() {
                    continue;
                }
                if !a.is_active() && !b.is_active() {
                    continue;
                }
                if !self.layers.collides(a.layer, b.layer) {
                    continue;
                }
                let pair = (si.min(sj), si.max(sj));
                if !jointed.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
        pairs.sort_unstable();
        pairs
    }

    fn narrow_phase(&mut self, pairs: &[(usize, usize)]) -> Vec<(PairKey, ContactManifold)> {
        let margin = self.settings.speculative_distance;
        let mut out = Vec::new();
        let mut wake: Vec<usize> = Vec::new();
        for &(ia, ib) in pairs {
            let (Some(a), Some(b)) = (&self.slots[ia].body, &self.slots[ib].body) else {
                continue;
            };
            let pa = Placed::new(&a.shape, a.position, a.rotation);
            let pb = Placed::new(&b.shape, b.position, b.rotation);
            let mut found = Vec::new();
            collide_shapes(&pa, &pb, margin, &mut found);
            if found.is_empty() {
                continue;
            }
            let moving = |x: &Body| {
                x.is_active()
                    && (x.is_dynamic()
                        || x.linear_velocity.length_squared() > 0.0
                        || x.angular_velocity.length_squared() > 0.0)
            };
            if a.sleeping && moving(b) {
                wake.push(ia);
            }
            if b.sleeping && moving(a) {
                wake.push(ib);
            }
            for (sub, manifold) in found {
                out.push(((a.id, b.id, sub), manifold, ia, ib));
            }
        }
        for i in wake {
            if let Some(b) = self.slots[i].body.as_mut() {
                b.sleeping = false;
                b.sleep_timer = 0.0;
            }
        }
        out.into_iter()
            .filter(|(_, _, ia, ib)| {
                let active = |i: usize| self.slots[i].body.as_ref().is_some_and(|b| b.is_active());
                active(*ia) || active(*ib)
            })
            .map(|(k, m, _, _)| (k, m))
            .collect()
    }

    fn build_constraints(
        &self,
        manifolds: &[(PairKey, ContactManifold)],
        bodies: &[SolverBody],
        dt: f32,
    ) -> Vec<SolverContact> {
        let s = &self.settings;
        let match_sq = s.contact_match_distance * s.contact_match_distance;
        let mut out = Vec::with_capacity(manifolds.len());
        for (key, m) in manifolds {
            let (id_a, id_b, _) = key;
            let (ia, ib) = (id_a.index as usize, id_b.index as usize);
            let (Some(a), Some(b)) = (&self.slots[ia].body, &self.slots[ib].body) else {
                continue;
            };
            let (ba, bb) = (bodies[ia], bodies[ib]);
            let n = m.normal;
            let (t1, t2) = orthonormal_basis(n);
            let friction = (a.friction * b.friction).sqrt();
            let restitution = a.restitution.max(b.restitution);
            let cached = self.cache.get(key);
            let rot_a_t = Mat3::from_quat(ba.rotation).transpose();
            let rot_b_t = Mat3::from_quat(bb.rotation).transpose();
            let mut points = Vec::with_capacity(m.points.len());
            for cp in &m.points {
                let r_a = cp.position_a - ba.com;
                let r_b = cp.position_b - bb.com;
                let local_a = rot_a_t.mul_vec(r_a);
                let local_b = rot_b_t.mul_vec(r_b);
                let eff = |dir: Vec3| {
                    let ca = r_a.cross(dir);
                    let cb = r_b.cross(dir);
                    let k = ba.inv_mass
                        + bb.inv_mass
                        + ba.inv_inertia.mul_vec(ca).dot(ca)
                        + bb.inv_inertia.mul_vec(cb).dot(cb);
                    if k > 0.0 { 1.0 / k } else { 0.0 }
                };
                let rel = (bb.v + bb.w.cross(r_b)) - (ba.v + ba.w.cross(r_a));
                let vn = rel.dot(n);
                let mut target = if cp.depth < 0.0 { cp.depth / dt } else { 0.0 };
                if restitution > 0.0 && vn < -s.restitution_threshold {
                    target = target.max(-restitution * vn);
                }
                let (mut ni, mut ti) = (0.0, [0.0, 0.0]);
                if let Some(prev) = cached {
                    let mut best = match_sq;
                    for c in prev {
                        let d = (c.local_a - local_a).length_squared();
                        if d <= best {
                            best = d;
                            ni = c.normal_impulse;
                            ti = c.tangent_impulse;
                        }
                    }
                }
                points.push(SolverPoint {
                    r_a,
                    r_b,
                    local_a,
                    local_b,
                    normal_mass: eff(n),
                    tangent_mass: [eff(t1), eff(t2)],
                    target_velocity: target,
                    normal_impulse: ni,
                    tangent_impulse: ti,
                });
            }
            out.push(SolverContact {
                a: ia,
                b: ib,
                normal: n,
                tangents: [t1, t2],
                friction,
                points,
            });
        }
        out
    }

    fn update_sleep(&mut self, constraints: &[SolverContact], dt: f32) {
        let s = self.settings;
        let lin_sq = s.sleep_linear_threshold * s.sleep_linear_threshold;
        let ang_sq = s.sleep_angular_threshold * s.sleep_angular_threshold;
        for slot in self.slots.iter_mut() {
            let Some(b) = slot.body.as_mut() else {
                continue;
            };
            if !b.is_dynamic() || b.sleeping {
                continue;
            }
            if b.linear_velocity.length_squared() < lin_sq
                && b.angular_velocity.length_squared() < ang_sq
            {
                b.sleep_timer += dt;
            } else {
                b.sleep_timer = 0.0;
            }
        }
        // Islands: dynamic bodies linked by contacts.
        let n = self.slots.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let dynamic =
            |slots: &[Slot], i: usize| slots[i].body.as_ref().is_some_and(|b| b.is_dynamic());
        let mut links: Vec<(usize, usize)> = constraints.iter().map(|c| (c.a, c.b)).collect();
        for c in self.constraints().filter(|c| c.is_active()) {
            if let (Some(a), Some(b)) = (
                self.slot_of(c.settings.body_a),
                c.settings.body_b.and_then(|b| self.slot_of(b)),
            ) {
                links.push((a, b));
            }
        }
        for (a, b) in links {
            if dynamic(&self.slots, a) && dynamic(&self.slots, b) {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra != rb {
                    parent[ra.max(rb)] = ra.min(rb);
                }
            }
        }
        // An island may sleep only if every member may.
        let mut can_sleep = vec![true; n];
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(b) = &slot.body else {
                continue;
            };
            if !b.is_dynamic() || b.sleeping {
                continue;
            }
            let r = find(&mut parent, i);
            if !b.allow_sleeping || b.sleep_timer < s.time_before_sleep {
                can_sleep[r] = false;
            }
        }
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let r = find(&mut parent, i);
            let Some(b) = slot.body.as_mut() else {
                continue;
            };
            if b.is_dynamic() && !b.sleeping && can_sleep[r] {
                b.sleeping = true;
                b.linear_velocity = Vec3::ZERO;
                b.angular_velocity = Vec3::ZERO;
            }
        }
    }
}

fn apply_impulse(
    bodies: &mut [SolverBody],
    a: usize,
    b: usize,
    r_a: Vec3,
    r_b: Vec3,
    impulse: Vec3,
) {
    let ba = &mut bodies[a];
    ba.v -= impulse * ba.inv_mass;
    ba.w -= ba.inv_inertia.mul_vec(r_a.cross(impulse));
    let bb = &mut bodies[b];
    bb.v += impulse * bb.inv_mass;
    bb.w += bb.inv_inertia.mul_vec(r_b.cross(impulse));
}

fn relative_velocity(bodies: &[SolverBody], a: usize, b: usize, r_a: Vec3, r_b: Vec3) -> Vec3 {
    let (ba, bb) = (&bodies[a], &bodies[b]);
    (bb.v + bb.w.cross(r_b)) - (ba.v + ba.w.cross(r_a))
}

fn solve_velocity(bodies: &mut [SolverBody], c: &mut SolverContact) {
    for p in c.points.iter_mut() {
        // Friction, bounded by the current normal impulse (circular cone).
        let rel = relative_velocity(bodies, c.a, c.b, p.r_a, p.r_b);
        let old = p.tangent_impulse;
        let mut new = [
            old[0] - rel.dot(c.tangents[0]) * p.tangent_mass[0],
            old[1] - rel.dot(c.tangents[1]) * p.tangent_mass[1],
        ];
        let limit = c.friction * p.normal_impulse;
        let len = (new[0] * new[0] + new[1] * new[1]).sqrt();
        if len > limit {
            let s = if len > 0.0 { limit / len } else { 0.0 };
            new = [new[0] * s, new[1] * s];
        }
        p.tangent_impulse = new;
        let delta = c.tangents[0] * (new[0] - old[0]) + c.tangents[1] * (new[1] - old[1]);
        apply_impulse(bodies, c.a, c.b, p.r_a, p.r_b, delta);
    }
    for p in c.points.iter_mut() {
        let rel = relative_velocity(bodies, c.a, c.b, p.r_a, p.r_b);
        let vn = rel.dot(c.normal);
        let lambda = -(vn - p.target_velocity) * p.normal_mass;
        let new = (p.normal_impulse + lambda).max(0.0);
        let delta = new - p.normal_impulse;
        p.normal_impulse = new;
        apply_impulse(bodies, c.a, c.b, p.r_a, p.r_b, c.normal * delta);
    }
}

fn solve_position(bodies: &mut [SolverBody], c: &SolverContact, s: &WorldSettings) {
    let n = c.normal;
    for p in &c.points {
        let (ba, bb) = (bodies[c.a], bodies[c.b]);
        let r_a = ba.rotation.rotate_vec3(p.local_a);
        let r_b = bb.rotation.rotate_vec3(p.local_b);
        let separation = (bb.com + r_b - ba.com - r_a).dot(n);
        let error = separation + s.penetration_slop;
        if error >= 0.0 {
            continue;
        }
        let correction = (-s.baumgarte * error).min(s.max_penetration_correction);
        let ca = r_a.cross(n);
        let cb = r_b.cross(n);
        let k = ba.inv_mass
            + bb.inv_mass
            + ba.inv_inertia.mul_vec(ca).dot(ca)
            + bb.inv_inertia.mul_vec(cb).dot(cb);
        if k <= 0.0 {
            continue;
        }
        let impulse = n * (correction / k);
        let a = &mut bodies[c.a];
        a.com -= impulse * a.inv_mass;
        a.rotation = integrate_rotation(
            a.rotation,
            a.inv_inertia.mul_vec(r_a.cross(impulse)) * -1.0,
            1.0,
        );
        let b = &mut bodies[c.b];
        b.com += impulse * b.inv_mass;
        b.rotation = integrate_rotation(b.rotation, b.inv_inertia.mul_vec(r_b.cross(impulse)), 1.0);
    }
}

/// Convex pieces of a placed shape: the shape itself or the children of a compound, with
/// their world poses.
fn collect_pieces(placed: &Placed<'_>, out: &mut Vec<(Shape, Vec3, Quat)>) {
    match placed.shape {
        Shape::Compound(c) => {
            for child in c.children() {
                let p = placed.child(&child.shape, child.position, child.rotation);
                out.push((child.shape.clone(), p.position, p.quat));
            }
        }
        shape => out.push((shape.clone(), placed.position, placed.quat)),
    }
}
