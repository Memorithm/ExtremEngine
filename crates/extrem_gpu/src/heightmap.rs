//! Opt-in heightmap terrain: regions of terrain kept on the GPU as height, colour and hole
//! textures, drawn by displacing one shared patch grid in the vertex stage.
//!
//! Nothing here is created until [`crate::MeshRenderer::set_heightmap`] receives a layer, so
//! frames that never use it go through exactly the same pipelines and passes as before. The
//! layer is drawn after the regular draws of the main opaque pass and into the geometry
//! prepass. Shading uses the frame's sun and the hemispherical fill of the legacy ambient;
//! terrain drawn this way neither casts nor receives sun shadows yet.
//!
//! Triangulation matches the CPU patch mesher: each quad is split along the diagonal from its
//! minimum corner to its maximum corner, normals are central differences at the patch stride,
//! and patch borders carry vertical skirts.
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

const GRID_STRIDE: u64 = 16;
const PATCH_STRIDE: u64 = 16;
const TILE_UNIFORM_BYTES: u64 = 32;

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
}

impl HeightmapLayer {
    /// Checks limits, tile indices and that every patch stays inside its tile.
    pub fn validate(&self) -> Result<(), MeshError> {
        if self.patches.len() > MAX_HEIGHTMAP_PATCHES || self.tiles.len() > MAX_HEIGHTMAP_TILES {
            return Err(MeshError::Capacity);
        }
        if !self.skirt_depth.is_finite() || self.skirt_depth < 0.0 {
            return Err(MeshError::InvalidVertex);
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
    _uniforms: wgpu::Buffer,
    _textures: [wgpu::Texture; 3],
}

struct Grid {
    cells: u32,
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    count: u32,
}

pub(crate) struct Heightmap {
    forward: wgpu::RenderPipeline,
    /// Main pass variant that also clears the reflection planes.
    reflective: Option<wgpu::RenderPipeline>,
    geometry: wgpu::RenderPipeline,
    frame_layout: wgpu::BindGroupLayout,
    frame_group: wgpu::BindGroup,
    tile_layout: wgpu::BindGroupLayout,
    previous_camera: wgpu::Buffer,
    patches: wgpu::Buffer,
    tiles: Vec<ResidentTile>,
    grid: Option<Grid>,
    skirt_depth: f32,
    /// `(resident tile, instance range)` in draw order.
    batches: Vec<(usize, std::ops::Range<u32>)>,
}

/// Full WGSL of the heightmap pipelines.
pub(crate) fn shader_source() -> String {
    format!(
        "{}\n{}",
        crate::mesh_shader::FORWARD,
        include_str!("shaders/mesh/heightmap.wgsl")
    )
}

impl Heightmap {
    pub(crate) fn new(
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        visibility: &wgpu::Buffer,
        scene_format: wgpu::TextureFormat,
    ) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine heightmap terrain"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, visibility, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Heightmap frame"),
            entries: &[
                uniform(0, both),
                uniform(1, wgpu::ShaderStages::VERTEX),
                wgpu::BindGroupLayoutEntry {
                    binding: 20,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let tile_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Heightmap tile"),
            entries: &[
                uniform(16, both),
                texture(
                    17,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture(
                    18,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::TextureSampleType::Float { filterable: true },
                ),
                texture(
                    19,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::TextureSampleType::Uint,
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Heightmap terrain"),
            bind_group_layouts: &[Some(&frame_layout), Some(&tile_layout)],
            immediate_size: 0,
        });
        let grid_attributes = wgpu::vertex_attr_array![0 => Uint32x4];
        let patch_attributes = wgpu::vertex_attr_array![1 => Uint32x4];
        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: GRID_STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &grid_attributes,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: PATCH_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &patch_attributes,
            }),
        ];
        let depth = Some(wgpu::DepthStencilState {
            format: crate::mesh_renderer::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let pipeline = |label, entry, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_heightmap"),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                // Surface triangles wind counter-clockwise seen from above; skirts face
                // outwards. Both sides are drawn so skirts hide cracks from any angle.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth.clone(),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let forward = pipeline(
            "ExtremEngine heightmap terrain",
            "fs_heightmap",
            &[Some(scene_format.into())],
        );
        // Screen reflections exist on linear scene targets only.
        let reflective = (scene_format == crate::develop::SCENE_FORMAT).then(|| {
            pipeline(
                "ExtremEngine heightmap terrain with reflection planes",
                "fs_heightmap_reflective",
                &crate::screen_space::reflective_targets(scene_format),
            )
        });
        let geometry = pipeline(
            "ExtremEngine heightmap geometry prepass",
            "fs_heightmap_geometry",
            &[
                Some(crate::geometry::NORMAL_FORMAT.into()),
                Some(crate::geometry::ALBEDO_FORMAT.into()),
                Some(crate::geometry::MOTION_FORMAT.into()),
            ],
        );
        let previous_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Heightmap previous and unjittered view projections"),
            size: 128,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_group = bind_frame(device, &frame_layout, frame, &previous_camera, visibility);
        let patches = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Heightmap patches"),
            size: MAX_HEIGHTMAP_PATCHES as u64 * PATCH_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            forward,
            reflective,
            geometry,
            frame_layout,
            frame_group,
            tile_layout,
            previous_camera,
            patches,
            tiles: Vec::new(),
            grid: None,
            skirt_depth: 0.0,
            batches: Vec::new(),
        })
    }

    /// Replaces the drawn layer. Tiles no longer referenced are released; new ones uploaded.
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
            let index = if let Some(i) =
                self.tiles.iter().position(|t| Arc::ptr_eq(&t.source, tile))
            {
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
                        write_dirty(queue, &self.tiles[i]._textures, tile, rect);
                        self.tiles[i].source = Arc::clone(tile);
                    }
                    None => {
                        self.tiles[i] = upload_tile(device, queue, &self.tile_layout, tile, layer)?;
                    }
                }
                i
            } else {
                self.tiles
                    .push(upload_tile(device, queue, &self.tile_layout, tile, layer)?);
                self.tiles.len() - 1
            };
            resident.push(index);
        }
        // A tile shared by layers with different skirts or cells keeps its first uniforms;
        // refresh them when either changes.
        if self.skirt_depth != layer.skirt_depth
            || self.grid.as_ref().is_some_and(|g| g.cells != layer.cells)
        {
            for tile in &self.tiles {
                write_tile_uniforms(queue, &tile._uniforms, &tile.source, layer);
            }
        }
        self.skirt_depth = layer.skirt_depth;
        if !layer.patches.is_empty() && self.grid.as_ref().is_none_or(|g| g.cells != layer.cells) {
            self.grid = Some(build_grid(device, layer.cells)?);
        }

        let mut order: Vec<usize> = (0..layer.patches.len()).collect();
        order.sort_by_key(|&i| layer.patches[i].tile);
        let mut bytes = Vec::with_capacity(order.len() * PATCH_STRIDE as usize);
        let mut batches: Vec<(usize, std::ops::Range<u32>)> = Vec::new();
        for (slot, &i) in order.iter().enumerate() {
            let patch = &layer.patches[i];
            for value in [patch.origin[0], patch.origin[1], patch.stride, 0] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            let tile = resident[patch.tile];
            let slot = slot as u32;
            match batches.last_mut() {
                Some((last, range)) if *last == tile => range.end = slot + 1,
                _ => batches.push((tile, slot..slot + 1)),
            }
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.patches, 0, &bytes);
        }
        scope.check()?;
        self.batches = batches;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Writes the previous camera used for motion in the geometry prepass.
    /// `current_camera` is the unjittered view, so motion ignores jitter.
    pub(crate) fn prepare(
        &self,
        queue: &wgpu::Queue,
        previous_camera: &[f32; 16],
        current_camera: &[f32; 16],
    ) {
        if self.batches.is_empty() {
            return;
        }
        let camera: Vec<u8> = previous_camera
            .iter()
            .chain(current_camera)
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.previous_camera, 0, &camera);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline) -> usize {
        let Some(grid) = self.grid.as_ref().filter(|_| !self.batches.is_empty()) else {
            return 0;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_vertex_buffer(0, grid.vertex.slice(..));
        pass.set_vertex_buffer(1, self.patches.slice(..));
        pass.set_index_buffer(grid.index.slice(..), wgpu::IndexFormat::Uint32);
        for (tile, range) in &self.batches {
            pass.set_bind_group(1, &self.tiles[*tile].group, &[]);
            pass.draw_indexed(0..grid.count, 0, range.clone());
        }
        self.batches.len()
    }

    /// Binds another screen-space visibility buffer.
    pub(crate) fn rebind_visibility(
        &mut self,
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        visibility: &wgpu::Buffer,
    ) {
        self.frame_group = bind_frame(
            device,
            &self.frame_layout,
            frame,
            &self.previous_camera,
            visibility,
        );
    }

    /// Draws into the main opaque pass and returns the draw calls encoded.
    /// `reflective` selects the pipeline for a pass with reflection planes.
    pub(crate) fn draw_forward(&self, pass: &mut wgpu::RenderPass<'_>, reflective: bool) -> usize {
        match &self.reflective {
            Some(pipeline) if reflective => self.draw(pass, pipeline),
            _ => self.draw(pass, &self.forward),
        }
    }

    /// Draws into the geometry prepass.
    pub(crate) fn draw_geometry(&self, pass: &mut wgpu::RenderPass<'_>) -> usize {
        self.draw(pass, &self.geometry)
    }
}

