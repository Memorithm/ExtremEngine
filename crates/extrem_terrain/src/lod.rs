//! Camera-driven level-of-detail patches and renderable patch meshes.
//!
//! Each allocated region starts as one coarse square patch. Patches close
//! to the camera are split into four children at half the vertex stride,
//! down to full resolution. The result is a set of non-overlapping,
//! grid-aligned patches whose vertex density falls off with distance.
//!
//! [`Terrain::build_patch_mesh`] turns one patch into an indexed mesh with
//! smooth normals, layer-blended vertex colours and skirts. Skirts are short
//! vertical strips hanging from the patch border; they hide the cracks that
//! appear where neighbouring patches use different strides.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use extrem_math::Vec3;

use crate::{ControlWord, MAX_TEXTURE_ID, RegionCoord, Terrain, TerrainError, VertexColor};

/// Tuning of patch selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodSettings {
    /// Quads along one side of a patch, whatever its stride. Power of two,
    /// at least 4 and at most the region size.
    pub patch_cells: u32,
    /// A patch is split while the camera is closer than
    /// `detail_distance * patch world size`.
    pub detail_distance: f32,
    /// Hard cap on the number of selected patches. Splitting stops, nearest
    /// patches first, once another split would exceed it.
    pub max_patches: usize,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self {
            patch_cells: 32,
            detail_distance: 1.5,
            max_patches: 192,
        }
    }
}

/// One square, grid-aligned piece of terrain drawn at a single stride.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TerrainPatch {
    pub region: RegionCoord,
    /// Global vertex index of the patch's minimum corner.
    pub origin: (i64, i64),
    /// Distance in vertices between two patch vertices. `1` is full detail.
    pub stride: u32,
    /// Quads along one side.
    pub cells: u32,
}

impl TerrainPatch {
    /// Vertices covered along one side, edge to edge.
    pub fn span(&self) -> i64 {
        i64::from(self.stride) * i64::from(self.cells)
    }

    /// World-space `(min, max)` X/Z corners.
    pub fn world_rect(&self, spacing: f32) -> ([f32; 2], [f32; 2]) {
        let span = self.span();
        (
            [
                self.origin.0 as f32 * spacing,
                self.origin.1 as f32 * spacing,
            ],
            [
                (self.origin.0 + span) as f32 * spacing,
                (self.origin.1 + span) as f32 * spacing,
            ],
        )
    }

    fn children(&self) -> [Self; 4] {
        let stride = self.stride / 2;
        let half = i64::from(stride) * i64::from(self.cells);
        let (x, z) = self.origin;
        [(0, 0), (half, 0), (0, half), (half, half)].map(|(dx, dz)| Self {
            region: self.region,
            origin: (x + dx, z + dz),
            stride,
            cells: self.cells,
        })
    }
}

/// Material description used to colour patch meshes.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPalette {
    /// Linear RGB albedo per texture layer id. Missing ids render magenta.
    pub layers: Vec<[f32; 3]>,
    /// Layer used on gentle slopes by automatically textured vertices.
    pub automatic_flat: u8,
    /// Layer used on steep slopes by automatically textured vertices.
    pub automatic_steep: u8,
    /// Normal Y below which automatic texturing switches to the steep layer.
    pub steep_threshold: f32,
}

impl Default for TerrainPalette {
    fn default() -> Self {
        Self {
            layers: vec![
                [0.18, 0.32, 0.10],
                [0.36, 0.34, 0.31],
                [0.45, 0.36, 0.22],
                [0.76, 0.70, 0.52],
                [0.85, 0.88, 0.92],
            ],
            automatic_flat: 0,
            automatic_steep: 1,
            steep_threshold: 0.8,
        }
    }
}

const MISSING_LAYER: [f32; 3] = [1.0, 0.0, 1.0];

impl TerrainPalette {
    fn layer(&self, id: u8) -> [f32; 3] {
        self.layers
            .get(usize::from(id.min(MAX_TEXTURE_ID)))
            .copied()
            .unwrap_or(MISSING_LAYER)
    }

    /// Linear RGB surface colour for one vertex.
    pub fn shade(&self, control: ControlWord, tint: VertexColor, normal: Vec3) -> [f32; 3] {
        let albedo = if control.is_automatic() {
            // Blend over a narrow band around the threshold to avoid hard
            // stair steps along contour lines.
            let band = 0.08;
            let t = ((self.steep_threshold + band - normal.y) / (2.0 * band)).clamp(0.0, 1.0);
            lerp3(
                self.layer(self.automatic_flat),
                self.layer(self.automatic_steep),
                t,
            )
        } else {
            lerp3(
                self.layer(control.base_texture()),
                self.layer(control.overlay_texture()),
                f32::from(control.blend()) / 255.0,
            )
        };
        let mut color = [0.0; 3];
        for (channel, (base, tint)) in color.iter_mut().zip(albedo.iter().zip(tint)) {
            *channel = (base * srgb_to_linear(tint)).clamp(0.0, 1.0);
        }
        color
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn srgb_to_linear(value: u8) -> f32 {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    })[usize::from(value)]
}

