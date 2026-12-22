//! Facial animation: sparse morph targets, expressions combining morphs and
//! face joints, and viseme tracks for speech.
use crate::rig::{BodyPart, Rig, Side};
use crate::{AnimationError, JointId, LocalPose};
use extrem_math::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Largest number of morph targets in one set.
pub const MAX_MORPH_TARGETS: usize = 256;

/// Sparse displacement of some vertices of a mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphTarget {
    pub name: String,
    /// `(vertex, position delta, normal delta)`, strictly increasing vertex indices.
    pub deltas: Vec<(u32, Vec3, Vec3)>,
}

/// Reason face data is refused.
#[derive(Clone, Debug, PartialEq)]
pub enum FaceError {
    TooManyTargets(usize),
    DuplicateName(String),
    /// Target name and the offending vertex.
    VertexOutOfRange {
        target: String,
        vertex: u32,
    },
    UnsortedDeltas(String),
    NonFinite(String),
    UnknownTarget(String),
    WeightCount {
        expected: usize,
        actual: usize,
    },
    InvalidWeight,
    MeshLength {
        expected: usize,
        actual: usize,
    },
    Animation(AnimationError),
}

impl From<AnimationError> for FaceError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl std::fmt::Display for FaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for FaceError {}

/// Validated morph targets of one mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct MorphSet {
    vertex_count: usize,
    targets: Vec<MorphTarget>,
}

impl MorphSet {
    pub fn new(vertex_count: usize, targets: Vec<MorphTarget>) -> Result<Self, FaceError> {
        if targets.len() > MAX_MORPH_TARGETS {
            return Err(FaceError::TooManyTargets(targets.len()));
        }
        for (i, t) in targets.iter().enumerate() {
            if targets[..i].iter().any(|o| o.name == t.name) {
                return Err(FaceError::DuplicateName(t.name.clone()));
            }
            let mut previous: Option<u32> = None;
            for &(v, dp, dn) in &t.deltas {
                if v as usize >= vertex_count {
                    return Err(FaceError::VertexOutOfRange {
                        target: t.name.clone(),
                        vertex: v,
                    });
                }
                if previous.is_some_and(|p| p >= v) {
                    return Err(FaceError::UnsortedDeltas(t.name.clone()));
                }
                if !dp.is_finite() || !dn.is_finite() {
                    return Err(FaceError::NonFinite(t.name.clone()));
                }
                previous = Some(v);
            }
        }
        Ok(Self {
            vertex_count,
            targets,
        })
    }

    pub fn targets(&self) -> &[MorphTarget] {
        &self.targets
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.targets.iter().position(|t| t.name == name)
    }

    /// Adds weighted deltas to positions and normals; normals are renormalised.
    /// Weights lie in `[-1, 1]`; negative weights allow corrective shapes.
    pub fn apply(
        &self,
        positions: &mut [Vec3],
        normals: &mut [Vec3],
        weights: &[f32],
    ) -> Result<(), FaceError> {
        if positions.len() != self.vertex_count || normals.len() != self.vertex_count {
            return Err(FaceError::MeshLength {
                expected: self.vertex_count,
                actual: positions.len().min(normals.len()),
            });
        }
        if weights.len() != self.targets.len() {
            return Err(FaceError::WeightCount {
                expected: self.targets.len(),
                actual: weights.len(),
            });
        }
        if weights.iter().any(|w| !(-1.0..=1.0).contains(w)) {
            return Err(FaceError::InvalidWeight);
        }
        let mut touched = vec![false; self.vertex_count];
        for (t, &w) in self.targets.iter().zip(weights) {
            if w == 0. {
                continue;
            }
            for &(v, dp, dn) in &t.deltas {
                let v = v as usize;
                positions[v] += dp * w;
                normals[v] += dn * w;
                touched[v] = true;
            }
        }
        for (n, t) in normals.iter_mut().zip(touched) {
            if t {
                let unit = n.normalized();
                if unit != Vec3::ZERO {
                    *n = unit;
                }
            }
        }
        Ok(())
    }
}

/// Offset of one face joint at full expression weight, applied after the
/// joint's current local rotation and added to its translation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointOffset {
    pub joint: JointId,
    pub rotation: Quat,
    pub translation: Vec3,
}

