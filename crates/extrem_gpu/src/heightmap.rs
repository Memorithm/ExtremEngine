//! Opt-in heightmap terrain: regions of terrain kept on the GPU as height, colour and hole
//! textures, expanded by a compute pass into ordinary mesh vertices and indices.
//!
//! The expanded terrain is drawn by the renderer's own mesh pipelines, in every pass that
//! draws meshes: sun and cascaded shadows (cast and received), spot shadows, the geometry
//! prepass, pool reflection, submerged surfaces and the main opaque pass, with the same
//! materials, environment lighting and clustered local lights as any other draw.
//!
//! Nothing here is created until [`crate::MeshRenderer::set_heightmap`] receives a layer, so
//! frames that never use it go through exactly the same pipelines and passes as before.
//!
//! Triangulation matches the CPU patch mesher: each quad is split along the diagonal from its
//! minimum corner to its maximum corner, normals are central differences at the patch stride,
//! a drawn quad holding a hole or missing a corner is removed whole, and solid border quads
//! carry vertical skirts. Vertex colours come from the tile, one per sample.
use crate::mesh_data::MeshError;
use crate::mesh_safety::GpuScopes;
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Upper bound on patches in one layer.
pub const MAX_HEIGHTMAP_PATCHES: usize = 4096;
/// Upper bound on tiles in one layer.
pub const MAX_HEIGHTMAP_TILES: usize = 1024;
/// Upper bound on quads along one side of a patch.
pub const MAX_HEIGHTMAP_PATCH_CELLS: u32 = 256;
/// Largest texture side a tile may need, including its apron.
pub const MAX_HEIGHTMAP_TEXTURE_SIDE: u32 = 8192;

const PATCH_STRIDE: u64 = 16;
const TILE_UNIFORM_BYTES: u64 = 32;
const LAYER_UNIFORM_BYTES: u64 = 32;
/// Bytes per expanded vertex: position, linear colour and normal, as regular meshes.
const VERTEX_BYTES: u64 = 36;

/// One square block of terrain samples, normally one terrain region plus its far edge.
///
/// Equality compares layout, samples and identity, not versions or dirty rectangles.
#[derive(Clone, Debug)]
pub struct HeightmapTile {
    origin: [f32; 2],
    spacing: f32,
    size: u32,
    apron: u32,
    heights: Vec<f32>,
    colors: Vec<[u8; 4]>,
    holes: Vec<u8>,
    identity: Option<u64>,
    /// Unique per constructed tile; lets the GPU check a dirty rectangle's base.
    version: u64,
    /// Changed texels relative to the tile of version `.0`.
    dirty: Option<(u64, [u32; 4])>,
}

impl PartialEq for HeightmapTile {
    fn eq(&self, other: &Self) -> bool {
        self.same_layout(other)
            && self.identity == other.identity
            && self.heights == other.heights
            && self.colors == other.colors
            && self.holes == other.holes
    }
}

