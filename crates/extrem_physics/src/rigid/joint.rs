//! Constraints between pairs of bodies (or a body and the world) and their solver rows.

use super::RigidError;
use super::body::BodyId;
use super::math::{Mat3, integrate_rotation, neg, orthonormal_basis, quat_from_basis, wrap_angle};
use extrem_math::{Quat, Vec3};

/// Stable handle to a constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConstraintId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

/// Soft-constraint parameters. A frequency of `0` makes the constraint rigid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Oscillation frequency in Hz.
    pub frequency: f32,
    /// Damping ratio; `1` is critical damping.
    pub damping: f32,
}

impl Spring {
    pub const RIGID: Self = Self {
        frequency: 0.0,
        damping: 0.0,
    };

    pub fn new(frequency: f32, damping: f32) -> Self {
        Self { frequency, damping }
    }

    fn is_valid(self) -> bool {
        self.frequency.is_finite()
            && self.frequency >= 0.0
            && self.damping.is_finite()
            && self.damping >= 0.0
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self::RIGID
    }
}

/// What a motor drives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MotorMode {
    Off,
    /// Target angular (rad/s) or linear (m/s) velocity.
    Velocity(f32),
    /// Target angle (rad) or position (m), reached through the motor spring.
    Position(f32),
}

/// Motor of a hinge or slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    pub mode: MotorMode,
    /// Largest torque (N·m) or force (N) the motor applies.
    pub max_force: f32,
    /// Spring used in [`MotorMode::Position`].
    pub spring: Spring,
}

impl Default for Motor {
    fn default() -> Self {
        Self {
            mode: MotorMode::Off,
            max_force: f32::INFINITY,
            spring: Spring::new(2.0, 1.0),
        }
    }
}

impl Motor {
    pub fn velocity(target: f32, max_force: f32) -> Self {
        Self {
            mode: MotorMode::Velocity(target),
            max_force,
            ..Self::default()
        }
    }

    pub fn position(target: f32, max_force: f32, spring: Spring) -> Self {
        Self {
            mode: MotorMode::Position(target),
            max_force,
            spring,
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        let target_ok = match self.mode {
            MotorMode::Off => true,
            MotorMode::Velocity(v) | MotorMode::Position(v) => v.is_finite(),
        };
        target_ok
            && !self.max_force.is_nan()
            && self.max_force >= 0.0
            && self.spring.is_valid()
            && (!matches!(self.mode, MotorMode::Position(_)) || self.spring.frequency > 0.0)
    }
}

/// Kind of constraint. Points and axes are given in world space at creation time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConstraintKind {
    /// Welds the two bodies together.
    Fixed { point: Vec3 },
    /// Ball-and-socket: the anchor points coincide, rotation is free.
    Point { point: Vec3 },
    /// Keeps the distance between two anchors within `[min, max]`. A negative bound uses the
    /// current distance.
    Distance {
        point_a: Vec3,
        point_b: Vec3,
        min_distance: f32,
        max_distance: f32,
        spring: Spring,
    },
    /// Rotation about `axis` only. `normal` (perpendicular to the axis) sets angle zero.
    Hinge {
        point: Vec3,
        axis: Vec3,
        normal: Vec3,
        limits: Option<(f32, f32)>,
        motor: Motor,
    },
    /// Translation along `axis` only, no rotation.
    Slider {
        point: Vec3,
        axis: Vec3,
        normal: Vec3,
        limits: Option<(f32, f32)>,
        motor: Motor,
    },
    /// Ball-and-socket whose `axis` may tilt by at most `half_angle`.
    Cone {
        point: Vec3,
        axis: Vec3,
        half_angle: f32,
    },
    /// Ball-and-socket with a swing cone around `twist_axis` and twist limits about it,
    /// suited to shoulders and hips.
    SwingTwist {
        point: Vec3,
        twist_axis: Vec3,
        normal: Vec3,
        swing_half_angle: f32,
        twist_min: f32,
        twist_max: f32,
    },
}

/// Everything needed to create a constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstraintSettings {
    pub body_a: BodyId,
    /// `None` attaches body A to the world.
    pub body_b: Option<BodyId>,
    pub kind: ConstraintKind,
    /// Whether the two bodies still collide with each other.
    pub collide_connected: bool,
    /// The constraint breaks when its impulse in one step exceeds this value (N·s).
    pub break_impulse: Option<f32>,
}

