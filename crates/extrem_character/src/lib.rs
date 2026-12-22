//! Rigged, textured 3D characters built from a single front-view image.
//!
//! The pipeline is fully local and deterministic:
//!
//! 1. [`segment`] separates the character from a plain or transparent
//!    background.
//! 2. [`silhouette`] measures the body (heights of neck, shoulders, waist,
//!    hips, crotch, knees; widths; arm reach and thickness; feet).
//! 3. [`rig`] fits the engine's standard humanoid rig (`extrem.rig` format,
//!    72 joints: spine, neck, head and face, clavicles, arms with twist
//!    joints, three phalanges per finger, legs, feet and toes) with an
//!    anatomical limit, role and mirror for every joint.
//! 4. [`mesh`] builds the body from elliptical tubes around the bones and,
//!    by default, welds them through smoothly blended distance fields: one
//!    surface for trunk and limbs, a finer one for the head with its face
//!    (nose, brows, eye sockets, chin and jaw, ears) and one per hand. Skin weights are continuous across
//!    joints and part junctions; texture coordinates are projected on the
//!    image.
//! 5. [`gltf`] writes a binary glTF file with the skeleton, the skin and the
//!    source picture as base-colour texture.
//!
//! # Limits
//!
//! One front view carries no depth: body depths come from fixed width ratios
//! and the back of the character reuses the front colours. The input must show
//! the whole body standing upright and facing the camera on a uniform
//! background, ideally with arms away from the torso. Clothing that hides the
//! legs (long dresses, coats) falls back to average proportions. These limits
//! are the subject of later steps, see the crate's `ROADMAP.md`.

use extrem_animation::rig::RigError;
use std::fmt;

pub mod autoskin;
pub mod face;
pub mod gltf;
pub mod image;
pub mod mesh;
pub mod rig;
pub mod segment;
pub mod silhouette;
pub mod texture;
pub mod views;
mod weld;

pub use face::FaceShapes;
pub use image::RgbaImage;
pub use mesh::{MeshStyle, SkinnedMesh};
pub use rig::{CharacterRig, Side};
pub use segment::{Mask, SegmentOptions};
pub use silhouette::{BodyMeasurements, Keypoints, LimbKeypoints, LimbPoints};
pub use views::DepthProfile;

/// Errors from character generation and export.
#[derive(Debug, PartialEq)]
pub enum CharacterError {
    ImageSize { width: u32, height: u32 },
    ImageBufferLength { expected: usize, actual: usize },
    Png(String),
    NoForeground,
    SilhouetteTooSmall,
    InvalidOption(&'static str),
    Rig(RigError),
    MissingJoint(String),
    InvalidMesh,
    Export(String),
}

impl fmt::Display for CharacterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ImageSize { width, height } => write!(
                f,
                "image size {width}x{height} is empty or above {} pixels per side",
                RgbaImage::MAX_SIDE
            ),
            Self::ImageBufferLength { expected, actual } => {
                write!(f, "image buffer holds {actual} bytes, expected {expected}")
            }
            Self::Png(message) => write!(f, "PNG error: {message}"),
            Self::NoForeground => write!(f, "no character found in the image"),
            Self::SilhouetteTooSmall => write!(f, "the character is too small in the image"),
            Self::InvalidOption(message) => write!(f, "invalid option: {message}"),
            Self::Rig(error) => write!(f, "rig error: {error}"),
            Self::MissingJoint(name) => write!(f, "rig template lacks joint {name}"),
            Self::InvalidMesh => write!(f, "mesh buffers are inconsistent"),
            Self::Export(message) => write!(f, "export error: {message}"),
        }
    }
}

impl std::error::Error for CharacterError {}

/// Settings for [`character_from_image`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterOptions {
    /// Standing height of the generated character, in metres.
    pub height: f32,
    pub segment: SegmentOptions,
    /// Vertices around each body tube.
    pub radial_segments: usize,
    /// Separate tubes or one welded body surface.
    pub mesh_style: MeshStyle,
    /// Largest side of the embedded texture, in pixels.
    pub max_texture_side: u32,
    /// Joint positions known in the picture, overriding the estimates.
    pub keypoints: Option<Keypoints>,
    /// Build facial expression shapes (morph targets).
    pub expressions: bool,
}

