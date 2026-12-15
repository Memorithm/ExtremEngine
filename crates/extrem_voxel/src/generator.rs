//! Deterministic procedural voxel sources.
//!
//! A generator fills a buffer whose voxel `(x, y, z)` covers world voxel
//! `origin + (x, y, z) * 2^lod`. Distances are written in units of that level's voxels
//! and clamped to [`SDF_CLAMP`], so every level meshes with the same thresholds.

use crate::buffer::VoxelBuffer;
use crate::noise::Fractal;
use crate::{AIR, SDF_CLAMP, VoxelPos};
use extrem_math::Vec3;

/// A procedural source of voxels. Implementations must be pure: the same inputs always
/// produce the same voxels, whatever order blocks are requested in.
pub trait VoxelGenerator: Send + Sync {
    /// Fills `out` starting at world voxel `origin` with a stride of `2^lod` voxels.
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer);
}

impl<G: VoxelGenerator + ?Sized> VoxelGenerator for Box<G> {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        (**self).generate(origin, lod, out);
    }
}

impl<G: VoxelGenerator + ?Sized> VoxelGenerator for std::sync::Arc<G> {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        (**self).generate(origin, lod, out);
    }
}

fn clamp_sdf(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-SDF_CLAMP, SDF_CLAMP)
    } else {
        SDF_CLAMP
    }
}

/// Samples a distance function on every voxel of the buffer.
fn fill_with(
    origin: VoxelPos,
    lod: u8,
    out: &mut VoxelBuffer,
    mut sample: impl FnMut(Vec3) -> (f32, u16),
) {
    let stride = 1i64 << lod.min(16);
    let scale = stride as f32;
    let [sx, sy, sz] = out.size().map(|axis| axis as i32);
    for z in 0..sz {
        for y in 0..sy {
            for x in 0..sx {
                let world =
                    |local: i32, base: i32| (i64::from(base) + i64::from(local) * stride) as f32;
                let point = Vec3::new(
                    world(x, origin[0]),
                    world(y, origin[1]),
                    world(z, origin[2]),
                );
                let (sdf, voxel_type) = sample(point);
                let sdf = clamp_sdf(sdf / scale);
                if let Some(index) = out.index([x, y, z]) {
                    out.set_at(index, voxel_type, sdf);
                }
            }
        }
    }
    out.compress_uniform();
}

/// Horizontal ground at a fixed height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatGenerator {
    /// World voxel height of the surface.
    pub height: f32,
    /// Material below the surface.
    pub voxel_type: u16,
}

impl VoxelGenerator for FlatGenerator {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        let height = self.height;
        let solid = self.voxel_type;
        fill_with(origin, lod, out, |p| {
            let sdf = p.y - height;
            (sdf, if sdf < 0.0 { solid } else { AIR })
        });
    }
}

/// Layered materials used by heightmap terrain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strata {
    /// Material of the top layer (grass, sand...).
    pub top: u16,
    /// Thickness of the top layer, in voxels.
    pub top_depth: f32,
    /// Material under the top layer (dirt...).
    pub middle: u16,
    /// Thickness of the middle layer, in voxels.
    pub middle_depth: f32,
    /// Material of the deep layer (rock...).
    pub deep: u16,
}

impl Strata {
    /// One material everywhere.
    pub const fn single(voxel_type: u16) -> Self {
        Self {
            top: voxel_type,
            top_depth: 0.0,
            middle: voxel_type,
            middle_depth: 0.0,
            deep: voxel_type,
        }
    }

    /// Material at a given depth below the surface (positive inside the ground).
    pub fn at_depth(&self, depth: f32) -> u16 {
        if depth < self.top_depth {
            self.top
        } else if depth < self.top_depth + self.middle_depth {
            self.middle
        } else {
            self.deep
        }
    }
}

/// Rolling hills from 2D fractal noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseHeightmapGenerator {
    pub noise: Fractal,
    /// Average surface height in voxels.
    pub base_height: f32,
    /// Maximum deviation from the base height in voxels.
    pub amplitude: f32,
    pub strata: Strata,
}

impl NoiseHeightmapGenerator {
    /// Surface height at a world column.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.base_height + self.noise.sample_2d(x, z) * self.amplitude
    }
}

impl VoxelGenerator for NoiseHeightmapGenerator {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        // Columns share their height: cache one value per (x, z).
        let stride = 1i64 << lod.min(16);
        let [sx, _, sz] = out.size().map(|axis| axis as usize);
        let column = |i: usize, base: i32| (i64::from(base) + i as i64 * stride) as f32;
        let mut heights = vec![0.0f32; sx * sz];
        for z in 0..sz {
            for x in 0..sx {
                heights[x + sx * z] = self.height_at(column(x, origin[0]), column(z, origin[2]));
            }
        }
        // Skip sampling entirely when the block lies far above or below the surface.
        let (lowest, highest) = heights
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &h| {
                (lo.min(h), hi.max(h))
            });
        let block_bottom = origin[1] as f32;
        let block_top = column(out.size()[1] as usize, origin[1]);
        let margin = SDF_CLAMP * stride as f32;
        if block_bottom > highest + margin {
            *out = VoxelBuffer::with_values(out.size(), AIR, SDF_CLAMP)
                .unwrap_or_else(|_| out.clone());
            return;
        }
        if block_top < lowest - margin - self.strata.top_depth - self.strata.middle_depth {
            *out = VoxelBuffer::with_values(out.size(), self.strata.deep, -SDF_CLAMP)
                .unwrap_or_else(|_| out.clone());
            return;
        }
        let x0 = origin[0] as f32;
        let z0 = origin[2] as f32;
        let step = stride as f32;
        fill_with(origin, lod, out, |p| {
            let ix = ((p.x - x0) / step) as usize;
            let iz = ((p.z - z0) / step) as usize;
            let height = heights[ix.min(sx - 1) + sx * iz.min(sz - 1)];
            let sdf = p.y - height;
            let voxel_type = if sdf < 0.0 {
                self.strata.at_depth(-sdf)
            } else {
                AIR
            };
            (sdf, voxel_type)
        });
    }
}

