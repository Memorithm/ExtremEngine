//! Imported glTF surfaces in the frame: resident textured meshes and materials, drawn in the
//! main opaque pass with the layered material model and written to the geometry prepass.
//!
//! Lighting uses the frame's sun and a hemispherical fill matching the legacy ambient. These
//! surfaces neither cast nor receive sun shadows yet and are not culled; that is the next step
//! once the shadow and environment passes take external geometry.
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
const VERTEX_STRIDE: u64 = 56;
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
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    count: u32,
}

pub(crate) struct Imported {
    forward: wgpu::RenderPipeline,
    geometry: wgpu::RenderPipeline,
    frame_group: wgpu::BindGroup,
    empty_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    previous_camera: wgpu::Buffer,
    instances: wgpu::Buffer,
    _lut: PbrLutTexture,
    meshes: Vec<ResidentMesh>,
    materials: Vec<(Arc<GltfMaterial>, GpuMaterial)>,
    batches: Vec<(usize, usize)>,
    models: Vec<[f32; 16]>,
    previous: Vec<[f32; 16]>,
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
        scene_format: wgpu::TextureFormat,
    ) -> Result<Self, MeshError> {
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
            entries: &[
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
            ],
        });
        let empty_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Imported unused group"),
            entries: &[],
        });
        let material_layout = material_bind_group_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Imported surfaces"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&empty_layout),
                Some(&material_layout),
            ],
            immediate_size: 0,
        });
        let vertex_attributes = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2, 4 => Float32x4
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
        let pipeline = |label, entry, targets: &[Option<wgpu::ColorTargetState>]| {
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
            "ExtremEngine imported surfaces",
            "fs_imported",
            &[Some(scene_format.into())],
        );
        let geometry = pipeline(
            "ExtremEngine imported geometry prepass",
            "fs_imported_geometry",
            &[
                Some(crate::geometry::NORMAL_FORMAT.into()),
                Some(crate::geometry::ALBEDO_FORMAT.into()),
                Some(crate::geometry::MOTION_FORMAT.into()),
            ],
        );
        let previous_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported previous view projection"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lut = PbrLutTexture::create(device, queue);
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Imported frame"),
            layout: &frame_layout,
            entries: &[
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
            ],
        });
        let empty_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Imported unused group"),
            layout: &empty_layout,
            entries: &[],
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported instances"),
            size: MAX_IMPORTED_DRAWS as u64 * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            forward,
            geometry,
            frame_group,
            empty_group,
            material_layout,
            previous_camera,
            instances,
            _lut: lut,
            meshes: Vec::new(),
            materials: Vec::new(),
            batches: Vec::new(),
            models: Vec::new(),
            previous: Vec::new(),
        })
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
        self.batches = batches;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Writes instance transforms and the previous camera for this frame.
    pub(crate) fn prepare(&self, queue: &wgpu::Queue, previous_camera: &[f32; 16]) {
        if self.batches.is_empty() {
            return;
        }
        let bytes: Vec<u8> = self
            .models
            .iter()
            .zip(&self.previous)
            .flat_map(|(m, p)| m.iter().chain(p))
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.instances, 0, &bytes);
        let camera: Vec<u8> = previous_camera
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.previous_camera, 0, &camera);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline) -> usize {
        if self.batches.is_empty() {
            return 0;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_bind_group(1, &self.empty_group, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for (i, &(mesh, material)) in self.batches.iter().enumerate() {
            let mesh = &self.meshes[mesh];
            pass.set_bind_group(2, &self.materials[material].1.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, i as u32..i as u32 + 1);
        }
        self.batches.len()
    }

    /// Draws into the main opaque pass and returns the draw calls encoded.
    pub(crate) fn draw_forward(&self, pass: &mut wgpu::RenderPass<'_>) -> usize {
        self.draw(pass, &self.forward)
    }

    /// Draws into the geometry prepass (normal, base colour and motion planes).
    pub(crate) fn draw_geometry(&self, pass: &mut wgpu::RenderPass<'_>) -> usize {
        self.draw(pass, &self.geometry)
    }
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
    let mut bytes = Vec::with_capacity(mesh.vertices().len() * VERTEX_STRIDE as usize);
    for i in 0..mesh.vertices().len() {
        let values = mesh.vertices()[i]
            .position
            .iter()
            .chain(&mesh.normals()[i])
            .chain(&uv0[i])
            .chain(&uv1[i])
            .chain(&tangents[i]);
        for v in values {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let indices: Vec<u8> = mesh
        .indices()
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    Ok(ResidentMesh {
        source: Arc::clone(geometry),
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
