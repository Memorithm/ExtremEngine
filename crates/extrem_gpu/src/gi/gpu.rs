//! GPU resources of the probe grid: storage, capture faces and the passes
//! that rasterise and integrate a batch of probes.
use super::{Batch, IrradianceProbe, IrradianceProbes, MAX_PROBES_PER_FRAME, ProbeState, Schedule};
use crate::MeshError;
use crate::mesh_safety::GpuScopes;
use std::sync::mpsc;

/// Face side in texels, `GI_FACE` in `capture.wgsl`.
pub(crate) const FACE: u32 = 16;
const HEADER_BYTES: u64 = 64;
/// Size of `GiProbe`: nine vectors and 256 packed distance moments.
pub(crate) const PROBE_BYTES: u64 = 9 * 16 + 256 * 4;
const FACE_STRIDE: u64 = 256;
const BATCH_BYTES: usize = 32 + 16 * MAX_PROBES_PER_FRAME as usize;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn storage(device: &wgpu::Device, probes: u32) -> wgpu::Buffer {
    use wgpu::BufferUsages as U;
    buffer(
        device,
        "Irradiance probe grid",
        HEADER_BYTES + u64::from(probes) * PROBE_BYTES,
        U::STORAGE | U::COPY_DST | U::COPY_SRC,
    )
}

/// Grid storage bound by every shaded view, and the passes while enabled.
pub(crate) struct ProbeGrid {
    /// A disabled header with one probe until a grid is set.
    pub storage: wgpu::Buffer,
    pub active: Option<ActiveGrid>,
}

pub(crate) struct ActiveGrid {
    pub settings: IrradianceProbes,
    pub schedule: Schedule,
    passes: Passes,
    pending: Option<Pending>,
}

/// Change measured by a completed pass, on its way back from the GPU.
struct Pending {
    epoch: u64,
    mapped: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

/// Bind group resources shared with the shaded passes.
pub(crate) struct CaptureInputs<'a> {
    pub frame: &'a [wgpu::BindGroupEntry<'a>],
    /// Frame entries of the integration, which looks up the sky.
    pub integration: &'a [wgpu::BindGroupEntry<'a>],
    pub maps: &'a [wgpu::BindGroupEntry<'a>],
    pub sky: &'a [wgpu::BindGroupEntry<'a>],
    pub instances: &'a wgpu::Buffer,
}

struct Passes {
    capture: wgpu::RenderPipeline,
    project: wgpu::ComputePipeline,
    measure: wgpu::ComputePipeline,
    faces: wgpu::Buffer,
    batch: wgpu::Buffer,
    change: wgpu::Buffer,
    readback: wgpu::Buffer,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

fn floats(values: &[f32]) -> impl Iterator<Item = u8> + '_ {
    values.iter().flat_map(|v| v.to_le_bytes())
}

fn header(grid: &IrradianceProbes) -> Vec<u8> {
    let [x, y, z] = grid.origin;
    let [a, b, c] = grid.spacing;
    let [i, j, k] = grid.counts;
    let mut bytes: Vec<u8> = floats(&[x, y, z, 1.0, a, b, c, grid.intensity]).collect();
    bytes.extend(
        [i, j, k, grid.probe_count()]
            .iter()
            .flat_map(|v| v.to_le_bytes()),
    );
    // Surfaces look up the grid a quarter step off themselves.
    bytes.extend(floats(&[0.25 * grid.min_spacing(), grid.range(), 1.0, 0.0]));
    bytes
}

impl ProbeGrid {
    pub fn disabled(device: &wgpu::Device) -> Self {
        Self {
            storage: storage(device, 1),
            active: None,
        }
    }

    /// Applies new settings. Returns whether `storage` was replaced.
    pub fn configure(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: Option<IrradianceProbes>,
    ) -> bool {
        let Some(settings) = settings else {
            let replaced = self.active.is_some();
            if replaced {
                *self = Self::disabled(device);
            }
            return replaced;
        };
        if let Some(active) = &mut self.active {
            if active.settings.same_lattice(&settings) {
                active.settings = settings;
                queue.write_buffer(&self.storage, 0, &header(&settings));
                return false;
            }
        }
        self.storage = storage(device, settings.probe_count());
        queue.write_buffer(&self.storage, 0, &header(&settings));
        let passes = match self.active.take() {
            Some(active) => active.passes,
            None => Passes::new(device),
        };
        // A copy still being mapped belongs to the discarded grid.
        let passes = Passes {
            readback: readback(device),
            ..passes
        };
        self.active = Some(ActiveGrid {
            settings,
            schedule: Schedule::default(),
            passes,
            pending: None,
        });
        true
    }

