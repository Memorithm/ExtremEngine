//! Morph targets (blend shapes): per-vertex offsets mixed by weights.
//!
//! A [`MorphSet`] stores sparse offsets for a mesh. Weights come from
//! keyframed [`MorphClip`]s, from named [`Expression`] presets, or from the
//! skeleton through [`MorphDriver`]s, so a face can be animated by the same
//! clips, blend spaces and state machines that move its joints. Weights from
//! several sources are mixed with [`blend_morph_weights`] and
//! [`add_morph_weights`], then [`MorphSet::apply`] deforms the bind mesh
//! before skinning.

use crate::{InterpolationMode, JointId, Keyframe, LocalPose, Skeleton, clamp_or_loop_time};
use extrem_math::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;

/// Errors raised when building or evaluating morph data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MorphError {
    /// Two targets share a name.
    DuplicateTarget(String),
    /// A target name is not in the set.
    UnknownTarget(String),
    /// A joint name is not in the skeleton.
    UnknownJoint(String),
    /// A target refers to a vertex past the mesh.
    VertexOutOfRange { vertex: u32, vertex_count: usize },
    /// Vertex indices must be strictly increasing.
    UnsortedVertices,
    /// Index, position and normal lists differ in length.
    LengthMismatch,
    /// A value is NaN or infinite.
    NonFinite,
    /// A weight list or mesh does not match the set.
    CountMismatch { expected: usize, found: usize },
    /// Bad clip duration or keyframe times.
    InvalidClip,
    /// A driver has a zero axis or an empty angle range.
    InvalidDriver,
}

impl fmt::Display for MorphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTarget(name) => write!(f, "duplicate morph target `{name}`"),
            Self::UnknownTarget(name) => write!(f, "unknown morph target `{name}`"),
            Self::UnknownJoint(name) => write!(f, "unknown joint `{name}`"),
            Self::VertexOutOfRange {
                vertex,
                vertex_count,
            } => write!(f, "vertex {vertex} is past the {vertex_count}-vertex mesh"),
            Self::UnsortedVertices => f.write_str("morph vertices must be strictly increasing"),
            Self::LengthMismatch => f.write_str("morph index and offset lists differ in length"),
            Self::NonFinite => f.write_str("morph data must be finite"),
            Self::CountMismatch { expected, found } => {
                write!(f, "expected {expected} entries, found {found}")
            }
            Self::InvalidClip => f.write_str("invalid morph clip timing"),
            Self::InvalidDriver => f.write_str("invalid morph driver"),
        }
    }
}

impl std::error::Error for MorphError {}

/// Sparse offsets of one shape: only the listed vertices move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphTarget {
    pub name: String,
    /// Strictly increasing vertex indices.
    pub vertices: Vec<u32>,
    /// Position offset of each listed vertex at weight 1.
    pub positions: Vec<Vec3>,
    /// Normal offset of each listed vertex at weight 1.
    pub normals: Vec<Vec3>,
}

/// The morph targets of one mesh. Deserialisation runs the same checks as
/// [`MorphSet::new`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MorphSetData")]
pub struct MorphSet {
    vertex_count: usize,
    targets: Vec<MorphTarget>,
}

#[derive(Deserialize)]
struct MorphSetData {
    vertex_count: usize,
    targets: Vec<MorphTarget>,
}

impl TryFrom<MorphSetData> for MorphSet {
    type Error = MorphError;

    fn try_from(data: MorphSetData) -> Result<Self, MorphError> {
        Self::new(data.vertex_count, data.targets)
    }
}

impl MorphSet {
    /// Checks names, indices and values against a mesh of `vertex_count`.
    pub fn new(vertex_count: usize, targets: Vec<MorphTarget>) -> Result<Self, MorphError> {
        let mut names = HashSet::new();
        for target in &targets {
            if !names.insert(target.name.as_str()) {
                return Err(MorphError::DuplicateTarget(target.name.clone()));
            }
            if target.positions.len() != target.vertices.len()
                || target.normals.len() != target.vertices.len()
            {
                return Err(MorphError::LengthMismatch);
            }
            if target.vertices.windows(2).any(|w| w[0] >= w[1]) {
                return Err(MorphError::UnsortedVertices);
            }
            if let Some(&vertex) = target.vertices.last() {
                if vertex as usize >= vertex_count {
                    return Err(MorphError::VertexOutOfRange {
                        vertex,
                        vertex_count,
                    });
                }
            }
            if target
                .positions
                .iter()
                .chain(&target.normals)
                .any(|v| !v.is_finite())
            {
                return Err(MorphError::NonFinite);
            }
        }
        Ok(Self {
            vertex_count,
            targets,
        })
    }

