//! GPU resources and passes of the participating media.
use super::{FrameInputs, SHADOW_SIDE, UNIFORM_FLOATS, Volumetrics};
use crate::sky::gpu::SkyTables;
use crate::{MeshError, mesh_safety::GpuScopes};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const NOISE_SIDE: u32 = 96;
const ENVIRONMENT_SIDE: u32 = 256;
/// First binding of the media in the frame group of the mesh shaders.
const FIRST: u32 = 21;

pub(crate) const FOG_SHADER_TAIL: &str = include_str!("fog.wgsl");
pub(crate) const CLOUD_SHADER: &str = concat!(
    include_str!("../sky/common.wgsl"),
    include_str!("common.wgsl"),
    include_str!("clouds.wgsl"),
);

struct Fog {
    inject: wgpu::ComputePipeline,
    integrate: wgpu::ComputePipeline,
    grid: [u32; 3],
    media: wgpu::TextureView,
}

struct Clouds {
    view: wgpu::ComputePipeline,
    environment: wgpu::ComputePipeline,
    shadow: wgpu::ComputePipeline,
    noise: wgpu::TextureView,
    repeat: wgpu::Sampler,
}

/// Sampled by every mesh shader through the frame group. Until the media are
/// enabled the views are single texels and the uniform block is zero.
pub(crate) struct MediaResources {
    pub uniforms: wgpu::Buffer,
    /// Copies of the maps below, read by the shaded passes.
    store: wgpu::Buffer,
    layout: Layout,
    fog_view: wgpu::TextureView,
    cloud_view: wgpu::TextureView,
    environment: wgpu::TextureView,
    shadow: wgpu::TextureView,
    fog: Option<Fog>,
    clouds: Option<Clouds>,
    cloud_extent: (u32, u32),
    maps: bool,
    /// Inputs of the retained environment and shadow maps.
    environment_key: Vec<f32>,
    shadow_key: Vec<f32>,
    enabled: bool,
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 3],
    volume: bool,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: size[2],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: if volume {
            wgpu::TextureDimension::D3
        } else {
            wgpu::TextureDimension::D2
        },
        format,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn map_view(device: &wgpu::Device, label: &str, side: u32) -> wgpu::TextureView {
    texture(device, label, [side, side, 1], false, FORMAT).create_view(&Default::default())
}

fn layers_view(device: &wgpu::Device, extent: (u32, u32)) -> wgpu::TextureView {
    texture(device, "Cloud view", [extent.0, extent.1, 2], false, FORMAT).create_view(
        &wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        },
    )
}

fn volume_view(device: &wgpu::Device, label: &str, grid: [u32; 3]) -> wgpu::TextureView {
    texture(device, label, grid, true, FORMAT).create_view(&Default::default())
}

fn view(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn sampler(binding: u32, sampler: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Sampler(sampler),
    }
}

fn buffer(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn dispatch(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    groups: &[&[wgpu::BindGroupEntry<'_>]],
    size: [u32; 3],
) {
    let groups: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(i, entries)| {
            (!entries.is_empty()).then(|| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Participating media"),
                    layout: &pipeline.get_bind_group_layout(i as u32),
                    entries,
                })
            })
        })
        .collect();
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("Participating media"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    for (i, group) in groups.iter().enumerate() {
        if let Some(group) = group {
            pass.set_bind_group(i as u32, group, &[]);
        }
    }
    pass.dispatch_workgroups(size[0], size[1], size[2]);
}

/// Scene resources read by the fog volume, all owned by other passes.
pub(crate) struct FogScene<'a> {
    pub frame: &'a wgpu::Buffer,
    pub lights: [wgpu::BindGroupEntry<'a>; 4],
    pub sun_depth: &'a wgpu::TextureView,
    pub cascades: &'a crate::cascades::CascadeMaps,
}

/// Rows of a map copied to a buffer start on 256-byte boundaries.
const PITCH_TEXELS: u32 = 256 / TEXEL_BYTES;
const TEXEL_BYTES: u32 = 8;
/// Texels of the environment and shadow maps, at the start of the buffer.
const FIXED_TEXELS: u32 = ENVIRONMENT_SIDE * ENVIRONMENT_SIDE + SHADOW_SIDE * SHADOW_SIDE;