impl ConstraintSettings {
    pub fn new(body_a: BodyId, body_b: Option<BodyId>, kind: ConstraintKind) -> Self {
        Self {
            body_a,
            body_b,
            kind,
            collide_connected: false,
            break_impulse: None,
        }
    }

    pub fn with_break_impulse(mut self, impulse: f32) -> Self {
        self.break_impulse = Some(impulse);
        self
    }

    pub fn with_collide_connected(mut self, collide: bool) -> Self {
        self.collide_connected = collide;
        self
    }
}

/// Pose of one body used to build constraint rows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SolverBody {
    pub v: Vec3,
    pub w: Vec3,
    pub com: Vec3,
    pub rotation: Quat,
    pub inv_mass: f32,
    pub inv_inertia: Mat3,
}

impl SolverBody {
    pub const WORLD: Self = Self {
        v: Vec3::ZERO,
        w: Vec3::ZERO,
        com: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        inv_mass: 0.0,
        inv_inertia: Mat3::ZERO,
    };
}

const MAX_ROWS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowKind {
    Equality,
    /// Error must stay non-negative.
    Lower,
    /// Error must stay non-positive.
    Upper,
    /// Velocity drive with no position error.
    Drive,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    slot: usize,
    kind: RowKind,
    lin_a: Vec3,
    ang_a: Vec3,
    lin_b: Vec3,
    ang_b: Vec3,
    error: f32,
    target: f32,
    lower: f32,
    upper: f32,
    /// `(gamma, bias)` for soft rows.
    soft: Option<(f32, f32)>,
    inv_k: f32,
    /// Set on the first of three rows solved together; holds the inverse 3x3 effective mass.
    block: Option<Mat3>,
    /// Part of a three-row block.
    grouped: bool,
}

impl Row {
    fn new(
        slot: usize,
        kind: RowKind,
        lin_a: Vec3,
        ang_a: Vec3,
        lin_b: Vec3,
        ang_b: Vec3,
        error: f32,
    ) -> Self {
        let (lower, upper) = match kind {
            RowKind::Equality | RowKind::Drive => (f32::NEG_INFINITY, f32::INFINITY),
            RowKind::Lower => (0.0, f32::INFINITY),
            RowKind::Upper => (f32::NEG_INFINITY, 0.0),
        };
        Self {
            slot,
            kind,
            lin_a,
            ang_a,
            lin_b,
            ang_b,
            error,
            target: 0.0,
            lower,
            upper,
            soft: None,
            inv_k: 0.0,
            block: None,
            grouped: false,
        }
    }

    fn linear(slot: usize, kind: RowKind, r_a: Vec3, r_b: Vec3, dir: Vec3, error: f32) -> Self {
        Self::new(
            slot,
            kind,
            neg(dir),
            neg(r_a.cross(dir)),
            dir,
            r_b.cross(dir),
            error,
        )
    }

    fn angular(slot: usize, kind: RowKind, axis: Vec3, error: f32) -> Self {
        Self::new(slot, kind, Vec3::ZERO, neg(axis), Vec3::ZERO, axis, error)
    }

    fn effective_mass_inv(&self, a: &SolverBody, b: &SolverBody) -> f32 {
        let k = a.inv_mass * self.lin_a.length_squared()
            + b.inv_mass * self.lin_b.length_squared()
            + a.inv_inertia.mul_vec(self.ang_a).dot(self.ang_a)
            + b.inv_inertia.mul_vec(self.ang_b).dot(self.ang_b);
        if k > 1.0e-12 { k } else { 0.0 }
    }

    /// Fills the velocity target, impulse bounds and softness for a step of `dt`.
    fn prepare(&mut self, a: &SolverBody, b: &SolverBody, dt: f32, spring: Spring) {
        self.inv_k = self.effective_mass_inv(a, b);
        match self.kind {
            RowKind::Lower => self.target = (-self.error / dt).min(0.0),
            RowKind::Upper => self.target = (-self.error / dt).max(0.0),
            _ => {}
        }
        if spring.frequency > 0.0 && self.inv_k > 0.0 && self.kind != RowKind::Drive {
            let mass = 1.0 / self.inv_k;
            let omega = std::f32::consts::TAU * spring.frequency;
            let k = mass * omega * omega;
            let c = 2.0 * mass * spring.damping * omega;
            let denom = c + dt * k;
            if denom > 0.0 {
                self.soft = Some((1.0 / (dt * denom), self.error * k / denom));
            }
        }
    }

