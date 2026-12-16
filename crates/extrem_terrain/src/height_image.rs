//! Height images: import and export of grayscale heightmaps.
//!
//! Supported encodings need no image library:
//!
//! * binary PGM (`P5`), 8-bit or 16-bit big-endian samples, the format most
//!   terrain tools can write;
//! * raw little-endian 16-bit unsigned samples (`.r16`);
//! * raw little-endian 32-bit float samples (`.r32`), stored unchanged.
//!
//! Integer samples are normalized to `0..=1` and mapped onto a caller-given
//! height range on import. Export picks the range from the data and returns
//! it, so an exported image re-imports to the same heights within one
//! 16-bit step.

use crate::{Terrain, TerrainError};

/// Largest image accepted on import, in samples.
pub const MAX_HEIGHT_IMAGE_SAMPLES: usize = 16_384 * 16_384;

/// Decoded height samples, row-major (`y * width + x`); Z grows with `y`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightImage {
    pub width: u32,
    pub height: u32,
    /// Normalized `0..=1` for integer formats, world heights for float data.
    pub samples: Vec<f32>,
    /// Whether `samples` are normalized (integer source) or absolute.
    pub normalized: bool,
}

/// Errors raised while reading height images.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeightImageError {
    Malformed(&'static str),
    TooLarge,
    SizeMismatch { expected: usize, found: usize },
}

impl std::fmt::Display for HeightImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(what) => write!(f, "height image is malformed: {what}"),
            Self::TooLarge => write!(f, "height image exceeds {MAX_HEIGHT_IMAGE_SAMPLES} samples"),
            Self::SizeMismatch { expected, found } => {
                write!(f, "expected {expected} bytes of samples, found {found}")
            }
        }
    }
}

impl std::error::Error for HeightImageError {}

fn sample_count(width: u32, height: u32) -> Result<usize, HeightImageError> {
    if width == 0 || height == 0 {
        return Err(HeightImageError::Malformed("zero dimension"));
    }
    let count = (width as usize)
        .checked_mul(height as usize)
        .ok_or(HeightImageError::TooLarge)?;
    if count > MAX_HEIGHT_IMAGE_SAMPLES {
        return Err(HeightImageError::TooLarge);
    }
    Ok(count)
}

impl HeightImage {
    /// Reads a binary PGM (`P5`) image with 8-bit or 16-bit samples.
    pub fn from_pgm(bytes: &[u8]) -> Result<Self, HeightImageError> {
        let mut at = 0usize;
        let mut fields = [0u32; 3];
        if bytes.get(..2) != Some(b"P5") {
            return Err(HeightImageError::Malformed("missing P5 signature"));
        }
        at += 2;
        for field in &mut fields {
            // Skip whitespace and comments.
            loop {
                match bytes.get(at) {
                    Some(b) if b.is_ascii_whitespace() => at += 1,
                    Some(b'#') => {
                        while bytes.get(at).is_some_and(|b| *b != b'\n') {
                            at += 1;
                        }
                    }
                    Some(_) => break,
                    None => return Err(HeightImageError::Malformed("truncated header")),
                }
            }
            let start = at;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            let text = std::str::from_utf8(&bytes[start..at])
                .map_err(|_| HeightImageError::Malformed("header"))?;
            *field = text
                .parse()
                .map_err(|_| HeightImageError::Malformed("header number"))?;
        }
        // Exactly one whitespace byte separates the header from the data.
        if !bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            return Err(HeightImageError::Malformed("header terminator"));
        }
        at += 1;
        let [width, height, max] = fields;
        if max == 0 || max > 65_535 {
            return Err(HeightImageError::Malformed("maximum value"));
        }
        let count = sample_count(width, height)?;
        let wide = max > 255;
        let data = &bytes[at..];
        let expected = count * if wide { 2 } else { 1 };
        if data.len() != expected {
            return Err(HeightImageError::SizeMismatch {
                expected,
                found: data.len(),
            });
        }
        let max = max as f32;
        let samples = if wide {
            data.chunks_exact(2)
                .map(|pair| (f32::from(u16::from_be_bytes([pair[0], pair[1]])) / max).min(1.0))
                .collect()
        } else {
            data.iter()
                .map(|&value| (f32::from(value) / max).min(1.0))
                .collect()
        };
        Ok(Self {
            width,
            height,
            samples,
            normalized: true,
        })
    }

    /// Reads raw little-endian unsigned 16-bit samples.
    pub fn from_r16(bytes: &[u8], width: u32, height: u32) -> Result<Self, HeightImageError> {
        let count = sample_count(width, height)?;
        if bytes.len() != count * 2 {
            return Err(HeightImageError::SizeMismatch {
                expected: count * 2,
                found: bytes.len(),
            });
        }
        Ok(Self {
            width,
            height,
            samples: bytes
                .chunks_exact(2)
                .map(|pair| f32::from(u16::from_le_bytes([pair[0], pair[1]])) / 65_535.0)
                .collect(),
            normalized: true,
        })
    }

    /// Reads raw little-endian 32-bit float samples (absolute heights).
    pub fn from_r32(bytes: &[u8], width: u32, height: u32) -> Result<Self, HeightImageError> {
        let count = sample_count(width, height)?;
        if bytes.len() != count * 4 {
            return Err(HeightImageError::SizeMismatch {
                expected: count * 4,
                found: bytes.len(),
            });
        }
        let samples: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|q| f32::from_le_bytes([q[0], q[1], q[2], q[3]]))
            .collect();
        if samples.iter().any(|s| !s.is_finite()) {
            return Err(HeightImageError::Malformed("non-finite sample"));
        }
        Ok(Self {
            width,
            height,
            samples,
            normalized: false,
        })
    }
}

