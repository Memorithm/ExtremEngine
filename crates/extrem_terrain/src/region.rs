//! Square tiles of terrain data allocated on demand.

use serde::{Deserialize, Serialize};

use crate::TerrainError;
use crate::control::ControlWord;

/// Integer address of a region in the region grid (X and Z axes).
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
pub struct RegionCoord {
    pub x: i32,
    pub z: i32,
}

impl RegionCoord {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

/// Linear RGBA tint, stored as 8-bit sRGB-encoded channels. The alpha channel
/// carries a per-vertex roughness modifier where 127 means "unchanged".
pub type VertexColor = [u8; 4];

/// Neutral colour applied to freshly allocated vertices.
pub const DEFAULT_COLOR: VertexColor = [255, 255, 255, 127];

/// One square tile of `size * size` vertices.
///
/// The three maps are row-major with Z as the row axis: the vertex at local
/// `(x, z)` lives at index `z * size + x`. One map texel is one vertex.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Region {
    coord: RegionCoord,
    size: u32,
    heights: Vec<f32>,
    control: Vec<ControlWord>,
    color: Vec<VertexColor>,
}

impl Region {
    /// Allocates a flat region at height `0.0`.
    pub fn new(coord: RegionCoord, size: u32) -> Self {
        let count = (size as usize) * (size as usize);
        Self {
            coord,
            size,
            heights: vec![0.0; count],
            control: vec![ControlWord::default(); count],
            color: vec![DEFAULT_COLOR; count],
        }
    }

    /// Builds a region from existing maps, rejecting inconsistent or
    /// non-finite data.
    pub fn from_maps(
        coord: RegionCoord,
        size: u32,
        heights: Vec<f32>,
        control: Vec<ControlWord>,
        color: Vec<VertexColor>,
    ) -> Result<Self, TerrainError> {
        let region = Self {
            coord,
            size,
            heights,
            control,
            color,
        };
        region.validate(size)?;
        Ok(region)
    }

    /// Checks map sizes against the expected region size and rejects
    /// non-finite heights.
    pub fn validate(&self, expected_size: u32) -> Result<(), TerrainError> {
        if self.size != expected_size {
            return Err(TerrainError::RegionSizeMismatch {
                coord: self.coord,
                expected: expected_size,
                found: self.size,
            });
        }
        let count = (self.size as usize) * (self.size as usize);
        if self.heights.len() != count || self.control.len() != count || self.color.len() != count {
            return Err(TerrainError::MapLengthMismatch { coord: self.coord });
        }
        if self.heights.iter().any(|height| !height.is_finite()) {
            return Err(TerrainError::NonFiniteHeight { coord: self.coord });
        }
        Ok(())
    }

    pub fn coord(&self) -> RegionCoord {
        self.coord
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn control(&self) -> &[ControlWord] {
        &self.control
    }

    pub fn colors(&self) -> &[VertexColor] {
        &self.color
    }

    /// Lowest and highest stored heights.
    pub fn height_range(&self) -> (f32, f32) {
        self.heights
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &h| {
                (lo.min(h), hi.max(h))
            })
    }

    pub(crate) fn index(&self, x: u32, z: u32) -> usize {
        (z as usize) * (self.size as usize) + (x as usize)
    }

    pub fn height(&self, x: u32, z: u32) -> f32 {
        self.heights[self.index(x, z)]
    }

    pub fn control_at(&self, x: u32, z: u32) -> ControlWord {
        self.control[self.index(x, z)]
    }

    pub fn color_at(&self, x: u32, z: u32) -> VertexColor {
        self.color[self.index(x, z)]
    }

    pub(crate) fn set_height(&mut self, x: u32, z: u32, height: f32) {
        let index = self.index(x, z);
        self.heights[index] = height;
    }

    pub(crate) fn set_control(&mut self, x: u32, z: u32, control: ControlWord) {
        let index = self.index(x, z);
        self.control[index] = control;
    }

    pub(crate) fn set_color(&mut self, x: u32, z: u32, color: VertexColor) {
        let index = self.index(x, z);
        self.color[index] = color;
    }
}
