//! Opt-in geometry prepass: main-camera depth, normals, base colour and
//! screen motion written to dedicated planes. The forward passes neither read
//! nor depend on these planes, so enabling them leaves shaded images intact.
use crate::mesh_data::{MAX_FRAME_DRAWS, MeshError};
use crate::mesh_safety::GpuScopes;
use std::borrow::Cow;

pub(crate) const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const ALBEDO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(crate) const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const MODEL_BYTES: usize = 64;

/// One plane of the geometry buffer, for readback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryPlane {
    /// Projected depth in `[0, 1]`, one value per pixel, 1 where nothing was drawn.
    Depth,
    /// Unit world normal XYZ and roughness, four values per pixel. Zero where empty.
    Normal,
    /// Linear base colour RGB and metalness, four values per pixel. Zero where empty.
    Albedo,
    /// Screen-space UV displacement since the previous frame (current minus
    /// previous, X right, Y down), two values per pixel. Zero where empty.
    Motion,
}

impl GeometryPlane {
    pub(crate) fn format(self) -> wgpu::TextureFormat {
        match self {
            GeometryPlane::Depth => crate::mesh_renderer::DEPTH_FORMAT,
            GeometryPlane::Normal => NORMAL_FORMAT,
            GeometryPlane::Albedo => ALBEDO_FORMAT,
            GeometryPlane::Motion => MOTION_FORMAT,
        }
    }
}

/// Pipeline and per-extent planes of the geometry prepass.
pub(crate) struct Geometry {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    previous_camera: wgpu::Buffer,
    pub(crate) previous_models: wgpu::Buffer,
    frame_bind: wgpu::BindGroup,
    /// Water heights of the last submitted frame.
    previous_water: wgpu::Texture,
    planes: Option<Planes>,
    /// View-projection of the last submitted main view, if any.
    pub(crate) history: Option<[f32; 16]>,
    /// Weather seconds and wind speed of the last submitted frame.
    pub(crate) past: Option<[f32; 2]>,
}

pub(crate) struct Planes {
    pub(crate) extent: (u32, u32),
    pub(crate) depth: wgpu::Texture,
    pub(crate) normal: wgpu::Texture,
    pub(crate) albedo: wgpu::Texture,
    pub(crate) motion: wgpu::Texture,
}

impl Planes {
    pub(crate) fn texture(&self, plane: GeometryPlane) -> &wgpu::Texture {
        match plane {
            GeometryPlane::Depth => &self.depth,
            GeometryPlane::Normal => &self.normal,
            GeometryPlane::Albedo => &self.albedo,
            GeometryPlane::Motion => &self.motion,
        }
    }
}