static NEXT_TILE_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl HeightmapTile {
    /// Validates a tile.
    ///
    /// - `origin`: world X/Z of sample `(0, 0)`; `spacing`: world distance between samples.
    /// - `size`: quads per side, a power of two; the tile holds `(size + 1)²` samples.
    /// - `apron`: extra samples around the tile, read only for normals (use the largest patch
    ///   stride so coarse normals match the neighbouring data).
    /// - `heights`: `(size + 1 + 2 * apron)²` finite heights, row-major with Z rows; sample
    ///   `(x, z)` is at `(z + apron) * side + x + apron`.
    /// - `colors`: `(size + 1)²` sRGB-encoded colours, one per sample; alpha is ignored.
    /// - `holes`: `size²` flags; non-zero removes the quad whose minimum corner is `(x, z)`.
    pub fn new(
        origin: [f32; 2],
        spacing: f32,
        size: u32,
        apron: u32,
        heights: Vec<f32>,
        colors: Vec<[u8; 4]>,
        holes: Vec<u8>,
    ) -> Result<Self, MeshError> {
        if !origin.iter().all(|v| v.is_finite()) || !spacing.is_finite() || spacing <= 0.0 {
            return Err(MeshError::InvalidVertex);
        }
        let side = u64::from(size) + 1 + 2 * u64::from(apron);
        if !size.is_power_of_two() || side > u64::from(MAX_HEIGHTMAP_TEXTURE_SIDE) {
            return Err(MeshError::InvalidExtent);
        }
        let samples = (u64::from(size) + 1).pow(2);
        if heights.len() as u64 != side * side
            || colors.len() as u64 != samples
            || holes.len() as u64 != u64::from(size).pow(2)
        {
            return Err(MeshError::InvalidExtent);
        }
        if heights.iter().any(|h| !h.is_finite()) {
            return Err(MeshError::InvalidVertex);
        }
        Ok(Self {
            origin,
            spacing,
            size,
            apron,
            heights,
            colors,
            holes,
            identity: None,
            version: NEXT_TILE_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            dirty: None,
        })
    }

    /// Gives the tile a stable identity, for example its region. A later tile with the same
    /// identity replaces this one on the GPU; with [`Self::with_dirty`] only the changed
    /// texels are uploaded.
    pub fn with_identity(mut self, identity: u64) -> Self {
        self.identity = Some(identity);
        self
    }

    /// Declares that this tile differs from `base` only inside `[x0, z0, x1, z1]`
    /// (inclusive) of the height texture, apron included. When the GPU still holds `base`
    /// under the same identity, colours are re-uploaded over the same samples, heights over
    /// the rectangle and the hole mask as a whole; otherwise the tile is uploaded whole.
    pub fn with_dirty(mut self, base: &HeightmapTile, rect: [u32; 4]) -> Result<Self, MeshError> {
        let last = self.side() - 1;
        if rect[0] > rect[2] || rect[1] > rect[3] || rect[2] > last || rect[3] > last {
            return Err(MeshError::IndexOutOfBounds);
        }
        self.dirty = Some((base.version, rect));
        Ok(self)
    }

    pub fn identity(&self) -> Option<u64> {
        self.identity
    }

    /// Changed rectangle of the height texture, if this tile was declared as an update.
    pub fn dirty(&self) -> Option<[u32; 4]> {
        self.dirty.map(|(_, rect)| rect)
    }

    fn same_layout(&self, other: &HeightmapTile) -> bool {
        self.origin == other.origin
            && self.spacing == other.spacing
            && self.size == other.size
            && self.apron == other.apron
    }

    pub fn origin(&self) -> [f32; 2] {
        self.origin
    }

    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    /// Quads per side.
    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn apron(&self) -> u32 {
        self.apron
    }

    /// Heights, apron included, row-major with Z rows.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// sRGB-encoded colour of every sample.
    pub fn colors(&self) -> &[[u8; 4]] {
        &self.colors
    }

    /// Hole flag of every quad.
    pub fn holes(&self) -> &[u8] {
        &self.holes
    }

    fn side(&self) -> u32 {
        self.size + 1 + 2 * self.apron
    }
}

/// One drawn patch: `cells × cells` quads of a tile, `stride` samples apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HeightmapPatch {
    /// Index into [`HeightmapLayer::tiles`].
    pub tile: usize,
    /// Minimum sample of the patch inside the tile.
    pub origin: [u32; 2],
    pub stride: u32,
}

/// Everything the heightmap pipeline draws in one frame.
#[derive(Clone, Debug, Default)]
pub struct HeightmapLayer {
    /// Tiles stay resident on the GPU while a later layer references the same `Arc`.
    pub tiles: Vec<Arc<HeightmapTile>>,
    pub patches: Vec<HeightmapPatch>,
    /// Quads along one side of every patch.
    pub cells: u32,
    /// Depth of the crack-hiding skirts, in world units.
    pub skirt_depth: f32,
    /// Material of the whole layer, as for a regular draw. `None` keeps the vertex-colour
    /// model, which neither casts nor receives sun shadows, like any draw without material.
    pub material: Option<crate::PbrMaterial>,
    /// Blinn-Phong shininess used without material.
    pub shininess: f32,
}

impl HeightmapLayer {
    /// Vertices written per patch: the grid plus two per border segment for skirts.
    pub(crate) fn vertices_per_patch(&self) -> u64 {
        let n = u64::from(self.cells) + 1;
        n * n + 8 * u64::from(self.cells)
    }

    /// Indices written per patch: two triangles per quad and per border segment.
    pub(crate) fn indices_per_patch(&self) -> u64 {
        let cells = u64::from(self.cells);
        6 * (cells * cells + 4 * cells)
    }