/// Volumetric terrain from 3D fractal noise: overhangs, arches and caves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise3dGenerator {
    pub noise: Fractal,
    /// Height around which the surface oscillates.
    pub base_height: f32,
    /// Vertical distance over which the density goes from fully solid to fully empty.
    pub height_range: f32,
    /// Strength of the noise relative to the height gradient.
    pub amplitude: f32,
    pub voxel_type: u16,
}

impl VoxelGenerator for Noise3dGenerator {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        let range = self.height_range.max(1.0);
        fill_with(origin, lod, out, |p| {
            let gradient = (p.y - self.base_height) / range;
            let density = gradient - self.noise.sample_3d(p.x, p.y, p.z) * self.amplitude;
            // Scale back to approximately voxel units.
            let sdf = density * range * 0.5;
            (sdf, if sdf < 0.0 { self.voxel_type } else { AIR })
        });
    }
}

/// A solid ball, for planets and test scenes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SphereGenerator {
    pub center: Vec3,
    pub radius: f32,
    pub voxel_type: u16,
}

impl VoxelGenerator for SphereGenerator {
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        fill_with(origin, lod, out, |p| {
            let sdf = (p - self.center).length() - self.radius;
            (sdf, if sdf < 0.0 { self.voxel_type } else { AIR })
        });
    }
}

/// Wraps any pure distance function `p -> (distance, type)`.
pub struct FnGenerator<F>(pub F);

impl<F> VoxelGenerator for FnGenerator<F>
where
    F: Fn(Vec3) -> (f32, u16) + Send + Sync,
{
    fn generate(&self, origin: VoxelPos, lod: u8, out: &mut VoxelBuffer) {
        fill_with(origin, lod, out, &self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_ground_splits_air_and_matter() {
        let mut buffer = VoxelBuffer::new([8; 3]).unwrap();
        FlatGenerator {
            height: 3.5,
            voxel_type: 2,
        }
        .generate([0, 0, 0], 0, &mut buffer);
        assert_eq!(buffer.voxel_type([1, 3, 1]), Some(2));
        assert_eq!(buffer.voxel_type([1, 4, 1]), Some(AIR));
        assert_eq!(buffer.sdf([0, 0, 0]), Some(-3.5));
        assert_eq!(buffer.sdf([0, 7, 0]), Some(3.5));
    }

    #[test]
    fn far_blocks_are_uniform() {
        let generator = NoiseHeightmapGenerator {
            noise: Fractal::default(),
            base_height: 0.0,
            amplitude: 8.0,
            strata: Strata {
                top: 1,
                top_depth: 1.0,
                middle: 2,
                middle_depth: 3.0,
                deep: 3,
            },
        };
        let mut sky = VoxelBuffer::new([16; 3]).unwrap();
        generator.generate([0, 64, 0], 0, &mut sky);
        assert!(sky.is_empty_air());
        let mut rock = VoxelBuffer::new([16; 3]).unwrap();
        generator.generate([0, -64, 0], 0, &mut rock);
        assert!(rock.is_uniform(crate::Channel::Type));
        assert_eq!(rock.voxel_type([0, 0, 0]), Some(3));
    }

    #[test]
    fn generation_is_order_independent() {
        let generator = Noise3dGenerator {
            noise: Fractal {
                seed: 42,
                ..Fractal::default()
            },
            base_height: 0.0,
            height_range: 16.0,
            amplitude: 1.0,
            voxel_type: 1,
        };
        let mut whole = VoxelBuffer::new([16, 8, 8]).unwrap();
        generator.generate([-8, -4, 0], 0, &mut whole);
        let mut half = VoxelBuffer::new([8; 3]).unwrap();
        generator.generate([0, -4, 0], 0, &mut half);
        for z in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    assert_eq!(whole.sdf([x + 8, y, z]), half.sdf([x, y, z]));
                }
            }
        }
    }

    #[test]
    fn lod_stride_scales_distances() {
        let generator = SphereGenerator {
            center: Vec3::ZERO,
            radius: 10.0,
            voxel_type: 1,
        };
        let mut lod1 = VoxelBuffer::new([4; 3]).unwrap();
        generator.generate([0, 0, 0], 1, &mut lod1);
        // Voxel (2,0,0) at lod 1 is world x = 4: distance -6 voxels = -3 lod-1 voxels.
        assert_eq!(lod1.sdf([2, 0, 0]), Some(-3.0));
    }
}