    pub fn vertex_count(&self) -> usize {
        self.vertex_count
    }

    pub fn targets(&self) -> &[MorphTarget] {
        &self.targets
    }

    pub fn len(&self) -> usize {
        self.targets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// Index of the target called `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.targets.iter().position(|t| t.name == name)
    }

    /// All weights at zero: the bind shape.
    pub fn neutral_weights(&self) -> Vec<f32> {
        vec![0.0; self.targets.len()]
    }

    /// Weights of a named expression; targets it does not list stay at zero.
    pub fn expression_weights(&self, expression: &Expression) -> Result<Vec<f32>, MorphError> {
        let mut weights = self.neutral_weights();
        for (name, weight) in &expression.weights {
            if !weight.is_finite() {
                return Err(MorphError::NonFinite);
            }
            let i = self
                .index_of(name)
                .ok_or_else(|| MorphError::UnknownTarget(name.clone()))?;
            weights[i] = *weight;
        }
        Ok(weights)
    }

    /// Deforms the bind mesh: `out = base + Σ weight · offset`. Normals are
    /// renormalised wherever a target moved them.
    pub fn apply(
        &self,
        weights: &[f32],
        positions: &[Vec3],
        normals: &[Vec3],
        out_positions: &mut Vec<Vec3>,
        out_normals: &mut Vec<Vec3>,
    ) -> Result<(), MorphError> {
        self.check_weights(weights)?;
        for list in [positions, normals] {
            if list.len() != self.vertex_count {
                return Err(MorphError::CountMismatch {
                    expected: self.vertex_count,
                    found: list.len(),
                });
            }
        }
        out_positions.clear();
        out_positions.extend_from_slice(positions);
        out_normals.clear();
        out_normals.extend_from_slice(normals);
        let mut touched = vec![false; self.vertex_count];
        for (target, &w) in self.targets.iter().zip(weights) {
            if w == 0.0 {
                continue;
            }
            for ((&v, &dp), &dn) in target
                .vertices
                .iter()
                .zip(&target.positions)
                .zip(&target.normals)
            {
                let v = v as usize;
                out_positions[v] += dp * w;
                out_normals[v] += dn * w;
                touched[v] = true;
            }
        }
        for (n, _) in out_normals.iter_mut().zip(&touched).filter(|(_, t)| **t) {
            if n.length_squared() > 1.0e-12 {
                *n = n.normalized();
            }
        }
        Ok(())
    }

    fn check_weights(&self, weights: &[f32]) -> Result<(), MorphError> {
        if weights.len() != self.targets.len() {
            return Err(MorphError::CountMismatch {
                expected: self.targets.len(),
                found: weights.len(),
            });
        }
        if weights.iter().any(|w| !w.is_finite()) {
            return Err(MorphError::NonFinite);
        }
        Ok(())
    }
}

/// A named mix of targets, such as a facial expression or a viseme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    pub name: String,
    /// `(target name, weight)` pairs.
    pub weights: Vec<(String, f32)>,
}

impl Expression {
    pub fn new(name: impl Into<String>, weights: &[(&str, f32)]) -> Self {
        Self {
            name: name.into(),
            weights: weights.iter().map(|(n, w)| ((*n).to_owned(), *w)).collect(),
        }
    }
}

/// Keyframed weight of one target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphTrack {
    pub target: String,
    pub interpolation: InterpolationMode,
    pub keyframes: Vec<Keyframe<f32>>,
}

/// Weight animation over time, played like a joint clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphClip {
    pub name: String,
    pub duration: f32,
    pub tracks: Vec<MorphTrack>,
}

impl MorphClip {
    pub fn new(
        name: impl Into<String>,
        duration: f32,
        tracks: Vec<MorphTrack>,
    ) -> Result<Self, MorphError> {
        let clip = Self {
            name: name.into(),
            duration,
            tracks,
        };
        clip.validate()?;
        Ok(clip)
    }