    /// Checks limits, tile indices and that every patch stays inside its tile.
    pub fn validate(&self) -> Result<(), MeshError> {
        if self.patches.len() > MAX_HEIGHTMAP_PATCHES || self.tiles.len() > MAX_HEIGHTMAP_TILES {
            return Err(MeshError::Capacity);
        }
        if !self.skirt_depth.is_finite() || self.skirt_depth < 0.0 {
            return Err(MeshError::InvalidVertex);
        }
        if !self.shininess.is_finite() || self.shininess < 0.0 {
            return Err(MeshError::InvalidColor);
        }
        if let Some(material) = self.material {
            material.validate()?;
            // Patterns that displace vertices or select special passes need their own meshes.
            if matches!(
                material.pattern,
                crate::SurfacePattern::Water
                    | crate::SurfacePattern::Pool
                    | crate::SurfacePattern::Sky
                    | crate::SurfacePattern::Foliage
            ) {
                return Err(MeshError::InvalidColor);
            }
        }
        if self.patches.is_empty() {
            return Ok(());
        }
        let mut identities: Vec<u64> = self.tiles.iter().filter_map(|t| t.identity).collect();
        identities.sort_unstable();
        if identities.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(MeshError::InvalidExtent);
        }
        if self.cells == 0 || self.cells > MAX_HEIGHTMAP_PATCH_CELLS {
            return Err(MeshError::InvalidExtent);
        }
        for patch in &self.patches {
            let tile = self
                .tiles
                .get(patch.tile)
                .ok_or(MeshError::IndexOutOfBounds)?;
            let span = u64::from(patch.stride) * u64::from(self.cells);
            // Strides are powers of two and origins are stride-aligned, as in the level of
            // detail quadtree, so a coarse quad is one texel of a hole mip level.
            if !patch.stride.is_power_of_two()
                || patch.origin[0] % patch.stride != 0
                || patch.origin[1] % patch.stride != 0
                || u64::from(patch.origin[0]) + span > u64::from(tile.size)
                || u64::from(patch.origin[1]) + span > u64::from(tile.size)
            {
                return Err(MeshError::IndexOutOfBounds);
            }
        }
        Ok(())
    }
}

struct ResidentTile {
    source: Arc<HeightmapTile>,
    group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    textures: [wgpu::Texture; 3],
    /// World-space height range of the tile's samples, skirts excluded.
    heights: (f32, f32),
}

/// Expanded geometry of the current layer.
struct Expanded {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Capacity in patches of both buffers, for patches of `cells` quads.
    capacity: u64,
    cells: u32,
}

pub(crate) struct Heightmap {
    vertices_pipeline: wgpu::ComputePipeline,
    indices_pipeline: wgpu::ComputePipeline,
    tile_layout: wgpu::BindGroupLayout,
    layer_uniforms: wgpu::Buffer,
    patches: wgpu::Buffer,
    tiles: Vec<ResidentTile>,
    expanded: Option<Expanded>,
    index_count: u32,
    instance: [f32; 24],
    material: Option<crate::PbrMaterial>,
    bounds: Option<crate::frustum::Aabb>,
    /// World bounds of every patch in slot order, `indices_per_patch` indices each.
    patch_bounds: Vec<crate::frustum::Aabb>,
    indices_per_patch: u32,
    signature: u64,
}

/// WGSL of the expansion pass.
pub(crate) fn shader_source() -> &'static str {
    include_str!("shaders/mesh/heightmap.wgsl")
}

