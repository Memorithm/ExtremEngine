//! Weighted blending of many poses, one- and two-dimensional blend spaces,
//! phase-synchronised sampling and clip events.
use crate::{AnimationClip, AnimationError, LocalPose, Skeleton, sample_clip};
use extrem_math::{Quat, Transform, Vec3};
use serde::{Deserialize, Serialize};

/// Blends any number of poses. Weights must be finite and non-negative with a
/// positive sum; they are normalised. Translations and scales are averaged;
/// rotations are summed in the hemisphere of the first contributing pose and
/// normalised, which is order-independent up to that hemisphere choice and
/// matches spherical interpolation closely for nearby rotations.
pub fn blend_many(inputs: &[(&LocalPose, f32)]) -> Result<LocalPose, AnimationError> {
    let Some((first, _)) = inputs.first() else {
        return Err(AnimationError::InvalidBlendWeight);
    };
    let count = first.transforms.len();
    let mut total = 0.;
    for (pose, weight) in inputs {
        if !weight.is_finite() || *weight < 0. {
            return Err(AnimationError::InvalidBlendWeight);
        }
        if pose.transforms.len() != count {
            return Err(AnimationError::PoseLengthMismatch {
                left: count,
                right: pose.transforms.len(),
            });
        }
        total += weight;
    }
    if !(total.is_finite() && total > 0.) {
        return Err(AnimationError::InvalidBlendWeight);
    }
    let mut transforms = Vec::with_capacity(count);
    for joint in 0..count {
        let mut translation = Vec3::ZERO;
        let mut scale = Vec3::ZERO;
        let mut rotation = Quat::new(0., 0., 0., 0.);
        let mut reference: Option<Quat> = None;
        for (pose, weight) in inputs {
            if *weight == 0. {
                continue;
            }
            let t = pose.transforms[joint];
            if !t.is_valid() {
                return Err(AnimationError::InvalidTransform);
            }
            let w = weight / total;
            translation += t.translation * w;
            scale += t.scale * w;
            let r = t.rotation;
            let sign = match reference {
                None => {
                    reference = Some(r);
                    1.
                }
                Some(q) if q.dot(r) < 0. => -1.,
                Some(_) => 1.,
            };
            let k = w * sign;
            rotation = Quat::new(
                rotation.x + r.x * k,
                rotation.y + r.y * k,
                rotation.z + r.z * k,
                rotation.w + r.w * k,
            );
        }
        let rotation = if rotation.length_squared() > 1e-12 {
            rotation.normalized()
        } else {
            reference.unwrap_or(Quat::IDENTITY)
        };
        let t = Transform {
            translation,
            rotation,
            scale,
        };
        if !t.is_valid() {
            return Err(AnimationError::InvalidTransform);
        }
        transforms.push(t);
    }
    Ok(LocalPose { transforms })
}

/// Reason a blend space is rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendSpaceError {
    Empty,
    NonFinite,
    DuplicatePoint,
    ClipOutOfRange { clip: usize, library: usize },
}

impl std::fmt::Display for BlendSpaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BlendSpaceError {}

#[derive(Deserialize)]
struct Points1D {
    points: Vec<(f32, usize)>,
}

impl TryFrom<Points1D> for BlendSpace1D {
    type Error = BlendSpaceError;
    fn try_from(raw: Points1D) -> Result<Self, Self::Error> {
        Self::new(raw.points)
    }
}

#[derive(Deserialize)]
struct Points2D {
    points: Vec<([f32; 2], usize)>,
}

impl TryFrom<Points2D> for BlendSpace2D {
    type Error = BlendSpaceError;
    fn try_from(raw: Points2D) -> Result<Self, Self::Error> {
        Self::new(raw.points)
    }
}

/// Clips placed along one parameter (for example speed). Deserialization
/// goes through [`BlendSpace1D::new`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Points1D")]
pub struct BlendSpace1D {
    /// `(parameter, clip index)`, sorted by parameter on construction.
    points: Vec<(f32, usize)>,
}

impl BlendSpace1D {
    pub fn new(mut points: Vec<(f32, usize)>) -> Result<Self, BlendSpaceError> {
        if points.is_empty() {
            return Err(BlendSpaceError::Empty);
        }
        if points.iter().any(|(p, _)| !p.is_finite()) {
            return Err(BlendSpaceError::NonFinite);
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if points.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(BlendSpaceError::DuplicatePoint);
        }
        Ok(Self { points })
    }

    pub fn points(&self) -> &[(f32, usize)] {
        &self.points
    }

    /// `(clip, weight)` pairs with positive weights summing to one. The
    /// parameter is clamped to the covered range.
    pub fn weights(&self, parameter: f32) -> Vec<(usize, f32)> {
        let p = if parameter.is_finite() { parameter } else { 0. };
        let points = &self.points;
        let first = points[0];
        let last = points[points.len() - 1];
        if p <= first.0 {
            return vec![(first.1, 1.)];
        }
        if p >= last.0 {
            return vec![(last.1, 1.)];
        }
        let i = points.partition_point(|(x, _)| *x <= p);
        let (a, b) = (points[i - 1], points[i]);
        let t = (p - a.0) / (b.0 - a.0);
        if t <= 0. {
            vec![(a.1, 1.)]
        } else {
            vec![(a.1, 1. - t), (b.1, t)]
        }
    }
}

/// Clips scattered over two parameters (for example forward and lateral
/// speed). Weights use gradient-band interpolation: each sample's influence
/// falls linearly toward every other sample, and the minimum over those
/// bands is normalised. A sample's own position gives it full weight.
/// Deserialization goes through [`BlendSpace2D::new`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Points2D")]
pub struct BlendSpace2D {
    points: Vec<([f32; 2], usize)>,
}