    fn velocity(&self, a: &SolverBody, b: &SolverBody) -> f32 {
        self.lin_a.dot(a.v) + self.ang_a.dot(a.w) + self.lin_b.dot(b.v) + self.ang_b.dot(b.w)
    }

    fn apply(&self, a: &mut SolverBody, b: &mut SolverBody, lambda: f32) {
        a.v += self.lin_a * (a.inv_mass * lambda);
        a.w += a.inv_inertia.mul_vec(self.ang_a) * lambda;
        b.v += self.lin_b * (b.inv_mass * lambda);
        b.w += b.inv_inertia.mul_vec(self.ang_b) * lambda;
    }

    /// One velocity iteration; returns the new accumulated impulse.
    fn solve(&self, a: &mut SolverBody, b: &mut SolverBody, accumulated: f32) -> f32 {
        if self.inv_k <= 0.0 {
            return accumulated;
        }
        let jv = self.velocity(a, b);
        let lambda = match self.soft {
            Some((gamma, bias)) => -(jv + bias + gamma * accumulated) / (self.inv_k + gamma),
            None => -(jv - self.target) / self.inv_k,
        };
        let new = (accumulated + lambda).clamp(self.lower, self.upper);
        self.apply(a, b, new - accumulated);
        new
    }

    /// One position iteration on the current poses.
    fn correct(&self, a: &mut SolverBody, b: &mut SolverBody, baumgarte: f32, max_correction: f32) {
        if self.inv_k <= 0.0 || self.soft.is_some() {
            return;
        }
        let violated = match self.kind {
            RowKind::Equality => true,
            RowKind::Lower => self.error < 0.0,
            RowKind::Upper => self.error > 0.0,
            RowKind::Drive => false,
        };
        if !violated {
            return;
        }
        let correction = (-baumgarte * self.error).clamp(-max_correction, max_correction);
        self.displace(a, b, correction / self.inv_k);
    }

    /// Moves the poses by a positional impulse along the row.
    fn displace(&self, a: &mut SolverBody, b: &mut SolverBody, lambda: f32) {
        a.com += self.lin_a * (a.inv_mass * lambda);
        a.rotation =
            integrate_rotation(a.rotation, a.inv_inertia.mul_vec(self.ang_a) * lambda, 1.0);
        b.com += self.lin_b * (b.inv_mass * lambda);
        b.rotation =
            integrate_rotation(b.rotation, b.inv_inertia.mul_vec(self.ang_b) * lambda, 1.0);
    }
}

/// Live constraint.
#[derive(Clone, Debug)]
pub struct Constraint {
    pub(crate) id: ConstraintId,
    pub(crate) settings: ConstraintSettings,
    pub(crate) anchor_a: Vec3,
    pub(crate) anchor_b: Vec3,
    pub(crate) frame_a: Quat,
    pub(crate) frame_b: Quat,
    pub(crate) min_distance: f32,
    pub(crate) max_distance: f32,
    pub(crate) impulses: [f32; MAX_ROWS],
    /// Solver order: a body attached to the world becomes the second body so that measured
    /// values and motor targets describe its motion relative to the world.
    pub(crate) inner_a: Option<BodyId>,
    pub(crate) inner_b: Option<BodyId>,
    pub(crate) enabled: bool,
    pub(crate) broken: bool,
}

/// Pose of a constrained body at creation: centre of mass and rotation.
pub(crate) struct Pose {
    pub com: Vec3,
    pub rotation: Quat,
}

fn finite_dir(v: Vec3) -> Option<Vec3> {
    let n = v.normalized();
    (v.is_finite() && n != Vec3::ZERO).then_some(n)
}