impl Heightmap {
    pub(crate) fn new(device: &wgpu::Device) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine heightmap expansion"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let compute = wgpu::ShaderStages::COMPUTE;
        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: compute,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: compute,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Heightmap layer"),
            entries: &[
                buffer(0, wgpu::BufferBindingType::Uniform),
                buffer(1, storage(true)),
                buffer(2, storage(false)),
                buffer(3, storage(false)),
            ],
        });
        let tile_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Heightmap tile"),
            entries: &[
                buffer(0, wgpu::BufferBindingType::Uniform),
                texture(1, wgpu::TextureSampleType::Float { filterable: false }),
                texture(2, wgpu::TextureSampleType::Float { filterable: true }),
                texture(3, wgpu::TextureSampleType::Uint),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Heightmap expansion"),
            bind_group_layouts: &[Some(&layer_layout), Some(&tile_layout)],
            immediate_size: 0,
        });
        let pipeline = |label, entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let vertices_pipeline = pipeline("Heightmap vertex expansion", "expand_vertices");
        let indices_pipeline = pipeline("Heightmap index expansion", "expand_indices");
        let layer_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Heightmap layer uniforms"),
            size: LAYER_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let patches = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Heightmap patches"),
            size: MAX_HEIGHTMAP_PATCHES as u64 * PATCH_STRIDE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            vertices_pipeline,
            indices_pipeline,
            tile_layout,
            layer_uniforms,
            patches,
            tiles: Vec::new(),
            expanded: None,
            index_count: 0,
            instance: [0.0; 24],
            material: None,
            bounds: None,
            patch_bounds: Vec::new(),
            indices_per_patch: 0,
            signature: 0,
        })
    }

    /// Replaces the drawn layer and expands it on the GPU. Tiles no longer referenced are
    /// released; new ones uploaded, updated tiles patched over their dirty rectangle.
    pub(crate) fn set_layer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layer: &HeightmapLayer,
    ) -> Result<(), MeshError> {
        layer.validate()?;
        let scope = GpuScopes::new(device);
        let same_identity =
            |a: &HeightmapTile, b: &HeightmapTile| a.identity.is_some() && a.identity == b.identity;
        self.tiles.retain(|t| {
            layer
                .tiles
                .iter()
                .any(|s| Arc::ptr_eq(s, &t.source) || same_identity(s, &t.source))
        });
        let mut resident = Vec::with_capacity(layer.tiles.len());
        for tile in &layer.tiles {
            let index =
                if let Some(i) = self.tiles.iter().position(|t| Arc::ptr_eq(&t.source, tile)) {
                    i
                } else if let Some(i) = self
                    .tiles
                    .iter()
                    .position(|t| same_identity(&t.source, tile))
                {
                    let held = &self.tiles[i].source;
                    let partial = tile
                        .dirty
                        .filter(|(base, _)| *base == held.version && tile.same_layout(held));
                    match partial {
                        Some((_, rect)) => {
                            write_dirty(queue, &self.tiles[i].textures, tile, rect);
                            self.tiles[i].source = Arc::clone(tile);
                            self.tiles[i].heights = height_range(tile);
                        }
                        None => {
                            self.tiles[i] = upload_tile(device, queue, &self.tile_layout, tile)?;
                        }
                    }
                    i
                } else {
                    self.tiles
                        .push(upload_tile(device, queue, &self.tile_layout, tile)?);
                    self.tiles.len() - 1
                };
            resident.push(index);
        }

        let mut order: Vec<usize> = (0..layer.patches.len()).collect();
        order.sort_by_key(|&i| layer.patches[i].tile);
        let mut bytes = Vec::with_capacity(order.len() * PATCH_STRIDE as usize);
        // `(resident tile, first slot, patch count)` in slot order.
        let mut batches: Vec<(usize, u32, u32)> = Vec::new();
        let mut bounds: Option<crate::frustum::Aabb> = None;
        let mut patch_bounds = Vec::with_capacity(order.len());
        for (slot, &i) in order.iter().enumerate() {
            let patch = &layer.patches[i];
            for value in [patch.origin[0], patch.origin[1], patch.stride, 0] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            let tile = resident[patch.tile];
            let slot = slot as u32;
            match batches.last_mut() {
                Some((last, _, count)) if *last == tile => *count += 1,
                _ => batches.push((tile, slot, 1)),
            }
            let source = &self.tiles[tile].source;
            let (low, high) = self.tiles[tile].heights;
            let span = (patch.stride * layer.cells) as f32 * source.spacing;
            let min = [
                source.origin[0] + patch.origin[0] as f32 * source.spacing,
                low - layer.skirt_depth,
                source.origin[1] + patch.origin[1] as f32 * source.spacing,
            ];
            let max = [min[0] + span, high, min[2] + span];
            patch_bounds.push(crate::frustum::Aabb { min, max });
            bounds = Some(match bounds {
                Some(b) => crate::frustum::Aabb {
                    min: std::array::from_fn(|k| b.min[k].min(min[k])),
                    max: std::array::from_fn(|k| b.max[k].max(max[k])),
                },
                None => crate::frustum::Aabb { min, max },
            });
        }

        let count = order.len() as u64;
        let vertices = count * layer.vertices_per_patch();
        let indices = count * layer.indices_per_patch();
        let limit: u64 = device.limits().max_storage_buffer_binding_size;
        if vertices * VERTEX_BYTES > limit || indices * 4 > limit || indices > u64::from(u32::MAX) {
            return Err(MeshError::Capacity);
        }
        if count > 0 {
            queue.write_buffer(&self.patches, 0, &bytes);
            let mut uniforms = Vec::with_capacity(LAYER_UNIFORM_BYTES as usize);
            for value in [
                layer.cells,
                layer.vertices_per_patch() as u32,
                layer.indices_per_patch() as u32,
                0,
            ] {
                uniforms.extend_from_slice(&value.to_le_bytes());
            }
            for value in [layer.skirt_depth, 0.0, 0.0, 0.0] {
                uniforms.extend_from_slice(&value.to_le_bytes());
            }
            queue.write_buffer(&self.layer_uniforms, 0, &uniforms);
            if self
                .expanded
                .as_ref()
                .is_none_or(|e| e.capacity < count || e.cells != layer.cells)
            {
                let capacity = count.next_power_of_two().min(MAX_HEIGHTMAP_PATCHES as u64);
                let capacity = capacity.max(count);
                let make = |label, size, usage| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size,
                        usage: wgpu::BufferUsages::STORAGE | usage,
                        mapped_at_creation: false,
                    })
                };
                self.expanded = Some(Expanded {
                    vertices: make(
                        "Heightmap expanded vertices",
                        (capacity * layer.vertices_per_patch() * VERTEX_BYTES).min(limit),
                        wgpu::BufferUsages::VERTEX,
                    ),
                    indices: make(
                        "Heightmap expanded indices",
                        (capacity * layer.indices_per_patch() * 4).min(limit),
                        wgpu::BufferUsages::INDEX,
                    ),
                    capacity,
                    cells: layer.cells,
                });
            }
            for &(tile, first, _) in &batches {
                write_tile_uniforms(
                    queue,
                    &self.tiles[tile].uniforms,
                    &self.tiles[tile].source,
                    first,
                );
            }
            if let Some(expanded) = &self.expanded {
                let layer_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Heightmap layer"),
                    layout: &self.vertices_pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.layer_uniforms.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.patches.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: expanded.vertices.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: expanded.indices.as_entire_binding(),
                        },
                    ],
                });
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Heightmap expansion"),
                });
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("Heightmap expansion"),
                        timestamp_writes: None,
                    });
                    pass.set_bind_group(0, &layer_group, &[]);
                    let items = [
                        (&self.vertices_pipeline, layer.vertices_per_patch()),
                        (&self.indices_pipeline, layer.indices_per_patch() / 6),
                    ];
                    for (pipeline, work) in items {
                        pass.set_pipeline(pipeline);
                        for &(tile, _, patches) in &batches {
                            pass.set_bind_group(1, &self.tiles[tile].group, &[]);
                            pass.dispatch_workgroups(work.div_ceil(64) as u32, patches, 1);
                        }
                    }
                }
                queue.submit([encoder.finish()]);
            }
        }
        scope.check()?;
        self.index_count = indices as u32;
        self.bounds = bounds;
        self.patch_bounds = patch_bounds;
        self.indices_per_patch = layer.indices_per_patch() as u32;
        self.material = layer.material;
        let packed = layer
            .material
            .map_or([layer.shininess, 0.0, 0.0, 0.0], crate::PbrMaterial::packed);
        let identity = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        self.instance = std::array::from_fn(|i| match i {
            0..16 => identity[i],
            16..20 => 1.0,
            _ => packed[i - 20],
        });
        self.signature = surface_signature(layer, &self.instance);
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.index_count == 0
    }

    /// Instance attributes of the layer: identity model, white tint and packed material.
    pub(crate) fn instance(&self) -> &[f32; 24] {
        &self.instance
    }

    pub(crate) fn material(&self) -> Option<crate::PbrMaterial> {
        self.material
    }

    /// World bounds of every drawn patch, skirts included.
    pub(crate) fn bounds(&self) -> Option<crate::frustum::Aabb> {
        self.bounds
    }

    /// Changes with the surface itself: samples, covered area or material, not with the level
    /// of detail a camera selects.
    pub(crate) fn signature(&self) -> u64 {
        self.signature
    }

    /// Like [`Self::draw`], for the patches whose world bounds pass `seen` only.
    pub(crate) fn draw_seen(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instance: u32,
        seen: impl Fn(&crate::frustum::Aabb) -> bool,
    ) {
        let Some(expanded) = self.expanded.as_ref().filter(|_| self.index_count > 0) else {
            return;
        };
        pass.set_vertex_buffer(0, expanded.vertices.slice(..));
        pass.set_index_buffer(expanded.indices.slice(..), wgpu::IndexFormat::Uint32);
        for run in seen_runs(&self.patch_bounds, seen) {
            pass.draw_indexed(
                run.start * self.indices_per_patch..run.end * self.indices_per_patch,
                0,
                instance..instance + 1,
            );
        }
    }

    /// Draws the expanded terrain with whatever mesh pipeline the pass has bound, as
    /// instance `instance` of the pass's instance buffer. Returns the draw calls encoded.
    /// Expanded vertices, bound again as the prepass's previous positions:
    /// the terrain does not deform between frames.
    pub(crate) fn vertices(&self) -> Option<&wgpu::Buffer> {
        self.expanded.as_ref().map(|expanded| &expanded.vertices)
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, instance: u32) -> usize {
        let Some(expanded) = self.expanded.as_ref().filter(|_| self.index_count > 0) else {
            return 0;
        };
        pass.set_vertex_buffer(0, expanded.vertices.slice(..));
        pass.set_index_buffer(expanded.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, instance..instance + 1);
        1
    }
}

