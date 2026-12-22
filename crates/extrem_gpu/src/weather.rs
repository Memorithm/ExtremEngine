//! Bounded depth-tested particle pass for the native mesh renderer.
use crate::{MeshError, mesh_safety::GpuScopes};

const LIMIT: usize = 4096;
const STRIDE: u64 = 32;
pub const WATER_BYTES: usize = 128 * 64 * 4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Weather {
    pub seconds: f32,
    pub rain: f32,
    pub wind: f32,
    pub flame: [f32; 3],
    pub intensity: f32,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ParticleKind {
    Drop,
    Flame,
    Smoke,
    Ember,
    Splash,
    Snow,
    Dust,
    Sand,
    Crown,
}
#[derive(Clone, Copy)]
pub struct Particle {
    pub position: [f32; 3],
    pub radius: f32,
    pub kind: ParticleKind,
    pub age: f32,
    pub phase: f32,
    pub opacity: f32,
}
impl Weather {
    pub(crate) fn validate(&self, water: &[u8], particles: &[Particle]) -> Result<(), MeshError> {
        if (!water.is_empty() && water.len() != WATER_BYTES) || particles.len() > LIMIT {
            return Err(MeshError::Capacity);
        }
        if !(0.0..=1.0).contains(&self.rain)
            || !(0.0..=1.0).contains(&self.intensity)
            || !(-50.0..=50.0).contains(&self.wind)
            || !(0.0..=1e7).contains(&self.seconds)
            || !self.flame.iter().all(|n| n.abs() <= 1e5)
            || particles.iter().any(|p| {
                !(0.0..=10.).contains(&p.radius)
                    || !p.position.iter().all(|n| n.abs() <= 1e5)
                    || ![p.age, p.phase, p.opacity]
                        .iter()
                        .all(|n| (0.0..=1.0).contains(n))
            })
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(())
    }
}

pub(crate) struct Layer {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    /// Same sprites writing their coverage into the temporal reactivity mask.
    mask: wgpu::RenderPipeline,
    mask_group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
}
impl Layer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        uniforms: &wgpu::Buffer,
    ) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Weather"),
            source: wgpu::ShaderSource::Wgsl(include_str!("weather.wgsl").into()),
        });
        let pipeline_for = |label, target: wgpu::ColorTargetState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4],
                    })],
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(target)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = pipeline_for(
            "World particles",
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let mask = pipeline_for(
            "World particle reactivity",
            crate::temporal::reactive_target(),
        );
        scope.check()?;
        let scope = GpuScopes::new(device);
        let camera = |layout: &wgpu::BindGroupLayout| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Particle camera"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                }],
            })
        };
        let group = camera(&pipeline.get_bind_group_layout(0));
        let mask_group = camera(&mask.get_bind_group_layout(0));
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Particle instances"),
            size: STRIDE * LIMIT as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            pipeline,
            group,
            mask,
            mask_group,
            buffer,
            bytes: Vec::new(),
        })
    }
    pub fn upload(&mut self, queue: &wgpu::Queue, particles: &[Particle]) {
        self.bytes.clear();
        for p in particles {
            for n in p.position.into_iter().chain([
                p.radius,
                p.kind as u8 as f32,
                p.age,
                p.phase,
                p.opacity,
            ]) {
                self.bytes.extend_from_slice(&n.to_le_bytes())
            }
        }
        if !self.bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, &self.bytes)
        }
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.bytes.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..6, 0..(self.bytes.len() / STRIDE as usize) as u32);
    }
    /// Draws the particles' coverage into the temporal reactivity mask.
    pub fn draw_reactive(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.bytes.is_empty() {
            return;
        }
        pass.set_pipeline(&self.mask);
        pass.set_bind_group(0, &self.mask_group, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..6, 0..(self.bytes.len() / STRIDE as usize) as u32);
    }
}
