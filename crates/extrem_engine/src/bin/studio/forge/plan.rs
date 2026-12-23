//! Description of an object to model. A model proposes it, this module bounds
//! it: every number, name and count is checked before a modelling process
//! starts, and the messages say what to change so that a model can retry.
use super::super::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_MATERIALS: usize = 8;
const MAX_PARTS: usize = 64;
const MAX_CUTS: usize = 8;
const MAX_COPIES: usize = 32;
const MAX_PIECES: usize = 256;
const MAX_ANIMATIONS: usize = 8;
const MAX_TRACKS: usize = 32;
const MAX_KEYS: usize = 64;
const MAX_SAMPLES: f32 = 20_000.;
const REACH: f32 = 20.;
const SMALLEST: f32 = 0.002;
/// Name of the node that carries the parts that never move.
pub(super) const ROOT: &str = "objet";

type V3 = [f32; 3];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Pattern {
    #[default]
    Plain,
    Wood,
    Planks,
    Stone,
    Bricks,
    Metal,
    Rust,
    Fabric,
    Marble,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialInput {
    name: String,
    #[serde(default)]
    pattern: Pattern,
    color: String,
    color2: Option<String>,
    #[serde(default = "half")]
    roughness: f32,
    #[serde(default)]
    metallic: f32,
    #[serde(default)]
    emission: f32,
    #[serde(default)]
    transmission: f32,
    #[serde(default = "one")]
    scale: f32,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Material {
    name: String,
    pattern: Pattern,
    color: V3,
    color2: V3,
    roughness: f32,
    metallic: f32,
    emission: f32,
    transmission: f32,
    scale: f32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Shape {
    Box {
        size: V3,
    },
    Cylinder {
        radius: f32,
        radius_top: Option<f32>,
        height: f32,
        #[serde(default = "segments")]
        segments: u32,
    },
    Sphere {
        size: V3,
        #[serde(default = "segments")]
        segments: u32,
    },
    Torus {
        radius: f32,
        tube: f32,
        #[serde(default = "segments")]
        segments: u32,
    },
    Extrude {
        outline: Vec<[f32; 2]>,
        depth: f32,
    },
    Lathe {
        profile: Vec<[f32; 2]>,
        #[serde(default = "segments")]
        segments: u32,
    },
    Tube {
        path: Vec<V3>,
        radius: f32,
        #[serde(default = "tube_segments")]
        segments: u32,
        #[serde(default)]
        smooth: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    shape: Shape,
    #[serde(default)]
    position: V3,
    #[serde(default)]
    rotation: V3,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Array {
    count: usize,
    #[serde(default)]
    step: V3,
    #[serde(default)]
    turn: V3,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Part {
    name: String,
    parent: Option<String>,
    shape: Shape,
    material: String,
    #[serde(default)]
    position: V3,
    #[serde(default)]
    rotation: V3,
    #[serde(default)]
    offset: V3,
    #[serde(default)]
    bevel: f32,
    #[serde(default)]
    cuts: Vec<Cut>,
    array: Option<Array>,
    mirror: Option<Axis>,
    #[serde(default = "yes")]
    solid: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Rotation,
    Position,
    Scale,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Easing {
    #[default]
    Smooth,
    Linear,
}

/// Degrees for a rotation, a vector for the other channels.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum KeyValue {
    Angle(f32),
    Vector(V3),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Key {
    t: f32,
    value: KeyValue,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MotionTrack {
    part: String,
    channel: Channel,
    axis: Option<V3>,
    #[serde(default)]
    easing: Easing,
    keys: Vec<Key>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Animation {
    name: String,
    duration: f32,
    tracks: Vec<MotionTrack>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Trigger {
    #[default]
    Manual,
    Loop,
    Proximity,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Behavior {
    #[serde(default)]
    trigger: Trigger,
    animation: Option<String>,
    distance: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
    materials: Vec<MaterialInput>,
    parts: Vec<Part>,
    #[serde(default)]
    animations: Vec<Animation>,
    #[serde(default)]
    behavior: Behavior,
}

/// A plan that passed every check, ready for the modelling script.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Plan {
    pub name: String,
    materials: Vec<Material>,
    parts: Vec<Part>,
    animations: Vec<Animation>,
    behavior: Behavior,
}

fn half() -> f32 {
    0.5
}
fn one() -> f32 {
    1.
}
fn yes() -> bool {
    true
}
fn segments() -> u32 {
    24
}
fn tube_segments() -> u32 {
    10
}

fn within(label: &str, value: f32, low: f32, high: f32) -> Result<()> {
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!("{label} : {value} est hors de l’intervalle [{low} ; {high}]").into())
    }
}

fn all_within(label: &str, values: &[f32], low: f32, high: f32) -> Result<()> {
    values.iter().try_for_each(|&v| within(label, v, low, high))
}

fn count(label: &str, value: usize, low: usize, high: usize) -> Result<()> {
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!("{label} : {value} éléments, il en faut de {low} à {high}").into())
    }
}

fn identifier(label: &str, name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 32
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "{label} « {} » : 1 à 32 caractères parmi a-z, 0-9, _ et -, sans accent",
            name.chars().take(40).collect::<String>()
        )
        .into());
    }
    Ok(())
}

fn color(label: &str, text: &str) -> Result<V3> {
    let digits = text
        .strip_prefix('#')
        .filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| format!("{label} : couleur attendue sous la forme #rrggbb"))?;
    let value = u32::from_str_radix(digits, 16)?;
    Ok([16, 8, 0].map(|shift| ((value >> shift) & 255) as f32 / 255.))
}

impl Shape {
    fn check(&self, label: &str) -> Result<()> {
        let length = |name: &str, v: f32| within(&format!("{label}, {name}"), v, SMALLEST, REACH);
        let turns = |n: u32| count(&format!("{label}, segments"), n as usize, 3, 64);
        match self {
            Self::Box { size } => size.iter().try_for_each(|&v| length("size", v)),
            Self::Cylinder {
                radius,
                radius_top,
                height,
                segments,
            } => {
                turns(*segments)?;
                length("radius", *radius)?;
                length("height", *height)?;
                within(
                    &format!("{label}, radius_top"),
                    radius_top.unwrap_or(*radius),
                    0.,
                    REACH,
                )
            }
            Self::Sphere { size, segments } => {
                turns(*segments)?;
                size.iter().try_for_each(|&v| length("size", v))
            }
            Self::Torus {
                radius,
                tube,
                segments,
            } => {
                turns(*segments)?;
                length("radius", *radius)?;
                length("tube", *tube)?;
                if tube >= radius {
                    return Err(format!("{label} : tube doit être inférieur à radius").into());
                }
                Ok(())
            }
            Self::Extrude { outline, depth } => {
                count(&format!("{label}, outline"), outline.len(), 3, 64)?;
                all_within(
                    &format!("{label}, outline"),
                    outline.as_flattened(),
                    -REACH,
                    REACH,
                )?;
                simple(label, outline)?;
                length("depth", *depth)
            }
            Self::Lathe { profile, segments } => {
                turns(*segments)?;
                count(&format!("{label}, profile"), profile.len(), 2, 32)?;
                for [r, y] in profile {
                    within(&format!("{label}, rayon du profil"), *r, 0., REACH)?;
                    within(&format!("{label}, hauteur du profil"), *y, -REACH, REACH)?;
                }
                if profile.iter().all(|p| p[0] < SMALLEST) {
                    return Err(format!("{label} : le profil n’a aucun rayon").into());
                }
                if profile.windows(2).any(|p| near(&p[0], &p[1])) {
                    return Err(format!("{label} : deux points du profil se confondent").into());
                }
                Ok(())
            }
            Self::Tube {
                path,
                radius,
                segments,
                ..
            } => {
                turns(*segments)?;
                length("radius", *radius)?;
                count(&format!("{label}, path"), path.len(), 2, 32)?;
                all_within(
                    &format!("{label}, path"),
                    path.as_flattened(),
                    -REACH,
                    REACH,
                )?;
                if path.windows(2).any(|p| near(&p[0], &p[1])) {
                    return Err(format!("{label} : deux points du chemin se confondent").into());
                }
                Ok(())
            }
        }
    }
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() < 1e-8
}

/// Refuses an outline whose edges cross or touch.
fn simple(label: &str, outline: &[[f32; 2]]) -> Result<()> {
    let n = outline.len();
    let side = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if area.abs() < 1e-6 {
        return Err(format!("{label} : le contour n’a pas de surface").into());
    }
    for i in 0..n {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        if near(&a, &b) {
            return Err(format!("{label} : deux points du contour se confondent").into());
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (c, d) = (outline[j], outline[(j + 1) % n]);
            if side(a, b, c) * side(a, b, d) <= 0. && side(c, d, a) * side(c, d, b) <= 0. {
                return Err(format!("{label} : le contour se croise").into());
            }
        }
    }
    Ok(())
}

impl MaterialInput {
    fn check(self) -> Result<Material> {
        identifier("Matériau", &self.name)?;
        let label = format!("Matériau {}", self.name);
        within(&format!("{label}, roughness"), self.roughness, 0., 1.)?;
        within(&format!("{label}, metallic"), self.metallic, 0., 1.)?;
        within(&format!("{label}, emission"), self.emission, 0., 20.)?;
        within(&format!("{label}, transmission"), self.transmission, 0., 1.)?;
        within(&format!("{label}, scale"), self.scale, 0.05, 10.)?;
        let first = color(&label, &self.color)?;
        let second = match &self.color2 {
            Some(text) => color(&label, text)?,
            None => first.map(|v| v * 0.6),
        };
        Ok(Material {
            name: self.name,
            pattern: self.pattern,
            color: first,
            color2: second,
            roughness: self.roughness,
            metallic: self.metallic,
            emission: self.emission,
            transmission: self.transmission,
            scale: self.scale,
        })
    }
}

impl Part {
    /// Checks one part and returns how many pieces it makes.
    fn check(&mut self, materials: &BTreeSet<&str>) -> Result<usize> {
        let label = format!("Pièce {}", self.name);
        self.shape.check(&label)?;
        if let Shape::Cylinder {
            radius, radius_top, ..
        } = &mut self.shape
        {
            radius_top.get_or_insert(*radius);
        }
        if !materials.contains(self.material.as_str()) {
            return Err(format!("{label} : le matériau « {} » est absent", self.material).into());
        }
        all_within(&format!("{label}, position"), &self.position, -REACH, REACH)?;
        all_within(&format!("{label}, offset"), &self.offset, -REACH, REACH)?;
        all_within(&format!("{label}, rotation"), &self.rotation, -360., 360.)?;
        within(&format!("{label}, bevel"), self.bevel, 0., 1.)?;
        count(&format!("{label}, cuts"), self.cuts.len(), 0, MAX_CUTS)?;
        for cut in &mut self.cuts {
            let label = format!("{label}, coupe");
            cut.shape.check(&label)?;
            if let Shape::Cylinder {
                radius, radius_top, ..
            } = &mut cut.shape
            {
                radius_top.get_or_insert(*radius);
            }
            all_within(&label, &cut.position, -REACH, REACH)?;
            all_within(&label, &cut.rotation, -360., 360.)?;
        }
        let mut pieces = 1;
        if let Some(array) = &self.array {
            count(&format!("{label}, array.count"), array.count, 2, MAX_COPIES)?;
            all_within(&format!("{label}, array.step"), &array.step, -REACH, REACH)?;
            all_within(&format!("{label}, array.turn"), &array.turn, -360., 360.)?;
            if array.step == [0.; 3] && array.turn == [0.; 3] {
                return Err(format!("{label} : array demande un step ou un turn").into());
            }
            pieces = array.count;
        }
        Ok(pieces * if self.mirror.is_some() { 2 } else { 1 })
    }
}

impl MotionTrack {
    fn check(&mut self, label: &str, duration: f32) -> Result<()> {
        let label = format!("{label}, piste {}", self.part);
        count(&format!("{label}, keys"), self.keys.len(), 2, MAX_KEYS)?;
        match (self.channel, self.axis) {
            (Channel::Rotation, Some(axis)) => {
                all_within(&format!("{label}, axis"), &axis, -1., 1.)?;
                if near(&axis, &[0.; 3]) {
                    return Err(format!("{label} : axis est nul").into());
                }
            }
            (Channel::Rotation, None) => {
                return Err(format!("{label} : une rotation demande un axis [x, y, z]").into());
            }
            (_, Some(_)) => {
                return Err(format!("{label} : axis ne sert qu’aux rotations").into());
            }
            _ => (),
        }
        if self.keys[0].t != 0. {
            return Err(format!("{label} : la première clé doit être à t = 0").into());
        }
        if self.keys.windows(2).any(|k| k[1].t - k[0].t < 0.01) {
            return Err(format!("{label} : les clés doivent être espacées de 0,01 s").into());
        }
        for key in &self.keys {
            within(&format!("{label}, t"), key.t, 0., duration)?;
            match (self.channel, key.value) {
                (Channel::Rotation, KeyValue::Angle(a)) => {
                    within(&format!("{label}, angle"), a, -7200., 7200.)?;
                }
                (Channel::Position, KeyValue::Vector(v)) => {
                    all_within(&format!("{label}, déplacement"), &v, -REACH, REACH)?;
                }
                (Channel::Scale, KeyValue::Vector(v)) => {
                    all_within(&format!("{label}, facteur"), &v, 0.01, 10.)?;
                }
                (Channel::Rotation, _) => {
                    return Err(format!("{label} : value est un angle en degrés").into());
                }
                _ => return Err(format!("{label} : value est un vecteur [x, y, z]").into()),
            }
        }
        Ok(())
    }
}

impl Plan {
    pub fn read(raw: serde_json::Value) -> Result<Self> {
        let input: Input = serde_json::from_value(raw).map_err(|e| format!("Plan : {e}"))?;
        count("materials", input.materials.len(), 1, MAX_MATERIALS)?;
        count("parts", input.parts.len(), 1, MAX_PARTS)?;
        count("animations", input.animations.len(), 0, MAX_ANIMATIONS)?;
        let materials = input
            .materials
            .into_iter()
            .map(MaterialInput::check)
            .collect::<Result<Vec<_>>>()?;
        let names: BTreeSet<&str> = materials.iter().map(|m| m.name.as_str()).collect();
        if names.len() != materials.len() {
            return Err("Deux matériaux portent le même nom".into());
        }
        let mut parts = input.parts;
        let mut pieces = 0;
        let mut known = BTreeSet::new();
        for part in &mut parts {
            identifier("Pièce", &part.name)?;
            if part.name == ROOT {
                return Err(format!("Le nom de pièce « {ROOT} » est réservé").into());
            }
            if part.parent.as_ref().is_some_and(|p| !known.contains(p)) {
                return Err(format!(
                    "Pièce {} : son parent doit être déclaré avant elle",
                    part.name
                )
                .into());
            }
            pieces += part.check(&names)?;
            if !known.insert(part.name.clone()) {
                return Err(format!("Deux pièces s’appellent « {} »", part.name).into());
            }
        }
        count("Pièces après répétition", pieces, 1, MAX_PIECES)?;

        let mut animations = input.animations;
        let mut samples = 0.;
        let mut clips = BTreeMap::new();
        for animation in &mut animations {
            identifier("Animation", &animation.name)?;
            let label = format!("Animation {}", animation.name);
            within(&format!("{label}, duration"), animation.duration, 0.05, 60.)?;
            count(
                &format!("{label}, tracks"),
                animation.tracks.len(),
                1,
                MAX_TRACKS,
            )?;
            let mut driven = BTreeSet::new();
            for track in &mut animation.tracks {
                if !known.contains(&track.part) {
                    return Err(format!("{label} : la pièce « {} » est absente", track.part).into());
                }
                if !driven.insert((track.part.clone(), track.channel)) {
                    return Err(format!(
                        "{label} : deux pistes animent la même propriété de {}",
                        track.part
                    )
                    .into());
                }
                track.check(&label, animation.duration)?;
                samples += animation.duration * 30.;
            }
            if clips.insert(animation.name.clone(), ()).is_some() {
                return Err(format!("Deux animations s’appellent « {} »", animation.name).into());
            }
        }
        if samples > MAX_SAMPLES {
            return Err("Animations trop longues au total, réduisez durées ou pistes".into());
        }

        let mut behavior = input.behavior;
        match (&behavior.trigger, &behavior.animation) {
            (Trigger::Manual, None) => (),
            (_, Some(name)) if clips.contains_key(name) => (),
            (_, Some(name)) => {
                return Err(format!("behavior : l’animation « {name} » est absente").into());
            }
            (_, None) => return Err("behavior : ce trigger demande une animation".into()),
        }
        if behavior.trigger == Trigger::Proximity {
            let distance = *behavior.distance.get_or_insert(2.);
            within("behavior, distance", distance, 0.3, 20.)?;
        } else if behavior.distance.is_some() {
            return Err("behavior : distance ne sert qu’au trigger proximity".into());
        }
        let name = input.name.trim().to_owned();
        if file_stem(&name).is_empty() || name.chars().count() > 40 {
            return Err("name : 1 à 40 caractères, dont au moins une lettre ou un chiffre".into());
        }
        Ok(Self {
            name,
            materials,
            parts,
            animations,
            behavior,
        })
    }

    pub fn clips(&self) -> impl Iterator<Item = (&str, f32)> {
        self.animations
            .iter()
            .map(|a| (a.name.as_str(), a.duration))
    }

    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "materials": self.materials.len(),
            "parts": self.parts.iter().map(|p| &p.name).collect::<Vec<_>>(),
            "animations": self.clips().map(|(name, duration)| {
                serde_json::json!({"name": name, "duration": duration})
            }).collect::<Vec<_>>(),
            "behavior": self.behavior,
        })
    }
}

/// ASCII file name accepted by the asset catalogue.
pub(super) fn file_stem(name: &str) -> String {
    let mut stem = String::new();
    for c in name.chars() {
        let mapped = match c {
            'à' | 'â' | 'ä' | 'À' | 'Â' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'e',
            'î' | 'ï' | 'Î' => 'i',
            'ô' | 'ö' | 'Ô' => 'o',
            'ù' | 'û' | 'ü' | 'Ù' => 'u',
            'ç' | 'Ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if mapped != '-' || !(stem.is_empty() || stem.ends_with('-')) {
            stem.push(mapped);
        }
    }
    stem.truncate(36);
    stem.trim_end_matches('-').to_owned()
}