/// Consecutive patches passing `seen`, as ranges of slots.
fn seen_runs(
    bounds: &[crate::frustum::Aabb],
    seen: impl Fn(&crate::frustum::Aabb) -> bool,
) -> Vec<std::ops::Range<u32>> {
    let mut runs: Vec<std::ops::Range<u32>> = Vec::new();
    for (slot, _) in (0u32..).zip(bounds).filter(|(_, b)| seen(b)) {
        match runs.last_mut() {
            Some(run) if run.end == slot => run.end += 1,
            _ => runs.push(slot..slot + 1),
        }
    }
    runs
}

/// Fingerprint of a square of samples that adds up: the squares of any
/// subdivision sum to the fingerprint of the whole, other areas differ.
fn area_fingerprint(origin: [u32; 2], span: u32) -> u64 {
    // A scrambled primitive per axis; the area is the product of its differences.
    let mix = |axis: u64, at: u32| {
        let mut v = (u64::from(at) + (axis << 32)).wrapping_add(1);
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        v ^ (v >> 31)
    };
    let side = |axis: usize| {
        let start = origin[axis];
        mix(axis as u64, start + span).wrapping_sub(mix(axis as u64, start))
    };
    side(0).wrapping_mul(side(1))
}

fn surface_signature(layer: &HeightmapLayer, instance: &[f32; 24]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut tiles: Vec<(u64, u64)> = layer.tiles.iter().map(|t| (t.version, 0)).collect();
    for patch in &layer.patches {
        let area = &mut tiles[patch.tile].1;
        *area = area.wrapping_add(area_fingerprint(patch.origin, patch.stride * layer.cells));
    }
    tiles.retain(|(_, covered)| *covered > 0);
    tiles.sort_unstable();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    tiles.hash(&mut hash);
    for value in instance {
        value.to_bits().hash(&mut hash);
    }
    hash.finish()
}

