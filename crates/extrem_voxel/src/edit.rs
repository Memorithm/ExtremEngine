//! Runtime terrain modification.
//!
//! Shapes write both channels so the same edit works for cube and smooth worlds: the
//! distance channel is combined with the shape's distance (union when adding,
//! subtraction when removing) and the type channel follows the shape's interior.
//! Voxels whose block is not loaded are skipped and counted.

use crate::map::VoxelMap;
use crate::{AIR, SDF_CLAMP, VoxelPos};
use extrem_math::Vec3;

/// What a shape does to the voxels it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// Fill with matter of the given type.
    Add(u16),
    /// Carve to empty space.
    Remove,
    /// Change the type of existing matter only; the distance channel is untouched.
    Paint(u16),
}

/// Outcome of an edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditReport {
    /// Voxels whose value changed.
    pub changed: usize,
    /// Voxels skipped because their block is not loaded.
    pub skipped: usize,
}

/// Edits a [`VoxelMap`] in voxel coordinates.
pub struct VoxelTool<'a> {
    map: &'a mut VoxelMap,
}

impl<'a> VoxelTool<'a> {
    pub fn new(map: &'a mut VoxelMap) -> Self {
        Self { map }
    }

    /// Sets one voxel as fully solid (`Add`) or empty (`Remove`), or repaints it.
    pub fn set_voxel(&mut self, pos: VoxelPos, mode: EditMode) -> EditReport {
        self.apply_shape(pos, pos, mode, |p| {
            let d = (p - Vec3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32)).length();
            d - 0.5
        })
    }

    /// Applies a ball of `radius` voxels centred on `center`.
    pub fn sphere(&mut self, center: Vec3, radius: f32, mode: EditMode) -> EditReport {
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return EditReport::default();
        }
        let reach = radius + SDF_CLAMP;
        let min = [center.x - reach, center.y - reach, center.z - reach].map(|v| v.floor() as i32);
        let max = [center.x + reach, center.y + reach, center.z + reach].map(|v| v.ceil() as i32);
        self.apply_shape(min, max, mode, |p| (p - center).length() - radius)
    }

    /// Applies an axis-aligned box covering voxels `min..=max`.
    pub fn aabb(&mut self, min: VoxelPos, max: VoxelPos, mode: EditMode) -> EditReport {
        let lo = Vec3::new(
            min[0] as f32 - 0.5,
            min[1] as f32 - 0.5,
            min[2] as f32 - 0.5,
        );
        let hi = Vec3::new(
            max[0] as f32 + 0.5,
            max[1] as f32 + 0.5,
            max[2] as f32 + 0.5,
        );
        let pad = SDF_CLAMP as i32;
        let reach_min = min.map(|v| v - pad);
        let reach_max = max.map(|v| v + pad);
        self.apply_shape(reach_min, reach_max, mode, |p| box_distance(p, lo, hi))
    }

    fn apply_shape(
        &mut self,
        min: VoxelPos,
        max: VoxelPos,
        mode: EditMode,
        distance: impl Fn(Vec3) -> f32,
    ) -> EditReport {
        let mut report = EditReport::default();
        for z in min[2]..=max[2] {
            for y in min[1]..=max[1] {
                for x in min[0]..=max[0] {
                    let pos = [x, y, z];
                    let (Some(old_type), Some(old_sdf)) =
                        (self.map.voxel_type(pos), self.map.sdf(pos))
                    else {
                        report.skipped += 1;
                        continue;
                    };
                    let d = distance(Vec3::new(x as f32, y as f32, z as f32))
                        .clamp(-SDF_CLAMP, SDF_CLAMP);
                    let inside = d < 0.0;
                    let (new_type, new_sdf) = match mode {
                        EditMode::Add(voxel_type) => {
                            (if inside { voxel_type } else { old_type }, old_sdf.min(d))
                        }
                        EditMode::Remove => (if inside { AIR } else { old_type }, old_sdf.max(-d)),
                        EditMode::Paint(voxel_type) => (
                            if inside && old_type != AIR {
                                voxel_type
                            } else {
                                old_type
                            },
                            old_sdf,
                        ),
                    };
                    if new_type != old_type || new_sdf != old_sdf {
                        // The block is loaded (read above) and values are finite.
                        if self.map.set_voxel(pos, new_type, new_sdf).is_ok() {
                            report.changed += 1;
                        }
                    }
                }
            }
        }
        report
    }
}

