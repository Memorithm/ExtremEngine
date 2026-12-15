//! Triangle mesh extraction for collision, navigation and offline tools.
//!
//! [`Terrain::extract_geometry`] turns a world-space rectangle of terrain
//! into an indexed triangle list. The triangulation is the one used by
//! [`Terrain::height_at`], so a navigation mesh or a collision mesh built
//! from this output sits exactly on the gameplay surface (at `lod_step == 1`).

use std::collections::HashMap;

use extrem_math::Vec3;

use crate::{RegionCoord, Terrain, TerrainError};

/// Upper bound on quads produced by a single extraction request.
pub const MAX_GEOMETRY_QUADS: u64 = 1 << 24;

/// Which quads to keep.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GeometryFilter {
    /// Every solid quad (holes and unallocated space are always skipped).
    #[default]
    All,
    /// Only quads whose covered vertices are all flagged navigable.
    NavigableOnly,
}

/// World-space area and resolution of an extraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometryRequest {
    /// World X/Z rectangle as `(min, max)` corners. `None` means the whole
    /// terrain.
    pub area: Option<([f32; 2], [f32; 2])>,
    /// Vertex stride. `1` is full resolution; larger powers of two give
    /// coarser meshes. Must not exceed the region size.
    pub lod_step: u32,
    pub filter: GeometryFilter,
}

impl Default for GeometryRequest {
    fn default() -> Self {
        Self {
            area: None,
            lod_step: 1,
            filter: GeometryFilter::All,
        }
    }
}

impl GeometryRequest {
    /// Full-resolution request over the whole terrain.
    pub fn whole() -> Self {
        Self::default()
    }

    /// Full-resolution request over a world rectangle given by its X/Z
    /// corners.
    pub fn area(min: [f32; 2], max: [f32; 2]) -> Self {
        Self {
            area: Some((min, max)),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_lod_step(mut self, lod_step: u32) -> Self {
        self.lod_step = lod_step;
        self
    }

    #[must_use]
    pub fn with_filter(mut self, filter: GeometryFilter) -> Self {
        self.filter = filter;
        self
    }
}

/// Per-triangle attributes carried alongside the mesh.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TriangleFlags {
    /// Every vertex covered by the source quad is flagged navigable.
    pub navigable: bool,
    /// Region owning the source quad.
    pub region: RegionCoord,
}

/// Indexed triangle list in world space, counter-clockwise when seen from
/// above (+Y).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainGeometry {
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// One entry per triangle (`indices.len() / 3`).
    pub triangle_flags: Vec<TriangleFlags>,
}

impl TerrainGeometry {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Corner positions of one triangle.
    pub fn triangle(&self, index: usize) -> [Vec3; 3] {
        let base = index * 3;
        [
            self.positions[self.indices[base] as usize],
            self.positions[self.indices[base + 1] as usize],
            self.positions[self.indices[base + 2] as usize],
        ]
    }
}