fn height_range(tile: &HeightmapTile) -> (f32, f32) {
    tile.heights
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &h| {
            (lo.min(h), hi.max(h))
        })
}

fn write_tile_uniforms(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    tile: &HeightmapTile,
    first_slot: u32,
) {
    let mut bytes = Vec::with_capacity(TILE_UNIFORM_BYTES as usize);
    for value in [tile.origin[0], tile.origin[1], tile.spacing, 0.0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [tile.size, tile.apron, first_slot, 0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    queue.write_buffer(buffer, 0, &bytes);
}

fn upload_tile(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    tile: &Arc<HeightmapTile>,
) -> Result<ResidentTile, MeshError> {
    let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Heightmap tile uniforms"),
        size: TILE_UNIFORM_BYTES,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let make = |label, side: u32, mips: u32, format, bytes: &[u8]| {
        device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
    };
    let heights: Vec<u8> = tile.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    let colors: Vec<u8> = tile.colors.iter().flatten().copied().collect();
    let textures = [
        make(
            "Heightmap heights",
            tile.side(),
            1,
            wgpu::TextureFormat::R32Float,
            &heights,
        ),
        make(
            "Heightmap colours",
            tile.size + 1,
            1,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            &colors,
        ),
        make(
            "Heightmap holes",
            tile.size,
            tile.size.ilog2() + 1,
            wgpu::TextureFormat::R8Uint,
            &hole_levels(tile.size, &tile.holes).concat(),
        ),
    ];
    let views: Vec<wgpu::TextureView> = textures
        .iter()
        .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Heightmap tile"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&views[2]),
            },
        ],
    });
    Ok(ResidentTile {
        source: Arc::clone(tile),
        group,
        uniforms,
        textures,
        heights: height_range(tile),
    })
}

