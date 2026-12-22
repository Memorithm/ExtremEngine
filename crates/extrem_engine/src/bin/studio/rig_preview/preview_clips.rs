//! Project-local rig-relative rotation clips; no external assets or runtime writes.
use crate::{Result, projects::plain_project_entry};
use extrem_animation::{AnimationClip, InterpolationMode, Keyframe, Track, rig::Rig};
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

pub(super) fn walk(rig: &Rig) -> Result<AnimationClip> {
    let mut tracks = Vec::new();
    for (name, sign) in [
        ("upper_arm.L", 1.),
        ("upper_arm.R", -1.),
        ("thigh.L", -1.),
        ("thigh.R", 1.),
    ] {
        if let Some(track) = angled_track(
            rig,
            name,
            Vec3::X,
            &[(0., 0.), (0.25, 0.3 * sign), (0.75, -0.3 * sign), (1., 0.)],
        ) {
            tracks.push(track);
        }
    }
    if tracks.is_empty() {
        return Err("Squelette non compatible avec l’exercice de marche".into());
    }
    Ok(AnimationClip::new("Marche", 1., vec![], tracks, vec![])?)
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
    Ok(Some(AnimationClip::new(
        "Salut",
        2.,
        vec![],
        vec![upper, lower],
        vec![],
    )?))
}