/// Named facial expression combining morph weights and joint offsets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    pub name: String,
    #[serde(default)]
    pub morphs: Vec<(String, f32)>,
    #[serde(default)]
    pub joints: Vec<JointOffset>,
}

/// Evaluated face: morph weights per target and joint offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct FacePose {
    pub morph_weights: Vec<f32>,
    pub joints: Vec<JointOffset>,
}

/// Mixes expressions. Morph contributions add up and are clamped to
/// `[-1, 1]`; joint offsets are scaled by their weight (rotation by
/// spherical interpolation from identity) and composed in order.
pub fn mix_expressions(
    expressions: &[Expression],
    weights: &[(usize, f32)],
    morphs: Option<&MorphSet>,
) -> Result<FacePose, FaceError> {
    let count = morphs.map_or(0, |m| m.targets.len());
    let mut morph_weights = vec![0f32; count];
    let mut joints: Vec<JointOffset> = Vec::new();
    for &(index, w) in weights {
        if !(0.0..=1.0).contains(&w) {
            return Err(FaceError::InvalidWeight);
        }
        let e = expressions
            .get(index)
            .ok_or_else(|| FaceError::UnknownTarget(index.to_string()))?;
        if w == 0. {
            continue;
        }
        for (name, amount) in &e.morphs {
            let set = morphs.ok_or_else(|| FaceError::UnknownTarget(name.clone()))?;
            let i = set
                .index(name)
                .ok_or_else(|| FaceError::UnknownTarget(name.clone()))?;
            if !amount.is_finite() {
                return Err(FaceError::NonFinite(name.clone()));
            }
            morph_weights[i] += amount * w;
        }
        for offset in &e.joints {
            if !offset.rotation.is_finite() || !offset.translation.is_finite() {
                return Err(FaceError::NonFinite(e.name.clone()));
            }
            let scaled = JointOffset {
                joint: offset.joint,
                rotation: Quat::IDENTITY.slerp(offset.rotation.normalized(), w),
                translation: offset.translation * w,
            };
            match joints.iter_mut().find(|j| j.joint == offset.joint) {
                Some(existing) => {
                    existing.rotation = (existing.rotation * scaled.rotation).normalized();
                    existing.translation += scaled.translation;
                }
                None => joints.push(scaled),
            }
        }
    }
    for w in &mut morph_weights {
        *w = w.clamp(-1., 1.);
    }
    Ok(FacePose {
        morph_weights,
        joints,
    })
}

impl FacePose {
    /// Applies the joint offsets to a pose; with a rig, the face joints are
    /// then clamped to their articulation limits.
    pub fn apply_joints(&self, pose: &mut LocalPose, rig: Option<&Rig>) -> Result<(), FaceError> {
        for o in &self.joints {
            let t = pose
                .transforms
                .get_mut(o.joint.0)
                .ok_or(AnimationError::JointOutOfRange {
                    joint: o.joint.0,
                    skeleton_len: 0,
                })?;
            t.rotation = (t.rotation * o.rotation).normalized();
            t.translation += o.translation;
        }
        if let Some(rig) = rig {
            for o in &self.joints {
                if let Some(limit) = rig.limit(o.joint) {
                    let bind = rig.skeleton().joints()[o.joint.0].bind_pose.rotation;
                    let t = &mut pose.transforms[o.joint.0];
                    t.rotation = limit.clamp(bind, t.rotation);
                }
            }
        }
        Ok(())
    }
}

/// Mouth shapes for speech.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Viseme {
    Silence,
    /// p, b, m
    Bilabial,
    /// f, v
    Labiodental,
    /// th
    Dental,
    /// t, d
    Alveolar,
    /// k, g
    Velar,
    /// ch, j, sh
    Postalveolar,
    /// s, z
    Sibilant,
    /// n, l
    Nasal,
    /// r
    Rhotic,
    /// a
    OpenA,
    /// e
    MidE,
    /// i
    CloseI,
    /// o
    RoundO,
    /// u, ou
    RoundU,
}

#[derive(Deserialize)]
struct VisemeKeys {
    keys: Vec<(f32, Viseme)>,
}

impl TryFrom<VisemeKeys> for VisemeTrack {
    type Error = AnimationError;
    fn try_from(raw: VisemeKeys) -> Result<Self, Self::Error> {
        Self::new(raw.keys)
    }
}