/// Uploads the dirty rectangle of heights and colours and the whole hole mask.
fn write_dirty(
    queue: &wgpu::Queue,
    textures: &[wgpu::Texture; 3],
    tile: &HeightmapTile,
    rect: [u32; 4],
) {
    let write = |texture: &wgpu::Texture,
                 origin: [u32; 2],
                 extent: [u32; 2],
                 bytes: &[u8],
                 texel: u32,
                 mip: u32| {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: mip,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(extent[0] * texel),
                rows_per_image: Some(extent[1]),
            },
            wgpu::Extent3d {
                width: extent[0],
                height: extent[1],
                depth_or_array_layers: 1,
            },
        );
    };
    let side = tile.side() as usize;
    let [x0, z0, x1, z1] = rect;
    let mut heights = Vec::with_capacity(((x1 - x0 + 1) * (z1 - z0 + 1) * 4) as usize);
    for z in z0..=z1 {
        let row = z as usize * side;
        for h in &tile.heights[row + x0 as usize..=row + x1 as usize] {
            heights.extend_from_slice(&h.to_le_bytes());
        }
    }
    write(
        &textures[0],
        [x0, z0],
        [x1 - x0 + 1, z1 - z0 + 1],
        &heights,
        4,
        0,
    );

    // Colour samples are the height texels shifted by the apron.
    let a = tile.apron;
    let clamp = |v: u32| v.saturating_sub(a).min(tile.size);
    let (cx0, cz0, cx1, cz1) = (clamp(x0), clamp(z0), clamp(x1), clamp(z1));
    if x1 >= a && z1 >= a && x0 <= a + tile.size && z0 <= a + tile.size {
        let samples = tile.size as usize + 1;
        let mut colors = Vec::with_capacity(((cx1 - cx0 + 1) * (cz1 - cz0 + 1) * 4) as usize);
        for z in cz0..=cz1 {
            let row = z as usize * samples;
            for c in &tile.colors[row + cx0 as usize..=row + cx1 as usize] {
                colors.extend_from_slice(c);
            }
        }
        write(
            &textures[1],
            [cx0, cz0],
            [cx1 - cx0 + 1, cz1 - cz0 + 1],
            &colors,
            4,
            0,
        );
    }

    for (mip, level) in hole_levels(tile.size, &tile.holes).iter().enumerate() {
        let side = (tile.size >> mip).max(1);
        write(&textures[2], [0, 0], [side, side], level, 1, mip as u32);
    }
}