/// Place of the maps that depend on the settings, in texels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Layout {
    clouds: (u32, u32),
    fog: [u32; 3],
}

impl Layout {
    fn pitch(columns: u32) -> u32 {
        columns.next_multiple_of(PITCH_TEXELS)
    }
    fn fog_start(&self) -> u32 {
        FIXED_TEXELS + 2 * Self::pitch(self.clouds.0) * self.clouds.1
    }
    fn texels(&self) -> u32 {
        self.fog_start() + Self::pitch(self.fog[0]) * self.fog[1] * self.fog[2]
    }
    /// Rows `store` and `store_view` of the uniform block.
    fn rows(&self) -> [f32; 8] {
        [
            FIXED_TEXELS as f32,
            Self::pitch(self.clouds.0) as f32,
            self.fog_start() as f32,
            Self::pitch(self.fog[0]) as f32,
            self.clouds.0 as f32,
            self.clouds.1 as f32,
            0.0,
            0.0,
        ]
    }
}

fn store_buffer(device: &wgpu::Device, texels: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Participating media maps"),
        size: u64::from(texels) * u64::from(TEXEL_BYTES),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl MediaResources {
    /// Copies a whole map to its place in the buffer.
    fn publish(&self, encoder: &mut wgpu::CommandEncoder, map: &wgpu::TextureView, first: u32) {
        let texture = map.texture();
        let size = texture.size();
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.store,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: u64::from(first) * u64::from(TEXEL_BYTES),
                    bytes_per_row: Some(Layout::pitch(size.width) * TEXEL_BYTES),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
    }

    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Participating media uniforms"),
                size: (UNIFORM_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            store: store_buffer(device, 1),
            layout: Layout::default(),
            fog_view: volume_view(device, "Fog volume", [1; 3]),
            cloud_view: layers_view(device, (1, 1)),
            environment: map_view(device, "Media environment", 1),
            shadow: map_view(device, "Cloud shadow", 1),
            fog: None,
            clouds: None,
            cloud_extent: (1, 1),
            maps: false,
            environment_key: Vec::new(),
            shadow_key: Vec::new(),
            enabled: false,
        }
    }

    /// Entries of the frame group shared by all mesh pipelines.
    pub fn frame_entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            buffer(FIRST, &self.uniforms),
            buffer(FIRST + 1, &self.store),
        ]
    }

    /// The same entries for pipelines with an explicit layout.
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
        [
            wgpu::BufferBindingType::Uniform,
            wgpu::BufferBindingType::Storage { read_only: true },
        ]
        .into_iter()
        .zip(FIRST..)
        .map(|(ty, binding)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or_else(|_| unreachable!("two entries"))
    }

    /// Environment map binding for image-based lighting captures.
    pub fn environment(&self) -> &wgpu::TextureView {
        &self.environment
    }

    #[cfg(test)]
    pub fn shadow_texture(&self) -> &wgpu::Texture {
        self.shadow.texture()
    }

    /// Stops every contribution; textures stay allocated for the next use.
    pub fn disable(&mut self, queue: &wgpu::Queue) {
        if self.enabled {
            queue.write_buffer(&self.uniforms, 0, &[0; UNIFORM_FLOATS * 4]);
            self.enabled = false;
            self.environment_key.clear();
            self.shadow_key.clear();
        }
    }

    /// Allocates what `settings` needs. Returns whether a view sampled by the
    /// frame groups was replaced.
    fn ensure(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: &Volumetrics,
        inputs: &FrameInputs,
    ) -> bool {
        if let Some(fog) = &settings.fog {
            if self.fog.as_ref().is_none_or(|f| f.grid != fog.grid) {
                let (inject, integrate) = match self.fog.take() {
                    Some(f) => (f.inject, f.integrate),
                    None => {
                        let source = [crate::mesh_shader::FORWARD, FOG_SHADER_TAIL].concat();
                        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                            label: Some("Fog volume"),
                            source: wgpu::ShaderSource::Wgsl(source.into()),
                        });
                        (
                            pipeline(device, &module, "fog_inject"),
                            pipeline(device, &module, "fog_integrate"),
                        )
                    }
                };
                self.fog_view = volume_view(device, "Fog volume", fog.grid);
                self.fog = Some(Fog {
                    inject,
                    integrate,
                    grid: fog.grid,
                    media: volume_view(device, "Fog media", fog.grid),
                });
            }
        }
        let clouds = settings.active_clouds(inputs.physical);
        if inputs.physical {
            self.ensure_clouds(device, queue);
            if !self.maps {
                self.environment = map_view(device, "Media environment", ENVIRONMENT_SIDE);
                self.shadow = map_view(device, "Cloud shadow", SHADOW_SIDE);
                self.maps = true;
            }
        }
        if let Some(clouds) = clouds {
            // Very large targets take a coarser view that fits one binding.
            let limit = device.limits().max_storage_buffer_binding_size / u64::from(TEXEL_BYTES);
            let fits = |extent: (u32, u32)| {
                let clouds = Layout {
                    clouds: extent,
                    fog: [256, 256, crate::volumetric::MAX_FROXELS.div_ceil(256 * 256)],
                };
                u64::from(clouds.texels()) <= limit
            };
            let mut n = clouds.resolution_divisor;
            let mut extent = (inputs.extent.0.div_ceil(n), inputs.extent.1.div_ceil(n));
            while !fits(extent) && extent.0.max(extent.1) > 1 {
                n += 1;
                extent = (inputs.extent.0.div_ceil(n), inputs.extent.1.div_ceil(n));
            }
            if self.cloud_extent != extent {
                self.cloud_view = layers_view(device, extent);
                self.cloud_extent = extent;
            }
        }
        let layout = Layout {
            clouds: self.cloud_extent,
            fog: self.fog.as_ref().map_or([0; 3], |f| f.grid),
        };
        let replaced = layout != self.layout;
        if replaced {
            self.layout = layout;
            self.store = store_buffer(device, layout.texels());
        }
        replaced
    }

    fn ensure_clouds(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.clouds.is_some() {
            return;
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds"),
            source: wgpu::ShaderSource::Wgsl(CLOUD_SHADER.into()),
        });
        let noise = texture(
            device,
            "Cloud noise",
            [NOISE_SIDE; 3],
            true,
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        dispatch(
            device,
            &mut encoder,
            &pipeline(device, &module, "build_noise"),
            &[&[view(7, &noise)]],
            [NOISE_SIDE.div_ceil(4); 3],
        );
        queue.submit([encoder.finish()]);
        self.clouds = Some(Clouds {
            view: pipeline(device, &module, "view_clouds"),
            environment: pipeline(device, &module, "view_environment"),
            shadow: pipeline(device, &module, "cast_shadow"),
            noise,
            repeat: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Cloud noise"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        });
    }

    /// Inputs of the cloud marching passes, before their output.
    fn cloud_entries<'a>(
        &'a self,
        clouds: &'a Clouds,
        sky: &'a SkyTables,
    ) -> [wgpu::BindGroupEntry<'a>; 7] {
        [
            buffer(0, &self.uniforms),
            buffer(1, &sky.uniforms),
            view(2, &sky.transmittance_view),
            view(3, &sky.aerial),
            sampler(4, &sky.sampler),
            view(5, &clouds.noise),
            sampler(6, &clouds.repeat),
        ]
    }

    /// Uploads the frame's media and refreshes the environment and shadow
    /// maps whose inputs changed. Returns (frame groups must be rebuilt,
    /// environment map changed).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: &Volumetrics,
        inputs: &FrameInputs,
        sky: &SkyTables,
        sky_changed: bool,
    ) -> Result<(bool, bool), MeshError> {
        let scope = GpuScopes::new(device);
        let replaced = self.ensure(device, queue, settings, inputs);
        let mut uniform = settings.uniform(inputs);
        uniform[super::BLOCK + super::STORE..].copy_from_slice(&self.layout.rows());
        let bytes: Vec<u8> = uniform.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.uniforms, 0, &bytes);
        self.enabled = true;
        let mut refreshed = false;
        if let (true, Some(clouds)) = (inputs.physical, &self.clouds) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Participating media maps"),
            });
            let active = settings.active_clouds(true);
            // The environment follows the light, the eye height and, at the
            // layer's period, the drifting clouds.
            let period = active.map_or(0.0, |c| c.environment_period_s);
            let tick = match active {
                Some(_) if period > 0.0 => (settings.time_s / period).floor(),
                Some(_) => settings.time_s,
                None => 0.0,
            };
            let mut key = uniform[super::BLOCK..][..super::STORE].to_vec();
            key[0] = (inputs.eye[0] * inputs.metres_per_unit / 100.0).round();
            key[2] = (inputs.eye[2] * inputs.metres_per_unit / 100.0).round();
            key[32..40].fill(0.0); // fog banks and froxel grid
            key[48..50].fill(0.0); // drift, replaced by the tick
            key[56..58].fill(0.0); // shadow map centre
            key.push(tick);
            if sky_changed || key != self.environment_key {
                let mut entries = self.cloud_entries(clouds, sky).to_vec();
                entries.push(view(9, &self.environment));
                let n = ENVIRONMENT_SIDE.div_ceil(8);
                dispatch(
                    device,
                    &mut encoder,
                    &clouds.environment,
                    &[&entries],
                    [n, n, 1],
                );
                self.environment_key = key;
                refreshed = true;
            }
            if replaced || refreshed {
                self.publish(&mut encoder, &self.environment, 0);
            }
            let mut cast = false;
            if active.is_some() {
                // Layer rows, and the light direction the map is cast along.
                let rows = &uniform[super::BLOCK..][..super::STORE];
                let mut key = rows[40..].to_vec();
                key.extend_from_slice(&rows[4..7]);
                if key != self.shadow_key {
                    let entries = [
                        buffer(0, &self.uniforms),
                        view(5, &clouds.noise),
                        sampler(6, &clouds.repeat),
                        view(9, &self.shadow),
                    ];
                    let n = SHADOW_SIDE.div_ceil(8);
                    dispatch(device, &mut encoder, &clouds.shadow, &[&entries], [n, n, 1]);
                    self.shadow_key = key;
                    cast = true;
                }
            }
            if replaced || cast {
                let first = ENVIRONMENT_SIDE * ENVIRONMENT_SIDE;
                self.publish(&mut encoder, &self.shadow, first);
            }
            queue.submit([encoder.finish()]);
        }
        scope.check()?;
        Ok((replaced, refreshed))
    }

    /// Marches the clouds seen by the main camera.
    pub fn encode_clouds(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sky: &SkyTables,
    ) {
        let Some(clouds) = &self.clouds else { return };
        let mut entries = self.cloud_entries(clouds, sky).to_vec();
        entries.push(view(8, &self.cloud_view));
        let (w, h) = self.cloud_extent;
        dispatch(
            device,
            encoder,
            &clouds.view,
            &[&entries],
            [w.div_ceil(8), h.div_ceil(8), 1],
        );
        self.publish(encoder, &self.cloud_view, FIXED_TEXELS);
    }

    /// Lights and integrates the froxels of the main camera.
    pub fn encode_fog(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &FogScene<'_>,
    ) {
        let Some(fog) = &self.fog else { return };
        let [x, y, z] = fog.grid;
        let mut frame = vec![buffer(0, scene.frame)];
        frame.extend(scene.lights.iter().cloned());
        frame.extend(self.frame_entries());
        let maps = [
            view(0, scene.sun_depth),
            buffer(12, &scene.cascades.uniforms),
            view(13, &scene.cascades.array),
            sampler(14, &scene.cascades.compare),
            buffer(16, &scene.cascades.local_uniform),
        ];
        dispatch(
            device,
            encoder,
            &fog.inject,
            &[&frame, &maps, &[view(20, &fog.media)]],
            [x.div_ceil(4), y.div_ceil(4), z.div_ceil(4)],
        );
        dispatch(
            device,
            encoder,
            &fog.integrate,
            &[
                &[buffer(FIRST, &self.uniforms)],
                &[],
                &[view(21, &fog.media), view(22, &self.fog_view)],
            ],
            [x.div_ceil(8), y.div_ceil(8), 1],
        );
        self.publish(encoder, &self.fog_view, self.layout.fog_start());
    }
}