    /// Reads every probe back.
    pub fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<IrradianceProbe>, MeshError> {
        let Some(active) = &self.active else {
            return Ok(Vec::new());
        };
        let grid = &active.settings;
        let size = u64::from(grid.probe_count()) * PROBE_BYTES;
        let raw = crate::ibl::gpu::read_buffer(device, queue, size, |encoder, target| {
            encoder.copy_buffer_to_buffer(&self.storage, HEADER_BYTES, target, 0, size);
        })?;
        Ok(raw
            .chunks_exact(PROBE_BYTES as usize)
            .zip(0u32..)
            .map(|(bytes, index)| {
                let f = |i: usize| {
                    f32::from_le_bytes([
                        bytes[4 * i],
                        bytes[4 * i + 1],
                        bytes[4 * i + 2],
                        bytes[4 * i + 3],
                    ])
                };
                let lattice = lattice_position(grid, index);
                IrradianceProbe {
                    position: std::array::from_fn(|c| lattice[c] + f(4 * (c + 1) + 3)),
                    state: match f(3) {
                        s if s > 0.0 => ProbeState::Lit,
                        s if s < 0.0 => ProbeState::Buried,
                        _ => ProbeState::Pending,
                    },
                    harmonics: std::array::from_fn(|k| [f(4 * k), f(4 * k + 1), f(4 * k + 2)]),
                }
            })
            .collect())
    }
}

/// Undisplaced position of a probe.
pub(crate) fn lattice_position(grid: &IrradianceProbes, index: u32) -> [f32; 3] {
    let [nx, ny, _] = grid.counts;
    let cell = [index % nx, (index / nx) % ny, index / (nx * ny)];
    std::array::from_fn(|c| grid.origin[c] + cell[c] as f32 * grid.spacing[c])
}

impl ActiveGrid {
    /// Near plane of the capture faces.
    fn near(&self) -> f32 {
        0.01 * self.settings.min_spacing()
    }

    /// Uploads the batch of probes refreshed by the coming frame.
    pub fn prepare(&self, queue: &wgpu::Queue, batch: &Batch) {
        let settings = &self.settings;
        let mut bytes = Vec::with_capacity(BATCH_BYTES);
        bytes.extend_from_slice(&(batch.probes.len() as u32).to_le_bytes());
        bytes.resize(16, 0);
        bytes.extend(floats(&[
            settings.hysteresis,
            0.15 * settings.min_spacing(),
            0.0,
            0.0,
        ]));
        let mut faces = vec![0u8; batch.probes.len() * 6 * FACE_STRIDE as usize];
        for (slot, &index) in batch.probes.iter().enumerate() {
            for v in [index, u32::from(batch.movable), 0, 0] {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            for face in 0..6 {
                let view =
                    crate::ibl::cube_face_view_projection(face, [0.0; 3], self.near(), 900.0);
                let at = (slot * 6 + face) * FACE_STRIDE as usize;
                for (k, byte) in floats(&view).enumerate() {
                    faces[at + k] = byte;
                }
                faces[at + 64..at + 68].copy_from_slice(&index.to_le_bytes());
            }
        }
        queue.write_buffer(&self.passes.batch, 0, &bytes);
        queue.write_buffer(&self.passes.faces, 0, &faces);
    }

    /// Encodes the capture of the batch, then its integration. `draw` issues
    /// the draws whose bounds pass the culling matrix of one face, given the
    /// largest displacement of the probe from the matrix's origin.
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        storage: &wgpu::Buffer,
        inputs: &CaptureInputs<'_>,
        batch: &Batch,
        mut draw: impl FnMut(&mut wgpu::RenderPass<'_>, &[f32; 16], [f32; 3]),
    ) {
        let passes = &self.passes;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let maps = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Probe capture maps"),
            layout: &passes.capture.get_bind_group_layout(1),
            entries: inputs.maps,
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Irradiance probe capture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &passes.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &passes.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&passes.capture);
            pass.set_bind_group(1, &maps, &[]);
            pass.set_vertex_buffer(1, inputs.instances.slice(..));
            let reach = self.settings.spacing.map(|s| 0.45 * s);
            for (slot, &index) in batch.probes.iter().enumerate() {
                let position = lattice_position(&self.settings, index);
                for face in 0..6u32 {
                    let mut entries = inputs.frame.to_vec();
                    entries.push(entry(
                        18,
                        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &passes.faces,
                            offset: (slot as u64 * 6 + u64::from(face)) * FACE_STRIDE,
                            size: wgpu::BufferSize::new(80),
                        }),
                    ));
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Probe capture face"),
                        layout: &passes.capture.get_bind_group_layout(0),
                        entries: &entries,
                    });
                    pass.set_bind_group(0, &group, &[]);
                    pass.set_viewport(
                        (face * FACE) as f32,
                        (slot as u32 * FACE) as f32,
                        FACE as f32,
                        FACE as f32,
                        0.0,
                        1.0,
                    );
                    let view = crate::ibl::cube_face_view_projection(
                        face as usize,
                        position,
                        self.near(),
                        900.0,
                    );
                    draw(&mut pass, &view, reach);
                }
            }
        }
        let integrate = |pipeline: &wgpu::ComputePipeline| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Probe integration"),
                layout: &pipeline.get_bind_group_layout(2),
                entries: &[
                    entry(10, wgpu::BindingResource::TextureView(&passes.color)),
                    entry(11, storage.as_entire_binding()),
                    entry(12, passes.batch.as_entire_binding()),
                ],
            })
        };
        let frame = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Probe integration frame"),
            layout: &passes.project.get_bind_group_layout(0),
            entries: inputs.integration,
        });
        let sky = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Probe integration sky"),
            layout: &passes.project.get_bind_group_layout(1),
            entries: inputs.sky,
        });
        let count = batch.probes.len() as u32;
        if batch.restarted {
            encoder.clear_buffer(&passes.change, 0, None);
        }
        let project = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Probe projection"),
            layout: &passes.project.get_bind_group_layout(2),
            entries: &[
                entry(10, wgpu::BindingResource::TextureView(&passes.color)),
                entry(11, storage.as_entire_binding()),
                entry(12, passes.batch.as_entire_binding()),
                entry(13, passes.change.as_entire_binding()),
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Irradiance probe integration"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&passes.measure);
        pass.set_bind_group(2, &integrate(&passes.measure), &[]);
        pass.dispatch_workgroups(2, 2, count);
        pass.set_pipeline(&passes.project);
        pass.set_bind_group(0, &frame, &[]);
        pass.set_bind_group(1, &sky, &[]);
        pass.set_bind_group(2, &project, &[]);
        pass.dispatch_workgroups(count, 1, 1);
        drop(pass);
        // While a measurement is in flight the next one keeps accumulating.
        if batch.completes && self.pending.is_none() {
            encoder.copy_buffer_to_buffer(&passes.change, 0, &passes.readback, 0, 4);
            encoder.clear_buffer(&passes.change, 0, None);
        }
    }
}

