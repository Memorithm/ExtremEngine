//! Packed per-vertex surface control word.
//!
//! Every terrain vertex carries one `u32` that describes how the surface is
//! textured and which gameplay flags apply to it. The layout, from the most
//! significant bit down, is:
//!
//! | Field              | Bits  | Range |
//! |--------------------|-------|-------|
//! | base texture id    | 31-27 | 0-31  |
//! | overlay texture id | 26-22 | 0-31  |
//! | overlay blend      | 21-14 | 0-255 |
//! | uv rotation step   | 13-10 | 0-15  |
//! | uv scale step      | 9-7   | 0-7   |
//! | reserved           | 6-3   |       |
//! | hole               | 2     | 0-1   |
//! | navigable          | 1     | 0-1   |
//! | automatic texturing| 0     | 0-1   |
//!
//! The same word is meant to be uploaded unchanged to the GPU, so the shader
//! side decodes it with the same shifts and masks.

use serde::{Deserialize, Serialize};

/// Highest texture layer index addressable by a control word.
pub const MAX_TEXTURE_ID: u8 = 31;

const BASE_SHIFT: u32 = 27;
const OVERLAY_SHIFT: u32 = 22;
const BLEND_SHIFT: u32 = 14;
const UV_ANGLE_SHIFT: u32 = 10;
const UV_SCALE_SHIFT: u32 = 7;
const HOLE_BIT: u32 = 1 << 2;
const NAVIGABLE_BIT: u32 = 1 << 1;
const AUTO_BIT: u32 = 1;

/// Packed per-vertex texturing and gameplay flags.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ControlWord(pub u32);

impl Default for ControlWord {
    /// Fresh terrain uses automatic texturing and is navigable.
    fn default() -> Self {
        Self(NAVIGABLE_BIT | AUTO_BIT)
    }
}

impl ControlWord {
    /// Builds a word from its decoded fields. Out-of-range values are masked.
    pub fn from_fields(fields: ControlFields) -> Self {
        let mut word = 0u32;
        word |= (u32::from(fields.base_texture) & 0x1F) << BASE_SHIFT;
        word |= (u32::from(fields.overlay_texture) & 0x1F) << OVERLAY_SHIFT;
        word |= u32::from(fields.blend) << BLEND_SHIFT;
        word |= (u32::from(fields.uv_angle) & 0xF) << UV_ANGLE_SHIFT;
        word |= (u32::from(fields.uv_scale) & 0x7) << UV_SCALE_SHIFT;
        if fields.hole {
            word |= HOLE_BIT;
        }
        if fields.navigable {
            word |= NAVIGABLE_BIT;
        }
        if fields.automatic {
            word |= AUTO_BIT;
        }
        Self(word)
    }

    /// Decodes every field of the word.
    pub fn fields(self) -> ControlFields {
        ControlFields {
            base_texture: self.base_texture(),
            overlay_texture: self.overlay_texture(),
            blend: self.blend(),
            uv_angle: self.uv_angle(),
            uv_scale: self.uv_scale(),
            hole: self.is_hole(),
            navigable: self.is_navigable(),
            automatic: self.is_automatic(),
        }
    }

    pub fn base_texture(self) -> u8 {
        ((self.0 >> BASE_SHIFT) & 0x1F) as u8
    }

    pub fn overlay_texture(self) -> u8 {
        ((self.0 >> OVERLAY_SHIFT) & 0x1F) as u8
    }

    /// Overlay weight: 0 shows only the base layer, 255 only the overlay.
    pub fn blend(self) -> u8 {
        ((self.0 >> BLEND_SHIFT) & 0xFF) as u8
    }

    pub fn uv_angle(self) -> u8 {
        ((self.0 >> UV_ANGLE_SHIFT) & 0xF) as u8
    }

    pub fn uv_scale(self) -> u8 {
        ((self.0 >> UV_SCALE_SHIFT) & 0x7) as u8
    }

    pub fn is_hole(self) -> bool {
        self.0 & HOLE_BIT != 0
    }

    pub fn is_navigable(self) -> bool {
        self.0 & NAVIGABLE_BIT != 0
    }

    pub fn is_automatic(self) -> bool {
        self.0 & AUTO_BIT != 0
    }

    #[must_use]
    pub fn with_base_texture(self, id: u8) -> Self {
        self.with_field(BASE_SHIFT, 0x1F, u32::from(id.min(MAX_TEXTURE_ID)))
    }

    #[must_use]
    pub fn with_overlay_texture(self, id: u8) -> Self {
        self.with_field(OVERLAY_SHIFT, 0x1F, u32::from(id.min(MAX_TEXTURE_ID)))
    }

    #[must_use]
    pub fn with_blend(self, blend: u8) -> Self {
        self.with_field(BLEND_SHIFT, 0xFF, u32::from(blend))
    }

    #[must_use]
    pub fn with_uv_angle(self, angle: u8) -> Self {
        self.with_field(UV_ANGLE_SHIFT, 0xF, u32::from(angle & 0xF))
    }

    #[must_use]
    pub fn with_uv_scale(self, scale: u8) -> Self {
        self.with_field(UV_SCALE_SHIFT, 0x7, u32::from(scale & 0x7))
    }

    #[must_use]
    pub fn with_hole(self, hole: bool) -> Self {
        self.with_flag(HOLE_BIT, hole)
    }

    #[must_use]
    pub fn with_navigable(self, navigable: bool) -> Self {
        self.with_flag(NAVIGABLE_BIT, navigable)
    }

    #[must_use]
    pub fn with_automatic(self, automatic: bool) -> Self {
        self.with_flag(AUTO_BIT, automatic)
    }

    fn with_field(self, shift: u32, mask: u32, value: u32) -> Self {
        Self((self.0 & !(mask << shift)) | ((value & mask) << shift))
    }

    fn with_flag(self, bit: u32, on: bool) -> Self {
        if on {
            Self(self.0 | bit)
        } else {
            Self(self.0 & !bit)
        }
    }
}

/// Decoded view of a [`ControlWord`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ControlFields {
    pub base_texture: u8,
    pub overlay_texture: u8,
    pub blend: u8,
    pub uv_angle: u8,
    pub uv_scale: u8,
    pub hole: bool,
    pub navigable: bool,
    pub automatic: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_round_trip_through_the_packed_word() {
        let fields = ControlFields {
            base_texture: 31,
            overlay_texture: 7,
            blend: 200,
            uv_angle: 15,
            uv_scale: 5,
            hole: true,
            navigable: false,
            automatic: true,
        };
        let word = ControlWord::from_fields(fields);
        assert_eq!(word.fields(), fields);
    }

    #[test]
    fn setters_do_not_disturb_neighbouring_fields() {
        let word = ControlWord::default()
            .with_base_texture(3)
            .with_overlay_texture(9)
            .with_blend(128)
            .with_hole(true);
        let word = word.with_blend(0).with_base_texture(200);
        assert_eq!(word.base_texture(), MAX_TEXTURE_ID);
        assert_eq!(word.overlay_texture(), 9);
        assert_eq!(word.blend(), 0);
        assert!(word.is_hole());
        assert!(word.is_navigable());
        assert!(word.is_automatic());
    }
}
