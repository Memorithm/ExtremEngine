//! Analytic two-link inverse kinematics in model space.
use extrem_math::{Quat, Vec3};

pub mod solver;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IkError {
    NonFinite,
    InvalidLength,
    UndefinedDirection,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub bend: Vec3,
    pub end: Vec3,
    pub clamped: bool,
}

/// The pole is a point in the preferred half-plane of the knee or elbow.
/// A collinear pole uses the least aligned coordinate axis. A target at
/// the root has no direction and is rejected. Out-of-reach goals project
/// onto the reachable annulus without stretching either segment.
pub fn two_bone(
    root: Vec3,
    target: Vec3,
    pole: Vec3,
    upper: f32,
    lower: f32,
) -> Result<Reach, IkError> {
    if !root.is_finite()
        || !target.is_finite()
        || !pole.is_finite()
        || !upper.is_finite()
        || !lower.is_finite()
    {
        return Err(IkError::NonFinite);
    }
    if upper <= 0. || lower <= 0. {
        return Err(IkError::InvalidLength);
    }
    let delta = target - root;
    let length = delta.length();
    if !length.is_finite() || !(upper + lower).is_finite() {
        return Err(IkError::NonFinite);
    }
    if length <= f32::EPSILON {
        return Err(IkError::UndefinedDirection);
    }
    let axis = delta / length;
    let project = |v: Vec3| v - axis * axis.dot(v);
    let hint = pole - root;
    let mut normal = project(hint);
    if !normal.is_finite() || !normal.length_squared().is_finite() {
        return Err(IkError::NonFinite);
    }
    if normal.length_squared() <= 1e-10 * hint.length_squared().max(1.) {
        let least = [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .min_by(|a, b| axis.dot(*a).abs().total_cmp(&axis.dot(*b).abs()))
            .unwrap();
        normal = project(least);
    }
    let distance = length.clamp((upper - lower).abs(), upper + lower);
    // Keep cancellation near full extension out of the height calculation.
    let (a, b, d) = (f64::from(upper), f64::from(lower), f64::from(distance));
    let along = ((a - b) * (a + b) + d * d) / (2. * d);
    let height = ((a - along) * (a + along)).max(0.).sqrt();
    let bend = root + axis * along as f32 + normal.normalized() * height as f32;
    let end = root + axis * distance;
    if !bend.is_finite() || !end.is_finite() {
        return Err(IkError::NonFinite);
    }
    Ok(Reach {
        bend,
        end,
        clamped: distance != length,
    })
}

/// Shortest rotation between two directions. At a half turn the axis is
/// chosen deterministically, without relying on a noisy cross product.
pub fn align(from: Vec3, to: Vec3) -> Result<Quat, IkError> {
    if !from.is_finite() || !to.is_finite() {
        return Err(IkError::NonFinite);
    }
    let a = from.normalized();
    let b = to.normalized();
    if a == Vec3::ZERO || b == Vec3::ZERO {
        return Err(IkError::UndefinedDirection);
    }
    let cross = a.cross(b);
    let dot = a.dot(b).clamp(-1., 1.);
    let sin = cross.length();
    if sin > f32::EPSILON {
        return Ok(Quat::from_axis_angle(cross / sin, sin.atan2(dot)));
    }
    if dot >= 0. {
        return Ok(Quat::IDENTITY);
    }
    let basis = if a.x.abs() < 0.8 { Vec3::X } else { Vec3::Y };
    Ok(Quat::from_axis_angle(a.cross(basis), std::f32::consts::PI))
}
