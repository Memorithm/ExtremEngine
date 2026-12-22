//! Root motion: moving a character by the displacement authored in a clip.
//!
//! [`extract_root_motion`] removes the horizontal translation and the yaw of
//! one joint from a clip, leaving an in-place clip, and returns that motion as
//! a [`RootMotion`] curve. The character then advances by
//! [`RootMotion::delta`] between two playback times, expressed in its own
//! frame at the earlier time.
use crate::{AnimationClip, AnimationError, InterpolationMode, JointId, Keyframe};
use extrem_math::{Quat, Transform, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct RootMotionData {
    duration: f32,
    translation: Vec<Keyframe<Vec3>>,
    yaw: Vec<Keyframe<Quat>>,
    #[serde(default = "linear")]
    translation_interpolation: InterpolationMode,
    #[serde(default = "linear")]
    yaw_interpolation: InterpolationMode,
}

fn linear() -> InterpolationMode {
    InterpolationMode::Linear
}

impl TryFrom<RootMotionData> for RootMotion {
    type Error = AnimationError;
    fn try_from(raw: RootMotionData) -> Result<Self, Self::Error> {
        let motion = Self {
            duration: raw.duration,
            translation: raw.translation,
            yaw: raw.yaw,
            translation_interpolation: raw.translation_interpolation,
            yaw_interpolation: raw.yaw_interpolation,
        };
        motion.validate()?;
        Ok(motion)
    }
}

/// Horizontal displacement and yaw of a clip, relative to its first key.
/// Deserialization runs [`RootMotion::validate`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RootMotionData")]
pub struct RootMotion {
    pub duration: f32,
    pub translation: Vec<Keyframe<Vec3>>,
    pub yaw: Vec<Keyframe<Quat>>,
    /// Interpolation of the source tracks, kept so that playback matches the clip.
    pub translation_interpolation: InterpolationMode,
    pub yaw_interpolation: InterpolationMode,
}

/// Yaw (rotation around +Y) part of a rotation, and the remainder so that
/// `q = yaw * rest`.
pub fn split_yaw(q: Quat) -> (Quat, Quat) {
    let q = q.normalized();
    let len = (q.y * q.y + q.w * q.w).sqrt();
    let yaw = if len > 1e-9 {
        Quat::new(0., q.y / len, 0., q.w / len)
    } else {
        Quat::IDENTITY
    };
    (yaw, (yaw.inverse() * q).normalized())
}

fn sample_vec(keys: &[Keyframe<Vec3>], t: f32, mode: InterpolationMode) -> Vec3 {
    let Some(first) = keys.first() else {
        return Vec3::ZERO;
    };
    let i = keys.partition_point(|k| k.time <= t);
    if i == 0 {
        return first.value;
    }
    if i == keys.len() {
        return keys[i - 1].value;
    }
    let (a, b) = (&keys[i - 1], &keys[i]);
    if mode == InterpolationMode::Step || a.time == t {
        return a.value;
    }
    a.value.lerp(b.value, (t - a.time) / (b.time - a.time))
}

fn sample_quat(keys: &[Keyframe<Quat>], t: f32, mode: InterpolationMode) -> Quat {
    let Some(first) = keys.first() else {
        return Quat::IDENTITY;
    };
    let i = keys.partition_point(|k| k.time <= t);
    if i == 0 {
        return first.value;
    }
    if i == keys.len() {
        return keys[i - 1].value;
    }
    let (a, b) = (&keys[i - 1], &keys[i]);
    let amount = (t - a.time) / (b.time - a.time);
    match mode {
        InterpolationMode::Step => a.value,
        _ if a.time == t => a.value,
        InterpolationMode::Linear => a.value.nlerp(b.value, amount),
        InterpolationMode::Slerp => a.value.slerp(b.value, amount),
    }
}

impl RootMotion {
    /// Checks the duration, strictly increasing key times within it, finite
    /// translations and unit yaw rotations.
    pub fn validate(&self) -> Result<(), AnimationError> {
        if !(self.duration.is_finite() && self.duration >= 0.) {
            return Err(AnimationError::InvalidDuration);
        }
        let times = |keys: &mut dyn Iterator<Item = f32>| -> Result<(), AnimationError> {
            let mut previous: Option<f32> = None;
            for t in keys {
                if !t.is_finite() || t < 0. {
                    return Err(AnimationError::NonFiniteTime);
                }
                if t > self.duration {
                    return Err(AnimationError::KeyframeAfterDuration);
                }
                if previous.is_some_and(|p| p >= t) {
                    return Err(AnimationError::UnsortedKeyframes);
                }
                previous = Some(t);
            }
            Ok(())
        };
        times(&mut self.translation.iter().map(|k| k.time))?;
        times(&mut self.yaw.iter().map(|k| k.time))?;
        if self.translation.iter().any(|k| !k.value.is_finite()) {
            return Err(AnimationError::NonFiniteValue);
        }
        if self.yaw.iter().any(|k| !k.value.is_normalized(1e-3)) {
            return Err(AnimationError::InvalidQuaternion);
        }
        Ok(())
    }

    /// Accumulated displacement from the start to time `t` in `[0, duration]`.
    pub fn at(&self, t: f32) -> Transform {
        let t = t.clamp(0., self.duration);
        Transform {
            translation: sample_vec(&self.translation, t, self.translation_interpolation),
            rotation: sample_quat(&self.yaw, t, self.yaw_interpolation),
            scale: Vec3::ONE,
        }
    }

    /// Displacement from playback time `from` to `to`, in the frame the
    /// character had at `from`. Looping playback may wrap any number of
    /// times (at most 1024 cycles are composed). Backward motion is not
    /// supported: `to < from` yields the identity.
    pub fn delta(&self, from: f32, to: f32, looping: bool) -> Result<Transform, AnimationError> {
        if !from.is_finite() || !to.is_finite() {
            return Err(AnimationError::NonFiniteTime);
        }
        if to <= from {
            return Ok(Transform::IDENTITY);
        }
        let relative = |a: Transform, b: Transform| {
            let inv = a.rotation.inverse();
            Transform {
                translation: inv.rotate_vec3(b.translation - a.translation),
                rotation: (inv * b.rotation).normalized(),
                scale: Vec3::ONE,
            }
        };
        let d = self.duration;
        if !looping || d <= f32::EPSILON {
            return Ok(relative(self.at(from), self.at(to)));
        }
        let (ca, cb) = ((from / d).floor(), (to / d).floor());
        let (ta, tb) = (from - ca * d, to - cb * d);
        if ca == cb {
            return Ok(relative(self.at(ta), self.at(tb)));
        }
        let cycle = relative(self.at(0.), self.at(d));
        let mut total = relative(self.at(ta), self.at(d));
        let whole = ((cb - ca) as i64 - 1).clamp(0, 1024);
        for _ in 0..whole {
            total = Transform::combine(total, cycle);
        }
        total = Transform::combine(total, relative(self.at(0.), self.at(tb)));
        Ok(total)
    }
}

/// Removes the horizontal translation (X, Z) and the yaw of `joint` from a
/// clip, relative to the joint's first keys. Vertical motion, pitch and roll
/// stay in the clip. Returns the in-place clip and the extracted motion.
pub fn extract_root_motion(
    clip: &AnimationClip,
    joint: JointId,
) -> Result<(AnimationClip, RootMotion), AnimationError> {
    let mut clip = clip.clone();
    let mut motion = RootMotion {
        duration: clip.duration,
        translation: Vec::new(),
        yaw: Vec::new(),
        translation_interpolation: InterpolationMode::Linear,
        yaw_interpolation: InterpolationMode::Linear,
    };
    // Every matching track is made in place. Sampling lets the last matching
    // track win, so the last one defines the motion.
    for track in clip
        .translation_tracks
        .iter_mut()
        .filter(|t| t.joint == joint)
    {
        motion.translation.clear();
        motion.translation_interpolation = track.interpolation;
        let Some(origin) = track.keyframes.first().map(|k| k.value) else {
            continue;
        };
        for key in &mut track.keyframes {
            motion.translation.push(Keyframe {
                time: key.time,
                value: Vec3::new(key.value.x - origin.x, 0., key.value.z - origin.z),
            });
            key.value = Vec3::new(origin.x, key.value.y, origin.z);
        }
    }
    for track in clip.rotation_tracks.iter_mut().filter(|t| t.joint == joint) {
        motion.yaw.clear();
        motion.yaw_interpolation = track.interpolation;
        let Some(first) = track.keyframes.first().map(|k| k.value) else {
            continue;
        };
        let (yaw0, _) = split_yaw(first);
        for key in &mut track.keyframes {
            let (yaw, rest) = split_yaw(key.value);
            motion.yaw.push(Keyframe {
                time: key.time,
                value: (yaw * yaw0.inverse()).normalized(),
            });
            key.value = (yaw0 * rest).normalized();
        }
    }
    let clip = AnimationClip::new(
        clip.name,
        clip.duration,
        clip.translation_tracks,
        clip.rotation_tracks,
        clip.scale_tracks,
    )?;
    Ok((clip, motion))
}

/// Applies a root-motion delta to a character placed at `world`.
pub fn apply(world: Transform, delta: Transform) -> Transform {
    Transform {
        translation: world.translation + world.rotation.rotate_vec3(delta.translation),
        rotation: (world.rotation * delta.rotation).normalized(),
        scale: world.scale,
    }
}