impl Geometry {
    pub(crate) fn new(device: &wgpu::Device, frame: &wgpu::Buffer) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine geometry prepass shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(crate::mesh_shader::GEOMETRY)),
        });
        let vertices = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let instances = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
            6 => Float32x4, 7 => Float32x4, 8 => Float32x4
        ];
        let previous = wgpu::vertex_attr_array![
            9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32x4
        ];
        // Positions of the previous frame: a deformed mesh's last vertices,
        // otherwise the current vertex buffer bound a second time.
        let before = wgpu::vertex_attr_array![13 => Float32x3];
        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 36,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertices,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: crate::mesh_renderer::INSTANCE_STRIDE as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instances,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: MODEL_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &previous,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 36,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &before,
            }),
        ];
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let targets = [
            target(NORMAL_FORMAT),
            target(ALBEDO_FORMAT),
            target(MOTION_FORMAT),
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ExtremEngine geometry prepass"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_geometry"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::mesh_renderer::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_geometry"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let previous_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine previous and unjittered view projections"),
            size: 2 * MODEL_BYTES as u64 + 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let previous_models = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine previous model matrices"),
            size: ((MAX_FRAME_DRAWS + 1) * MODEL_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ExtremEngine geometry frame binding"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: previous_camera.as_entire_binding(),
                },
            ],
        });
        // Matches the surface-map sampler used by vs_main for water heights.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let previous_water = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Previous water displacement"),
            size: crate::surface_light::WATER_EXTENT,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        scope.check()?;
        Ok(Self {
            pipeline,
            sampler,
            previous_camera,
            previous_models,
            frame_bind,
            previous_water,
            planes: None,
            history: None,
            past: None,
        })
    }

    /// Allocates planes for a new extent. The previous camera is kept: a new
    /// internal resolution does not move the camera, and the temporal resolve
    /// still reprojects its history with it. Output resizes clear it.
    pub(crate) fn ensure_planes(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Result<(), MeshError> {
        if self
            .planes
            .as_ref()
            .is_some_and(|p| p.extent == (width, height))
        {
            return Ok(());
        }
        let scope = GpuScopes::new(device);
        let plane = |format, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let planes = Planes {
            extent: (width, height),
            depth: plane(crate::mesh_renderer::DEPTH_FORMAT, "Geometry depth"),
            normal: plane(NORMAL_FORMAT, "Geometry normal and roughness"),
            albedo: plane(ALBEDO_FORMAT, "Geometry base colour and metalness"),
            motion: plane(MOTION_FORMAT, "Geometry screen motion"),
        };
        scope.check()?;
        self.planes = Some(planes);
        Ok(())
    }

    pub(crate) fn planes(&self) -> Option<&Planes> {
        self.planes.as_ref()
    }

    /// Writes the previous camera (or the current one without history), the
    /// current camera without sub-pixel jitter, and the previous model of
    /// every main-view instance. Motion is measured between unjittered views,
    /// so it describes the scene and not the sampling pattern.
    ///
    /// `weather` is this frame's seconds and wind speed; the previous frame's
    /// values (or these, without history) drive the previous wind offset.
    pub(crate) fn upload(
        &self,
        queue: &wgpu::Queue,
        camera: &[f32; 16],
        previous: &[[f32; 16]],
        weather: [f32; 2],
    ) {
        let history = self.history.as_ref().unwrap_or(camera);
        let past = self
            .past
            .filter(|_| self.history.is_some())
            .unwrap_or(weather);
        let bytes: Vec<u8> = history
            .iter()
            .chain(camera)
            .chain(&[past[0], past[1], 0.0, 0.0])
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&self.previous_camera, 0, &bytes);
        if !previous.is_empty() {
            let bytes: Vec<u8> = previous
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            queue.write_buffer(&self.previous_models, 0, &bytes);
        }
    }

    /// Encodes the prepass. `maps_water` is the current water height map; it
    /// becomes the previous one once the prepass has read it.
    pub(crate) fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        maps_water: &wgpu::Texture,
        instances: &wgpu::Buffer,
        mut draw: impl FnMut(&mut wgpu::RenderPass<'_>),
    ) {
        let Some(planes) = &self.planes else {
            return;
        };
        let copy_water = |encoder: &mut wgpu::CommandEncoder| {
            encoder.copy_texture_to_texture(
                maps_water.as_image_copy(),
                self.previous_water.as_image_copy(),
                crate::surface_light::WATER_EXTENT,
            );
        };
        if self.history.is_none() {
            copy_water(encoder);
        }
        let water = maps_water.create_view(&wgpu::TextureViewDescriptor::default());
        let previous_water = self.previous_water.create_view(&Default::default());
        let maps_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ExtremEngine geometry maps binding"),
            layout: &self.pipeline.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&water),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&previous_water),
                },
            ],
        });
        let views = [&planes.normal, &planes.albedo, &planes.motion]
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        let depth = planes
            .depth
            .create_view(&wgpu::TextureViewDescriptor::default());
        let attachments = views.each_ref().map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Geometry prepass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.frame_bind, &[]);
        pass.set_bind_group(1, &maps_bind, &[]);
        pass.set_vertex_buffer(1, instances.slice(..));
        pass.set_vertex_buffer(2, self.previous_models.slice(..));
        draw(&mut pass);
        drop(pass);
        copy_water(encoder);
    }
}

/// Decodes one IEEE 754 binary16 value.
pub(crate) fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    match exponent {
        0 => sign * mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::half_to_f32;

    #[test]
    fn half_precision_decoding_covers_every_class() {
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x3555), 0.333_251_95);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(half_to_f32(0x7bff), 65504.0);
        assert_eq!(half_to_f32(0x7c00), f32::INFINITY);
        assert!(half_to_f32(0x7e00).is_nan());
    }
}
