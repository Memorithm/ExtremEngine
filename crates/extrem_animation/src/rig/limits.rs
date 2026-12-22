//! Articulation limits expressed in each joint's bind frame.
//!
//! A local rotation `r` is first compared with the bind rotation `b`:
//! `delta = b⁻¹ · r`. The delta is split into a twist around the joint's twist
//! axis followed by a swing perpendicular to it (`delta = swing · twist`).
//! Each part is clamped independently and the result is recomposed as
//! `b · swing' · twist'`.
use extrem_math::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Mechanical behaviour of one articulation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JointLimit {
    /// No restriction: the rotation is kept as authored or solved.
    Free,
    /// The joint keeps its bind rotation (rigid attachment).
    Fixed,
    /// One degree of freedom around `axis`, between `min` and `max` radians.
    Hinge { axis: Vec3, min: f32, max: f32 },
    /// Ball-and-socket joint: elliptical swing cone plus bounded twist.
    ///
    /// `twist_axis` usually points along the bone toward its child.
    /// `swing_axis` is any direction not parallel to it; it is
    /// orthogonalised and gives the first half-axis of the cone
    /// (`swing_limit_1`). The second half-axis (`swing_limit_2`) is
    /// `twist_axis × swing_axis`. Swing limits lie in `[0, π]`.
    BallSocket {
        twist_axis: Vec3,
        swing_axis: Vec3,
        swing_limit_1: f32,
        swing_limit_2: f32,
        twist_min: f32,
        twist_max: f32,
    },
    /// Ball-and-socket joint whose swing cone reaches further on one side
    /// than the other, such as a hip that flexes far forward but little
    /// backward.
    ///
    /// Axes are as for [`JointLimit::BallSocket`]. The cone is made of four
    /// quarter ellipses: toward `+swing_axis` it reaches `swing_positive_1`,
    /// toward `-swing_axis` `swing_negative_1`, and likewise along the second
    /// axis `twist_axis × swing_axis`. Neighbouring quarters share their
    /// half-axis, so the boundary is continuous.
    AsymmetricSocket {
        twist_axis: Vec3,
        swing_axis: Vec3,
        swing_positive_1: f32,
        swing_negative_1: f32,
        swing_positive_2: f32,
        swing_negative_2: f32,
        twist_min: f32,
        twist_max: f32,
    },
}

/// Reason a limit is rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitError {
    NonFinite,
    ZeroAxis,
    ParallelAxes,
    InvertedRange,
    AngleOutOfRange,
}

impl JointLimit {
    /// Symmetric ball-and-socket joint with a circular cone.
    pub fn cone(twist_axis: Vec3, swing: f32, twist: f32) -> Self {
        let swing_axis = least_aligned_axis(twist_axis);
        Self::BallSocket {
            twist_axis,
            swing_axis,
            swing_limit_1: swing,
            swing_limit_2: swing,
            twist_min: -twist,
            twist_max: twist,
        }
    }