/// Renderable mesh of one patch, in world space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatchMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Linear RGB.
    pub colors: Vec<[f32; 3]>,
    /// Counter-clockwise triangles seen from above; skirts are vertical.
    pub indices: Vec<u32>,
    /// Triangles that belong to the surface (the rest are skirts).
    pub surface_triangles: usize,
}

impl PatchMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

struct Candidate {
    priority: f32,
    patch: TerrainPatch,
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .total_cmp(&other.priority)
            .then_with(|| other.patch.cmp(&self.patch))
    }
}

impl Terrain {
    /// Chooses the patches to draw for a camera at `camera`.
    ///
    /// Output is sorted (coarse patches first, then by position) so equal
    /// inputs give identical lists.
    pub fn select_patches(
        &self,
        camera: Vec3,
        settings: &LodSettings,
    ) -> Result<Vec<TerrainPatch>, TerrainError> {
        let size = self.config().region_size();
        let cells = settings.patch_cells;
        if !cells.is_power_of_two() || cells < 4 || cells > size {
            return Err(TerrainError::InvalidLodSettings);
        }
        if !settings.detail_distance.is_finite()
            || settings.detail_distance < 0.0
            || !camera.is_finite()
        {
            return Err(TerrainError::NonFiniteValue);
        }
        let root_stride = size / cells;
        let spacing = self.config().vertex_spacing();
        // Height ranges are scanned once per region, not once per patch.
        let ranges: std::collections::HashMap<RegionCoord, (f32, f32)> = self
            .regions()
            .map(|region| (region.coord(), region.height_range()))
            .collect();

        let mut leaves: Vec<TerrainPatch> = Vec::new();
        let mut heap = BinaryHeap::new();
        let mut count = 0usize;
        for region in self.regions() {
            let coord = region.coord();
            let patch = TerrainPatch {
                region: coord,
                origin: (
                    i64::from(coord.x) * i64::from(size),
                    i64::from(coord.z) * i64::from(size),
                ),
                stride: root_stride,
                cells,
            };
            count += 1;
            heap.push(Candidate {
                priority: split_priority(&patch, camera, spacing, settings, &ranges),
                patch,
            });
        }
        if count > settings.max_patches {
            return Err(TerrainError::InvalidLodSettings);
        }

        while let Some(Candidate { priority, patch }) = heap.pop() {
            let can_split = patch.stride > 1 && priority > 1.0 && count + 3 <= settings.max_patches;
            if !can_split {
                leaves.push(patch);
                continue;
            }
            count += 3;
            for child in patch.children() {
                heap.push(Candidate {
                    priority: split_priority(&child, camera, spacing, settings, &ranges),
                    patch: child,
                });
            }
        }
        leaves.sort_by(|a, b| b.stride.cmp(&a.stride).then_with(|| a.cmp(b)));
        Ok(leaves)
    }