/// Timed visemes, keys strictly increasing in time. Deserialization goes
/// through [`VisemeTrack::new`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "VisemeKeys")]
pub struct VisemeTrack {
    pub keys: Vec<(f32, Viseme)>,
}

impl VisemeTrack {
    pub fn new(keys: Vec<(f32, Viseme)>) -> Result<Self, AnimationError> {
        let mut previous: Option<f32> = None;
        for (t, _) in &keys {
            if !t.is_finite() || *t < 0. {
                return Err(AnimationError::NonFiniteTime);
            }
            if previous.is_some_and(|p| p >= *t) {
                return Err(AnimationError::UnsortedKeyframes);
            }
            previous = Some(*t);
        }
        Ok(Self { keys })
    }

    /// Weights at `time` with co-articulation: each key's shape ramps in over
    /// `blend` seconds before the key and hands over to the next key over the
    /// same span. Weights are positive and sum to one.
    pub fn weights(&self, time: f32, blend: f32) -> Vec<(Viseme, f32)> {
        let blend = if blend.is_finite() {
            blend.max(1e-4)
        } else {
            0.08
        };
        if self.keys.is_empty() || !time.is_finite() {
            return vec![(Viseme::Silence, 1.)];
        }
        let i = self.keys.partition_point(|(t, _)| *t <= time);
        if i == 0 {
            let (t0, v0) = self.keys[0];
            let w = (1. - (t0 - time) / blend).clamp(0., 1.);
            return normalise(vec![(Viseme::Silence, 1. - w), (v0, w)]);
        }
        let (_, current) = self.keys[i - 1];
        match self.keys.get(i) {
            None => vec![(current, 1.)],
            Some(&(t1, next)) => {
                let w = (1. - (t1 - time) / blend).clamp(0., 1.);
                normalise(vec![(current, 1. - w), (next, w)])
            }
        }
    }
}

fn normalise(v: Vec<(Viseme, f32)>) -> Vec<(Viseme, f32)> {
    let mut merged: Vec<(Viseme, f32)> = Vec::new();
    for (k, w) in v {
        if w <= 0. {
            continue;
        }
        match merged.iter_mut().find(|(m, _)| *m == k) {
            Some(e) => e.1 += w,
            None => merged.push((k, w)),
        }
    }
    let total: f32 = merged.iter().map(|(_, w)| w).sum();
    if total <= 0. {
        return vec![(Viseme::Silence, 1.)];
    }
    merged.into_iter().map(|(k, w)| (k, w / total)).collect()
}

