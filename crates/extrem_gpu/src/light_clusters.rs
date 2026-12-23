//! GPU resources of the local lights: packed lights, the binning compute
//! pass and the per-cluster lists read by every shaded view.
use crate::MeshError;
use crate::local_light::{
    CLUSTER_COUNT, CLUSTER_GRID, CORNERS, ClusterFrame, LocalLights, MAX_LIGHTS_PER_CLUSTER,
    MAX_LOCAL_LIGHTS, PACKED_LIGHT_BYTES,
};

/// Uniform block shared by the binning pass and the shading module.
pub(crate) const UNIFORM_BYTES: usize = 128;
const WORKGROUP: u32 = 64;

pub(crate) struct Clusters {
    uniforms: wgpu::Buffer,
    rays: wgpu::Buffer,
    lights: wgpu::Buffer,
    counts: wgpu::Buffer,
    indices: wgpu::Buffer,
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    /// Lights uploaded for the next frame, and whether they are binned.
    count: u32,
    clustered: bool,
}

impl Clusters {
    pub fn new(device: &wgpu::Device) -> Self {
        let storage = |label, size: usize, writable: bool| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | if writable {
                        wgpu::BufferUsages::empty()
                    } else {
                        wgpu::BufferUsages::COPY_DST
                    },
                mapped_at_creation: false,
            })
        };
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Local light frame"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rays = storage("Cluster corner rays", CORNERS * 32, false);
        let lights = storage("Local lights", MAX_LOCAL_LIGHTS * PACKED_LIGHT_BYTES, false);
        let counts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cluster light counts"),
            size: (CLUSTER_COUNT * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cluster light indices"),
            size: (CLUSTER_COUNT * MAX_LIGHTS_PER_CLUSTER * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Local light binning"),
            source: wgpu::ShaderSource::Wgsl(include_str!("light_clusters.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Local light binning"),
            layout: None,
            module: &module,
            entry_point: Some("bin"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Local light binning"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, &uniforms),
                entry(1, &rays),
                entry(2, &lights),
                entry(3, &counts),
                entry(4, &indices),
            ],
        });
        Self {
            uniforms,
            rays,
            lights,
            counts,
            indices,
            pipeline,
            bind,
            count: 0,
            clustered: false,
        }
    }

    /// Entries of the shaded passes' frame group (bindings 2 to 5).
    pub fn frame_entries(&self) -> [wgpu::BindGroupEntry<'_>; 4] {
        [
            entry(2, &self.uniforms),
            entry(3, &self.lights),
            entry(4, &self.counts),
            entry(5, &self.indices),
        ]
    }

    /// Uploads the frame's lights for the main camera. `None` disables them.
    pub fn upload(
        &mut self,
        queue: &wgpu::Queue,
        lights: Option<&LocalLights>,
        view_projection: [f32; 16],
        exposure: f32,
        shadow_views: &[Option<u32>],
    ) {
        let lights = lights.filter(|l| !l.lights.is_empty());
        let mut uniform = [0u8; UNIFORM_BYTES];
        let Some(lights) = lights else {
            self.count = 0;
            self.clustered = false;
            queue.write_buffer(&self.uniforms, 0, &uniform);
            return;
        };
        let frame = ClusterFrame::new(view_projection, lights.depth);
        self.count = lights.lights.len() as u32;
        self.clustered = frame.rays.is_some();
        let mut floats = Vec::with_capacity(32);
        floats.extend_from_slice(&view_projection);
        floats.extend_from_slice(&frame.metric);
        let [nx, ny, nz] = CLUSTER_GRID;
        let words = [nx, ny, nz, self.count];
        let params = [
            frame.near,
            frame.far,
            exposure,
            if frame.ortho { 1.0 } else { 0.0 },
        ];
        let flags = [
            u32::from(self.clustered),
            MAX_LIGHTS_PER_CLUSTER as u32,
            0,
            0,
        ];
        let mut at = 0;
        for v in floats {
            uniform[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        }
        for v in words {
            uniform[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        }
        for v in params {
            uniform[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        }
        for v in flags {
            uniform[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        }
        queue.write_buffer(&self.uniforms, 0, &uniform);
        let mut bytes = Vec::with_capacity(lights.lights.len() * PACKED_LIGHT_BYTES);
        for (n, light) in lights.lights.iter().enumerate() {
            let first = shadow_views.get(n).copied().flatten();
            for v in light.packed_with_shadow(first) {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        queue.write_buffer(&self.lights, 0, &bytes);
        if let Some(rays) = &frame.rays {
            let mut bytes = Vec::with_capacity(CORNERS * 32);
            for (o, d) in rays {
                for v in [o[0], o[1], o[2], 0.0, d[0], d[1], d[2], 0.0] {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            queue.write_buffer(&self.rays, 0, &bytes);
        }
    }

    /// Whether the frame needs the binning pass.
    pub fn needs_binning(&self) -> bool {
        self.count > 0 && self.clustered
    }

    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.needs_binning() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Local light binning"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.dispatch_workgroups((CLUSTER_COUNT as u32).div_ceil(WORKGROUP), 1, 1);
    }

    /// Reads back the per-cluster counts and lists of the last binning.
    pub fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(Vec<u32>, Vec<Vec<u32>>), MeshError> {
        let counts = read_words(device, queue, &self.counts)?;
        let indices = read_words(device, queue, &self.indices)?;
        let lists = counts
            .iter()
            .enumerate()
            .map(|(c, &n)| {
                let n = (n as usize).min(MAX_LIGHTS_PER_CLUSTER);
                let start = c * MAX_LIGHTS_PER_CLUSTER;
                indices[start..start + n].to_vec()
            })
            .collect();
        Ok((counts, lists))
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn read_words(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
) -> Result<Vec<u32>, MeshError> {
    let size = source.size();
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Cluster readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &staging, 0, size);
    let submission = queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (send, receive) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = send.send(result);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .map_err(|e| MeshError::Gpu(e.to_string()))?;
    receive
        .recv()
        .map_err(|e| MeshError::Gpu(e.to_string()))?
        .map_err(|e| MeshError::Gpu(e.to_string()))?;
    let mapped = slice
        .get_mapped_range()
        .map_err(|e| MeshError::Gpu(e.to_string()))?;
    let words = mapped
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    drop(mapped);
    staging.unmap();
    Ok(words)
}

/// Frame group of a shaded pass: its camera uniforms, the local lights and
/// the participating media, then its screen-space ambient visibility.
pub(crate) fn frame_group<'a>(
    camera: &'a wgpu::Buffer,
    clusters: &'a Clusters,
    media: &'a crate::volumetric::gpu::MediaResources,
    visibility: &'a wgpu::Buffer,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    let mut entries = vec![entry(0, camera)];
    entries.extend(clusters.frame_entries());
    entries.extend(media.frame_entries());
    entries.push(entry(20, visibility));
    entries
}
