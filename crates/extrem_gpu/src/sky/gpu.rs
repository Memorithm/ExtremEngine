//! GPU tables of the physical atmosphere, filled by compute passes.
use super::reference::{AERIAL_SIZE, SCATTER_SIZE, TRANSMITTANCE_SIZE, VIEW_SIZE};
use std::borrow::Cow;

pub(crate) const UNIFORM_FLOATS: usize = 36;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(crate) const SHADER: &str = concat!(include_str!("common.wgsl"), include_str!("luts.wgsl"));

struct Pass {
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    groups: [u32; 3],
}

/// Persistent tables. Created with every renderer so the mesh shader can
/// always bind them; the passes run only while the physical sky is enabled
/// and its inputs change.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct SkyTables {
    pub uniforms: wgpu::Buffer,
    pub transmittance: wgpu::Texture,
    pub scatter: wgpu::Texture,
    pub transmittance_view: wgpu::TextureView,
    pub view: wgpu::TextureView,
    pub aerial: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub view_texture: wgpu::Texture,
    pub aerial_texture: wgpu::Texture,
    passes: Vec<Pass>,
    medium: Option<[f32; UNIFORM_FLOATS]>,
    last: Option<[f32; UNIFORM_FLOATS]>,
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: [usize; 3],
    dimension: wgpu::TextureDimension,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0] as u32,
            height: size[1] as u32,
            depth_or_array_layers: size[2] as u32,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format: FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl SkyTables {
    pub fn new(device: &wgpu::Device) -> Self {
        let d2 = wgpu::TextureDimension::D2;
        let [tw, th] = TRANSMITTANCE_SIZE;
        let [sw, sh] = SCATTER_SIZE;
        let [vw, vh] = VIEW_SIZE;
        let transmittance = texture(device, "Sky transmittance", [tw, th, 1], d2);
        let scatter = texture(device, "Sky multiple scattering", [sw, sh, 1], d2);
        let view_texture = texture(device, "Sky view", [vw, vh, 1], d2);
        let aerial_texture = texture(
            device,
            "Sky aerial perspective",
            AERIAL_SIZE,
            wgpu::TextureDimension::D3,
        );
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sky uniforms"),
            size: (UNIFORM_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Sky clamped linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Sky tables"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let views = [&transmittance, &scatter, &view_texture, &aerial_texture]
            .map(|t| t.create_view(&Default::default()));
        let size = |s: [usize; 2]| [s[0].div_ceil(8) as u32, s[1].div_ceil(8) as u32, 1];
        let a = AERIAL_SIZE.map(|n| n.div_ceil(4) as u32);
        // (entry point, sampled inputs, output view index, workgroups)
        let specs: [(&str, &[usize], usize, [u32; 3]); 4] = [
            ("build_transmittance", &[], 0, size(TRANSMITTANCE_SIZE)),
            ("build_scatter", &[0], 1, size(SCATTER_SIZE)),
            ("build_view", &[0, 1], 2, size(VIEW_SIZE)),
            ("build_aerial", &[0, 1], 3, a),
        ];
        let passes = specs
            .iter()
            .map(|&(entry, inputs, output, groups)| {
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                });
                let mut entries = vec![wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                }];
                for &i in inputs {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 1 + i as u32,
                        resource: wgpu::BindingResource::TextureView(&views[i]),
                    });
                }
                if !inputs.is_empty() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    });
                }
                entries.push(wgpu::BindGroupEntry {
                    binding: if output == 3 { 5 } else { 4 },
                    resource: wgpu::BindingResource::TextureView(&views[output]),
                });
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(entry),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries,
                });
                Pass {
                    pipeline,
                    bind,
                    groups,
                }
            })
            .collect();
        let [transmittance_view, _, view, aerial] = views;
        Self {
            uniforms,
            transmittance,
            scatter,
            transmittance_view,
            view,
            aerial,
            sampler,
            view_texture,
            aerial_texture,
            passes,
            medium: None,
            last: None,
        }
    }

    /// Uploads new inputs and refills the tables they affect. The medium
    /// tables only depend on the first five vectors. Returns whether anything changed.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: [f32; UNIFORM_FLOATS],
    ) -> bool {
        if self.last == Some(data) {
            return false;
        }
        let mut bytes = Vec::with_capacity(UNIFORM_FLOATS * 4);
        for v in data {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        queue.write_buffer(&self.uniforms, 0, &bytes);
        let mut medium = data;
        medium[20..].fill(0.0);
        medium[2] = 0.0;
        let first = if self.medium == Some(medium) { 2 } else { 0 };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Sky tables"),
        });
        for pass in &self.passes[first..] {
            let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Sky table"),
                timestamp_writes: None,
            });
            compute.set_pipeline(&pass.pipeline);
            compute.set_bind_group(0, &pass.bind, &[]);
            let [x, y, z] = pass.groups;
            compute.dispatch_workgroups(x, y, z);
        }
        queue.submit([encoder.finish()]);
        self.medium = Some(medium);
        self.last = Some(data);
        true
    }

    /// Disables sampling in the mesh shader without touching the tables.
    pub fn disable(&mut self, queue: &wgpu::Queue) {
        if self.last.is_some() {
            queue.write_buffer(&self.uniforms, 0, &[0; UNIFORM_FLOATS * 4]);
            self.last = None;
        }
    }
}
