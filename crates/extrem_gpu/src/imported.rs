//! Imported glTF surfaces in the frame: resident textured meshes and materials, drawn in the
//! main opaque pass with the layered material model and written to the geometry prepass.
//!
//! Lighting uses the frame's sun and a hemispherical fill matching the legacy ambient. These
//! surfaces neither cast nor receive sun shadows yet and are not culled; that is the next step
//! once the shadow and environment passes take external geometry.
//!
//! Blended (`AlphaMode::Blend`) and transmissive materials skip the opaque and geometry passes.
//! They are sorted back to front by the distance from the eye to their world bounds centre and
//! drawn after the opaque pass with premultiplied alpha and depth testing without depth writes.
//! When the opaque target can be sampled, it is first captured so transmission refracts the
//! scene behind the surface in screen space; otherwise transmission lets the destination
//! through by its transmittance.
use crate::mesh_data::{MeshError, validate_matrix};
use crate::mesh_safety::GpuScopes;
use crate::{
    GltfMaterial, GpuMaterial, PbrLutTexture, TexturedGeometry, generate_tangents,
    material_bind_group_layout, material_shader_source,
};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Upper bound on imported draws in one frame.
pub const MAX_IMPORTED_DRAWS: usize = 1024;
const VERTEX_STRIDE: u64 = 72;
const INSTANCE_STRIDE: u64 = 128;

/// One imported primitive placed in the world.
#[derive(Clone, Debug)]
pub struct ImportedDraw {
    pub geometry: Arc<TexturedGeometry>,
    pub material: Arc<GltfMaterial>,
    /// Column-major model matrix.
    pub model: [f32; 16],
}

struct ResidentMesh {
    source: Arc<TexturedGeometry>,
    /// Centre of the object-space bounds, used to order transparent draws.
    center: [f32; 3],
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    count: u32,
}

pub(crate) struct Imported {
    forward: wgpu::RenderPipeline,
    /// Main pass variant that also clears the reflection planes.
    reflective: Option<wgpu::RenderPipeline>,
    geometry: wgpu::RenderPipeline,
    transparent: wgpu::RenderPipeline,
    /// Transparent surfaces writing their coverage into the reactivity mask.
    reactive: wgpu::RenderPipeline,
    frame_group: wgpu::BindGroup,
    frame_layout: wgpu::BindGroupLayout,
    frame: wgpu::Buffer,
    background_layout: wgpu::BindGroupLayout,
    background_sampler: wgpu::Sampler,
    /// Image-based lighting shared with the main pass (group 1, bindings 20-22).
    environment: Environment,
    /// Group 1 without a capture: a black texel and `captured = 0`.
    uncaptured: wgpu::BindGroup,
    view_uniform: wgpu::Buffer,
    _blank_uniform: wgpu::Buffer,
    capture: Option<Capture>,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    scene_format: wgpu::TextureFormat,
    material_layout: wgpu::BindGroupLayout,
    previous_camera: wgpu::Buffer,
    instances: wgpu::Buffer,
    lut: PbrLutTexture,
    meshes: Vec<ResidentMesh>,
    materials: Vec<(Arc<GltfMaterial>, GpuMaterial)>,
    batches: Vec<(usize, usize)>,
    /// Draw indices of opaque and masked materials, in list order.
    opaque: Vec<usize>,
    /// Draw indices of blended and transmissive materials, back to front after `prepare`.
    blended: Vec<usize>,
    models: Vec<[f32; 16]>,
    previous: Vec<[f32; 16]>,
}

/// Environment lighting resources of the main pass, sampled when it is enabled.
struct Environment {
    uniforms: wgpu::Buffer,
    cube: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

/// Copy of the opaque frame sampled by transmissive surfaces.
struct Capture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    size: (u32, u32),
}

/// Whether a material is drawn in the transparent pass.
pub(crate) fn is_transparent(material: &GltfMaterial) -> bool {
    material.alpha_mode == crate::AlphaMode::Blend
        || material
            .transmission
            .as_ref()
            .is_some_and(|t| t.factor > 0.0)
}