    /// Builds the renderable mesh of one patch.
    ///
    /// Quads that touch a hole or unallocated space are left out. Every
    /// emitted quad edge on the patch border gets a skirt `skirt_depth` deep.
    pub fn build_patch_mesh(
        &self,
        patch: &TerrainPatch,
        palette: &TerrainPalette,
        skirt_depth: f32,
    ) -> Result<PatchMesh, TerrainError> {
        if !skirt_depth.is_finite() || skirt_depth < 0.0 {
            return Err(TerrainError::NonFiniteValue);
        }
        if patch.stride == 0 || !patch.stride.is_power_of_two() || patch.cells == 0 {
            return Err(TerrainError::InvalidLodSettings);
        }
        let n = patch.cells as usize + 1;
        let stride = i64::from(patch.stride);
        let spacing = self.config().vertex_spacing();
        let (ox, oz) = patch.origin;
        let mut mesh = PatchMesh::default();

        // Grid vertices; `None` where no data exists.
        let mut grid: Vec<Option<u32>> = Vec::with_capacity(n * n);
        for j in 0..n {
            for i in 0..n {
                let gx = ox + i as i64 * stride;
                let gz = oz + j as i64 * stride;
                let Some(vertex) = self.vertex(gx, gz) else {
                    grid.push(None);
                    continue;
                };
                let normal = self.strided_normal(gx, gz, stride, vertex.height);
                mesh.positions
                    .push([gx as f32 * spacing, vertex.height, gz as f32 * spacing]);
                mesh.normals.push([normal.x, normal.y, normal.z]);
                mesh.colors
                    .push(palette.shade(vertex.control, vertex.color, normal));
                grid.push(Some((mesh.positions.len() - 1) as u32));
            }
        }

        let cells = patch.cells as usize;
        let mut solid = vec![false; cells * cells];
        for j in 0..cells {
            for i in 0..cells {
                let qx = ox + i as i64 * stride;
                let qz = oz + j as i64 * stride;
                let corners = [
                    grid[j * n + i],
                    grid[j * n + i + 1],
                    grid[(j + 1) * n + i],
                    grid[(j + 1) * n + i + 1],
                ];
                let [Some(p00), Some(p10), Some(p01), Some(p11)] = corners else {
                    continue;
                };
                if self.block_has_hole(qx, qz, stride) {
                    continue;
                }
                solid[j * cells + i] = true;
                mesh.indices
                    .extend_from_slice(&[p00, p01, p11, p00, p11, p10]);
            }
        }
        mesh.surface_triangles = mesh.indices.len() / 3;

        if skirt_depth > 0.0 {
            let at = |i: usize, j: usize| grid[j * n + i].unwrap_or(0);
            let last = cells - 1;
            for j in 0..cells {
                for i in 0..cells {
                    if !solid[j * cells + i] {
                        continue;
                    }
                    // Only patch borders can meet a neighbour with another
                    // stride, so only they get skirts.
                    if j == 0 {
                        add_skirt(&mut mesh, at(i, j), at(i + 1, j), skirt_depth);
                    }
                    if j == last {
                        add_skirt(&mut mesh, at(i + 1, j + 1), at(i, j + 1), skirt_depth);
                    }
                    if i == 0 {
                        add_skirt(&mut mesh, at(i, j + 1), at(i, j), skirt_depth);
                    }
                    if i == last {
                        add_skirt(&mut mesh, at(i + 1, j), at(i + 1, j + 1), skirt_depth);
                    }
                }
            }
        }
        Ok(mesh)
    }

    /// Whether any vertex of the `step x step` block at `(qx, qz)` is a
    /// hole. Reads the region's control slice directly when the block lies
    /// in one region (always the case for stride-aligned patches).
    fn block_has_hole(&self, qx: i64, qz: i64, step: i64) -> bool {
        let Some((coord, x, z)) = self.config().locate_vertex(qx, qz) else {
            return true;
        };
        let size = i64::from(self.config().region_size());
        let Some(region) = self.region(coord) else {
            return true;
        };
        if i64::from(x) + step > size || i64::from(z) + step > size {
            return self.coarse_quad(qx, qz, step).is_none();
        }
        let control = region.control();
        let row = size as usize;
        (0..step as usize).any(|dz| {
            let start = (z as usize + dz) * row + x as usize;
            control[start..start + step as usize]
                .iter()
                .any(|word| word.is_hole())
        })
    }

    fn strided_normal(&self, gx: i64, gz: i64, stride: i64, center: f32) -> Vec3 {
        let sample = |x: i64, z: i64| self.vertex_height(x, z).unwrap_or(center);
        let dx = sample(gx + stride, gz) - sample(gx - stride, gz);
        let dz = sample(gx, gz + stride) - sample(gx, gz - stride);
        let spacing = self.config().vertex_spacing() * stride as f32;
        Vec3::new(-dx, 2.0 * spacing, -dz).normalized()
    }
}

/// Appends a vertical strip hanging `depth` below the edge `a -> b`.
fn add_skirt(mesh: &mut PatchMesh, a: u32, b: u32, depth: f32) {
    let base = mesh.positions.len() as u32;
    for index in [a, b] {
        let mut position = mesh.positions[index as usize];
        position[1] -= depth;
        let normal = mesh.normals[index as usize];
        let color = mesh.colors[index as usize];
        mesh.positions.push(position);
        mesh.normals.push(normal);
        mesh.colors.push(color);
    }
    mesh.indices
        .extend_from_slice(&[a, b, base + 1, a, base + 1, base]);
}

/// Greater than one when the patch is close enough to be split.
fn split_priority(
    patch: &TerrainPatch,
    camera: Vec3,
    spacing: f32,
    settings: &LodSettings,
    ranges: &std::collections::HashMap<RegionCoord, (f32, f32)>,
) -> f32 {
    let (min, max) = patch.world_rect(spacing);
    let (low, high) = ranges.get(&patch.region).copied().unwrap_or((0.0, 0.0));
    let dx = (min[0] - camera.x).max(camera.x - max[0]).max(0.0);
    let dz = (min[1] - camera.z).max(camera.z - max[1]).max(0.0);
    let dy = (low - camera.y).max(camera.y - high).max(0.0);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let size = max[0] - min[0];
    let threshold = settings.detail_distance * size;
    if distance <= f32::EPSILON {
        f32::MAX
    } else {
        threshold / distance
    }
}
