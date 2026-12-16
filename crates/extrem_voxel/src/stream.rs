//! Block persistence.
//!
//! The binary block format is little-endian:
//!
//! ```text
//! magic "EXVB" | version u16 = 1 | size u32 × 3
//! type channel | sdf channel
//! channel = tag u8 (0 uniform, 1 runs) then
//!   uniform: value
//!   runs:    run count u32, then (length u32, value) per run
//! ```
//!
//! `u16` types and `f32` distances are stored by value. Decoding checks every length,
//! rejects non-finite distances, trailing bytes and runs that do not cover the buffer
//! exactly, so malformed input never yields a partially filled block.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use crate::buffer::{Store, VoxelBuffer};
use crate::{BlockPos, VoxelError};

const MAGIC: &[u8; 4] = b"EXVB";
const VERSION: u16 = 1;

/// Storage for edited blocks. Implementations decide where bytes live.
pub trait VoxelStream: Send {
    /// Loads a saved block of a level of detail, or `Ok(None)` when there is none.
    fn load_block(&mut self, lod: u8, block: BlockPos) -> Result<Option<VoxelBuffer>, VoxelError>;
    /// Saves a block of a level of detail, replacing any previous version.
    fn save_block(
        &mut self,
        lod: u8,
        block: BlockPos,
        voxels: &VoxelBuffer,
    ) -> Result<(), VoxelError>;
}

/// In-memory stream holding encoded blocks. Useful for tests, editors and sessions
/// that persist elsewhere.
#[derive(Clone, Debug, Default)]
pub struct MemoryStream {
    blocks: HashMap<(u8, BlockPos), Vec<u8>>,
}

impl MemoryStream {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of saved blocks.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// True when nothing was saved.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Encoded bytes of a saved block.
    pub fn encoded(&self, lod: u8, block: BlockPos) -> Option<&[u8]> {
        self.blocks.get(&(lod, block)).map(Vec::as_slice)
    }
}

impl VoxelStream for MemoryStream {
    fn load_block(&mut self, lod: u8, block: BlockPos) -> Result<Option<VoxelBuffer>, VoxelError> {
        self.blocks
            .get(&(lod, block))
            .map(|bytes| decode_block(bytes))
            .transpose()
    }

    fn save_block(
        &mut self,
        lod: u8,
        block: BlockPos,
        voxels: &VoxelBuffer,
    ) -> Result<(), VoxelError> {
        self.blocks.insert((lod, block), encode_block(voxels));
        Ok(())
    }
}

/// Largest block file accepted from disk. A 64³ block of alternating values encodes
/// to about 4 MiB; anything far larger is not a block.
pub const MAX_BLOCK_FILE_BYTES: u64 = 16 << 20;

/// One file per saved block under a root directory:
/// `<root>/lod<l>/<x>_<y>_<z>.exvb`. Names are built from integers only. Writes go to
/// a temporary file renamed into place, so a crash never leaves a half-written block.
#[derive(Clone, Debug)]
pub struct FileStream {
    root: PathBuf,
}

impl FileStream {
    /// Uses `root`, creating it when missing.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, VoxelError> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(io_error)?;
        Ok(Self { root })
    }

    /// Root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of a block's file.
    pub fn block_path(&self, lod: u8, block: BlockPos) -> PathBuf {
        self.root
            .join(format!("lod{lod}"))
            .join(format!("{}_{}_{}.exvb", block[0], block[1], block[2]))
    }
}

fn io_error(error: std::io::Error) -> VoxelError {
    VoxelError::Stream(error.to_string())
}

impl VoxelStream for FileStream {
    fn load_block(&mut self, lod: u8, block: BlockPos) -> Result<Option<VoxelBuffer>, VoxelError> {
        let file = match std::fs::File::open(self.block_path(lod, block)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BLOCK_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 > MAX_BLOCK_FILE_BYTES {
            return Err(VoxelError::Corrupt("block file too large"));
        }
        decode_block(&bytes).map(Some)
    }

    fn save_block(
        &mut self,
        lod: u8,
        block: BlockPos,
        voxels: &VoxelBuffer,
    ) -> Result<(), VoxelError> {
        let path = self.block_path(lod, block);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io_error)?;
        }
        let temporary = path.with_extension("exvb.tmp");
        std::fs::write(&temporary, encode_block(voxels)).map_err(io_error)?;
        std::fs::rename(&temporary, &path).map_err(io_error)
    }
}