    pub fn validate(&self) -> Result<(), LimitError> {
        let angle = |a: f32| {
            if !a.is_finite() {
                Err(LimitError::NonFinite)
            } else if !(-PI..=PI).contains(&a) {
                Err(LimitError::AngleOutOfRange)
            } else {
                Ok(())
            }
        };
        let axis = |v: Vec3| {
            if !v.is_finite() {
                Err(LimitError::NonFinite)
            } else if v.length_squared() <= 1e-12 {
                Err(LimitError::ZeroAxis)
            } else {
                Ok(())
            }
        };
        match *self {
            Self::Free | Self::Fixed => Ok(()),
            Self::Hinge { axis: a, min, max } => {
                axis(a)?;
                angle(min)?;
                angle(max)?;
                if min > max {
                    return Err(LimitError::InvertedRange);
                }
                Ok(())
            }
            Self::BallSocket {
                twist_axis,
                swing_axis,
                swing_limit_1,
                swing_limit_2,
                twist_min,
                twist_max,
            } => {
                axis(twist_axis)?;
                axis(swing_axis)?;
                if twist_axis
                    .normalized()
                    .cross(swing_axis.normalized())
                    .length()
                    < 1e-3
                {
                    return Err(LimitError::ParallelAxes);
                }
                for a in [swing_limit_1, swing_limit_2, twist_min, twist_max] {
                    angle(a)?;
                }
                if swing_limit_1 < 0. || swing_limit_2 < 0. {
                    return Err(LimitError::AngleOutOfRange);
                }
                if twist_min > twist_max {
                    return Err(LimitError::InvertedRange);
                }
                Ok(())
            }
            Self::AsymmetricSocket {
                twist_axis,
                swing_axis,
                swing_positive_1,
                swing_negative_1,
                swing_positive_2,
                swing_negative_2,
                twist_min,
                twist_max,
            } => {
                let swings = [
                    swing_positive_1,
                    swing_negative_1,
                    swing_positive_2,
                    swing_negative_2,
                ];
                for a in swings {
                    angle(a)?;
                }
                // The four half-axes share the checks of a symmetric socket.
                Self::BallSocket {
                    twist_axis,
                    swing_axis,
                    swing_limit_1: swing_positive_1.min(swing_negative_1),
                    swing_limit_2: swing_positive_2.min(swing_negative_2),
                    twist_min,
                    twist_max,
                }
                .validate()
            }
        }
    }

    /// Largest swing angle the limit allows in any direction, or `None` for
    /// joints without a swing cone.
    pub fn max_swing(&self) -> Option<f32> {
        match *self {
            Self::BallSocket {
                swing_limit_1,
                swing_limit_2,
                ..
            } => Some(swing_limit_1.max(swing_limit_2)),
            Self::AsymmetricSocket {
                swing_positive_1,
                swing_negative_1,
                swing_positive_2,
                swing_negative_2,
                ..
            } => Some(
                swing_positive_1
                    .max(swing_negative_1)
                    .max(swing_positive_2)
                    .max(swing_negative_2),
            ),
            _ => None,
        }
    }

    /// Clamps a local rotation. `bind` is the joint's bind rotation. The
    /// limit must have been validated; the returned rotation is normalised.
    pub fn clamp(&self, bind: Quat, rotation: Quat) -> Quat {
        match *self {
            Self::Free => rotation,
            Self::Fixed => bind,
            Self::Hinge { axis, min, max } => {
                let axis = axis.normalized();
                let delta = canonical(bind.inverse() * rotation);
                let (_, angle) = twist_of(delta, axis);
                (bind * Quat::from_axis_angle(axis, angle.clamp(min, max))).normalized()
            }
            Self::BallSocket {
                twist_axis,
                swing_axis,
                swing_limit_1,
                swing_limit_2,
                twist_min,
                twist_max,
            } => clamp_socket(
                bind,
                rotation,
                twist_axis,
                swing_axis,
                [swing_limit_1; 2],
                [swing_limit_2; 2],
                (twist_min, twist_max),
            ),
            Self::AsymmetricSocket {
                twist_axis,
                swing_axis,
                swing_positive_1,
                swing_negative_1,
                swing_positive_2,
                swing_negative_2,
                twist_min,
                twist_max,
            } => clamp_socket(
                bind,
                rotation,
                twist_axis,
                swing_axis,
                [swing_positive_1, swing_negative_1],
                [swing_positive_2, swing_negative_2],
                (twist_min, twist_max),
            ),
        }
    }

    /// True when the rotation already satisfies the limit (within `tolerance` radians).
    pub fn admits(&self, bind: Quat, rotation: Quat, tolerance: f32) -> bool {
        let clamped = self.clamp(bind, rotation);
        angle_between(clamped, rotation) <= tolerance
    }
}

