//! Compact binary encoding of terrain regions and whole terrains.
//!
//! The text document ([`crate::TerrainDocument`]) is convenient for tests
//! and small worlds; this format stores the same data in 12 bytes per vertex
//! (little-endian `f32` height, `u32` control word, RGBA8 colour) behind a
//! small header and a 64-bit checksum, and decodes fail-closed.
//!
//! Region blob layout:
//!
//! | Offset | Size        | Field                                  |
//! |--------|-------------|----------------------------------------|
//! | 0      | 4           | magic `XTRG`                           |
//! | 4      | 2           | format version (1)                     |
//! | 6      | 2           | reserved, zero                         |
//! | 8      | 4           | region size (vertices per side)        |
//! | 12     | 4 + 4       | region coordinate X, Z (`i32`)         |
//! | 20     | 4 * n       | heights (`f32`)                        |
//! |        | 4 * n       | control words (`u32`)                  |
//! |        | 4 * n       | colours (RGBA8)                        |
//! |        | 8           | FNV-1a 64 checksum of all prior bytes  |
//!
//! A terrain blob (`XTRT`) holds the version, the region size, the vertex
//! spacing, the region count and then each region blob prefixed by its
//! byte length, followed by a checksum of the whole file.

use crate::{ControlWord, MAX_REGIONS, Region, RegionCoord, Terrain, TerrainConfig, TerrainError};

const REGION_MAGIC: &[u8; 4] = b"XTRG";
const TERRAIN_MAGIC: &[u8; 4] = b"XTRT";
/// Version written by this build and the only one it reads.
pub const BINARY_VERSION: u16 = 1;
const REGION_HEADER: usize = 20;
const CHECKSUM: usize = 8;

/// Errors raised while decoding binary terrain data.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatError {
    Truncated,
    BadMagic,
    UnsupportedVersion(u16),
    ChecksumMismatch,
    TrailingBytes,
    Invalid(TerrainError),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => write!(f, "terrain data is truncated"),
            Self::BadMagic => write!(f, "data is not an ExtremEngine terrain blob"),
            Self::UnsupportedVersion(v) => write!(f, "terrain blob version {v} is not supported"),
            Self::ChecksumMismatch => write!(f, "terrain blob checksum does not match"),
            Self::TrailingBytes => write!(f, "terrain blob has trailing bytes"),
            Self::Invalid(error) => write!(f, "terrain blob is invalid: {error}"),
        }
    }
}

impl std::error::Error for FormatError {}

impl From<TerrainError> for FormatError {
    fn from(error: TerrainError) -> Self {
        Self::Invalid(error)
    }
}

/// FNV-1a 64-bit hash; detects corruption, not tampering.
fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self.at.checked_add(n).ok_or(FormatError::Truncated)?;
        let slice = self.bytes.get(self.at..end).ok_or(FormatError::Truncated)?;
        self.at = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u16(&mut self) -> Result<u16, FormatError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, FormatError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32, FormatError> {
        Ok(f32::from_le_bytes(self.array()?))
    }
}

/// Splits off and verifies the trailing checksum.
fn verified(bytes: &[u8]) -> Result<&[u8], FormatError> {
    if bytes.len() < CHECKSUM {
        return Err(FormatError::Truncated);
    }
    let (body, tail) = bytes.split_at(bytes.len() - CHECKSUM);
    let mut stored = [0u8; 8];
    stored.copy_from_slice(tail);
    if checksum(body) != u64::from_le_bytes(stored) {
        return Err(FormatError::ChecksumMismatch);
    }
    Ok(body)
}

impl Region {
    /// Encodes the region as a standalone binary blob.
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = self.heights().len();
        let mut out = Vec::with_capacity(REGION_HEADER + 12 * n + CHECKSUM);
        out.extend_from_slice(REGION_MAGIC);
        out.extend_from_slice(&BINARY_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.size().to_le_bytes());
        out.extend_from_slice(&self.coord().x.to_le_bytes());
        out.extend_from_slice(&self.coord().z.to_le_bytes());
        for height in self.heights() {
            out.extend_from_slice(&height.to_le_bytes());
        }
        for control in self.control() {
            out.extend_from_slice(&control.0.to_le_bytes());
        }
        for color in self.colors() {
            out.extend_from_slice(color);
        }
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Decodes a region blob, checking it against the expected region size.
    pub fn from_bytes(bytes: &[u8], expected_size: u32) -> Result<Self, FormatError> {
        let body = verified(bytes)?;
        let mut reader = Reader { bytes: body, at: 0 };
        if &reader.array::<4>()? != REGION_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = reader.u16()?;
        if version != BINARY_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let _reserved = reader.u16()?;
        let size = reader.u32()?;
        let coord = RegionCoord::new(reader.i32()?, reader.i32()?);
        if size != expected_size {
            return Err(TerrainError::RegionSizeMismatch {
                coord,
                expected: expected_size,
                found: size,
            }
            .into());
        }
        let n = (size as usize) * (size as usize);
        if body.len() != REGION_HEADER + 12 * n {
            return Err(if body.len() < REGION_HEADER + 12 * n {
                FormatError::Truncated
            } else {
                FormatError::TrailingBytes
            });
        }
        let mut heights = Vec::with_capacity(n);
        for _ in 0..n {
            heights.push(reader.f32()?);
        }
        let mut control = Vec::with_capacity(n);
        for _ in 0..n {
            control.push(ControlWord(reader.u32()?));
        }
        let mut colors = Vec::with_capacity(n);
        for _ in 0..n {
            colors.push(reader.array::<4>()?);
        }
        Ok(Region::from_maps(coord, size, heights, control, colors)?)
    }
}

impl Terrain {
    /// Encodes the whole terrain (configuration and every region).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(TERRAIN_MAGIC);
        out.extend_from_slice(&BINARY_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.config().region_size().to_le_bytes());
        out.extend_from_slice(&self.config().vertex_spacing().to_le_bytes());
        out.extend_from_slice(&(self.region_count() as u32).to_le_bytes());
        for region in self.regions() {
            let blob = region.to_bytes();
            out.extend_from_slice(&(blob.len() as u64).to_le_bytes());
            out.extend_from_slice(&blob);
        }
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Decodes a terrain blob, validating every region.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        let body = verified(bytes)?;
        let mut reader = Reader { bytes: body, at: 0 };
        if &reader.array::<4>()? != TERRAIN_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = reader.u16()?;
        if version != BINARY_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let _reserved = reader.u16()?;
        let config = TerrainConfig::new(reader.u32()?, reader.f32()?)?;
        let count = reader.u32()? as usize;
        if count > MAX_REGIONS {
            return Err(TerrainError::RegionLimitReached.into());
        }
        let mut terrain = Terrain::new(config);
        for _ in 0..count {
            let length = usize::try_from(u64::from_le_bytes(reader.array()?))
                .map_err(|_| FormatError::Truncated)?;
            let region = Region::from_bytes(reader.take(length)?, config.region_size())?;
            if terrain.has_region(region.coord()) {
                return Err(TerrainError::DuplicateRegion(region.coord()).into());
            }
            terrain.insert_region(region)?;
        }
        if reader.at != body.len() {
            return Err(FormatError::TrailingBytes);
        }
        Ok(terrain)
    }
}