/// Joint-driven expressions for rigs carrying the standard face roles (jaw,
/// eyelids, brows, lip corners): blink, smile, frown, surprise, anger, and one
/// expression per viseme named `viseme:<shape>`. Joints a rig lacks are
/// skipped, so the set also works on simpler faces.
pub fn standard_expressions(rig: &Rig) -> Vec<Expression> {
    let find = |part, side, segment| {
        rig.joints_with(part, side)
            .into_iter()
            .find(|j| rig.role(*j).is_some_and(|r| r.segment == segment))
    };
    let jaw = find(BodyPart::Jaw, Side::Center, 0);
    let lids: Vec<(JointId, f32)> = [Side::Left, Side::Right]
        .into_iter()
        .flat_map(|s| {
            [
                find(BodyPart::Eyelid, s, 0).map(|j| (j, 1.)),
                find(BodyPart::Eyelid, s, 1).map(|j| (j, -0.5)),
            ]
        })
        .flatten()
        .collect();
    let brows: Vec<(JointId, f32)> = [(Side::Left, 1.), (Side::Right, -1.)]
        .into_iter()
        .filter_map(|(s, x)| find(BodyPart::Brow, s, 0).map(|j| (j, x)))
        .collect();
    let corners: Vec<(JointId, f32)> = [(Side::Left, 1.), (Side::Right, -1.)]
        .into_iter()
        .filter_map(|(s, x)| find(BodyPart::Lip, s, 0).map(|j| (j, x)))
        .collect();
    // Face offsets scale with the head size, measured by the jaw offset.
    let size = jaw
        .map(|j| rig.skeleton().joints()[j.0].bind_pose.translation.length())
        .filter(|l| *l > 1e-6)
        .unwrap_or(0.04)
        * 0.25;
    let rot = |j: JointId, angle: f32| JointOffset {
        joint: j,
        rotation: Quat::from_axis_angle(Vec3::X, angle),
        translation: Vec3::ZERO,
    };
    let shift = |j: JointId, v: Vec3| JointOffset {
        joint: j,
        rotation: Quat::IDENTITY,
        translation: v * size,
    };
    let jaw_open = |a: f32| jaw.map(|j| rot(j, a)).into_iter().collect::<Vec<_>>();
    let mut out = vec![
        Expression {
            name: "blink".into(),
            morphs: vec![],
            joints: lids.iter().map(|&(j, a)| rot(j, a)).collect(),
        },
        Expression {
            name: "smile".into(),
            morphs: vec![],
            joints: corners
                .iter()
                .map(|&(j, x)| shift(j, Vec3::new(0.4 * x, 0.5, -0.1)))
                .chain(
                    brows
                        .iter()
                        .map(|&(j, _)| shift(j, Vec3::new(0., 0.15, 0.))),
                )
                .collect(),
        },
        Expression {
            name: "frown".into(),
            morphs: vec![],
            joints: corners
                .iter()
                .map(|&(j, x)| shift(j, Vec3::new(0.1 * x, -0.4, 0.)))
                .chain(
                    brows
                        .iter()
                        .map(|&(j, x)| shift(j, Vec3::new(-0.2 * x, -0.3, 0.))),
                )
                .collect(),
        },
        Expression {
            name: "surprise".into(),
            morphs: vec![],
            joints: brows
                .iter()
                .map(|&(j, _)| shift(j, Vec3::new(0., 0.6, 0.)))
                .chain(lids.iter().map(|&(j, a)| rot(j, -0.25 * a.signum())))
                .chain(jaw_open(0.3))
                .collect(),
        },
        Expression {
            name: "anger".into(),
            morphs: vec![],
            joints: brows
                .iter()
                .map(|&(j, x)| shift(j, Vec3::new(-0.3 * x, -0.4, 0.1)))
                .chain(lids.iter().map(|&(j, a)| rot(j, 0.3 * a)))
                .collect(),
        },
    ];
    let visemes = [
        (Viseme::Silence, 0., 0.),
        (Viseme::Bilabial, 0., -0.2),
        (Viseme::Labiodental, 0.05, -0.1),
        (Viseme::Dental, 0.1, 0.),
        (Viseme::Alveolar, 0.12, 0.),
        (Viseme::Velar, 0.15, 0.),
        (Viseme::Postalveolar, 0.1, -0.3),
        (Viseme::Sibilant, 0.06, 0.2),
        (Viseme::Nasal, 0.08, 0.),
        (Viseme::Rhotic, 0.12, -0.2),
        (Viseme::OpenA, 0.35, 0.1),
        (Viseme::MidE, 0.2, 0.3),
        (Viseme::CloseI, 0.1, 0.45),
        (Viseme::RoundO, 0.25, -0.45),
        (Viseme::RoundU, 0.12, -0.6),
    ];
    for (v, open, spread) in visemes {
        out.push(Expression {
            name: format!("viseme:{}", viseme_name(v)),
            morphs: vec![],
            joints: jaw_open(open)
                .into_iter()
                .chain(
                    corners
                        .iter()
                        .map(|&(j, x)| shift(j, Vec3::new(spread * x, 0., 0.))),
                )
                .collect(),
        });
    }
    out
}

/// Stable snake-case name of a viseme, as serialized.
pub fn viseme_name(v: Viseme) -> &'static str {
    match v {
        Viseme::Silence => "silence",
        Viseme::Bilabial => "bilabial",
        Viseme::Labiodental => "labiodental",
        Viseme::Dental => "dental",
        Viseme::Alveolar => "alveolar",
        Viseme::Velar => "velar",
        Viseme::Postalveolar => "postalveolar",
        Viseme::Sibilant => "sibilant",
        Viseme::Nasal => "nasal",
        Viseme::Rhotic => "rhotic",
        Viseme::OpenA => "open_a",
        Viseme::MidE => "mid_e",
        Viseme::CloseI => "close_i",
        Viseme::RoundO => "round_o",
        Viseme::RoundU => "round_u",
    }
}