/// Hole mip chain: texel `(x, z)` of level `k` is non-zero when any quad of the aligned
/// `2^k × 2^k` block is open, which is how the CPU mesher rejects a coarse quad.
pub(crate) fn hole_levels(size: u32, holes: &[u8]) -> Vec<Vec<u8>> {
    let mut levels = vec![holes.iter().map(|h| u8::from(*h != 0)).collect::<Vec<u8>>()];
    let mut side = size as usize;
    while side > 1 {
        let previous = levels.last().map(Vec::as_slice).unwrap_or_default();
        let half = side / 2;
        let mut next = vec![0u8; half * half];
        for z in 0..half {
            for x in 0..half {
                let at = |dx: usize, dz: usize| previous[(2 * z + dz) * side + 2 * x + dx];
                next[z * half + x] = at(0, 0) | at(1, 0) | at(0, 1) | at(1, 1);
            }
        }
        levels.push(next);
        side = half;
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(size: u32, apron: u32) -> HeightmapTile {
        let side = (size + 1 + 2 * apron) as usize;
        let samples = ((size + 1) * (size + 1)) as usize;
        HeightmapTile::new(
            [0.0, 0.0],
            1.0,
            size,
            apron,
            vec![0.0; side * side],
            vec![[255; 4]; samples],
            vec![0; (size * size) as usize],
        )
        .unwrap()
    }

    #[test]
    fn tiles_reject_wrong_lengths_and_non_finite_heights() {
        let good = tile(4, 1);
        assert_eq!(good.side(), 7);
        let mut heights = vec![0.0; 49];
        heights[3] = f32::NAN;
        assert_eq!(
            HeightmapTile::new([0.0; 2], 1.0, 4, 1, heights, vec![[0; 4]; 25], vec![0; 16]),
            Err(MeshError::InvalidVertex)
        );
        assert_eq!(
            HeightmapTile::new(
                [0.0; 2],
                1.0,
                4,
                1,
                vec![0.0; 48],
                vec![[0; 4]; 25],
                vec![0; 16]
            ),
            Err(MeshError::InvalidExtent)
        );
        assert_eq!(
            HeightmapTile::new(
                [0.0; 2],
                0.0,
                4,
                1,
                vec![0.0; 49],
                vec![[0; 4]; 25],
                vec![0; 16]
            ),
            Err(MeshError::InvalidVertex)
        );
    }

    #[test]
    fn layers_keep_patches_inside_their_tiles() {
        let mut layer = HeightmapLayer {
            tiles: vec![Arc::new(tile(8, 2))],
            patches: vec![HeightmapPatch {
                tile: 0,
                origin: [4, 0],
                stride: 1,
            }],
            cells: 4,
            skirt_depth: 1.0,
            material: None,
            shininess: 0.0,
        };
        assert_eq!(layer.validate(), Ok(()));
        layer.patches[0].stride = 2;
        assert_eq!(layer.validate(), Err(MeshError::IndexOutOfBounds));
        layer.patches[0] = HeightmapPatch {
            tile: 0,
            origin: [2, 0],
            stride: 4,
        };
        layer.cells = 1;
        assert_eq!(layer.validate(), Err(MeshError::IndexOutOfBounds));
        layer.cells = 4;
        layer.patches[0] = HeightmapPatch {
            tile: 1,
            origin: [0, 0],
            stride: 1,
        };
        assert_eq!(layer.validate(), Err(MeshError::IndexOutOfBounds));
    }

    #[test]
    fn seen_patches_merge_into_slot_runs() {
        let at = |x: f32| crate::frustum::Aabb {
            min: [x; 3],
            max: [x + 1.0; 3],
        };
        let bounds = [at(0.0), at(1.0), at(-5.0), at(2.0)];
        assert_eq!(seen_runs(&bounds, |b| b.min[0] >= 0.0), vec![0..2, 3..4]);
        assert!(seen_runs(&bounds, |_| false).is_empty());
    }

    #[test]
    fn surface_signature_ignores_the_level_of_detail() {
        let quarter = |x, z| HeightmapPatch {
            tile: 0,
            origin: [x, z],
            stride: 1,
        };
        let mut layer = HeightmapLayer {
            tiles: vec![Arc::new(tile(8, 2))],
            patches: vec![quarter(0, 0), quarter(4, 0), quarter(0, 4), quarter(4, 4)],
            cells: 4,
            skirt_depth: 1.0,
            material: None,
            shininess: 0.0,
        };
        let fine = surface_signature(&layer, &[0.0; 24]);
        layer.patches = vec![HeightmapPatch {
            stride: 2,
            ..quarter(0, 0)
        }];
        assert_eq!(surface_signature(&layer, &[0.0; 24]), fine);
        assert_ne!(surface_signature(&layer, &[1.0; 24]), fine);
        layer.patches[0].stride = 1;
        let corner = surface_signature(&layer, &[0.0; 24]);
        assert_ne!(corner, fine);
        // The same area elsewhere in the tile is another surface.
        layer.patches[0].origin = [4, 0];
        assert_ne!(surface_signature(&layer, &[0.0; 24]), corner);
        layer.patches[0].origin = [0, 0];
        layer.patches[0].stride = 2;
        layer.tiles = vec![Arc::new(tile(8, 2))];
        assert_ne!(surface_signature(&layer, &[0.0; 24]), fine);
    }

    #[test]
    fn hole_levels_mark_every_block_holding_an_open_quad() {
        let mut holes = vec![0u8; 16];
        holes[2 * 4 + 3] = 1;
        let levels = hole_levels(4, &holes);
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[1], vec![0, 0, 0, 1]);
        assert_eq!(levels[2], vec![1]);
    }

    #[test]
    fn shader_source_parses() {
        use wgpu::naga;
        let source = shader_source();
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }
}