    /// A clip that eases from neutral into `expression` and back:
    /// zero at the start and end, full weight at mid-duration.
    pub fn pulse(expression: &Expression, duration: f32) -> Result<Self, MorphError> {
        let tracks = expression
            .weights
            .iter()
            .map(|(target, w)| MorphTrack {
                target: target.clone(),
                interpolation: InterpolationMode::Linear,
                keyframes: vec![
                    Keyframe {
                        time: 0.0,
                        value: 0.0,
                    },
                    Keyframe {
                        time: duration * 0.5,
                        value: *w,
                    },
                    Keyframe {
                        time: duration,
                        value: 0.0,
                    },
                ],
            })
            .collect();
        Self::new(expression.name.clone(), duration, tracks)
    }

    fn validate(&self) -> Result<(), MorphError> {
        if !self.duration.is_finite() || self.duration < 0.0 {
            return Err(MorphError::InvalidClip);
        }
        for track in &self.tracks {
            let mut previous = None;
            for key in &track.keyframes {
                if !key.time.is_finite()
                    || key.time < 0.0
                    || key.time > self.duration
                    || previous.is_some_and(|p| key.time <= p)
                {
                    return Err(MorphError::InvalidClip);
                }
                if !key.value.is_finite() {
                    return Err(MorphError::NonFinite);
                }
                previous = Some(key.time);
            }
        }
        Ok(())
    }

    /// Resolves target names once, for repeated sampling.
    pub fn bind(&self, set: &MorphSet) -> Result<BoundMorphClip, MorphError> {
        self.validate()?;
        let targets = self
            .tracks
            .iter()
            .map(|t| {
                set.index_of(&t.target)
                    .ok_or_else(|| MorphError::UnknownTarget(t.target.clone()))
            })
            .collect::<Result<_, _>>()?;
        Ok(BoundMorphClip {
            clip: self.clone(),
            targets,
            target_count: set.len(),
        })
    }
}

/// A [`MorphClip`] whose tracks are resolved against one [`MorphSet`].
#[derive(Clone, Debug, PartialEq)]
pub struct BoundMorphClip {
    clip: MorphClip,
    targets: Vec<usize>,
    target_count: usize,
}

impl BoundMorphClip {
    pub fn clip(&self) -> &MorphClip {
        &self.clip
    }

    /// Weights at `time`; targets without a track are zero.
    pub fn sample(&self, time: f32, looping: bool) -> Result<Vec<f32>, MorphError> {
        let time = clamp_or_loop_time(time, self.clip.duration, looping)
            .map_err(|_| MorphError::InvalidClip)?;
        let mut weights = vec![0.0; self.target_count];
        for (track, &i) in self.clip.tracks.iter().zip(&self.targets) {
            weights[i] = sample_weight(track, time);
        }
        Ok(weights)
    }
}

fn sample_weight(track: &MorphTrack, time: f32) -> f32 {
    let keys = &track.keyframes;
    let Some(first) = keys.first() else {
        return 0.0;
    };
    let i = keys.partition_point(|k| k.time <= time);
    if i == 0 {
        return first.value;
    }
    let a = &keys[i - 1];
    if i == keys.len() || a.time == time || track.interpolation == InterpolationMode::Step {
        return a.value;
    }
    let b = &keys[i];
    let t = (time - a.time) / (b.time - a.time);
    a.value + (b.value - a.value) * t
}

/// Weighted average of weight lists, like a pose blend. Blend weights must
/// be finite and non-negative with a positive sum; they are normalised.
pub fn blend_morph_weights(inputs: &[(&[f32], f32)]) -> Result<Vec<f32>, MorphError> {
    let Some((first, _)) = inputs.first() else {
        return Err(MorphError::CountMismatch {
            expected: 1,
            found: 0,
        });
    };
    let total: f32 = inputs.iter().map(|(_, w)| *w).sum();
    if inputs.iter().any(|(_, w)| !w.is_finite() || *w < 0.0) || total.is_nan() || total <= 0.0 {
        return Err(MorphError::NonFinite);
    }
    let mut out = vec![0.0; first.len()];
    for (weights, w) in inputs {
        if weights.len() != out.len() {
            return Err(MorphError::CountMismatch {
                expected: out.len(),
                found: weights.len(),
            });
        }
        for (o, v) in out.iter_mut().zip(*weights) {
            *o += v * (w / total);
        }
    }
    Ok(out)
}

/// Adds `layer · amount` on top of `base`, as an additive layer, and keeps
/// every weight in `[0, 1]`.
pub fn add_morph_weights(base: &mut [f32], layer: &[f32], amount: f32) -> Result<(), MorphError> {
    if base.len() != layer.len() {
        return Err(MorphError::CountMismatch {
            expected: base.len(),
            found: layer.len(),
        });
    }
    if !amount.is_finite() || layer.iter().any(|w| !w.is_finite()) {
        return Err(MorphError::NonFinite);
    }
    for (b, l) in base.iter_mut().zip(layer) {
        *b = (*b + l * amount).clamp(0.0, 1.0);
    }
    Ok(())
}