trait Value: Copy + PartialEq {
    fn write(self, out: &mut Vec<u8>);
    fn read(input: &mut Reader<'_>) -> Result<Self, VoxelError>;
}

impl Value for u16 {
    fn write(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
    fn read(input: &mut Reader<'_>) -> Result<Self, VoxelError> {
        Ok(Self::from_le_bytes(input.take()?))
    }
}

impl Value for f32 {
    fn write(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
    fn read(input: &mut Reader<'_>) -> Result<Self, VoxelError> {
        let value = Self::from_le_bytes(input.take()?);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(VoxelError::Corrupt("non-finite distance"))
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], VoxelError> {
        let (head, tail) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or(VoxelError::Corrupt("truncated block"))?;
        self.bytes = tail;
        Ok(*head)
    }

    fn u32(&mut self) -> Result<u32, VoxelError> {
        Ok(u32::from_le_bytes(self.take()?))
    }
}

fn encode_store<T: Value>(store: &Store<T>, out: &mut Vec<u8>) {
    match store {
        Store::Uniform(value) => {
            out.push(0);
            value.write(out);
        }
        Store::Dense(values) => {
            let mut runs: Vec<(u32, T)> = Vec::new();
            for &value in values {
                match runs.last_mut() {
                    Some((length, last)) if *last == value => *length += 1,
                    _ => runs.push((1, value)),
                }
            }
            out.push(1);
            out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
            for (length, value) in runs {
                out.extend_from_slice(&length.to_le_bytes());
                value.write(out);
            }
        }
    }
}

fn decode_store<T: Value>(input: &mut Reader<'_>, volume: usize) -> Result<Store<T>, VoxelError> {
    match input.take::<1>()?[0] {
        0 => Ok(Store::Uniform(T::read(input)?)),
        1 => {
            let count = input.u32()? as usize;
            if count == 0 || count > volume {
                return Err(VoxelError::Corrupt("run count"));
            }
            let mut values = Vec::with_capacity(volume);
            for _ in 0..count {
                let length = input.u32()? as usize;
                let value = T::read(input)?;
                if length == 0 || length > volume - values.len() {
                    return Err(VoxelError::Corrupt("run length"));
                }
                values.resize(values.len() + length, value);
            }
            if values.len() != volume {
                return Err(VoxelError::Corrupt("runs do not cover the block"));
            }
            Ok(Store::Dense(values))
        }
        _ => Err(VoxelError::Corrupt("channel tag")),
    }
}

/// Encodes a buffer in the versioned block format.
pub fn encode_block(voxels: &VoxelBuffer) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    for axis in voxels.size() {
        out.extend_from_slice(&axis.to_le_bytes());
    }
    encode_store(&voxels.types, &mut out);
    encode_store(&voxels.sdf, &mut out);
    out
}

/// Decodes a block, failing closed on any inconsistency.
pub fn decode_block(bytes: &[u8]) -> Result<VoxelBuffer, VoxelError> {
    let mut input = Reader { bytes };
    if &input.take::<4>()? != MAGIC {
        return Err(VoxelError::Corrupt("magic"));
    }
    if u16::from_le_bytes(input.take()?) != VERSION {
        return Err(VoxelError::Corrupt("unsupported version"));
    }
    let size = [input.u32()?, input.u32()?, input.u32()?];
    let mut buffer = VoxelBuffer::new(size).map_err(|_| VoxelError::Corrupt("size"))?;
    let volume = buffer.volume();
    buffer.types = decode_store(&mut input, volume)?;
    buffer.sdf = decode_store(&mut input, volume)?;
    if !input.bytes.is_empty() {
        return Err(VoxelError::Corrupt("trailing bytes"));
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> VoxelBuffer {
        let mut buffer = VoxelBuffer::new([8, 4, 6]).unwrap();
        for x in 0..8 {
            buffer.set_type([x, 1, 2], (x % 3) as u16).unwrap();
            buffer.set_sdf([x, 2, 3], x as f32 * -0.25).unwrap();
        }
        buffer
    }

    #[test]
    fn round_trips_dense_and_uniform_channels() {
        let buffer = sample();
        assert_eq!(decode_block(&encode_block(&buffer)).unwrap(), buffer);
        let empty = VoxelBuffer::new([16; 3]).unwrap();
        let bytes = encode_block(&empty);
        assert!(bytes.len() < 32);
        assert_eq!(decode_block(&bytes).unwrap(), empty);
    }

    #[test]
    fn rejects_every_truncation_and_trailing_data() {
        let bytes = encode_block(&sample());
        for cut in 0..bytes.len() {
            assert!(
                decode_block(&bytes[..cut]).is_err(),
                "accepted truncation at {cut}"
            );
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(
            decode_block(&longer),
            Err(VoxelError::Corrupt("trailing bytes"))
        );
    }

    #[test]
    fn rejects_bad_headers_sizes_and_values() {
        let mut bytes = encode_block(&VoxelBuffer::new([4; 3]).unwrap());
        bytes[0] = b'X';
        assert!(decode_block(&bytes).is_err());

        let mut huge = encode_block(&VoxelBuffer::new([4; 3]).unwrap());
        huge[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_block(&huge), Err(VoxelError::Corrupt("size")));

        let mut nan = encode_block(&VoxelBuffer::new([4; 3]).unwrap());
        let len = nan.len();
        nan[len - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            decode_block(&nan),
            Err(VoxelError::Corrupt("non-finite distance"))
        );
    }

    #[test]
    fn file_stream_round_trips_and_rejects_damage() {
        let root = std::env::temp_dir().join(format!("extrem_voxel_stream_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut stream = FileStream::new(&root).unwrap();
        assert_eq!(stream.load_block(2, [-1, 0, 5]).unwrap(), None);
        stream.save_block(2, [-1, 0, 5], &sample()).unwrap();
        assert_eq!(stream.load_block(2, [-1, 0, 5]).unwrap(), Some(sample()));
        assert_eq!(stream.load_block(0, [-1, 0, 5]).unwrap(), None);
        assert!(
            stream
                .block_path(2, [-1, 0, 5])
                .ends_with("lod2/-1_0_5.exvb")
        );
        std::fs::create_dir_all(root.join("lod1")).unwrap();
        std::fs::write(stream.block_path(1, [0, 0, 0]), b"EXVB").unwrap();
        assert!(matches!(
            stream.load_block(1, [0, 0, 0]),
            Err(VoxelError::Corrupt(_))
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn memory_stream_round_trips() {
        let mut stream = MemoryStream::new();
        assert_eq!(stream.load_block(0, [1, 2, 3]).unwrap(), None);
        stream.save_block(0, [1, 2, 3], &sample()).unwrap();
        assert_eq!(stream.load_block(0, [1, 2, 3]).unwrap(), Some(sample()));
        assert_eq!(stream.len(), 1);
    }
}
