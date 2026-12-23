//! Meshes deformed on the GPU by [`crate::skinning::GpuSkin`], drawn by the
//! mesh renderer like any other mesh.
//!
//! The renderer keeps the authored mesh (colours, indices, bounds) and, each
//! frame, copies the skin's output positions and normals into that mesh's
//! vertex buffer, and the skin's previous output into a second buffer that
//! the geometry prepass reads for motion. Every pass (colour, shadows,
//! reflections, probes, prepass) therefore draws the posed mesh unchanged.

const WORKGROUP: u32 = 64;
const MAX_GROUPS_X: u32 = 65_535;

/// Skin buffers attached to one mesh.
#[derive(Clone)]
pub(crate) struct SkinSource {
    pub output: wgpu::Buffer,
    pub previous: wgpu::Buffer,
}

/// Repack pipeline shared by every skinned mesh.
pub(crate) struct Repack {
    pipeline: wgpu::ComputePipeline,
}

impl Repack {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Skinned mesh repack"),
            source: wgpu::ShaderSource::Wgsl(include_str!("skinned_mesh.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Skinned mesh repack"),
            layout: None,
            module: &module,
            entry_point: Some("cs_repack"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline }
    }

    /// Records the copy of `source` into `vertices` and `previous`, both
    /// nine floats per vertex.
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &SkinSource,
        vertices: &wgpu::Buffer,
        previous: &wgpu::Buffer,
        count: u32,
    ) {
        let groups = count.div_ceil(WORKGROUP).max(1);
        let x = groups.min(MAX_GROUPS_X);
        let y = groups.div_ceil(x);
        let mut bytes = [0_u8; 16];
        for (chunk, word) in bytes.chunks_exact_mut(4).zip([count, x * WORKGROUP]) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        let params = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Skinned mesh repack parameters"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let entries = [
            &source.output,
            &source.previous,
            vertices,
            previous,
            &params,
        ];
        let entries: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Skinned mesh repack"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Skinned mesh repack"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(x, y, 1);
    }
}