/// Back-to-front order of `centers` (world positions) seen from `eye`. Ties keep list order.
pub(crate) fn back_to_front(eye: [f32; 3], centers: &[(usize, [f32; 3])]) -> Vec<usize> {
    let mut keyed: Vec<(f32, usize)> = centers
        .iter()
        .map(|&(i, c)| {
            let d = [c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], i)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
    keyed.into_iter().map(|(_, i)| i).collect()
}

fn transform_point(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    let mut out = [m[12], m[13], m[14]];
    for (row, value) in out.iter_mut().enumerate() {
        *value += m[row] * p[0] + m[4 + row] * p[1] + m[8 + row] * p[2];
    }
    out
}

/// Full WGSL of the imported-surface pipelines.
pub(crate) fn shader_source() -> String {
    format!(
        "{}\n{}\n{}",
        crate::mesh_shader::FORWARD,
        material_shader_source(2, true),
        include_str!("shaders/mesh/imported.wgsl")
    )
}

impl Imported {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &wgpu::Buffer,
        media: &crate::volumetric::gpu::MediaResources,
        visibility: &wgpu::Buffer,
        scene_format: wgpu::TextureFormat,
        ibl: &crate::ibl::gpu::IblResources,
    ) -> Result<Self, MeshError> {
        let environment = Environment {
            uniforms: ibl.uniforms.clone(),
            cube: ibl.cube.clone(),
            sampler: ibl.sampler.clone(),
        };
        let scope = GpuScopes::new(device);
        let source = shader_source();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine imported surfaces"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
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
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Imported frame"),
            entries: &frame_layout_entries(&[
                uniform(0, both),
                uniform(1, wgpu::ShaderStages::VERTEX),
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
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
            ]),
        });
        let background_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Imported background"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 30,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 31,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform(32, wgpu::ShaderStages::FRAGMENT),
                uniform(20, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 21,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::CubeArray,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 22,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let material_layout = material_bind_group_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Imported surfaces"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&background_layout),
                Some(&material_layout),
            ],
            immediate_size: 0,
        });
        let vertex_attributes = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2, 4 => Float32x4,
            13 => Float32x4
        ];
        let instance_attributes = wgpu::vertex_attr_array![
            5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
            9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32x4
        ];
        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: VERTEX_STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attributes,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attributes,
            }),
        ];
        let depth = Some(wgpu::DepthStencilState {
            format: crate::mesh_renderer::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let pipeline = |label,
                        entry,
                        depth: Option<wgpu::DepthStencilState>,
                        targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_imported"),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth,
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
            "ExtremEngine imported surfaces",
            "fs_imported",
            depth.clone(),
            &[Some(scene_format.into())],
        );
        // Screen reflections exist on linear scene targets only.
        let reflective = (scene_format == crate::develop::SCENE_FORMAT).then(|| {
            pipeline(
                "ExtremEngine imported surfaces with reflection planes",
                "fs_imported_reflective",
                depth.clone(),
                &crate::screen_space::reflective_targets(scene_format),
            )
        });
        let geometry = pipeline(
            "ExtremEngine imported geometry prepass",
            "fs_imported_geometry",
            depth.clone(),
            &[
                Some(crate::geometry::NORMAL_FORMAT.into()),
                Some(crate::geometry::ALBEDO_FORMAT.into()),
                Some(crate::geometry::MOTION_FORMAT.into()),
            ],
        );
        let transparent = pipeline(
            "ExtremEngine imported transparent surfaces",
            "fs_imported_transparent",
            // Less-or-equal lets a blended layer drawn over identical opaque geometry
            // (a material fade) pass the depth test.
            depth.clone().map(|d| wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                ..d
            }),
            &[Some(wgpu::ColorTargetState {
                format: scene_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        );
        let reactive = pipeline(
            "ExtremEngine imported transparent reactivity",
            "fs_imported_reactive",
            depth.map(|d| wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                ..d
            }),
            &[Some(crate::temporal::reactive_target())],
        );
        let blit_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine opaque capture"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("shaders/mesh/imported_blit.wgsl").into(),
            ),
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Imported capture source"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Imported capture"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ExtremEngine opaque capture"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blit_module,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &blit_module,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &[Some(scene_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let background_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Imported background"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let view_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported view"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blank_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Imported view without capture"),
            contents: &[0u8; 16],
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let blank_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Imported blank background"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0, 0, 0, 255],
        );
        let blank_view = blank_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let uncaptured = background_group(
            device,
            &background_layout,
            &blank_view,
            &background_sampler,
            &blank_uniform,
            &environment,
        );
        let previous_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported previous and unjittered view projections"),
            size: 128,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lut = PbrLutTexture::create(device, queue);
        let frame_group = frame_group(
            device,
            &frame_layout,
            [frame, &previous_camera, visibility],
            &lut,
            media,
        );
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported instances"),
            size: MAX_IMPORTED_DRAWS as u64 * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            forward,
            reflective,
            geometry,
            transparent,
            reactive,
            frame_group,
            frame_layout,
            frame: frame.clone(),
            background_layout,
            background_sampler,
            environment,
            uncaptured,
            view_uniform,
            _blank_uniform: blank_uniform,
            capture: None,
            blit,
            blit_layout,
            scene_format,
            material_layout,
            previous_camera,
            instances,
            lut,
            meshes: Vec::new(),
            materials: Vec::new(),
            batches: Vec::new(),
            opaque: Vec::new(),
            blended: Vec::new(),
            models: Vec::new(),
            previous: Vec::new(),
        })
    }

    /// Rebuilds the frame group after the participating media or the
    /// screen-space visibility buffer changed.
    pub(crate) fn rebind(
        &mut self,
        device: &wgpu::Device,
        media: &crate::volumetric::gpu::MediaResources,
        visibility: &wgpu::Buffer,
    ) {
        self.frame_group = frame_group(
            device,
            &self.frame_layout,
            [&self.frame, &self.previous_camera, visibility],
            &self.lut,
            media,
        );
    }

    /// Replaces the imported draw list. Unused meshes and materials are released; models of the
    /// previous list at the same index become the motion history.
    pub(crate) fn set_draws(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        draws: &[ImportedDraw],
    ) -> Result<(), MeshError> {
        if draws.len() > MAX_IMPORTED_DRAWS {
            return Err(MeshError::Capacity);
        }
        for draw in draws {
            validate_matrix(&draw.model)?;
            draw.material
                .validate()
                .map_err(|_| MeshError::InvalidColor)?;
        }
        let scope = GpuScopes::new(device);
        self.meshes
            .retain(|m| draws.iter().any(|d| Arc::ptr_eq(&d.geometry, &m.source)));
        self.materials
            .retain(|(m, _)| draws.iter().any(|d| Arc::ptr_eq(&d.material, m)));
        let mut batches = Vec::with_capacity(draws.len());
        for draw in draws {
            let mesh = match self
                .meshes
                .iter()
                .position(|m| Arc::ptr_eq(&m.source, &draw.geometry))
            {
                Some(i) => i,
                None => {
                    self.meshes.push(upload(device, &draw.geometry)?);
                    self.meshes.len() - 1
                }
            };
            let material = match self
                .materials
                .iter()
                .position(|(m, _)| Arc::ptr_eq(m, &draw.material))
            {
                Some(i) => i,
                None => {
                    let gpu =
                        GpuMaterial::upload(device, queue, &self.material_layout, &draw.material)?;
                    self.materials.push((Arc::clone(&draw.material), gpu));
                    self.materials.len() - 1
                }
            };
            batches.push((mesh, material));
        }
        scope.check()?;
        let models: Vec<[f32; 16]> = draws.iter().map(|d| d.model).collect();
        self.previous = models
            .iter()
            .enumerate()
            .map(|(i, m)| self.models.get(i).copied().unwrap_or(*m))
            .collect();
        self.models = models;
        (self.opaque, self.blended) =
            (0..draws.len()).partition(|&i| !is_transparent(&draws[i].material));
        self.batches = batches;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Whether any draw goes through the transparent pass.
    pub(crate) fn has_transparent(&self) -> bool {
        !self.blended.is_empty()
    }

    /// Writes instance transforms and the previous camera for this frame, and orders the
    /// transparent draws back to front from `eye`.
    pub(crate) fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        previous_camera: &[f32; 16],
        current_camera: &[f32; 16],
        eye: [f32; 3],
    ) {
        if self.batches.is_empty() {
            return;
        }
        let centers: Vec<(usize, [f32; 3])> = self
            .blended
            .iter()
            .map(|&i| {
                let center = self.meshes[self.batches[i].0].center;
                (i, transform_point(&self.models[i], center))
            })
            .collect();
        self.blended = back_to_front(eye, &centers);
        let bytes: Vec<u8> = self
            .models
            .iter()
            .zip(&self.previous)
            .flat_map(|(m, p)| m.iter().chain(p))
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.instances, 0, &bytes);
        // The current camera is the unjittered one, so motion ignores jitter.
        let camera: Vec<u8> = previous_camera
            .iter()
            .chain(current_camera)
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.previous_camera, 0, &camera);
    }

    /// Draws the transparent surfaces' coverage into the temporal reactivity
    /// mask `mask`, tested against the opaque `depth`.
    pub(crate) fn encode_reactive(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mask: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        if self.blended.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ExtremEngine imported transparent reactivity"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: mask,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.draw(&mut pass, &self.reactive, &self.uncaptured, &self.blended);
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        background: &wgpu::BindGroup,
        order: &[usize],
    ) -> usize {
        if order.is_empty() {
            return 0;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_bind_group(1, background, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for &i in order {
            let (mesh, material) = self.batches[i];
            let mesh = &self.meshes[mesh];
            pass.set_bind_group(2, &self.materials[material].1.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, i as u32..i as u32 + 1);
        }
        order.len()
    }

    /// Draws opaque and masked materials into the main opaque pass; returns the draw calls.
    /// `reflective` selects the pipeline for a pass with reflection planes.
    pub(crate) fn draw_forward(&self, pass: &mut wgpu::RenderPass<'_>, reflective: bool) -> usize {
        let pipeline = match &self.reflective {
            Some(pipeline) if reflective => pipeline,
            _ => &self.forward,
        };
        self.draw(pass, pipeline, &self.uncaptured, &self.opaque)
    }

    /// Draws opaque and masked materials into the geometry prepass (normal, base colour and
    /// motion planes). Transparent surfaces leave the planes to what is behind them.
    pub(crate) fn draw_geometry(&self, pass: &mut wgpu::RenderPass<'_>) -> usize {
        self.draw(pass, &self.geometry, &self.uncaptured, &self.opaque)
    }

    /// Encodes the transparent pass over the finished opaque `color` and `depth`. `opaque` is
    /// a sampleable view of `color`'s texture of the frame size, or `None` when the target
    /// cannot be sampled. Returns the draw calls encoded.
    pub(crate) fn encode_transparent(
        &mut self,
        context: &crate::GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        opaque: Option<&wgpu::TextureView>,
        size: (u32, u32),
    ) -> usize {
        if self.blended.is_empty() {
            return 0;
        }
        let captured = opaque.is_some();
        if let Some(source) = opaque {
            self.capture_opaque(context.device(), context.queue(), encoder, source, size);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ExtremEngine imported transparent surfaces"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let group = match (&self.capture, captured) {
            (Some(capture), true) => &capture.group,
            _ => &self.uncaptured,
        };
        self.draw(&mut pass, &self.transparent, group, &self.blended)
    }

    fn capture_opaque(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        if self.capture.as_ref().is_none_or(|c| c.size != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Imported opaque capture"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.scene_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = background_group(
                device,
                &self.background_layout,
                &view,
                &self.background_sampler,
                &self.view_uniform,
                &self.environment,
            );
            self.capture = Some(Capture {
                _texture: texture,
                view,
                group,
                size,
            });
        }
        let values = [1.0f32, 1.0 / size.0 as f32, 1.0 / size.1 as f32, 0.0];
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.view_uniform, 0, &bytes);
        let Some(capture) = &self.capture else {
            return;
        };
        let source_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Imported capture source"),
            layout: &self.blit_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ExtremEngine opaque capture"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &capture.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &source_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Layout entries of the frame group: the pipeline's own, then the media.
fn frame_layout_entries(own: &[wgpu::BindGroupLayoutEntry]) -> Vec<wgpu::BindGroupLayoutEntry> {
    let media = crate::volumetric::gpu::MediaResources::layout_entries();
    own.iter().chain(&media).copied().collect()
}

fn frame_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [frame, previous_camera, visibility]: [&wgpu::Buffer; 3],
    lut: &PbrLutTexture,
    media: &crate::volumetric::gpu::MediaResources,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: frame.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: previous_camera.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 8,
            resource: wgpu::BindingResource::TextureView(&lut.view),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: wgpu::BindingResource::Sampler(&lut.sampler),
        },
        wgpu::BindGroupEntry {
            binding: 20,
            resource: visibility.as_entire_binding(),
        },
    ];
    entries.extend(media.frame_entries());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Imported frame"),
        layout,
        entries: &entries,
    })
}