/// Turns a joint's rotation into a target weight, so animating the face
/// joints (jaw, eyelids, brows, lip corners) also plays the matching shapes.
///
/// The weight is 0 when the joint's twist about `axis` (in its bind frame,
/// relative to the bind pose) equals `angles[0]`, 1 at `angles[1]`, linear
/// in between and clamped outside. A reversed range reacts to the opposite
/// direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphDriver {
    pub joint: String,
    pub axis: Vec3,
    pub angles: [f32; 2],
    pub target: String,
}

impl MorphDriver {
    pub fn new(joint: &str, axis: Vec3, angles: [f32; 2], target: &str) -> Self {
        Self {
            joint: joint.to_owned(),
            axis,
            angles,
            target: target.to_owned(),
        }
    }
}

/// Drivers resolved against one skeleton and morph set.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundMorphDrivers {
    drivers: Vec<(JointId, Quat, Vec3, [f32; 2], usize)>,
    target_count: usize,
}

impl BoundMorphDrivers {
    pub fn new(
        drivers: &[MorphDriver],
        skeleton: &Skeleton,
        set: &MorphSet,
    ) -> Result<Self, MorphError> {
        let mut bound = Vec::with_capacity(drivers.len());
        for d in drivers {
            let joint = skeleton
                .joints()
                .iter()
                .position(|j| j.name == d.joint)
                .ok_or_else(|| MorphError::UnknownJoint(d.joint.clone()))?;
            let target = set
                .index_of(&d.target)
                .ok_or_else(|| MorphError::UnknownTarget(d.target.clone()))?;
            if !d.axis.is_finite()
                || d.axis.length_squared() < 1.0e-12
                || !d.angles.iter().all(|a| a.is_finite())
                || d.angles[0] == d.angles[1]
            {
                return Err(MorphError::InvalidDriver);
            }
            let bind = skeleton.joints()[joint].bind_pose.rotation.normalized();
            bound.push((JointId(joint), bind, d.axis.normalized(), d.angles, target));
        }
        Ok(Self {
            drivers: bound,
            target_count: set.len(),
        })
    }

    /// Weights read from `pose`. A target fed by several drivers keeps the
    /// largest value.
    pub fn evaluate(&self, pose: &LocalPose) -> Result<Vec<f32>, MorphError> {
        let mut weights = vec![0.0f32; self.target_count];
        for &(joint, bind, axis, [a, b], target) in &self.drivers {
            let rotation = pose
                .transforms
                .get(joint.0)
                .ok_or(MorphError::CountMismatch {
                    expected: joint.0 + 1,
                    found: pose.transforms.len(),
                })?
                .rotation;
            let angle = twist_angle(bind.inverse() * rotation.normalized(), axis);
            let w = ((angle - a) / (b - a)).clamp(0.0, 1.0);
            weights[target] = weights[target].max(w);
        }
        Ok(weights)
    }
}

