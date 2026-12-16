//! Self-contained height grids for physics engines.
//!
//! A [`HeightfieldTile`] copies a rectangle of terrain into a plain regular
//! grid (heights plus a per-quad hole mask) that a collision shape can own
//! without depending on this crate. The grid uses the same triangulation
//! as [`Terrain::height_at`]: every quad is split along the diagonal from
//! its `(0, 0)` corner to its `(1, 1)` corner.

use crate::{RegionCoord, Terrain, TerrainError};

/// Largest tile accepted by [`Terrain::heightfield`], in samples.
pub const MAX_HEIGHTFIELD_SAMPLES: usize = 4096 * 4096;

/// Regular height grid with a quad hole mask, in world space.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightfieldTile {
    /// World X/Z of sample `(0, 0)`.
    pub origin: [f32; 2],
    /// World distance between neighbouring samples.
    pub spacing: f32,
    /// Samples along X.
    pub columns: u32,
    /// Samples along Z.
    pub rows: u32,
    /// Row-major heights: sample `(x, z)` is at `z * columns + x`.
    pub heights: Vec<f32>,
    /// Row-major quad mask, `(columns - 1) * (rows - 1)` entries: quad
    /// `(x, z)` at `z * (columns - 1) + x` is `true` when it has no surface
    /// (a hole, or missing terrain data).
    pub holes: Vec<bool>,
}

impl HeightfieldTile {
    /// Surface height at a world position, using the shared triangulation.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let fx = (x - self.origin[0]) / self.spacing;
        let fz = (z - self.origin[1]) / self.spacing;
        if !(fx >= 0.0 && fz >= 0.0) {
            return None;
        }
        let (qx, qz) = (fx.floor() as usize, fz.floor() as usize);
        let quads_x = self.columns.saturating_sub(1) as usize;
        let quads_z = self.rows.saturating_sub(1) as usize;
        if qx >= quads_x || qz >= quads_z || self.holes[qz * quads_x + qx] {
            return None;
        }
        let at = |i: usize, j: usize| self.heights[j * self.columns as usize + i];
        let (h00, h10, h01, h11) = (
            at(qx, qz),
            at(qx + 1, qz),
            at(qx, qz + 1),
            at(qx + 1, qz + 1),
        );
        let u = fx - qx as f32;
        let v = fz - qz as f32;
        Some(if u >= v {
            h00 + u * (h10 - h00) + v * (h11 - h10)
        } else {
            h00 + v * (h01 - h00) + u * (h11 - h01)
        })
    }
}

impl Terrain {
    /// Copies `columns x rows` samples starting at global vertex `origin`.
    ///
    /// Samples without data take the height of the nearest sample that has
    /// data in the same row (or `0.0`), and every quad touching them is
    /// marked as a hole, so the copy never invents walkable surface.
    pub fn heightfield(
        &self,
        origin: (i64, i64),
        columns: u32,
        rows: u32,
    ) -> Result<HeightfieldTile, TerrainError> {
        if columns < 2 || rows < 2 {
            return Err(TerrainError::SampleCountMismatch {
                expected: 4,
                found: (columns as usize) * (rows as usize),
            });
        }
        let count = (columns as usize) * (rows as usize);
        if count > MAX_HEIGHTFIELD_SAMPLES {
            return Err(TerrainError::GeometryTooLarge);
        }
        let spacing = self.config().vertex_spacing();
        let mut heights = Vec::with_capacity(count);
        for j in 0..i64::from(rows) {
            let mut last = 0.0;
            for i in 0..i64::from(columns) {
                let height = self.vertex_height(origin.0 + i, origin.1 + j);
                if let Some(height) = height {
                    last = height;
                }
                heights.push(height.unwrap_or(last));
            }
        }
        let quads_x = columns as usize - 1;
        let quads_z = rows as usize - 1;
        let mut holes = Vec::with_capacity(quads_x * quads_z);
        for j in 0..quads_z as i64 {
            for i in 0..quads_x as i64 {
                holes.push(!self.quad_is_solid(origin.0 + i, origin.1 + j));
            }
        }
        Ok(HeightfieldTile {
            origin: [origin.0 as f32 * spacing, origin.1 as f32 * spacing],
            spacing,
            columns,
            rows,
            heights,
            holes,
        })
    }

    /// Height grid of one region, including the shared border row and
    /// column read from neighbouring regions: `(size + 1)^2` samples, so
    /// adjacent tiles meet without gaps.
    pub fn region_heightfield(&self, coord: RegionCoord) -> Result<HeightfieldTile, TerrainError> {
        if !self.has_region(coord) {
            return Err(TerrainError::MissingRegion(coord));
        }
        let size = self.config().region_size();
        self.heightfield(
            (
                i64::from(coord.x) * i64::from(size),
                i64::from(coord.z) * i64::from(size),
            ),
            size + 1,
            size + 1,
        )
    }
}