impl Terrain {
    /// Builds an indexed triangle mesh of the requested area.
    ///
    /// Only allocated regions are visited, so sparse worlds stay cheap.
    /// Quads that touch a hole, an unallocated neighbour or (with
    /// [`GeometryFilter::NavigableOnly`]) a non-navigable vertex are skipped.
    /// Vertices are shared across region seams.
    pub fn extract_geometry(
        &self,
        request: &GeometryRequest,
    ) -> Result<TerrainGeometry, TerrainError> {
        let size = i64::from(self.config().region_size());
        let step = request.lod_step;
        if step == 0 || !step.is_power_of_two() || i64::from(step) > size {
            return Err(TerrainError::InvalidLodStep(step));
        }
        let step = i64::from(step);
        let spacing = self.config().vertex_spacing();

        // Requested vertex range, half-open, aligned to the stride.
        let range = match request.area {
            None => None,
            Some((min, max)) => {
                if !(min[0].is_finite()
                    && min[1].is_finite()
                    && max[0].is_finite()
                    && max[1].is_finite())
                {
                    return Err(TerrainError::NonFiniteValue);
                }
                let lo = self
                    .config()
                    .world_to_vertex_floor(min[0].min(max[0]), min[1].min(max[1]))
                    .ok_or(TerrainError::CoordinateOutOfRange)?;
                let hi = self
                    .config()
                    .world_to_vertex_floor(min[0].max(max[0]), min[1].max(max[1]))
                    .ok_or(TerrainError::CoordinateOutOfRange)?;
                Some((
                    lo.0.div_euclid(step) * step,
                    lo.1.div_euclid(step) * step,
                    hi.0 + 1,
                    hi.1 + 1,
                ))
            }
        };

        let mut budget: u64 = 0;
        let mut geometry = TerrainGeometry::default();
        let mut lookup: HashMap<(i64, i64), u32> = HashMap::new();

        for region in self.regions() {
            let coord = region.coord();
            let mut x0 = i64::from(coord.x) * size;
            let mut z0 = i64::from(coord.z) * size;
            let mut x1 = x0 + size;
            let mut z1 = z0 + size;
            if let Some((rx0, rz0, rx1, rz1)) = range {
                x0 = x0.max(rx0);
                z0 = z0.max(rz0);
                x1 = x1.min(rx1);
                z1 = z1.min(rz1);
                if x0 >= x1 || z0 >= z1 {
                    continue;
                }
            }

            let mut qz = z0;
            while qz < z1 {
                let mut qx = x0;
                while qx < x1 {
                    budget += 1;
                    if budget > MAX_GEOMETRY_QUADS {
                        return Err(TerrainError::GeometryTooLarge);
                    }
                    if let Some(navigable) = self.coarse_quad(qx, qz, step) {
                        if navigable || request.filter == GeometryFilter::All {
                            self.emit_quad(
                                &mut geometry,
                                &mut lookup,
                                (qx, qz),
                                step,
                                spacing,
                                TriangleFlags {
                                    navigable,
                                    region: coord,
                                },
                            );
                        }
                    }
                    qx += step;
                }
                qz += step;
            }
        }
        Ok(geometry)
    }

    /// Solidity and navigability of a `step`-sized quad. Returns `None` if
    /// any unit quad it covers is not solid.
    pub(crate) fn coarse_quad(&self, qx: i64, qz: i64, step: i64) -> Option<bool> {
        let mut navigable = true;
        for dz in 0..step {
            for dx in 0..step {
                if !self.quad_is_solid(qx + dx, qz + dz) {
                    return None;
                }
            }
        }
        for dz in 0..=step {
            for dx in 0..=step {
                let vertex = self.vertex(qx + dx, qz + dz)?;
                navigable &= vertex.control.is_navigable();
            }
        }
        Some(navigable)
    }

    fn emit_quad(
        &self,
        geometry: &mut TerrainGeometry,
        lookup: &mut HashMap<(i64, i64), u32>,
        (qx, qz): (i64, i64),
        step: i64,
        spacing: f32,
        flags: TriangleFlags,
    ) {
        let mut index = |gx: i64, gz: i64| -> u32 {
            *lookup.entry((gx, gz)).or_insert_with(|| {
                let height = self.vertex_height(gx, gz).unwrap_or(0.0);
                geometry.positions.push(Vec3::new(
                    gx as f32 * spacing,
                    height,
                    gz as f32 * spacing,
                ));
                (geometry.positions.len() - 1) as u32
            })
        };
        let p00 = index(qx, qz);
        let p10 = index(qx + step, qz);
        let p01 = index(qx, qz + step);
        let p11 = index(qx + step, qz + step);
        geometry
            .indices
            .extend_from_slice(&[p00, p01, p11, p00, p11, p10]);
        geometry.triangle_flags.push(flags);
        geometry.triangle_flags.push(flags);
    }
}
