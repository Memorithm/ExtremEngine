//! Dense voxel boxes with uniform-channel compression.

use crate::{AIR, DEFAULT_SDF, VoxelError};

/// Largest accepted voxel count for one buffer (256³).
pub const MAX_VOLUME: usize = 1 << 24;

/// Data channels carried by every voxel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Material or block model identifier. [`AIR`] is empty space.
    Type,
    /// Signed distance in voxel units: negative inside matter, positive outside.
    Sdf,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Store<T> {
    Uniform(T),
    Dense(Vec<T>),
}

impl<T: Copy + PartialEq> Store<T> {
    fn get(&self, index: usize) -> T {
        match self {
            Self::Uniform(value) => *value,
            Self::Dense(values) => values[index],
        }
    }

    fn set(&mut self, index: usize, value: T, volume: usize) {
        match self {
            Self::Uniform(current) if *current == value => {}
            Self::Uniform(current) => {
                let mut values = vec![*current; volume];
                values[index] = value;
                *self = Self::Dense(values);
            }
            Self::Dense(values) => values[index] = value,
        }
    }

    fn compress(&mut self) {
        let uniform = match self {
            Self::Dense(values) => values
                .first()
                .copied()
                .filter(|first| values.iter().all(|value| value == first)),
            Self::Uniform(_) => None,
        };
        if let Some(first) = uniform {
            *self = Self::Uniform(first);
        }
    }

    pub(crate) fn is_uniform(&self) -> bool {
        matches!(self, Self::Uniform(_))
    }
}

/// A box of voxels indexed `x + sx * (y + sy * z)`.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelBuffer {
    size: [u32; 3],
    pub(crate) types: Store<u16>,
    pub(crate) sdf: Store<f32>,
}

impl VoxelBuffer {
    /// Creates an empty buffer filled with [`AIR`] and [`DEFAULT_SDF`].
    pub fn new(size: [u32; 3]) -> Result<Self, VoxelError> {
        Self::with_values(size, AIR, DEFAULT_SDF)
    }

    /// Creates a buffer with both channels set to uniform values.
    pub fn with_values(size: [u32; 3], voxel_type: u16, sdf: f32) -> Result<Self, VoxelError> {
        let volume = size.iter().try_fold(1usize, |acc, &axis| {
            (axis > 0).then(|| acc.checked_mul(axis as usize)).flatten()
        });
        match volume {
            Some(volume) if volume <= MAX_VOLUME => {}
            _ => return Err(VoxelError::InvalidSize(size)),
        }
        if !sdf.is_finite() {
            return Err(VoxelError::NonFinite);
        }
        Ok(Self {
            size,
            types: Store::Uniform(voxel_type),
            sdf: Store::Uniform(sdf),
        })
    }

    /// Dimensions in voxels.
    pub fn size(&self) -> [u32; 3] {
        self.size
    }

    /// Number of voxels.
    pub fn volume(&self) -> usize {
        self.size.iter().map(|&axis| axis as usize).product()
    }

    /// Linear index of a position, or `None` outside the buffer.
    pub fn index(&self, pos: [i32; 3]) -> Option<usize> {
        let [sx, sy, sz] = self.size.map(|axis| axis as i32);
        let [x, y, z] = pos;
        if x < 0 || y < 0 || z < 0 || x >= sx || y >= sy || z >= sz {
            return None;
        }
        Some(x as usize + sx as usize * (y as usize + sy as usize * z as usize))
    }

    /// Material type at a position, or `None` outside the buffer.
    pub fn voxel_type(&self, pos: [i32; 3]) -> Option<u16> {
        self.index(pos).map(|index| self.types.get(index))
    }

    /// Signed distance at a position, or `None` outside the buffer.
    pub fn sdf(&self, pos: [i32; 3]) -> Option<f32> {
        self.index(pos).map(|index| self.sdf.get(index))
    }

    /// Material type at a linear index. Panics when the index is out of range.
    pub fn type_at(&self, index: usize) -> u16 {
        self.types.get(index)
    }

    /// Signed distance at a linear index. Panics when the index is out of range.
    pub fn sdf_at(&self, index: usize) -> f32 {
        self.sdf.get(index)
    }

    /// Writes a material type.
    pub fn set_type(&mut self, pos: [i32; 3], value: u16) -> Result<(), VoxelError> {
        let index = self.index(pos).ok_or(VoxelError::OutOfBounds)?;
        let volume = self.volume();
        self.types.set(index, value, volume);
        Ok(())
    }

    /// Writes a signed distance. Non-finite values are rejected.
    pub fn set_sdf(&mut self, pos: [i32; 3], value: f32) -> Result<(), VoxelError> {
        if !value.is_finite() {
            return Err(VoxelError::NonFinite);
        }
        let index = self.index(pos).ok_or(VoxelError::OutOfBounds)?;
        let volume = self.volume();
        self.sdf.set(index, value, volume);
        Ok(())
    }

    /// Writes both channels at a linear index. Panics when the index is out of range.
    pub(crate) fn set_at(&mut self, index: usize, voxel_type: u16, sdf: f32) {
        let volume = self.volume();
        self.types.set(index, voxel_type, volume);
        self.sdf.set(index, sdf, volume);
    }

