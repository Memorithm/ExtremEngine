//! Linear radiance images, display encoding and portable file formats.
use std::fmt;
use std::io::{self, Read, Write};

/// Linear scene-referred RGB radiance, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
}

/// Display-referred 8-bit sRGB, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
}

#[derive(Debug)]
pub enum ImageError {
    Io(io::Error),
    Format(&'static str),
    Size,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "image I/O: {e}"),
            Self::Format(m) => write!(f, "image format: {m}"),
            Self::Size => write!(f, "image sizes differ or are out of bounds"),
        }
    }
}

impl std::error::Error for ImageError {}

impl From<io::Error> for ImageError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// sRGB transfer function, linear [0, 1] to encoded [0, 1].
pub fn srgb_encode(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Inverse sRGB transfer function.
pub fn srgb_decode(encoded: f32) -> f32 {
    let c = encoded.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

impl LinearImage {
    /// Display transform of the reference: exposure, clip, sRGB encoding.
    /// Deliberately neutral, so tone-mapping choices of the real-time path
    /// show up as measured differences rather than being copied.
    pub fn to_display(&self, exposure: f32) -> DisplayImage {
        DisplayImage {
            width: self.width,
            height: self.height,
            pixels: self
                .pixels
                .iter()
                .map(|p| p.map(|c| (srgb_encode(c * exposure) * 255.0 + 0.5) as u8))
                .collect(),
        }
    }

    pub fn mean(&self) -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        for p in &self.pixels {
            for c in 0..3 {
                sum[c] += f64::from(p[c]);
            }
        }
        sum.map(|s| (s / self.pixels.len().max(1) as f64) as f32)
    }

    /// Portable float map (little-endian, rows bottom to top as the format requires).
    pub fn write_pfm(&self, mut out: impl Write) -> Result<(), ImageError> {
        write!(out, "PF\n{} {}\n-1.0\n", self.width, self.height)?;
        let mut bytes = Vec::with_capacity(self.pixels.len() * 12);
        for row in self.pixels.chunks_exact(self.width as usize).rev() {
            for p in row {
                for c in p {
                    bytes.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        out.write_all(&bytes)?;
        Ok(())
    }
}

impl DisplayImage {
    /// Drops alpha from tightly packed RGBA8 rows.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, ImageError> {
        if rgba.len() != width as usize * height as usize * 4 {
            return Err(ImageError::Size);
        }
        Ok(Self {
            width,
            height,
            pixels: rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect(),
        })
    }

    /// Binary portable pixmap.
    pub fn write_ppm(&self, mut out: impl Write) -> Result<(), ImageError> {
        write!(out, "P6\n{} {}\n255\n", self.width, self.height)?;
        out.write_all(&self.pixels.concat())?;
        Ok(())
    }

    /// Reads a binary portable pixmap with an 8-bit maximum value. Bounded and fail-closed.
    pub fn read_ppm(input: impl Read) -> Result<Self, ImageError> {
        let mut data = Vec::new();
        input.take(64 << 20).read_to_end(&mut data)?;
        let mut fields = Vec::new();
        let mut i = 0;
        while fields.len() < 4 {
            while i < data.len() && (data[i].is_ascii_whitespace() || data[i] == b'#') {
                if data[i] == b'#' {
                    while i < data.len() && data[i] != b'\n' {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            let start = i;
            while i < data.len() && !data[i].is_ascii_whitespace() {
                i += 1;
            }
            if start == i {
                return Err(ImageError::Format("truncated header"));
            }
            fields.push(&data[start..i]);
        }
        if fields[0] != b"P6" || fields[3] != b"255" {
            return Err(ImageError::Format("expected 8-bit binary pixmap"));
        }
        let parse = |f: &[u8]| -> Result<u32, ImageError> {
            std::str::from_utf8(f)
                .ok()
                .and_then(|s| s.parse().ok())
                .filter(|v| (1..=16384).contains(v))
                .ok_or(ImageError::Format("bad dimension"))
        };
        let width = parse(fields[1])?;
        let height = parse(fields[2])?;
        let body = data
            .get(i + 1..)
            .ok_or(ImageError::Format("missing body"))?;
        let expected = width as usize * height as usize * 3;
        if body.len() != expected {
            return Err(ImageError::Size);
        }
        Ok(Self {
            width,
            height,
            pixels: body.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect(),
        })
    }
}