impl Default for CharacterOptions {
    fn default() -> Self {
        Self {
            height: 1.75,
            segment: SegmentOptions::default(),
            radial_segments: 16,
            mesh_style: MeshStyle::default(),
            max_texture_side: 1024,
            keypoints: None,
            expressions: true,
        }
    }
}

/// A generated character, ready to animate or export.
#[derive(Clone, Debug)]
pub struct Character {
    pub measurements: BodyMeasurements,
    pub rig: CharacterRig,
    pub mesh: SkinnedMesh,
    pub texture: RgbaImage,
    /// Expression shapes, presets and joint drivers; empty when disabled.
    pub face: FaceShapes,
}

impl Character {
    /// Binary glTF bytes for this character.
    pub fn to_glb(&self, name: &str) -> Result<Vec<u8>, CharacterError> {
        gltf::export_glb(&self.rig, &self.mesh, &self.face, &self.texture, name)
    }

    /// The fitted rig in the `extrem.rig` exchange format, as JSON.
    pub fn rig_json(&self) -> Result<String, CharacterError> {
        serde_json::to_string_pretty(self.rig.definition())
            .map_err(|e| CharacterError::Export(e.to_string()))
    }
}

/// A side view of the character, standing upright.
#[derive(Clone, Copy, Debug)]
pub struct SideView<'a> {
    pub image: &'a RgbaImage,
    /// The character looks towards the right edge of the picture.
    pub faces_right: bool,
}

/// Pictures of one character: a front view, and optionally a side view (for
/// depth) and a back view (for the colours of the back).
#[derive(Clone, Copy, Debug)]
pub struct Views<'a> {
    pub front: &'a RgbaImage,
    pub side: Option<SideView<'a>>,
    pub back: Option<&'a RgbaImage>,
}

/// Build a rigged, textured character from a front-view picture.
pub fn character_from_image(
    image: &RgbaImage,
    options: &CharacterOptions,
) -> Result<Character, CharacterError> {
    character_from_views(
        &Views {
            front: image,
            side: None,
            back: None,
        },
        options,
    )
}

/// Build a rigged, textured character from one to three views.
pub fn character_from_views(
    views: &Views<'_>,
    options: &CharacterOptions,
) -> Result<Character, CharacterError> {
    let image = views.front;
    if let MeshStyle::Welded { cell, blend } = options.mesh_style {
        if !(0.002..=0.05).contains(&cell) || !(0.0..=0.05).contains(&blend) {
            return Err(CharacterError::InvalidOption(
                "welded cell must be in [0.002, 0.05] and blend in [0, 0.05] of the height",
            ));
        }
    }
    if !(3..=256).contains(&options.radial_segments) {
        return Err(CharacterError::InvalidOption(
            "radial_segments must be between 3 and 256",
        ));
    }
    let mask = segment::segment_foreground(image, &options.segment)?;
    let mut measurements = silhouette::measure_silhouette(&mask, options.height)?;
    if let Some(keypoints) = &options.keypoints {
        measurements.apply_keypoints(keypoints)?;
    }
    if let Some(side) = views.side {
        let side_mask = segment::segment_foreground(side.image, &options.segment)?;
        measurements.depth = Some(views::measure_side(
            &side_mask,
            options.height,
            side.faces_right,
        )?);
    }
    let rig = rig::build_rig(&measurements)?;
    let mut mesh = mesh::build_body_mesh(
        &measurements,
        &rig,
        options.radial_segments,
        options.mesh_style,
    );
    let texture = match views.back {
        None => texture::bleed_texture(image, &mask, options.max_texture_side),
        Some(back) => {
            let back_mask = segment::segment_foreground(back, &options.segment)?;
            let back_frame = silhouette::measure_silhouette(&back_mask, options.height)?.frame;
            views::project_front_and_back(&mut mesh, &measurements.frame, &back_frame);
            let front_tex = texture::bleed_texture(image, &mask, u32::MAX);
            let back_tex = texture::bleed_texture(back, &back_mask, u32::MAX);
            views::atlas(&front_tex, &back_tex)
                .downscaled(options.max_texture_side.saturating_mul(2))
        }
    };
    let face = if options.expressions {
        face::build_face_shapes(&measurements, &rig, &mesh)
    } else {
        FaceShapes::default()
    };
    Ok(Character {
        measurements,
        rig,
        mesh,
        texture,
        face,
    })
}
