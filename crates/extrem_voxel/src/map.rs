//! Unbounded grid of equally sized voxel blocks.

use std::collections::{BTreeSet, HashMap};

use crate::buffer::VoxelBuffer;
use crate::{BlockPos, VoxelError, VoxelPos, div_floor};

/// Voxels copied before a block's minimum corner when preparing it for meshing.
pub const MESH_PAD_MIN: i32 = 1;
/// Voxels copied after a block's maximum corner when preparing it for meshing.
pub const MESH_PAD_MAX: i32 = 2;

#[derive(Clone, Debug)]
struct Block {
    voxels: VoxelBuffer,
    modified: bool,
}

/// Blocks of `2^po2` voxels per side, keyed by block position.
///
/// Every voxel write marks the blocks whose padded meshing region contains the voxel as
/// dirty, so neighbours whose borders depend on it are remeshed too.
#[derive(Clone, Debug)]
pub struct VoxelMap {
    block_size_po2: u32,
    blocks: HashMap<BlockPos, Block>,
    dirty: BTreeSet<BlockPos>,
}

impl VoxelMap {
    /// Creates an empty map. `block_size_po2` must be in `2..=6` (4 to 64 voxels).
    pub fn new(block_size_po2: u32) -> Result<Self, VoxelError> {
        if !(2..=6).contains(&block_size_po2) {
            return Err(VoxelError::InvalidBlockSize(
                1u32.checked_shl(block_size_po2).unwrap_or(0),
            ));
        }
        Ok(Self {
            block_size_po2,
            blocks: HashMap::new(),
            dirty: BTreeSet::new(),
        })
    }

    /// Voxels per block side.
    pub fn block_size(&self) -> i32 {
        1 << self.block_size_po2
    }

    /// Power of two of the block size.
    pub fn block_size_po2(&self) -> u32 {
        self.block_size_po2
    }

    /// Block containing a voxel.
    pub fn voxel_to_block(&self, pos: VoxelPos) -> BlockPos {
        pos.map(|axis| axis >> self.block_size_po2)
    }

    /// Minimum voxel of a block.
    pub fn block_origin(&self, block: BlockPos) -> VoxelPos {
        block.map(|axis| axis << self.block_size_po2)
    }

    fn local(&self, pos: VoxelPos) -> [i32; 3] {
        let mask = self.block_size() - 1;
        pos.map(|axis| axis & mask)
    }

    /// Number of loaded blocks.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// True when no block is loaded.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// True when a block is loaded.
    pub fn has_block(&self, block: BlockPos) -> bool {
        self.blocks.contains_key(&block)
    }

    /// Loaded block positions, in no particular order.
    pub fn block_positions(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.blocks.keys().copied()
    }

    /// Voxels of a loaded block.
    pub fn block(&self, block: BlockPos) -> Option<&VoxelBuffer> {
        self.blocks.get(&block).map(|entry| &entry.voxels)
    }

    /// True when a loaded block was edited since it was inserted.
    pub fn is_modified(&self, block: BlockPos) -> bool {
        self.blocks.get(&block).is_some_and(|entry| entry.modified)
    }

    /// Inserts or replaces a block. The buffer must be exactly one block in size. The
    /// block and its neighbours become dirty.
    pub fn insert_block(&mut self, block: BlockPos, voxels: VoxelBuffer) -> Result<(), VoxelError> {
        let size = self.block_size() as u32;
        if voxels.size() != [size; 3] {
            return Err(VoxelError::SizeMismatch);
        }
        self.blocks.insert(
            block,
            Block {
                voxels,
                modified: false,
            },
        );
        self.mark_neighbourhood_dirty(block);
        Ok(())
    }

    /// Removes a block and returns its voxels and modification flag.
    pub fn remove_block(&mut self, block: BlockPos) -> Option<(VoxelBuffer, bool)> {
        let entry = self.blocks.remove(&block)?;
        self.dirty.remove(&block);
        Some((entry.voxels, entry.modified))
    }