impl Constraint {
    pub(crate) fn new(
        id: ConstraintId,
        settings: ConstraintSettings,
        a: Pose,
        b: Pose,
    ) -> Result<Self, RigidError> {
        if settings
            .break_impulse
            .is_some_and(|v| v.is_nan() || v <= 0.0)
        {
            return Err(RigidError::InvalidConstraint);
        }
        let angle_ok = |v: f32| v.is_finite() && (0.0..=std::f32::consts::PI).contains(&v);
        let (point_a, point_b, axis, normal) = match settings.kind {
            ConstraintKind::Fixed { point } | ConstraintKind::Point { point } => {
                (point, point, Vec3::X, Vec3::Y)
            }
            ConstraintKind::Distance {
                point_a,
                point_b,
                min_distance,
                max_distance,
                spring,
            } => {
                if min_distance.is_nan() || max_distance.is_nan() || !spring.is_valid() {
                    return Err(RigidError::InvalidConstraint);
                }
                (point_a, point_b, Vec3::X, Vec3::Y)
            }
            ConstraintKind::Hinge {
                point,
                axis,
                normal,
                limits,
                motor,
            } => {
                let limits_ok = limits.is_none_or(|(lo, hi)| {
                    lo.is_finite()
                        && hi.is_finite()
                        && lo <= hi
                        && lo >= -std::f32::consts::PI
                        && hi <= std::f32::consts::PI
                });
                if !limits_ok || !motor.is_valid() {
                    return Err(RigidError::InvalidConstraint);
                }
                (point, point, axis, normal)
            }
            ConstraintKind::Slider {
                point,
                axis,
                normal,
                limits,
                motor,
            } => {
                let limits_ok =
                    limits.is_none_or(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi);
                if !limits_ok || !motor.is_valid() {
                    return Err(RigidError::InvalidConstraint);
                }
                (point, point, axis, normal)
            }
            ConstraintKind::Cone {
                point,
                axis,
                half_angle,
            } => {
                if !angle_ok(half_angle) {
                    return Err(RigidError::InvalidConstraint);
                }
                let (n, _) = orthonormal_basis(axis.normalized());
                (point, point, axis, n)
            }
            ConstraintKind::SwingTwist {
                point,
                twist_axis,
                normal,
                swing_half_angle,
                twist_min,
                twist_max,
            } => {
                if !angle_ok(swing_half_angle)
                    || !twist_min.is_finite()
                    || !twist_max.is_finite()
                    || twist_min > twist_max
                    || twist_min < -std::f32::consts::PI
                    || twist_max > std::f32::consts::PI
                {
                    return Err(RigidError::InvalidConstraint);
                }
                (point, point, twist_axis, normal)
            }
        };
        if !point_a.is_finite() || !point_b.is_finite() {
            return Err(RigidError::InvalidConstraint);
        }
        // A body attached to the world is solved as the second body.
        let swapped = settings.body_b.is_none();
        let (a, b, point_a, point_b) = if swapped {
            (b, a, point_b, point_a)
        } else {
            (a, b, point_a, point_b)
        };
        let x = finite_dir(axis).ok_or(RigidError::InvalidConstraint)?;
        let y = finite_dir(normal - x * normal.dot(x)).ok_or(RigidError::InvalidConstraint)?;
        let frame = quat_from_basis(x, y, x.cross(y));
        let anchor_a = a.rotation.inverse().rotate_vec3(point_a - a.com);
        let anchor_b = b.rotation.inverse().rotate_vec3(point_b - b.com);
        let (mut min_distance, mut max_distance) = (0.0, 0.0);
        if let ConstraintKind::Distance {
            min_distance: lo,
            max_distance: hi,
            ..
        } = settings.kind
        {
            let current = (point_b - point_a).length();
            min_distance = if lo < 0.0 { current } else { lo };
            max_distance = if hi < 0.0 { current } else { hi };
            if min_distance > max_distance || !max_distance.is_finite() {
                return Err(RigidError::InvalidConstraint);
            }
        }
        Ok(Self {
            id,
            settings,
            anchor_a,
            anchor_b,
            frame_a: a.rotation.inverse() * frame,
            frame_b: b.rotation.inverse() * frame,
            min_distance,
            max_distance,
            impulses: [0.0; MAX_ROWS],
            inner_a: if swapped { None } else { Some(settings.body_a) },
            inner_b: if swapped {
                Some(settings.body_a)
            } else {
                settings.body_b
            },
            enabled: true,
            broken: false,
        })
    }

    pub fn id(&self) -> ConstraintId {
        self.id
    }