impl BlendSpace2D {
    pub fn new(points: Vec<([f32; 2], usize)>) -> Result<Self, BlendSpaceError> {
        if points.is_empty() {
            return Err(BlendSpaceError::Empty);
        }
        if points
            .iter()
            .any(|(p, _)| !p[0].is_finite() || !p[1].is_finite())
        {
            return Err(BlendSpaceError::NonFinite);
        }
        for (i, a) in points.iter().enumerate() {
            if points[..i].iter().any(|b| b.0 == a.0) {
                return Err(BlendSpaceError::DuplicatePoint);
            }
        }
        Ok(Self { points })
    }

    pub fn points(&self) -> &[([f32; 2], usize)] {
        &self.points
    }

    pub fn weights(&self, parameter: [f32; 2]) -> Vec<(usize, f32)> {
        let p = [
            if parameter[0].is_finite() {
                parameter[0]
            } else {
                0.
            },
            if parameter[1].is_finite() {
                parameter[1]
            } else {
                0.
            },
        ];
        if self.points.len() == 1 {
            return vec![(self.points[0].1, 1.)];
        }
        let mut raw: Vec<f32> = Vec::with_capacity(self.points.len());
        for (i, (pi, _)) in self.points.iter().enumerate() {
            let mut w = f32::INFINITY;
            for (j, (pj, _)) in self.points.iter().enumerate() {
                if i == j {
                    continue;
                }
                let e = [pj[0] - pi[0], pj[1] - pi[1]];
                let d = [p[0] - pi[0], p[1] - pi[1]];
                let band = 1. - (d[0] * e[0] + d[1] * e[1]) / (e[0] * e[0] + e[1] * e[1]);
                w = w.min(band);
            }
            raw.push(w.max(0.));
        }
        let total: f32 = raw.iter().sum();
        if total <= 1e-9 {
            // Outside every band: fall back to the nearest sample.
            let nearest = self
                .points
                .iter()
                .min_by(|a, b| {
                    let da = (a.0[0] - p[0]).powi(2) + (a.0[1] - p[1]).powi(2);
                    let db = (b.0[0] - p[0]).powi(2) + (b.0[1] - p[1]).powi(2);
                    da.total_cmp(&db)
                })
                .map_or(0, |n| n.1);
            return vec![(nearest, 1.)];
        }
        self.points
            .iter()
            .zip(raw)
            .filter(|(_, w)| *w > 0.)
            .map(|((_, clip), w)| (*clip, w / total))
            .collect()
    }
}

/// Weighted mean of clip durations, used to advance a synchronised blend.
pub fn synced_duration(
    clips: &[AnimationClip],
    weights: &[(usize, f32)],
) -> Result<f32, AnimationError> {
    let mut sum = 0.;
    let mut total = 0.;
    for &(clip, w) in weights {
        let c = clips.get(clip).ok_or(AnimationError::JointOutOfRange {
            joint: clip,
            skeleton_len: clips.len(),
        })?;
        sum += c.duration * w;
        total += w;
    }
    if total <= 0. {
        return Err(AnimationError::InvalidBlendWeight);
    }
    Ok(sum / total)
}

/// Samples every weighted clip at the same normalised `phase` in `[0, 1]`
/// (so that, for example, feet stay in step across walk and run) and blends
/// the results.
pub fn sample_synced(
    clips: &[AnimationClip],
    weights: &[(usize, f32)],
    skeleton: &Skeleton,
    phase: f32,
    looping: bool,
) -> Result<LocalPose, AnimationError> {
    if !phase.is_finite() {
        return Err(AnimationError::NonFiniteTime);
    }
    let phase = if looping {
        phase.rem_euclid(1.)
    } else {
        phase.clamp(0., 1.)
    };
    let mut poses = Vec::with_capacity(weights.len());
    for &(clip, w) in weights {
        let c = clips.get(clip).ok_or(AnimationError::JointOutOfRange {
            joint: clip,
            skeleton_len: clips.len(),
        })?;
        // Sampling exactly at the duration of a looping clip would wrap to 0.
        poses.push((sample_clip(c, skeleton, phase * c.duration, false)?, w));
    }
    let refs: Vec<(&LocalPose, f32)> = poses.iter().map(|(p, w)| (p, *w)).collect();
    blend_many(&refs)
}

/// Named marker at a normalised time in `[0, 1]` of a looping or one-shot motion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipEvent {
    pub phase: f32,
    pub name: String,
}

/// Events crossed when the phase moves from `from` to `to` (exclusive of
/// `from`, inclusive of `to`). Looping motions may wrap any number of times;
/// each crossing reports the event once. Events are returned in time order.
pub fn events_crossed(events: &[ClipEvent], from: f32, to: f32, looping: bool) -> Vec<&ClipEvent> {
    let mut fired = Vec::new();
    if !(from.is_finite() && to.is_finite()) || to <= from {
        return fired;
    }
    let mut sorted: Vec<&ClipEvent> = events.iter().filter(|e| e.phase.is_finite()).collect();
    sorted.sort_by(|a, b| a.phase.total_cmp(&b.phase));
    if !looping {
        let (a, b) = (from.clamp(0., 1.), to.clamp(0., 1.));
        fired.extend(sorted.into_iter().filter(|e| e.phase > a && e.phase <= b));
        return fired;
    }
    let start_cycle = from.floor();
    let end_cycle = to.floor();
    // Bound the work for huge jumps: at most 64 cycles are reported.
    let cycles = ((end_cycle - start_cycle) as i64).clamp(0, 64);
    for c in 0..=cycles {
        let base = start_cycle + c as f32;
        for e in &sorted {
            let t = base + e.phase.clamp(0., 1.);
            if t > from && t <= to {
                fired.push(*e);
            }
        }
    }
    fired
}