/// Swing-twist clamp shared by both socket kinds. `first` and `second` hold
/// the half-axes toward `+` and `-` along each swing axis.
fn clamp_socket(
    bind: Quat,
    rotation: Quat,
    twist_axis: Vec3,
    swing_axis: Vec3,
    first: [f32; 2],
    second: [f32; 2],
    (twist_min, twist_max): (f32, f32),
) -> Quat {
    let a = twist_axis.normalized();
    let b1 = (swing_axis - a * a.dot(swing_axis)).normalized();
    let b2 = a.cross(b1);
    let delta = canonical(bind.inverse() * rotation);
    let (twist, twist_angle) = twist_of(delta, a);
    let swing = canonical(delta * twist.inverse());
    // Swing as a rotation vector in the (b1, b2) plane.
    let v = Vec3::new(swing.x, swing.y, swing.z);
    let s = v.length();
    let angle = 2. * s.atan2(swing.w);
    let (x, y) = if s > 1e-9 {
        let dir = v / s;
        (dir.dot(b1) * angle, dir.dot(b2) * angle)
    } else {
        (0., 0.)
    };
    let l1 = if x >= 0. { first[0] } else { first[1] };
    let l2 = if y >= 0. { second[0] } else { second[1] };
    let (x, y) = clamp_to_ellipse(x, y, l1, l2);
    let swing_angle = (x * x + y * y).sqrt();
    let swing = if swing_angle > 1e-9 {
        Quat::from_axis_angle((b1 * x + b2 * y) / swing_angle, swing_angle)
    } else {
        Quat::IDENTITY
    };
    let twist = Quat::from_axis_angle(a, twist_angle.clamp(twist_min, twist_max));
    (bind * swing * twist).normalized()
}

/// Angle of the relative rotation between two orientations, in `[0, π]`.
pub fn angle_between(a: Quat, b: Quat) -> f32 {
    // atan2 of the relative rotation stays accurate near zero, unlike acos.
    let r = a.normalized().inverse() * b.normalized();
    let sin = Vec3::new(r.x, r.y, r.z).length();
    2. * sin.atan2(r.w.abs())
}

fn canonical(q: Quat) -> Quat {
    let q = q.normalized();
    if q.w < 0. {
        Quat::new(-q.x, -q.y, -q.z, -q.w)
    } else {
        q
    }
}

/// Twist component of `q` around unit `axis`, with its signed angle in `[-π, π]`.
fn twist_of(q: Quat, axis: Vec3) -> (Quat, f32) {
    let projection = axis.dot(Vec3::new(q.x, q.y, q.z));
    let len = (projection * projection + q.w * q.w).sqrt();
    if len <= 1e-9 {
        // Pure half-turn swing: no defined twist.
        return (Quat::IDENTITY, 0.);
    }
    let (p, w) = (projection / len, q.w / len);
    let mut angle = 2. * p.atan2(w);
    if angle > PI {
        angle -= 2. * PI;
    } else if angle < -PI {
        angle += 2. * PI;
    }
    (Quat::from_axis_angle(axis, angle), angle)
}

/// Brings `(x, y)` radially onto the ellipse of half-axes `(l1, l2)` when it
/// lies outside. A zero half-axis locks that direction entirely.
fn clamp_to_ellipse(x: f32, y: f32, l1: f32, l2: f32) -> (f32, f32) {
    const LOCKED: f32 = 1e-6;
    let x = if l1 <= LOCKED { 0. } else { x };
    let y = if l2 <= LOCKED { 0. } else { y };
    let term = |v: f32, l: f32| if v == 0. { 0. } else { (v / l) * (v / l) };
    let r = term(x, l1) + term(y, l2);
    if r <= 1. {
        (x, y)
    } else {
        let k = 1. / r.sqrt();
        (x * k, y * k)
    }
}

fn least_aligned_axis(v: Vec3) -> Vec3 {
    let n = v.normalized();
    [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .min_by(|a, b| n.dot(*a).abs().total_cmp(&n.dot(*b).abs()))
        .unwrap_or(Vec3::X)
}