    pub fn settings(&self) -> &ConstraintSettings {
        &self.settings
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    pub(crate) fn is_active(&self) -> bool {
        self.enabled && !self.broken
    }

    /// Hinge angle (rad), slider position (m) or anchor distance (m) for the given poses.
    pub(crate) fn measure(&self, a: &SolverBody, b: &SolverBody) -> Option<f32> {
        let g = Geometry::new(self, a, b);
        match self.settings.kind {
            ConstraintKind::Hinge { .. } => Some(g.hinge_angle()),
            ConstraintKind::Slider { .. } => Some(g.d.dot(g.x_a)),
            ConstraintKind::Distance { .. } => Some(g.d.length()),
            _ => None,
        }
    }

    pub(crate) fn rows(&self, a: &SolverBody, b: &SolverBody, dt: f32) -> Vec<Row> {
        let g = Geometry::new(self, a, b);
        let mut rows = Vec::with_capacity(MAX_ROWS);
        let mut springs = [Spring::RIGID; MAX_ROWS];
        let point_rows = |rows: &mut Vec<Row>| {
            for (i, e) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                let mut row = Row::linear(i, RowKind::Equality, g.r_a, g.r_b, e, g.d.dot(e));
                row.grouped = true;
                rows.push(row);
            }
        };
        let rotation_rows = |rows: &mut Vec<Row>, first: usize| {
            let err = g.rotation_error();
            for (i, e) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                let mut row = Row::angular(first + i, RowKind::Equality, e, err.dot(e));
                row.grouped = true;
                rows.push(row);
            }
        };
        match self.settings.kind {
            ConstraintKind::Fixed { .. } => {
                point_rows(&mut rows);
                rotation_rows(&mut rows, 3);
            }
            ConstraintKind::Point { .. } => point_rows(&mut rows),
            ConstraintKind::Distance { spring, .. } => {
                let len = g.d.length();
                let n = if len > 1.0e-6 { g.d / len } else { Vec3::Y };
                let (kind, error) = if self.min_distance == self.max_distance {
                    (RowKind::Equality, len - self.min_distance)
                } else if len - self.min_distance < self.max_distance - len {
                    (RowKind::Lower, len - self.min_distance)
                } else {
                    (RowKind::Upper, len - self.max_distance)
                };
                rows.push(Row::linear(0, kind, g.r_a, g.r_b, n, error));
                springs[0] = spring;
            }
            ConstraintKind::Hinge { limits, motor, .. } => {
                point_rows(&mut rows);
                for (slot, perp) in [(3, g.y_a), (4, g.z_a)] {
                    let axis = g.x_b.cross(perp);
                    rows.push(Row::angular(slot, RowKind::Equality, axis, perp.dot(g.x_b)));
                }
                let angle = g.hinge_angle();
                if let Some((lo, hi)) = limits {
                    rows.push(limit_row(lo, hi, angle, |kind, err| {
                        Row::angular(5, kind, g.x_a, err)
                    }));
                }
                if let Some((row, spring)) = motor_row(
                    motor,
                    |kind, err| Row::angular(6, kind, g.x_a, err),
                    angle,
                    true,
                ) {
                    springs[6] = spring;
                    rows.push(row);
                }
            }
            ConstraintKind::Slider { limits, motor, .. } => {
                rotation_rows(&mut rows, 0);
                let lever = g.r_a + g.d;
                let slide = |slot: usize, kind: RowKind, dir: Vec3, err: f32| {
                    Row::new(
                        slot,
                        kind,
                        neg(dir),
                        neg(lever.cross(dir)),
                        dir,
                        g.r_b.cross(dir),
                        err,
                    )
                };
                rows.push(slide(3, RowKind::Equality, g.y_a, g.d.dot(g.y_a)));
                rows.push(slide(4, RowKind::Equality, g.z_a, g.d.dot(g.z_a)));
                let position = g.d.dot(g.x_a);
                if let Some((lo, hi)) = limits {
                    rows.push(limit_row(lo, hi, position, |kind, err| {
                        slide(5, kind, g.x_a, err)
                    }));
                }
                if let Some((row, spring)) = motor_row(
                    motor,
                    |kind, err| slide(6, kind, g.x_a, err),
                    position,
                    false,
                ) {
                    springs[6] = spring;
                    rows.push(row);
                }
            }
            ConstraintKind::Cone { half_angle, .. } => {
                point_rows(&mut rows);
                if let Some(row) = swing_row(3, g.x_a, g.x_b, half_angle) {
                    rows.push(row);
                }
            }
            ConstraintKind::SwingTwist {
                swing_half_angle,
                twist_min,
                twist_max,
                ..
            } => {
                point_rows(&mut rows);
                if let Some(row) = swing_row(3, g.x_a, g.x_b, swing_half_angle) {
                    rows.push(row);
                }
                let axis = (g.x_a + g.x_b).normalized();
                let twist = g.twist_angle();
                rows.push(limit_row(twist_min, twist_max, twist, |kind, err| {
                    Row::angular(4, kind, axis, err)
                }));
            }
        }
        for row in rows.iter_mut() {
            row.prepare(a, b, dt, springs[row.slot]);
        }
        let mut i = 0;
        while i < rows.len() {
            if rows[i].grouped {
                let k = block_mass(&rows[i..i + 3], a, b);
                rows[i].block = k.inverse();
                i += 3;
            } else {
                i += 1;
            }
        }
        if let ConstraintKind::Hinge { motor, .. } | ConstraintKind::Slider { motor, .. } =
            self.settings.kind
        {
            if let Some(row) = rows.iter_mut().find(|r| r.slot == 6) {
                let max = motor.max_force * dt;
                row.lower = -max;
                row.upper = max;
            }
        }
        rows
    }

    pub(crate) fn warm_start(&self, rows: &[Row], a: &mut SolverBody, b: &mut SolverBody) {
        for row in rows {
            let lambda = self.impulses[row.slot].clamp(row.lower, row.upper);
            row.apply(a, b, lambda);
        }
    }

    pub(crate) fn solve_velocity(&mut self, rows: &[Row], a: &mut SolverBody, b: &mut SolverBody) {
        let mut i = 0;
        while i < rows.len() {
            let row = &rows[i];
            if row.grouped {
                if let Some(inv) = row.block {
                    let group = &rows[i..i + 3];
                    let jv = Vec3::new(
                        group[0].velocity(a, b),
                        group[1].velocity(a, b),
                        group[2].velocity(a, b),
                    );
                    let lambda = inv.mul_vec(jv) * -1.0;
                    for (r, l) in group.iter().zip([lambda.x, lambda.y, lambda.z]) {
                        self.impulses[r.slot] += l;
                        r.apply(a, b, l);
                    }
                }
                i += 3;
            } else {
                self.impulses[row.slot] = row.solve(a, b, self.impulses[row.slot]);
                i += 1;
            }
        }
    }

    pub(crate) fn solve_position(
        &self,
        a: &mut SolverBody,
        b: &mut SolverBody,
        dt: f32,
        baumgarte: f32,
        max_correction: f32,
    ) {
        let rows = self.rows(a, b, dt);
        let mut i = 0;
        while i < rows.len() {
            if rows[i].grouped {
                if let Some(inv) = rows[i].block {
                    let group = &rows[i..i + 3];
                    let error = Vec3::new(group[0].error, group[1].error, group[2].error);
                    let mut correction = error * -baumgarte;
                    let len = correction.length();
                    if len > max_correction {
                        correction *= max_correction / len;
                    }
                    let lambda = inv.mul_vec(correction);
                    for (r, l) in group.iter().zip([lambda.x, lambda.y, lambda.z]) {
                        r.displace(a, b, l);
                    }
                }
                i += 3;
            } else {
                rows[i].correct(a, b, baumgarte, max_correction);
                i += 1;
            }
        }
    }

    /// Clears impulses of rows absent this step, then checks the break threshold.
    pub(crate) fn finish_step(&mut self, rows: &[Row]) {
        let mut seen = [false; MAX_ROWS];
        for r in rows {
            seen[r.slot] = true;
        }
        for (slot, s) in seen.iter().enumerate() {
            if !s {
                self.impulses[slot] = 0.0;
            }
        }
        if let Some(limit) = self.settings.break_impulse {
            let total: f32 = rows
                .iter()
                .filter(|r| r.kind != RowKind::Drive)
                .map(|r| self.impulses[r.slot] * self.impulses[r.slot])
                .sum::<f32>()
                .sqrt();
            if total > limit {
                self.broken = true;
            }
        }
    }
}

