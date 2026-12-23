//! GPU authority of image-based lighting: capture, prefiltering and
//! spherical-harmonic projection by compute passes, sampled by the mesh shader.
use super::{
    CUBE_SIZE, EnvironmentCube, FACE_COUNT, MAX_REFLECTION_PROBES, PREFILTER_LEVELS,
    PREFILTER_SAMPLES, ReflectionProbe, f32_to_half, packed_dfg,
};
use crate::MeshError;
use crate::mesh_safety::GpuScopes;
use std::borrow::Cow;
use std::sync::mpsc;
use std::time::Duration;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Source mips from [`CUBE_SIZE`] down to one texel.
const SOURCE_LEVELS: u32 = CUBE_SIZE.trailing_zeros() + 1;
/// Face size of the source mip projected on spherical harmonics.
pub(crate) const SH_SIZE: u32 = 32;
const SH_LEVEL: u32 = (CUBE_SIZE / SH_SIZE).trailing_zeros();
/// Environments held by the renderer: the distant one, then the probes.
pub(crate) const SLOTS: u32 = 1 + MAX_REFLECTION_PROBES as u32;
const SH_STRIDE: u64 = 256;
const SH_BYTES: u64 = 9 * 16;
const SH_OFFSET: u64 = 16;
const PROBE_OFFSET: u64 = SH_OFFSET + SLOTS as u64 * SH_BYTES;
const DFG_OFFSET: u64 = PROBE_OFFSET + MAX_REFLECTION_PROBES as u64 * 48;
/// Size of `IblUniforms` in `sample.wgsl`.
pub(crate) const UNIFORM_BYTES: u64 = DFG_OFFSET + 512 * 16;

pub(crate) const SHADER: &str = concat!(
    include_str!("../sky/common.wgsl"),
    include_str!("../volumetric/common.wgsl"),
    include_str!("bake.wgsl")
);

/// Persistent textures and passes. Created with every renderer so the mesh
/// shader can always bind them; uniform `params.x` stays zero until enabled.
pub(crate) struct IblResources {
    pub uniforms: wgpu::Buffer,
    pub cube: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub prefiltered: wgpu::Texture,
    source: wgpu::Texture,
    sh: wgpu::Buffer,
    capture: wgpu::ComputePipeline,
    downsample: wgpu::ComputePipeline,
    prefilter: wgpu::ComputePipeline,
    project: wgpu::ComputePipeline,
    levels: Vec<wgpu::Buffer>,
}