fn box_distance(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    let center = (lo + hi) * 0.5;
    let half = (hi - lo) * 0.5;
    let q = Vec3::new(
        (p.x - center.x).abs() - half.x,
        (p.y - center.y).abs() - half.y,
        (p.z - center.z).abs() - half.z,
    );
    let outside = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).length();
    outside + q.x.max(q.y).max(q.z).min(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoxelGenerator;
    use crate::buffer::VoxelBuffer;
    use crate::generator::FlatGenerator;

    fn flat_map() -> VoxelMap {
        let mut map = VoxelMap::new(3).unwrap();
        let generator = FlatGenerator {
            height: 8.0,
            voxel_type: 1,
        };
        for z in -1..=1 {
            for y in 0..=2 {
                for x in -1..=1 {
                    let origin = map.block_origin([x, y, z]);
                    let mut buffer = VoxelBuffer::new([8; 3]).unwrap();
                    generator.generate(origin, 0, &mut buffer);
                    map.insert_block([x, y, z], buffer).unwrap();
                }
            }
        }
        map.take_dirty();
        map
    }

    #[test]
    fn carving_and_filling_a_sphere() {
        let mut map = flat_map();
        let report =
            VoxelTool::new(&mut map).sphere(Vec3::new(0.0, 8.0, 0.0), 3.0, EditMode::Remove);
        assert!(report.changed > 0);
        assert_eq!(map.voxel_type([0, 6, 0]), Some(AIR));
        assert!(map.sdf([0, 6, 0]).unwrap() > 0.0);
        assert_eq!(map.voxel_type([0, 2, 0]), Some(1));
        assert!(!map.take_dirty().is_empty());

        VoxelTool::new(&mut map).sphere(Vec3::new(0.0, 12.0, 0.0), 2.0, EditMode::Add(4));
        assert_eq!(map.voxel_type([0, 12, 0]), Some(4));
        assert!(map.sdf([0, 12, 0]).unwrap() < 0.0);
    }

    #[test]
    fn painting_keeps_shape_and_air() {
        let mut map = flat_map();
        let before = map.sdf([1, 7, 1]);
        VoxelTool::new(&mut map).sphere(Vec3::new(1.0, 8.0, 1.0), 2.5, EditMode::Paint(9));
        assert_eq!(map.voxel_type([1, 7, 1]), Some(9));
        assert_eq!(map.sdf([1, 7, 1]), before);
        assert_eq!(map.voxel_type([1, 9, 1]), Some(AIR));
    }

    #[test]
    fn boxes_and_single_voxels() {
        let mut map = flat_map();
        VoxelTool::new(&mut map).aabb([0, 9, 0], [2, 10, 2], EditMode::Add(2));
        assert_eq!(map.voxel_type([2, 10, 2]), Some(2));
        assert_eq!(map.voxel_type([3, 10, 2]), Some(AIR));
        VoxelTool::new(&mut map).set_voxel([1, 10, 1], EditMode::Remove);
        assert_eq!(map.voxel_type([1, 10, 1]), Some(AIR));
        assert_eq!(map.voxel_type([0, 10, 1]), Some(2));
    }

    #[test]
    fn unloaded_voxels_are_skipped() {
        let mut map = flat_map();
        let report =
            VoxelTool::new(&mut map).sphere(Vec3::new(11.0, 8.0, 0.0), 2.0, EditMode::Remove);
        assert!(report.skipped > 0 && report.changed > 0);
    }
}