fn upload(
    device: &wgpu::Device,
    geometry: &Arc<TexturedGeometry>,
) -> Result<ResidentMesh, MeshError> {
    let mesh = geometry.mesh();
    let uv0 = geometry.uv0();
    let uv1 = geometry.uv1().unwrap_or(uv0);
    let generated;
    let tangents = match geometry.tangents() {
        Some(t) => t,
        None => {
            let positions: Vec<[f32; 3]> = mesh.vertices().iter().map(|v| v.position).collect();
            generated = generate_tangents(&positions, mesh.normals(), uv0, mesh.indices())
                .map_err(|_| MeshError::InvalidNormal)?;
            &generated
        }
    };
    let colors = geometry.colors();
    let mut bytes = Vec::with_capacity(mesh.vertices().len() * VERTEX_STRIDE as usize);
    for i in 0..mesh.vertices().len() {
        let color = colors.map_or(&[1.0; 4], |c| &c[i]);
        let values = mesh.vertices()[i]
            .position
            .iter()
            .chain(&mesh.normals()[i])
            .chain(&uv0[i])
            .chain(&uv1[i])
            .chain(&tangents[i])
            .chain(color);
        for v in values {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let indices: Vec<u8> = mesh
        .indices()
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for vertex in mesh.vertices() {
        for axis in 0..3 {
            low[axis] = low[axis].min(vertex.position[axis]);
            high[axis] = high[axis].max(vertex.position[axis]);
        }
    }
    let center = std::array::from_fn(|axis| {
        if low[axis] <= high[axis] {
            0.5 * (low[axis] + high[axis])
        } else {
            0.0
        }
    });
    Ok(ResidentMesh {
        source: Arc::clone(geometry),
        center,
        vertex: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Imported vertices"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX,
        }),
        index: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Imported indices"),
            contents: &indices,
            usage: wgpu::BufferUsages::INDEX,
        }),
        count: u32::try_from(mesh.indices().len()).map_err(|_| MeshError::Capacity)?,
    })
}