fn bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl IblResources {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let cube_texture = |label, layers, levels, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: CUBE_SIZE,
                    height: CUBE_SIZE,
                    depth_or_array_layers: layers,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let usage = wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let source = cube_texture(
            "Environment source",
            FACE_COUNT as u32,
            SOURCE_LEVELS,
            usage | wgpu::TextureUsages::COPY_DST,
        );
        let prefiltered = cube_texture(
            "Environment prefiltered",
            FACE_COUNT as u32 * SLOTS,
            PREFILTER_LEVELS,
            usage,
        );
        let cube = prefiltered.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Environment cube array"),
            dimension: Some(wgpu::TextureViewDimension::CubeArray),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Environment trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Environment lighting uniforms"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dfg: Vec<f32> = packed_dfg().into_iter().flatten().collect();
        queue.write_buffer(&uniforms, DFG_OFFSET, &bytes(&dfg));
        let sh = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Environment harmonics"),
            size: SH_STRIDE * u64::from(SLOTS),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Environment bake"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let texel_angle = 4.0 * std::f32::consts::PI / (6.0 * (CUBE_SIZE * CUBE_SIZE) as f32);
        let levels = (0..PREFILTER_LEVELS)
            .map(|level| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Environment level"),
                    size: 16,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut data = Vec::with_capacity(16);
                data.extend_from_slice(&(CUBE_SIZE >> level).to_le_bytes());
                data.extend_from_slice(&PREFILTER_SAMPLES.to_le_bytes());
                data.extend_from_slice(
                    &super::level_roughness(level, PREFILTER_LEVELS).to_le_bytes(),
                );
                data.extend_from_slice(&texel_angle.to_le_bytes());
                queue.write_buffer(&buffer, 0, &data);
                buffer
            })
            .collect();
        Self {
            uniforms,
            cube,
            sampler,
            prefiltered,
            sh,
            capture: pipeline("capture_sky"),
            downsample: pipeline("downsample"),
            prefilter: pipeline("prefilter"),
            project: pipeline("project"),
            levels,
            source,
        }
    }

    fn faces(texture: &wgpu::Texture, level: u32, first_layer: u32) -> wgpu::TextureView {
        texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Environment faces"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_mip_level: level,
            mip_level_count: Some(1),
            base_array_layer: first_layer,
            array_layer_count: Some(FACE_COUNT as u32),
            ..Default::default()
        })
    }

    fn dispatch(
        encoder: &mut wgpu::CommandEncoder,
        device: &wgpu::Device,
        pipeline: &wgpu::ComputePipeline,
        entries: &[wgpu::BindGroupEntry<'_>],
        groups: [u32; 3],
    ) {
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Environment bake"),
            layout: &pipeline.get_bind_group_layout(0),
            entries,
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Environment bake"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
    }

    /// Fills the source cube from the physical sky tables (already updated),
    /// then bakes it into `slot`.
    pub fn capture_sky(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sky: &crate::sky::gpu::SkyTables,
        media: &crate::volumetric::gpu::MediaResources,
        slot: u32,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        let out = Self::faces(&self.source, 0, 0);
        let n = CUBE_SIZE.div_ceil(8);
        Self::dispatch(
            &mut encoder,
            device,
            &self.capture,
            &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&sky.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: sky.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&out),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(media.environment()),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: media.uniforms.as_entire_binding(),
                },
            ],
            [n, n, FACE_COUNT as u32],
        );
        self.encode_bake(&mut encoder, device, slot);
        queue.submit([encoder.finish()]);
    }

    /// Uploads a caller cube (resampled to [`CUBE_SIZE`]) and bakes it into `slot`.
    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cube: &EnvironmentCube,
        slot: u32,
    ) -> Result<(), MeshError> {
        let cube = cube.resampled(CUBE_SIZE)?;
        let mut data = Vec::with_capacity(cube.texels().len() * 8);
        for c in cube.texels() {
            for v in [c[0], c[1], c[2], 1.0] {
                data.extend_from_slice(&f32_to_half(v).to_le_bytes());
            }
        }
        queue.write_texture(
            self.source.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(CUBE_SIZE * 8),
                rows_per_image: Some(CUBE_SIZE),
            },
            wgpu::Extent3d {
                width: CUBE_SIZE,
                height: CUBE_SIZE,
                depth_or_array_layers: FACE_COUNT as u32,
            },
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        self.encode_bake(&mut encoder, device, slot);
        queue.submit([encoder.finish()]);
        Ok(())
    }

    fn encode_bake(&self, encoder: &mut wgpu::CommandEncoder, device: &wgpu::Device, slot: u32) {
        for level in 1..SOURCE_LEVELS {
            let src = Self::faces(&self.source, level - 1, 0);
            let out = Self::faces(&self.source, level, 0);
            let n = (CUBE_SIZE >> level).div_ceil(8);
            Self::dispatch(
                encoder,
                device,
                &self.downsample,
                &[
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&out),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&src),
                    },
                ],
                [n, n, FACE_COUNT as u32],
            );
        }
        let cube = self.source.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Environment source cube"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        for (level, params) in self.levels.iter().enumerate() {
            let out = Self::faces(&self.prefiltered, level as u32, slot * FACE_COUNT as u32);
            let n = (CUBE_SIZE >> level).div_ceil(8);
            Self::dispatch(
                encoder,
                device,
                &self.prefilter,
                &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&out),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&cube),
                    },
                ],
                [n, n, FACE_COUNT as u32],
            );
        }
        let faces = Self::faces(&self.source, SH_LEVEL, 0);
        Self::dispatch(
            encoder,
            device,
            &self.project,
            &[
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&faces),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.sh,
                        offset: SH_STRIDE * u64::from(slot),
                        size: wgpu::BufferSize::new(SH_BYTES),
                    }),
                },
            ],
            [1, 1, 1],
        );
        encoder.copy_buffer_to_buffer(
            &self.sh,
            SH_STRIDE * u64::from(slot),
            &self.uniforms,
            SH_OFFSET + SH_BYTES * u64::from(slot),
            SH_BYTES,
        );
    }

    /// Enables sampling with `intensity` and the probes occupying slots `1..`.
    pub fn configure(&self, queue: &wgpu::Queue, intensity: f32, probes: &[ReflectionProbe]) {
        let params = [
            1.0,
            intensity,
            probes.len().min(MAX_REFLECTION_PROBES) as f32,
            (PREFILTER_LEVELS - 1) as f32,
        ];
        queue.write_buffer(&self.uniforms, 0, &bytes(&params));
        let mut block = Vec::with_capacity(MAX_REFLECTION_PROBES * 12);
        for k in 0..MAX_REFLECTION_PROBES {
            match probes.get(k) {
                Some(p) => {
                    let [x, y, z] = p.position;
                    let [a, b, c] = p.box_min;
                    let [d, e, f] = p.box_max;
                    block.extend_from_slice(&[
                        x,
                        y,
                        z,
                        1.0,
                        a,
                        b,
                        c,
                        p.blend_distance,
                        d,
                        e,
                        f,
                        0.0,
                    ]);
                }
                None => block.extend_from_slice(&[0.0; 12]),
            }
        }
        queue.write_buffer(&self.uniforms, PROBE_OFFSET, &bytes(&block));
    }

    /// Stops sampling; baked contents are kept.
    pub fn disable(&self, queue: &wgpu::Queue) {
        queue.write_buffer(&self.uniforms, 0, &[0; 16]);
    }

    /// Reads one prefiltered level of `slot` (`prefiltered`) or one source
    /// level (`!prefiltered`) as linear RGB.
    pub fn read_level(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        prefiltered: bool,
        slot: u32,
        level: u32,
    ) -> Result<EnvironmentCube, MeshError> {
        let (texture, first) = if prefiltered {
            (&self.prefiltered, slot * FACE_COUNT as u32)
        } else {
            (&self.source, 0)
        };
        let size = (CUBE_SIZE >> level).max(1);
        let row = size * 8;
        let padded = row.div_ceil(256) * 256;
        let raw = read_buffer(
            device,
            queue,
            u64::from(padded * size) * FACE_COUNT as u64,
            |encoder, buffer| {
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: level,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: first,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(padded),
                            rows_per_image: Some(size),
                        },
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: FACE_COUNT as u32,
                    },
                );
            },
        )?;
        let mut texels = Vec::with_capacity(FACE_COUNT * (size * size) as usize);
        for r in 0..(FACE_COUNT as u32 * size) {
            let start = (r * padded) as usize;
            for x in 0..size as usize {
                let t = &raw[start + x * 8..start + x * 8 + 6];
                texels.push(std::array::from_fn(|c| {
                    crate::geometry::half_to_f32(u16::from_le_bytes([t[2 * c], t[2 * c + 1]]))
                }));
            }
        }
        EnvironmentCube::new(size, texels)
    }

    /// Reads the convolved harmonics of `slot`.
    pub fn read_harmonics(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: u32,
    ) -> Result<[[f32; 3]; 9], MeshError> {
        let raw = read_buffer(device, queue, SH_BYTES, |encoder, buffer| {
            encoder.copy_buffer_to_buffer(
                &self.sh,
                SH_STRIDE * u64::from(slot),
                buffer,
                0,
                SH_BYTES,
            );
        })?;
        let f = |i: usize| {
            f32::from_le_bytes([raw[4 * i], raw[4 * i + 1], raw[4 * i + 2], raw[4 * i + 3]])
        };
        Ok(std::array::from_fn(|k| {
            [f(4 * k), f(4 * k + 1), f(4 * k + 2)]
        }))
    }
}

pub(crate) fn read_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: u64,
    record: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::Buffer),
) -> Result<Vec<u8>, MeshError> {
    let scope = GpuScopes::new(device);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Environment readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    record(&mut encoder, &buffer);
    let submission = queue.submit([encoder.finish()]);
    scope.check()?;
    let (sender, receiver) = mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _delivery = sender.send(result);
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(60)),
        })
        .map_err(|error| MeshError::Gpu(error.to_string()))?;
    receiver
        .recv_timeout(Duration::from_secs(60))
        .map_err(|error| MeshError::Gpu(error.to_string()))?
        .map_err(|error| MeshError::Gpu(error.to_string()))?;
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|error| MeshError::Gpu(error.to_string()))?
        .to_vec();
    buffer.unmap();
    Ok(data)
}
