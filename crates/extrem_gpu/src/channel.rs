//! Connected 3D discharge geometry in world space. A strike is independent of
//! eye position, camera jitter, and reflection. All returns reuse the trunk.
use crate::{MeshError, mesh_safety::GpuScopes};
type Point = [f32; 3];
const LIMIT: usize = 512 + 16 * (64 + 32);
const STRIDE: u64 = 32;
struct Rng(u32);
impl Rng {
    fn centered(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216. - 0.5
    }
}
fn arc(a: Point, b: Point, n: usize, rough: f32, r: &mut Rng) -> Vec<Point> {
    let mut pts = vec![a; n + 1];
    pts[n] = b;
    let mut step = n;
    let mut scale = rough;
    while step > 1 {
        for i in (0..n).step_by(step) {
            let middle = std::array::from_fn(|k| {
                (pts[i][k] + pts[i + step][k]) * 0.5
                    + scale * r.centered() * if k == 1 { 0.25 } else { 1. }
            });
            pts[i + step / 2] = middle;
        }
        step /= 2;
        scale *= 0.56;
    }
    pts
}
fn bolt([x, y, z, p]: [f32; 4], branched: bool, seed: u32) -> Vec<[f32; 8]> {
    let mut r = Rng(seed);
    let far = [x + 5. * r.centered(), y + 14., z + 4. * r.centered()];
    let trunk = arc([x, y, z], far, 512, 3.8, &mut r);
    let mut lines = Vec::with_capacity(LIMIT);
    let mut add = |points: &[Point], width: f32, power: f32| {
        for (i, pair) in points.windows(2).enumerate() {
            let [ax, ay, az] = pair[0];
            let [bx, by, bz] = pair[1];
            let taper = if width < 0.01 {
                1. - i as f32 / points.len() as f32
            } else {
                1.
            };
            lines.push([ax, ay, az, width, bx, by, bz, power * taper]);
        }
    };
    add(&trunk, 0.011, p);
    if branched {
        for i in 0..16 {
            let origin = trunk[23 + i * 15 + (12. * r.centered()) as usize];
            let theta = i as f32 * 2.399963 + 0.78 * r.centered();
            let (s, c) = theta.sin_cos();
            let reach = (0.7 + 1.6 * r.centered().abs()) * (origin[1] - y).min(1.7);
            let end = [
                origin[0] + reach * c,
                origin[1] - reach * 0.68,
                origin[2] + reach * s,
            ];
            let arm = arc(origin, end, 64, reach * 0.47, &mut r);
            let fork = arm[29];
            let tip = [
                fork[0] + reach * (0.31 * c + 0.23 * s),
                fork[1] - 0.41 * reach,
                fork[2] + reach * (0.31 * s - 0.23 * c),
            ];
            add(&arm, 0.0058, p * 0.66);
            add(&arc(fork, tip, 32, reach * 0.18, &mut r), 0.0037, p * 0.41);
        }
    }
    lines
}
pub(crate) struct Layer {
    pipeline: wgpu::RenderPipeline,
    group: [wgpu::BindGroup; 2],
    /// Main-camera arcs writing their coverage into the reactivity mask.
    mask: wgpu::RenderPipeline,
    mask_group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
}
impl Layer {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cameras: [&wgpu::Buffer; 2],
    ) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("3D discharge"),
            source: wgpu::ShaderSource::Wgsl(include_str!("channel.wgsl").into()),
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
            "World lightning",
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let mask = pipeline_for(
            "World lightning reactivity",
            crate::temporal::reactive_target(),
        );
        scope.check()?;
        let scope = GpuScopes::new(device);
        let group = cameras.map(|uniforms| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Discharge camera"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                }],
            })
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Arc segments"),
            size: STRIDE * LIMIT as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        let mask_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Discharge reactivity camera"),
            layout: &mask.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cameras[0].as_entire_binding(),
            }],
        });
        Ok(Self {
            pipeline,
            group,
            mask,
            mask_group,
            buffer,
            bytes: Vec::new(),
        })
    }
    pub fn upload(&mut self, queue: &wgpu::Queue, strike: [f32; 4], age: f32, seed: u32) {
        self.bytes.clear();
        if strike[3] <= 0. {
            return;
        }
        for v in bolt(strike, age < 0.10, seed).into_iter().flatten() {
            self.bytes.extend_from_slice(&v.to_le_bytes());
        }
        if !self.bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, &self.bytes)
        }
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, mirror: bool) {
        if self.bytes.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group[usize::from(mirror)], &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..6, 0..(self.bytes.len() / STRIDE as usize) as u32);
    }
    /// Draws the main-camera arcs' coverage into the reactivity mask.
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_path_is_continuous_spatial_and_shared_by_returns() {
        let a = bolt([1., 2., 3., 1.], true, 42);
        let b = bolt([1., 2., 3., 0.4], false, 42);
        assert_eq!(a.len(), LIMIT);
        assert_eq!(b.len(), 512);
        assert_eq!(b[0][..3], [1., 2., 3.]);
        assert!(b.windows(2).all(|p| p[0][4..7] == p[1][..3]));
        assert!(a.iter().zip(&b).all(|(v, w)| v[..7] == w[..7]));
        let d = |i: usize| [b[i][0] - 1., b[i][1] - 2., b[i][2] - 3.];
        let [x, y, z] = d(89);
        let [u, v, w] = d(183);
        let [l, m, n] = d(301);
        assert!((x * (v * n - w * m) + y * (w * l - u * n) + z * (u * m - v * l)).abs() > 0.001);
    }
}