/// Heights exported from a terrain rectangle as 16-bit samples.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightExport {
    pub width: u32,
    pub height: u32,
    /// Height mapped to sample 0.
    pub min_height: f32,
    /// Height mapped to sample 65535.
    pub max_height: f32,
    /// Row-major samples; missing terrain is written as 0.
    pub samples: Vec<u16>,
}

impl HeightExport {
    /// Binary 16-bit PGM bytes.
    pub fn to_pgm(&self) -> Vec<u8> {
        let mut out = format!("P5\n{} {}\n65535\n", self.width, self.height).into_bytes();
        out.reserve(self.samples.len() * 2);
        for sample in &self.samples {
            out.extend_from_slice(&sample.to_be_bytes());
        }
        out
    }

    /// Raw little-endian 16-bit bytes.
    pub fn to_r16(&self) -> Vec<u8> {
        self.samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
}

impl Terrain {
    /// Writes an image's samples starting at global vertex `origin`,
    /// allocating regions as needed. Normalized samples are mapped linearly
    /// onto `min_height..=max_height`; absolute samples are offset by
    /// `min_height` and `max_height` is ignored.
    pub fn import_height_image(
        &mut self,
        origin: (i64, i64),
        image: &HeightImage,
        min_height: f32,
        max_height: f32,
    ) -> Result<(), TerrainError> {
        let (scale, offset) = if image.normalized {
            (max_height - min_height, min_height)
        } else {
            (1.0, min_height)
        };
        self.import_heights(
            origin,
            (image.width, image.height),
            &image.samples,
            scale,
            offset,
        )
    }

    /// Exports `columns x rows` vertex heights starting at global vertex
    /// `origin` as 16-bit samples spanning the data's own height range.
    pub fn export_heights(
        &self,
        origin: (i64, i64),
        columns: u32,
        rows: u32,
    ) -> Result<HeightExport, TerrainError> {
        let count = (columns as usize) * (rows as usize);
        if count == 0 || count > MAX_HEIGHT_IMAGE_SAMPLES {
            return Err(TerrainError::GeometryTooLarge);
        }
        let mut heights = Vec::with_capacity(count);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for z in 0..i64::from(rows) {
            for x in 0..i64::from(columns) {
                let h = self.vertex_height(origin.0 + x, origin.1 + z);
                if let Some(h) = h {
                    lo = lo.min(h);
                    hi = hi.max(h);
                }
                heights.push(h);
            }
        }
        if !lo.is_finite() {
            lo = 0.0;
            hi = 0.0;
        }
        let range = hi - lo;
        let samples = heights
            .into_iter()
            .map(|h| match h {
                Some(h) if range > 0.0 => (((h - lo) / range) * 65_535.0).round() as u16,
                _ => 0,
            })
            .collect();
        Ok(HeightExport {
            width: columns,
            height: rows,
            min_height: lo,
            max_height: hi,
            samples,
        })
    }
}