/// Effective mass matrix of three rows solved together.
fn block_mass(rows: &[Row], a: &SolverBody, b: &SolverBody) -> Mat3 {
    let mut cols = [Vec3::ZERO; 3];
    for (j, col) in cols.iter_mut().enumerate() {
        let rj = &rows[j];
        let ia = a.inv_inertia.mul_vec(rj.ang_a);
        let ib = b.inv_inertia.mul_vec(rj.ang_b);
        let entry = |ri: &Row| {
            a.inv_mass * ri.lin_a.dot(rj.lin_a)
                + ri.ang_a.dot(ia)
                + b.inv_mass * ri.lin_b.dot(rj.lin_b)
                + ri.ang_b.dot(ib)
        };
        *col = Vec3::new(entry(&rows[0]), entry(&rows[1]), entry(&rows[2]));
    }
    Mat3::from_cols(cols[0], cols[1], cols[2])
}

fn limit_row(lo: f32, hi: f32, value: f32, make: impl Fn(RowKind, f32) -> Row) -> Row {
    if lo == hi {
        make(RowKind::Equality, value - lo)
    } else if value - lo < hi - value {
        make(RowKind::Lower, value - lo)
    } else {
        make(RowKind::Upper, value - hi)
    }
}

fn motor_row(
    motor: Motor,
    make: impl Fn(RowKind, f32) -> Row,
    value: f32,
    angular: bool,
) -> Option<(Row, Spring)> {
    match motor.mode {
        MotorMode::Off => None,
        MotorMode::Velocity(target) if motor.max_force > 0.0 => {
            let mut row = make(RowKind::Drive, 0.0);
            row.target = target;
            Some((row, Spring::RIGID))
        }
        MotorMode::Position(target) if motor.max_force > 0.0 => {
            let error = if angular {
                wrap_angle(value - target)
            } else {
                value - target
            };
            Some((make(RowKind::Equality, error), motor.spring))
        }
        _ => None,
    }
}