/// Signed rotation angle of `q` about the unit `axis`, in `(-π, π]`.
pub fn twist_angle(q: Quat, axis: Vec3) -> f32 {
    let along = Vec3::new(q.x, q.y, q.z).dot(axis);
    let mut angle = 2.0 * along.atan2(q.w);
    if angle > std::f32::consts::PI {
        angle -= std::f32::consts::TAU;
    } else if angle <= -std::f32::consts::PI {
        angle += std::f32::consts::TAU;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Joint, Skeleton};
    use extrem_math::{Mat4, Transform};

    fn set() -> MorphSet {
        MorphSet::new(
            3,
            vec![
                MorphTarget {
                    name: "up".into(),
                    vertices: vec![1],
                    positions: vec![Vec3::Y],
                    normals: vec![Vec3::ZERO],
                },
                MorphTarget {
                    name: "side".into(),
                    vertices: vec![0, 2],
                    positions: vec![Vec3::X, Vec3::X * 2.0],
                    normals: vec![Vec3::X, Vec3::ZERO],
                },
            ],
        )
        .expect("valid set")
    }

    #[test]
    fn rejects_bad_targets() {
        let t = |vertices: Vec<u32>| MorphTarget {
            name: "t".into(),
            positions: vec![Vec3::ZERO; vertices.len()],
            normals: vec![Vec3::ZERO; vertices.len()],
            vertices,
        };
        assert_eq!(
            MorphSet::new(2, vec![t(vec![1, 0])]),
            Err(MorphError::UnsortedVertices)
        );
        assert!(matches!(
            MorphSet::new(2, vec![t(vec![2])]),
            Err(MorphError::VertexOutOfRange { .. })
        ));
        assert_eq!(
            MorphSet::new(2, vec![t(vec![0]), t(vec![1])]),
            Err(MorphError::DuplicateTarget("t".into()))
        );
    }

    #[test]
    fn deserialisation_is_validated() {
        let json = serde_json::to_string(&set()).expect("serialise");
        assert_eq!(
            serde_json::from_str::<MorphSet>(&json).expect("valid"),
            set()
        );
        let bad = json.replace("[0,2]", "[0,3]");
        assert_ne!(bad, json);
        assert!(serde_json::from_str::<MorphSet>(&bad).is_err());
    }

    #[test]
    fn apply_adds_weighted_offsets() {
        let set = set();
        let base = vec![Vec3::ZERO; 3];
        let normals = vec![Vec3::Z; 3];
        let (mut p, mut n) = (Vec::new(), Vec::new());
        set.apply(&[0.5, 1.0], &base, &normals, &mut p, &mut n)
            .expect("apply");
        assert_eq!(p, vec![Vec3::X, Vec3::Y * 0.5, Vec3::X * 2.0]);
        assert!((n[0] - Vec3::new(1.0, 0.0, 1.0).normalized()).length() < 1e-6);
        assert_eq!(n[1], Vec3::Z);
    }

    #[test]
    fn clips_expressions_and_blends() {
        let set = set();
        let smile = Expression::new("smile", &[("up", 0.8)]);
        assert_eq!(set.expression_weights(&smile), Ok(vec![0.8, 0.0]));
        let clip = MorphClip::pulse(&smile, 2.0)
            .expect("clip")
            .bind(&set)
            .expect("bind");
        assert_eq!(clip.sample(1.0, false), Ok(vec![0.8, 0.0]));
        assert_eq!(clip.sample(0.5, false), Ok(vec![0.4, 0.0]));
        assert_eq!(clip.sample(3.0, true), Ok(vec![0.8, 0.0]));
        let mixed = blend_morph_weights(&[(&[1.0, 0.0], 1.0), (&[0.0, 1.0], 3.0)]).expect("blend");
        assert_eq!(mixed, vec![0.25, 0.75]);
        let mut base = vec![0.9, 0.1];
        add_morph_weights(&mut base, &[0.5, 0.5], 1.0).expect("add");
        assert_eq!(base, vec![1.0, 0.6]);
        assert!(
            MorphClip::pulse(&Expression::new("x", &[("nope", 1.0)]), 1.0)
                .expect("clip")
                .bind(&set)
                .is_err()
        );
    }

    #[test]
    fn joints_drive_targets() {
        let bind = Quat::from_axis_angle(Vec3::Y, 0.7);
        let skeleton = Skeleton::new(vec![Joint {
            name: "jaw".into(),
            parent: None,
            bind_pose: Transform::from_rotation(bind),
            inverse_bind_matrix: Mat4::IDENTITY,
        }])
        .expect("skeleton");
        let set = set();
        let drivers = BoundMorphDrivers::new(
            &[
                MorphDriver::new("jaw", Vec3::X, [0.0, 0.5], "up"),
                MorphDriver::new("jaw", Vec3::X, [0.0, -0.5], "side"),
            ],
            &skeleton,
            &set,
        )
        .expect("drivers");
        let mut pose = LocalPose::from_bind_pose(&skeleton);
        assert_eq!(drivers.evaluate(&pose), Ok(vec![0.0, 0.0]));
        pose.transforms[0].rotation = bind * Quat::from_axis_angle(Vec3::X, 0.25);
        let w = drivers.evaluate(&pose).expect("evaluate");
        assert!((w[0] - 0.5).abs() < 1e-5 && w[1] == 0.0, "{w:?}");
        pose.transforms[0].rotation = bind * Quat::from_axis_angle(Vec3::X, -1.0);
        assert_eq!(drivers.evaluate(&pose), Ok(vec![0.0, 1.0]));
        assert!(
            BoundMorphDrivers::new(
                &[MorphDriver::new("neck", Vec3::X, [0.0, 1.0], "up")],
                &skeleton,
                &set
            )
            .is_err()
        );
    }
}
