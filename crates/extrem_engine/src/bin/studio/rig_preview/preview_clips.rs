//! Project-local rig-relative rotation clips; no external assets or runtime writes.
use crate::{Result, projects::plain_project_entry};
use extrem_animation::ik::align;
use extrem_animation::{
    AnimationClip, InterpolationMode, JointId, Keyframe, LocalPose, ModelPose, Track, rig::Rig,
};
use extrem_math::{Quat, Vec3};
use serde::Deserialize;
use std::{collections::BTreeSet, io::Read, path::Path};

const MAX_BYTES: u64 = 128 * 1024;
const INVALID: &str = "Clip natif invalide ou incompatible avec ce squelette";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClipSlot {
    Walk,
    Wave,
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Command {
    Choose(ClipSlot),
    Seek(u8),
    Toggle,
    /// Index into the face close-up's expressions.
    Expression(u8),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipFile {
    version: u8,
    name: String,
    duration_seconds: f32,
    rotations: Vec<RotationFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RotationFile {
    joint: String,
    keys: Vec<RotationKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RotationKey {
    at: f32,
    delta_xyzw: [f32; 4],
}

fn decode(bytes: &[u8], rig: &Rig) -> Result<AnimationClip> {
    let source: ClipFile = serde_json::from_slice(bytes)?;
    if source.version != 1
        || !(0.1..=60.).contains(&source.duration_seconds)
        || source.name.trim().is_empty()
        || source.name.chars().count() > 35
        || source.name.chars().any(char::is_control)
        || !(1..=64).contains(&source.rotations.len())
    {
        return Err(INVALID.into());
    }
    let mut tracks = Vec::new();
    let mut seen = BTreeSet::new();
    for rotation in source.rotations {
        let joint = rig.joint(&rotation.joint).ok_or(INVALID)?;
        if !seen.insert(joint.0) || !(1..=64).contains(&rotation.keys.len()) {
            return Err(INVALID.into());
        }
        let bind = rig.skeleton().joints()[joint.0].bind_pose.rotation;
        let mut keyframes = Vec::with_capacity(rotation.keys.len());
        for key in rotation.keys {
            let [x, y, z, w] = key.delta_xyzw;
            let delta = Quat { x, y, z, w };
            if !delta.is_normalized(1.0e-3) {
                return Err(INVALID.into());
            }
            keyframes.push(Keyframe {
                time: key.at,
                value: (bind * delta).normalized(),
            });
        }
        tracks.push(Track {
            joint,
            interpolation: InterpolationMode::Slerp,
            keyframes,
        });
    }
    let clip = AnimationClip::new(source.name, source.duration_seconds, vec![], tracks, vec![])?;
    clip.validate_for_skeleton(rig.skeleton())?;
    Ok(clip)
}

pub(super) fn load(directory: &Path, rig: &Rig) -> Result<Option<AnimationClip>> {
    let path = directory.join("Personnage.clip.json");
    let metadata = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_file() || !plain_project_entry(&metadata) || metadata.len() > MAX_BYTES {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(INVALID.into());
    }
    Ok(Some(decode(&bytes, rig)?))
}

fn angled_track(rig: &Rig, name: &str, axis: Vec3, samples: &[(f32, f32)]) -> Option<Track<Quat>> {
    let joint = rig.joint(name)?;
    let bind = rig.skeleton().joints()[joint.0].bind_pose.rotation;
    Some(Track {
        joint,
        interpolation: InterpolationMode::Slerp,
        keyframes: samples
            .iter()
            .map(|&(time, angle)| Keyframe {
                time,
                value: bind * Quat::from_axis_angle(axis, angle),
            })
            .collect(),
    })
}

/// Direction of a hanging left upper arm in the character's frame (+X to the left,
/// +Z forward): along the body, slightly out and forward.
const HANGING: Vec3 = Vec3::new(0.13, -1., 0.04);
/// Forward and back swing of the arms during the walk, in radians.
const ARM_SWING: f32 = 0.35;

/// An upper arm brought down along the body.
struct Arm {
    joint: JointId,
    /// World rotation of its parent in the bind pose.
    parent: Quat,
    /// World rotation of the arm once lowered.
    lowered: Quat,
    /// +1 on the left, -1 on the right.
    side: f32,
}

impl Arm {
    /// Local rotation giving the arm the world rotation `turn * lowered`.
    fn local(&self, turn: Quat) -> Quat {
        (self.parent.inverse() * turn * self.lowered).normalized()
    }
}

/// Upper arms of the rig turned to hang along the body; a picture with the arms
/// held out gives a bind pose with the arms out.
fn arms(rig: &Rig) -> Vec<Arm> {
    let skeleton = rig.skeleton();
    let Ok(model) = ModelPose::from_local_pose(&LocalPose::from_bind_pose(skeleton), skeleton)
    else {
        return Vec::new();
    };
    let mut arms = Vec::new();
    for (side, s) in [("L", 1.), ("R", -1.)] {
        let (Some(joint), Some(elbow)) = (
            rig.joint(&format!("upper_arm.{side}")),
            rig.joint(&format!("forearm.{side}")),
        ) else {
            continue;
        };
        let Some(parent) = skeleton.joints()[joint.0].parent else {
            continue;
        };
        let world = model.transforms[joint.0].rotation;
        let along = model.transforms[elbow.0].translation - model.transforms[joint.0].translation;
        let Ok(delta) = align(along, Vec3::new(HANGING.x * s, HANGING.y, HANGING.z)) else {
            continue;
        };
        arms.push(Arm {
            joint,
            parent: model.transforms[parent.0].rotation,
            lowered: (delta * world).normalized(),
            side: s,
        });
    }
    arms
}

/// Natural standing pose: the bind pose with the arms along the body.
pub(super) fn rest(rig: &Rig) -> LocalPose {
    let mut pose = LocalPose::from_bind_pose(rig.skeleton());
    for arm in arms(rig) {
        pose.transforms[arm.joint.0].rotation = arm.local(Quat::IDENTITY);
    }
    pose
}

fn arm_track(arm: &Arm, samples: &[(f32, f32)]) -> Track<Quat> {
    Track {
        joint: arm.joint,
        interpolation: InterpolationMode::Slerp,
        keyframes: samples
            .iter()
            .map(|&(time, angle)| Keyframe {
                time,
                value: arm.local(Quat::from_axis_angle(Vec3::X, angle)),
            })
            .collect(),
    }
}

pub(super) fn walk(rig: &Rig) -> Result<AnimationClip> {
    let mut tracks = Vec::new();
    for (name, sign) in [("thigh.L", -1.), ("thigh.R", 1.)] {
        if let Some(track) = angled_track(
            rig,
            name,
            Vec3::X,
            &[(0., 0.), (0.25, 0.3 * sign), (0.75, -0.3 * sign), (1., 0.)],
        ) {
            tracks.push(track);
        }
    }
    // Each arm swings back while the leg on its side steps forward. A positive turn
    // around +X takes a hanging arm backwards.
    let forward = left_leg_forward(rig, &tracks).unwrap_or(1.);
    for arm in arms(rig) {
        let back = ARM_SWING * forward * arm.side;
        tracks.push(arm_track(
            &arm,
            &[(0., 0.), (0.25, back), (0.75, -back), (1., 0.)],
        ));
    }
    if tracks.is_empty() {
        return Err("Squelette non compatible avec l’exercice de marche".into());
    }
    Ok(AnimationClip::new("Marche", 1., vec![], tracks, vec![])?)
}

/// +1 when the left knee is ahead of the hip a quarter into the leg tracks, -1 when
/// behind.
fn left_leg_forward(rig: &Rig, legs: &[Track<Quat>]) -> Option<f32> {
    let thigh = rig.joint("thigh.L")?;
    let knee = rig.joint("shin.L")?;
    let clip = AnimationClip::new("", 1., vec![], legs.to_vec(), vec![]).ok()?;
    let pose = extrem_animation::sample_clip(&clip, rig.skeleton(), 0.25, false).ok()?;
    let model = ModelPose::from_local_pose(&pose, rig.skeleton()).ok()?;
    let ahead = model.transforms[knee.0].translation.z - model.transforms[thigh.0].translation.z;
    Some(if ahead >= 0. { 1. } else { -1. })
}

pub(super) fn wave(rig: &Rig) -> Result<Option<AnimationClip>> {
    let Some(upper) = angled_track(
        rig,
        "upper_arm.R",
        Vec3::Z,
        &[(0., 0.), (0.4, -0.8), (1.6, -0.8), (2., 0.)],
    ) else {
        return Ok(None);
    };
    let Some(lower) = angled_track(
        rig,
        "forearm.R",
        Vec3::Y,
        &[
            (0., 0.),
            (0.4, 0.8),
            (0.7, 0.3),
            (1., 0.8),
            (1.3, 0.3),
            (1.6, 0.8),
            (2., 0.),
        ],
    ) else {
        return Ok(None);
    };
    let mut tracks = vec![upper, lower];
    // The other arm rests along the body.
    tracks.extend(
        arms(rig)
            .iter()
            .filter(|arm| arm.side > 0.)
            .map(|arm| arm_track(arm, &[(0., 0.), (2., 0.)])),
    );
    Ok(Some(AnimationClip::new(
        "Salut",
        2.,
        vec![],
        tracks,
        vec![],
    )?))
}