fn swing_row(slot: usize, axis_a: Vec3, axis_b: Vec3, half_angle: f32) -> Option<Row> {
    let cos = axis_a.dot(axis_b).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let rot_axis = axis_a.cross(axis_b);
    let len = rot_axis.length();
    if len <= 1.0e-6 {
        return None;
    }
    Some(Row::angular(
        slot,
        RowKind::Upper,
        rot_axis / len,
        angle - half_angle,
    ))
}

/// World-space quantities of a constraint for the current poses.
struct Geometry {
    r_a: Vec3,
    r_b: Vec3,
    /// From anchor A to anchor B.
    d: Vec3,
    frame_a: Quat,
    frame_b: Quat,
    x_a: Vec3,
    y_a: Vec3,
    z_a: Vec3,
    x_b: Vec3,
    y_b: Vec3,
}

impl Geometry {
    fn new(c: &Constraint, a: &SolverBody, b: &SolverBody) -> Self {
        let r_a = a.rotation.rotate_vec3(c.anchor_a);
        let r_b = b.rotation.rotate_vec3(c.anchor_b);
        let frame_a = a.rotation * c.frame_a;
        let frame_b = b.rotation * c.frame_b;
        Self {
            r_a,
            r_b,
            d: (b.com + r_b) - (a.com + r_a),
            frame_a,
            frame_b,
            x_a: frame_a.rotate_vec3(Vec3::X),
            y_a: frame_a.rotate_vec3(Vec3::Y),
            z_a: frame_a.rotate_vec3(Vec3::Z),
            x_b: frame_b.rotate_vec3(Vec3::X),
            y_b: frame_b.rotate_vec3(Vec3::Y),
        }
    }

    /// Small-angle rotation taking frame A onto frame B.
    fn rotation_error(&self) -> Vec3 {
        let mut q = self.frame_b * self.frame_a.inverse();
        if q.w < 0.0 {
            q = Quat::new(-q.x, -q.y, -q.z, -q.w);
        }
        Vec3::new(q.x, q.y, q.z) * 2.0
    }

    fn hinge_angle(&self) -> f32 {
        let sin = self.y_a.cross(self.y_b).dot(self.x_a);
        let cos = self.y_a.dot(self.y_b);
        sin.atan2(cos)
    }

    fn twist_angle(&self) -> f32 {
        let q = self.frame_a.inverse() * self.frame_b;
        wrap_angle(2.0 * q.x.atan2(q.w))
    }
}