    /// Replaces every voxel of one channel with a value.
    pub fn fill(&mut self, channel: Channel, value: f32) -> Result<(), VoxelError> {
        match channel {
            Channel::Type => {
                if !(0.0..=f32::from(u16::MAX)).contains(&value) || value.fract() != 0.0 {
                    return Err(VoxelError::OutOfBounds);
                }
                self.types = Store::Uniform(value as u16);
            }
            Channel::Sdf => {
                if !value.is_finite() {
                    return Err(VoxelError::NonFinite);
                }
                self.sdf = Store::Uniform(value);
            }
        }
        Ok(())
    }

    /// True when the channel is stored as a single value.
    pub fn is_uniform(&self, channel: Channel) -> bool {
        match channel {
            Channel::Type => self.types.is_uniform(),
            Channel::Sdf => self.sdf.is_uniform(),
        }
    }

    /// Collapses channels whose voxels all hold the same value.
    pub fn compress_uniform(&mut self) {
        self.types.compress();
        self.sdf.compress();
    }

    /// True when every voxel is empty space with a positive distance.
    pub fn is_empty_air(&self) -> bool {
        matches!(self.types, Store::Uniform(AIR))
            && matches!(self.sdf, Store::Uniform(sdf) if sdf > 0.0)
    }

    /// Copies a box from `src` (starting at `src_min`, extent `extent`) into `self` at
    /// `dst_min`. Both boxes must fit inside their buffers.
    pub fn copy_from(
        &mut self,
        src: &Self,
        src_min: [i32; 3],
        dst_min: [i32; 3],
        extent: [i32; 3],
    ) -> Result<(), VoxelError> {
        if extent.iter().any(|&axis| axis <= 0) {
            return Ok(());
        }
        let last = |min: [i32; 3]| {
            [
                min[0] + extent[0] - 1,
                min[1] + extent[1] - 1,
                min[2] + extent[2] - 1,
            ]
        };
        if src.index(src_min).is_none()
            || src.index(last(src_min)).is_none()
            || self.index(dst_min).is_none()
            || self.index(last(dst_min)).is_none()
        {
            return Err(VoxelError::OutOfBounds);
        }
        // Whole-buffer uniform copy keeps the destination compressed.
        if src_min == [0; 3]
            && dst_min == [0; 3]
            && extent == self.size.map(|a| a as i32)
            && src.size == self.size
        {
            self.types = src.types.clone();
            self.sdf = src.sdf.clone();
            return Ok(());
        }
        for z in 0..extent[2] {
            for y in 0..extent[1] {
                for x in 0..extent[0] {
                    let from = src
                        .index([src_min[0] + x, src_min[1] + y, src_min[2] + z])
                        .ok_or(VoxelError::OutOfBounds)?;
                    let to = self
                        .index([dst_min[0] + x, dst_min[1] + y, dst_min[2] + z])
                        .ok_or(VoxelError::OutOfBounds)?;
                    self.set_at(to, src.types.get(from), src.sdf.get(from));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_sizes() {
        assert!(VoxelBuffer::new([0, 4, 4]).is_err());
        assert!(VoxelBuffer::new([512, 512, 512]).is_err());
        assert!(VoxelBuffer::new([16, 16, 16]).is_ok());
    }

    #[test]
    fn uniform_until_written_then_compressible() {
        let mut buffer = VoxelBuffer::new([4, 4, 4]).unwrap();
        assert!(buffer.is_uniform(Channel::Type));
        buffer.set_type([1, 2, 3], 7).unwrap();
        assert!(!buffer.is_uniform(Channel::Type));
        assert_eq!(buffer.voxel_type([1, 2, 3]), Some(7));
        assert_eq!(buffer.voxel_type([0, 0, 0]), Some(AIR));
        buffer.set_type([1, 2, 3], AIR).unwrap();
        buffer.compress_uniform();
        assert!(buffer.is_uniform(Channel::Type));
        assert!(buffer.is_empty_air());
    }

    #[test]
    fn rejects_out_of_bounds_and_nan() {
        let mut buffer = VoxelBuffer::new([4, 4, 4]).unwrap();
        assert_eq!(buffer.set_type([4, 0, 0], 1), Err(VoxelError::OutOfBounds));
        assert_eq!(
            buffer.set_sdf([-1, 0, 0], 0.0),
            Err(VoxelError::OutOfBounds)
        );
        assert_eq!(
            buffer.set_sdf([0, 0, 0], f32::NAN),
            Err(VoxelError::NonFinite)
        );
        assert_eq!(buffer.sdf([0, 4, 0]), None);
    }

    #[test]
    fn copies_sub_boxes() {
        let mut src = VoxelBuffer::new([4, 4, 4]).unwrap();
        src.set_type([2, 2, 2], 3).unwrap();
        src.set_sdf([2, 2, 2], -0.5).unwrap();
        let mut dst = VoxelBuffer::new([3, 3, 3]).unwrap();
        dst.copy_from(&src, [1, 1, 1], [0, 0, 0], [3, 3, 3])
            .unwrap();
        assert_eq!(dst.voxel_type([1, 1, 1]), Some(3));
        assert_eq!(dst.sdf([1, 1, 1]), Some(-0.5));
        assert!(
            dst.copy_from(&src, [2, 2, 2], [0, 0, 0], [3, 3, 3])
                .is_err()
        );
    }
}