fn bind_frame(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    frame: &wgpu::Buffer,
    previous_camera: &wgpu::Buffer,
    visibility: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Heightmap frame"),
        layout,
        entries: &[
            entry(0, frame.as_entire_binding()),
            entry(1, previous_camera.as_entire_binding()),
            entry(20, visibility.as_entire_binding()),
        ],
    })
}

fn write_tile_uniforms(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    tile: &HeightmapTile,
    layer: &HeightmapLayer,
) {
    let mut bytes = Vec::with_capacity(TILE_UNIFORM_BYTES as usize);
    for value in [
        tile.origin[0],
        tile.origin[1],
        tile.spacing,
        layer.skirt_depth,
    ] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [tile.size, tile.apron, layer.cells, 0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    queue.write_buffer(buffer, 0, &bytes);
}

fn upload_tile(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    tile: &Arc<HeightmapTile>,
    layer: &HeightmapLayer,
) -> Result<ResidentTile, MeshError> {
    let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Heightmap tile uniforms"),
        size: TILE_UNIFORM_BYTES,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    write_tile_uniforms(queue, &uniforms, tile, layer);
    let make = |label, side: u32, format, bytes: &[u8]| {
        device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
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
            wgpu::TextureFormat::R32Float,
            &heights,
        ),
        make(
            "Heightmap colours",
            tile.size + 1,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            &colors,
        ),
        device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Heightmap holes"),
                size: wgpu::Extent3d {
                    width: tile.size,
                    height: tile.size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: tile.size.ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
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
                binding: 16,
                resource: uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 17,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 18,
                resource: wgpu::BindingResource::TextureView(&views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 19,
                resource: wgpu::BindingResource::TextureView(&views[2]),
            },
        ],
    });
    Ok(ResidentTile {
        source: Arc::clone(tile),
        group,
        _uniforms: uniforms,
        _textures: textures,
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

/// Shared grid of `(cells + 1)²` surface vertices plus one lowered copy of every border
/// vertex, with the same triangle order and diagonal as the CPU patch mesher.
pub(crate) fn grid_mesh(cells: u32) -> (Vec<[u32; 4]>, Vec<u32>) {
    let n = cells + 1;
    let mut vertices: Vec<[u32; 4]> = Vec::with_capacity((n * n + 4 * n) as usize);
    for j in 0..n {
        for i in 0..n {
            vertices.push([i, j, 0, 0]);
        }
    }
    let at = |i: u32, j: u32| j * n + i;
    let mut indices = Vec::with_capacity((cells * cells * 6 + cells * 24) as usize);
    for j in 0..cells {
        for i in 0..cells {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            // Same order and diagonal (a-d) as the CPU patch mesher.
            indices.extend_from_slice(&[a, c, d, a, d, b]);
        }
    }
    let mut skirt = |vertices: &mut Vec<[u32; 4]>, a: u32, b: u32| {
        let base = vertices.len() as u32;
        for index in [a, b] {
            let [i, j, _, _] = vertices[index as usize];
            vertices.push([i, j, 1, 0]);
        }
        indices.extend_from_slice(&[a, b, base + 1, a, base + 1, base]);
    };
    for k in 0..cells {
        skirt(&mut vertices, at(k, 0), at(k + 1, 0));
        skirt(&mut vertices, at(k + 1, cells), at(k, cells));
        skirt(&mut vertices, at(0, k + 1), at(0, k));
        skirt(&mut vertices, at(cells, k), at(cells, k + 1));
    }
    (vertices, indices)
}

fn build_grid(device: &wgpu::Device, cells: u32) -> Result<Grid, MeshError> {
    let (vertices, indices) = grid_mesh(cells);
    let vertex: Vec<u8> = vertices
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let index: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    Ok(Grid {
        cells,
        vertex: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Heightmap grid vertices"),
            contents: &vertex,
            usage: wgpu::BufferUsages::VERTEX,
        }),
        index: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Heightmap grid indices"),
            contents: &index,
            usage: wgpu::BufferUsages::INDEX,
        }),
        count: u32::try_from(indices.len()).map_err(|_| MeshError::Capacity)?,
    })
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
    fn hole_levels_mark_every_block_holding_an_open_quad() {
        let mut holes = vec![0u8; 16];
        holes[2 * 4 + 3] = 1;
        let levels = hole_levels(4, &holes);
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[1], vec![0, 0, 0, 1]);
        assert_eq!(levels[2], vec![1]);
    }

    #[test]
    fn grid_has_surface_quads_and_four_skirts() {
        let (vertices, indices) = grid_mesh(4);
        assert_eq!(vertices.len(), 25 + 4 * 4 * 2);
        assert_eq!(indices.len(), 16 * 6 + 16 * 6);
        assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
        assert_eq!(vertices.iter().filter(|v| v[2] == 1).count(), 32);
    }

    #[test]
    fn shader_source_parses() {
        use wgpu::naga;
        let source = shader_source();
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            // The forward source it extends declares the environment cube array.
            naga::valid::Capabilities::CUBE_ARRAY_TEXTURES,
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }
}
