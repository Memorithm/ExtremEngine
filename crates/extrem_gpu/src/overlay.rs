use crate::MeshError;
use crate::mesh_safety::GpuScopes;

const LIMIT: usize = 65_536;
const STRIDE: u64 = 20;

/// An sRGB quad in physical pixels, with a top-left origin and straight alpha.
#[derive(Clone, Copy, Debug)]
pub struct OverlayRect {
    pub xywh: [f32; 4],
    pub rgba: [u8; 4],
}

pub(crate) struct Overlay {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
    linear: [u8; 256],
}

impl Overlay {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Overlay"),
            source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: STRIDE,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4],
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Overlay instances"),
            size: STRIDE * LIMIT as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        let linear = std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            let l = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            if format.is_srgb() {
                (l * 255.0).round() as u8
            } else {
                i as u8
            }
        });
        Ok(Self {
            pipeline,
            buffer,
            bytes: Vec::new(),
            linear,
        })
    }

    pub fn upload(
        &mut self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rects: &[OverlayRect],
    ) -> Result<(), MeshError> {
        self.bytes.clear();
        if rects.len() > LIMIT {
            return Err(MeshError::Capacity);
        }
        if width == 0 || height == 0 {
            return Err(MeshError::InvalidExtent);
        }
        let sx = 2.0 / width as f32;
        let sy = 2.0 / height as f32;
        for rect in rects {
            let [x, y, w, h] = rect.xywh;
            let coords = [
                x * sx - 1.0,
                1.0 - y * sy,
                (x + w) * sx - 1.0,
                1.0 - (y + h) * sy,
            ];
            if w < 0.0 || h < 0.0 || !coords.iter().all(|v| v.is_finite()) {
                self.bytes.clear();
                return Err(MeshError::InvalidExtent);
            }
            for v in coords {
                self.bytes.extend_from_slice(&v.to_le_bytes());
            }
            for channel in &rect.rgba[..3] {
                self.bytes.push(self.linear[*channel as usize]);
            }
            self.bytes.push(rect.rgba[3]);
        }
        if !self.bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, &self.bytes);
        }
        Ok(())
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.bytes.is_empty() {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..(self.bytes.len() / STRIDE as usize) as u32);
        }
    }
}