impl ActiveGrid {
    /// Reports the change measured by a completed pass to the schedule. Call
    /// after every submission. `wait` blocks for it, which makes the number
    /// of refreshes reproducible; otherwise it arrives some frames later.
    pub fn collect(
        &mut self,
        device: &wgpu::Device,
        submission: wgpu::SubmissionIndex,
        batch: &Batch,
        wait: bool,
    ) -> Result<(), MeshError> {
        let buffer = &self.passes.readback;
        if batch.completes && self.pending.is_none() {
            let (sender, receiver) = mpsc::sync_channel(1);
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _delivery = sender.send(result);
                });
            self.pending = Some(Pending {
                epoch: self.schedule.epoch(),
                mapped: receiver,
            });
        }
        let Some(pending) = &self.pending else {
            return Ok(());
        };
        let poll = if wait {
            wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(60)),
            }
        } else {
            wgpu::PollType::Poll
        };
        device
            .poll(poll)
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        match pending.mapped.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(error) => return Err(MeshError::Gpu(error.to_string())),
            Ok(result) => result.map_err(|error| MeshError::Gpu(error.to_string()))?,
        }
        let bytes: Vec<u8> = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| MeshError::Gpu(error.to_string()))?
            .to_vec();
        buffer.unmap();
        let change = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        self.schedule.report(pending.epoch, change);
        self.pending = None;
        Ok(())
    }
}

fn readback(device: &wgpu::Device) -> wgpu::Buffer {
    buffer(
        device,
        "Probe change readback",
        4,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    )
}

impl Passes {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Irradiance probes"),
            source: wgpu::ShaderSource::Wgsl(crate::mesh_shader::probe_source().into()),
        });
        let vertices = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let instances = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
            6 => Float32x4, 7 => Float32x4, 8 => Float32x4
        ];
        let capture = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Irradiance probe capture"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_probe"),
                compilation_options: Default::default(),
                buffers: &[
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
                ],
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
                module: &module,
                entry_point: Some("fs_probe"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let compute = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let target = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: 6 * FACE,
                        height: MAX_PROBES_PER_FRAME * FACE,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        Self {
            capture,
            project: compute("gi_project"),
            measure: compute("gi_measure"),
            faces: buffer(
                device,
                "Probe capture faces",
                u64::from(MAX_PROBES_PER_FRAME) * 6 * FACE_STRIDE,
                uniform,
            ),
            batch: buffer(device, "Probe batch", BATCH_BYTES as u64, uniform),
            change: buffer(
                device,
                "Probe change",
                4,
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
            ),
            readback: readback(device),
            color: target("Probe faces", COLOR, wgpu::TextureUsages::TEXTURE_BINDING),
            depth: target(
                "Probe face depth",
                crate::mesh_renderer::DEPTH_FORMAT,
                wgpu::TextureUsages::empty(),
            ),
        }
    }
}

/// Creates the passes of a grid under error scopes.
pub(crate) fn configure_checked(
    grid: &mut ProbeGrid,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    settings: Option<IrradianceProbes>,
) -> Result<bool, MeshError> {
    let scope = GpuScopes::new(device);
    let replaced = grid.configure(device, queue, settings);
    scope.check()?;
    Ok(replaced)
}