    fn mark_neighbourhood_dirty(&mut self, block: BlockPos) {
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    self.dirty
                        .insert([block[0] + dx, block[1] + dy, block[2] + dz]);
                }
            }
        }
    }

    /// Marks a block dirty explicitly.
    pub fn mark_dirty(&mut self, block: BlockPos) {
        self.dirty.insert(block);
    }

    /// Returns dirty blocks that are loaded and clears the whole dirty set.
    pub fn take_dirty(&mut self) -> Vec<BlockPos> {
        let dirty = std::mem::take(&mut self.dirty);
        dirty
            .into_iter()
            .filter(|block| self.blocks.contains_key(block))
            .collect()
    }

    /// Dirty blocks that are loaded, without clearing them.
    pub fn dirty_blocks(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.dirty
            .iter()
            .copied()
            .filter(|block| self.blocks.contains_key(block))
    }

    /// Clears the dirty flag of one block.
    pub fn clear_dirty(&mut self, block: BlockPos) {
        self.dirty.remove(&block);
    }

    /// Material type of a voxel, or `None` when its block is not loaded.
    pub fn voxel_type(&self, pos: VoxelPos) -> Option<u16> {
        let block = self.blocks.get(&self.voxel_to_block(pos))?;
        block.voxels.voxel_type(self.local(pos))
    }

    /// Signed distance of a voxel, or `None` when its block is not loaded.
    pub fn sdf(&self, pos: VoxelPos) -> Option<f32> {
        let block = self.blocks.get(&self.voxel_to_block(pos))?;
        block.voxels.sdf(self.local(pos))
    }

    /// Writes a material type.
    pub fn set_type(&mut self, pos: VoxelPos, value: u16) -> Result<(), VoxelError> {
        self.write(pos, |voxels, local| voxels.set_type(local, value))
    }

    /// Writes a signed distance.
    pub fn set_sdf(&mut self, pos: VoxelPos, value: f32) -> Result<(), VoxelError> {
        self.write(pos, |voxels, local| voxels.set_sdf(local, value))
    }

    /// Writes both channels of a voxel.
    pub fn set_voxel(
        &mut self,
        pos: VoxelPos,
        voxel_type: u16,
        sdf: f32,
    ) -> Result<(), VoxelError> {
        self.write(pos, |voxels, local| {
            voxels.set_type(local, voxel_type)?;
            voxels.set_sdf(local, sdf)
        })
    }

    fn write(
        &mut self,
        pos: VoxelPos,
        apply: impl FnOnce(&mut VoxelBuffer, [i32; 3]) -> Result<(), VoxelError>,
    ) -> Result<(), VoxelError> {
        let block_pos = self.voxel_to_block(pos);
        let local = self.local(pos);
        let block = self
            .blocks
            .get_mut(&block_pos)
            .ok_or(VoxelError::BlockNotLoaded(block_pos))?;
        apply(&mut block.voxels, local)?;
        block.modified = true;
        self.mark_voxel_dirty(pos);
        Ok(())
    }

    /// Marks every block whose padded meshing region contains `pos`.
    pub fn mark_voxel_dirty(&mut self, pos: VoxelPos) {
        let size = self.block_size();
        let mut ranges = [[0i32; 2]; 3];
        for (axis, range) in ranges.iter_mut().enumerate() {
            // Block b covers voxels [b*s - PAD_MIN, b*s + s + PAD_MAX).
            let hi = div_floor(pos[axis] + MESH_PAD_MIN, size);
            let lo = div_floor(pos[axis] - size - MESH_PAD_MAX, size) + 1;
            *range = [lo.min(hi), hi];
        }
        for z in ranges[2][0]..=ranges[2][1] {
            for y in ranges[1][0]..=ranges[1][1] {
                for x in ranges[0][0]..=ranges[0][1] {
                    self.dirty.insert([x, y, z]);
                }
            }
        }
    }

    /// True when every block overlapped by the voxel box `[min, min + size)` is loaded.
    pub fn is_area_loaded(&self, min: VoxelPos, size: [i32; 3]) -> bool {
        let first = self.voxel_to_block(min);
        let last = self.voxel_to_block([
            min[0] + size[0] - 1,
            min[1] + size[1] - 1,
            min[2] + size[2] - 1,
        ]);
        (first[2]..=last[2]).all(|z| {
            (first[1]..=last[1])
                .all(|y| (first[0]..=last[0]).all(|x| self.blocks.contains_key(&[x, y, z])))
        })
    }

    /// Copies the voxel box `[min, min + out.size())` into `out`. Voxels of blocks that
    /// are not loaded are left untouched.
    pub fn copy_region(&self, min: VoxelPos, out: &mut VoxelBuffer) -> Result<(), VoxelError> {
        let size = out.size().map(|axis| axis as i32);
        let max = [min[0] + size[0], min[1] + size[1], min[2] + size[2]];
        let first = self.voxel_to_block(min);
        let last = self.voxel_to_block([max[0] - 1, max[1] - 1, max[2] - 1]);
        let block_size = self.block_size();
        for bz in first[2]..=last[2] {
            for by in first[1]..=last[1] {
                for bx in first[0]..=last[0] {
                    let Some(block) = self.blocks.get(&[bx, by, bz]) else {
                        continue;
                    };
                    let origin = self.block_origin([bx, by, bz]);
                    let mut src_min = [0; 3];
                    let mut dst_min = [0; 3];
                    let mut extent = [0; 3];
                    for axis in 0..3 {
                        let lo = origin[axis].max(min[axis]);
                        let hi = (origin[axis] + block_size).min(max[axis]);
                        src_min[axis] = lo - origin[axis];
                        dst_min[axis] = lo - min[axis];
                        extent[axis] = hi - lo;
                    }
                    out.copy_from(&block.voxels, src_min, dst_min, extent)?;
                }
            }
        }
        Ok(())
    }

    /// Copies a block plus [`MESH_PAD_MIN`]/[`MESH_PAD_MAX`] voxels of its neighbours,
    /// as expected by the meshers.
    pub fn padded_block(&self, block: BlockPos) -> Result<VoxelBuffer, VoxelError> {
        let side = (self.block_size() + MESH_PAD_MIN + MESH_PAD_MAX) as u32;
        let mut out = VoxelBuffer::new([side; 3])?;
        let origin = self.block_origin(block);
        self.copy_region(origin.map(|axis| axis - MESH_PAD_MIN), &mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_negative_coordinates() {
        let map = VoxelMap::new(4).unwrap();
        assert_eq!(map.voxel_to_block([-1, 0, 16]), [-1, 0, 1]);
        assert_eq!(map.local([-1, 0, 17]), [15, 0, 1]);
        assert_eq!(map.block_origin([-1, 2, 0]), [-16, 32, 0]);
        assert!(VoxelMap::new(1).is_err());
        assert!(VoxelMap::new(7).is_err());
    }

    #[test]
    fn writes_require_loaded_blocks_and_mark_neighbours() {
        let mut map = VoxelMap::new(2).unwrap();
        assert_eq!(
            map.set_type([0, 0, 0], 1),
            Err(VoxelError::BlockNotLoaded([0, 0, 0]))
        );
        map.insert_block([0, 0, 0], VoxelBuffer::new([4; 3]).unwrap())
            .unwrap();
        map.insert_block([-1, 0, 0], VoxelBuffer::new([4; 3]).unwrap())
            .unwrap();
        map.insert_block([1, 0, 0], VoxelBuffer::new([4; 3]).unwrap())
            .unwrap();
        map.take_dirty();
        // x = 0 lies in the padding (min side) of block -1 and in block 0 itself.
        map.set_type([0, 1, 1], 5).unwrap();
        let dirty = map.take_dirty();
        assert!(dirty.contains(&[0, 0, 0]));
        assert!(dirty.contains(&[-1, 0, 0]));
        assert!(!dirty.contains(&[1, 0, 0]));
        assert!(map.is_modified([0, 0, 0]));
        // x = 3 lies in the min padding of block 1.
        map.set_type([3, 1, 1], 5).unwrap();
        let dirty = map.take_dirty();
        assert!(dirty.contains(&[1, 0, 0]) && dirty.contains(&[0, 0, 0]));
        assert!(!dirty.contains(&[-1, 0, 0]));
        // x = 1 lies in the max padding (two voxels) of block -1.
        map.set_type([1, 1, 1], 5).unwrap();
        let dirty = map.take_dirty();
        assert!(dirty.contains(&[-1, 0, 0]) && dirty.contains(&[0, 0, 0]));
        assert!(!dirty.contains(&[1, 0, 0]));
    }

    #[test]
    fn padded_copy_reads_across_blocks() {
        let mut map = VoxelMap::new(2).unwrap();
        for x in -1..=1 {
            map.insert_block([x, 0, 0], VoxelBuffer::new([4; 3]).unwrap())
                .unwrap();
        }
        map.set_type([-1, 0, 0], 9).unwrap();
        map.set_type([5, 0, 0], 8).unwrap();
        let padded = map.padded_block([0, 0, 0]).unwrap();
        assert_eq!(padded.size(), [7; 3]);
        assert_eq!(padded.voxel_type([0, 1, 1]), Some(9));
        assert_eq!(padded.voxel_type([6, 1, 1]), Some(8));
        assert!(map.is_area_loaded([-4, 0, 0], [12, 4, 4]));
        assert!(!map.is_area_loaded([-5, 0, 0], [12, 4, 4]));
    }
}