fn background_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    uniform: &wgpu::Buffer,
    environment: &Environment,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Imported background"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 30,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 31,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 32,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 20,
                resource: environment.uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 21,
                resource: wgpu::BindingResource::TextureView(&environment.cube),
            },
            wgpu::BindGroupEntry {
                binding: 22,
                resource: wgpu::BindingResource::Sampler(&environment.sampler),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_draws_sort_far_to_near() {
        let eye = [0.0, 0.0, 0.0];
        let order = back_to_front(
            eye,
            &[
                (0, [0.0, 0.0, -1.0]),
                (3, [0.0, 0.0, -5.0]),
                (7, [2.0, 0.0, -2.0]),
            ],
        );
        assert_eq!(order, vec![3, 7, 0]);
    }

    #[test]
    fn blend_and_transmission_are_transparent() {
        let mut m = GltfMaterial::default();
        assert!(!is_transparent(&m));
        m.alpha_mode = crate::AlphaMode::Mask { cutoff: 0.5 };
        assert!(!is_transparent(&m));
        m.alpha_mode = crate::AlphaMode::Blend;
        assert!(is_transparent(&m));
        m.alpha_mode = crate::AlphaMode::Opaque;
        m.transmission = Some(crate::Transmission {
            factor: 0.9,
            texture: None,
        });
        assert!(is_transparent(&m));
    }

    #[test]
    fn model_moves_bounds_centre() {
        let mut m = [0.0f32; 16];
        m[0] = 2.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[12] = 3.0;
        assert_eq!(transform_point(&m, [1.0, 2.0, 3.0]), [5.0, 2.0, 3.0]);
    }

    #[test]
    fn shader_source_validates_with_vertex_colours() {
        use wgpu::naga;
        let source = shader_source();
        assert!(source.contains("@location(13) color: vec4f"));
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::CUBE_ARRAY_TEXTURES,
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }
}
