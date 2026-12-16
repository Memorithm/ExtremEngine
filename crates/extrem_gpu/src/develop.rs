//! Photographic development for renderers created with a linear scene target.
//!
//! The opaque scene, reflections, particles and volumes are drawn into a
//! half-float radiance target. Development then meters the image, adapts the
//! exposure, spreads bright light over a chain of reduced levels and encodes
//! the result for the display target.
use crate::{MeshError, mesh_safety::GpuScopes};

/// Format of the linear radiance target used by developed renderers.
pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Largest number of reduced glow levels.
pub const MAX_GLOW_LEVELS: u32 = 6;
const PARAM_BYTES: u64 = 64;
const BIN_BYTES: u64 = 256 * 4;
const STATE_BYTES: u64 = 16;
/// Lower and upper metering bounds of the histogram in log2 luminance.
pub const METERING_RANGE: [f32; 2] = [-12.0, 12.0];
const KEY: f32 = 0.18;
const FILM_SPEED: f32 = 0.8;

/// How the developed image chooses its exposure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metering {
    /// Fixed gain of `2^stops` applied to scene radiance.
    Manual { stops: f32 },
    /// Metered from the frame's luminance histogram.
    ///
    /// The geometric mean of the pixels between the 10th and 90th percentiles
    /// is clamped to `[min_log2, max_log2]` and mapped to 18 % reflectance.
    /// `adaptation` is the fraction of the remaining log2 difference closed per
    /// developed frame: 1 adapts immediately, smaller values adapt gradually.
    Automatic {
        min_log2: f32,
        max_log2: f32,
        adaptation: f32,
    },
}

/// Settings of the photographic development chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostProcess {
    pub metering: Metering,
    /// Stops added after metering. Ignored by manual metering, which already
    /// carries its own gain.
    pub compensation: f32,
    /// Fraction of each pixel replaced by light spread from the glow chain, in [0, 0.5].
    pub glow: f32,
    /// Saturation around luminance in [0, 2]; 1 keeps the scene chroma.
    pub saturation: f32,
    /// Linear per-channel white balance gains in [0.25, 4].
    pub white_balance: [f32; 3],
    /// Adds sub-quantum noise before 8-bit storage to hide banding.
    pub dither: bool,
}

impl Default for PostProcess {
    fn default() -> Self {
        Self {
            metering: Metering::Automatic {
                min_log2: -10.0,
                max_log2: 10.0,
                adaptation: 1.0,
            },
            compensation: 0.0,
            glow: 0.04,
            saturation: 1.0,
            white_balance: [1.0; 3],
            dither: true,
        }
    }
}

impl PostProcess {
    /// Rejects non-finite or out-of-contract settings.
    pub fn validate(&self) -> Result<(), MeshError> {
        let finite = |v: f32| v.is_finite();
        let exposure_ok = match self.metering {
            Metering::Manual { stops } => finite(stops) && (-16.0..=16.0).contains(&stops),
            Metering::Automatic {
                min_log2,
                max_log2,
                adaptation,
            } => {
                finite(min_log2)
                    && finite(max_log2)
                    && METERING_RANGE[0] <= min_log2
                    && min_log2 <= max_log2
                    && max_log2 <= METERING_RANGE[1]
                    && adaptation > 0.0
                    && adaptation <= 1.0
            }
        };
        if !exposure_ok
            || !(-8.0..=8.0).contains(&self.compensation)
            || !(0.0..=0.5).contains(&self.glow)
            || !(0.0..=2.0).contains(&self.saturation)
            || self.white_balance.iter().any(|g| !(0.25..=4.0).contains(g))
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(())
    }

    fn packed(&self, levels: u32, display_srgb: bool, reset: bool) -> [f32; 16] {
        let (automatic, stops, low, high, adaptation) = match self.metering {
            Metering::Manual { stops } => (0.0, stops, METERING_RANGE[0], METERING_RANGE[1], 1.0),
            Metering::Automatic {
                min_log2,
                max_log2,
                adaptation,
            } => (1.0, self.compensation, min_log2, max_log2, adaptation),
        };
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        let [r, g, b] = self.white_balance;
        [
            automatic,
            stops,
            low,
            high,
            adaptation,
            self.glow,
            self.saturation,
            flag(self.dither),
            r,
            g,
            b,
            flag(reset),
            levels as f32,
            flag(display_srgb),
            0.0,
            0.0,
        ]
    }

    /// CPU reference of the development of one linear pixel without glow,
    /// dithering or metering, for an already known exposure gain.
    ///
    /// Returns display-encoded sRGB values in [0, 1].
    pub fn develop_reference(&self, rgb: [f32; 3], gain: f32) -> [f32; 3] {
        let c: [f32; 3] = std::array::from_fn(|i| rgb[i] * gain * self.white_balance[i]);
        let y = luminance(c);
        c.map(|v| encode_srgb(film((y + (v - y) * self.saturation).max(0.0))))
    }

    /// Exposure gain that automatic metering assigns to a uniform image of
    /// luminance `y`, before histogram quantization.
    pub fn metered_gain(&self, y: f32) -> f32 {
        match self.metering {
            Metering::Manual { stops } => stops.exp2(),
            Metering::Automatic {
                min_log2, max_log2, ..
            } => {
                let log = y.log2().clamp(min_log2, max_log2);
                self.compensation.exp2() * KEY / log.exp2()
            }
        }
    }
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn film(x: f32) -> f32 {
    let v = x * FILM_SPEED;
    (v * (2.51 * v + 0.03) / (v * (2.43 * v + 0.59) + 0.14)).clamp(0.0, 1.0)
}

fn encode_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Number of glow levels for a scene extent: the first level has half the
/// scene resolution and every level keeps at least four texels per side.
pub fn glow_levels(width: u32, height: u32) -> u32 {
    let side = width.min(height) / 2;
    let mut levels = 0;
    while levels < MAX_GLOW_LEVELS && (side >> levels) >= 4 {
        levels += 1;
    }
    levels.max(1)
}

struct Targets {
    size: (u32, u32),
    scene_texture: wgpu::Texture,
    scene: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    meter_groups: [wgpu::BindGroup; 2],
    reduce_groups: Vec<wgpu::BindGroup>,
    expand_groups: Vec<wgpu::BindGroup>,
    develop_group: wgpu::BindGroup,
}

pub(crate) struct Development {
    settings: PostProcess,
    reset: bool,
    params: wgpu::Buffer,
    bins: wgpu::Buffer,
    state: wgpu::Buffer,
    sampler: wgpu::Sampler,
    histogram: wgpu::ComputePipeline,
    meter: wgpu::ComputePipeline,
    reduce_first: wgpu::RenderPipeline,
    reduce: wgpu::RenderPipeline,
    expand: wgpu::RenderPipeline,
    develop: wgpu::RenderPipeline,
    display: wgpu::TextureFormat,
    targets: Option<Targets>,
}

impl Development {
    pub fn new(
        device: &wgpu::Device,
        display: wgpu::TextureFormat,
        settings: PostProcess,
    ) -> Result<Self, MeshError> {
        settings.validate()?;
        let scope = GpuScopes::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Photographic development"),
            source: wgpu::ShaderSource::Wgsl(include_str!("develop.wgsl").into()),
        });
        let compute = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let screen = |entry: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_screen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let histogram = compute("histogram");
        let meter = compute("meter");
        let reduce_first = screen("fs_reduce_first", SCENE_FORMAT, None);
        let reduce = screen("fs_reduce", SCENE_FORMAT, None);
        let expand = screen("fs_expand", SCENE_FORMAT, Some(add));
        let develop = screen("fs_develop", display, None);
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let params = buffer(
            "Development settings",
            PARAM_BYTES,
            U::UNIFORM | U::COPY_DST,
        );
        let bins = buffer("Luminance histogram", BIN_BYTES, U::STORAGE | U::COPY_DST);
        let state = buffer("Adapted exposure", STATE_BYTES, U::STORAGE | U::COPY_DST);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Development filter"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        scope.check()?;
        Ok(Self {
            settings,
            reset: true,
            params,
            bins,
            state,
            sampler,
            histogram,
            meter,
            reduce_first,
            reduce,
            expand,
            develop,
            display,
            targets: None,
        })
    }

    pub fn settings(&self) -> PostProcess {
        self.settings
    }

    pub fn configure(&mut self, settings: PostProcess) -> Result<(), MeshError> {
        settings.validate()?;
        let was_auto = matches!(self.settings.metering, Metering::Automatic { .. });
        if !was_auto && matches!(settings.metering, Metering::Automatic { .. }) {
            self.reset = true;
        }
        self.settings = settings;
        Ok(())
    }

    /// The next developed frame adopts its metered exposure immediately.
    pub fn reset_adaptation(&mut self) {
        self.reset = true;
    }

    /// Returns the linear scene target, creating size-dependent resources.
    pub fn scene(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Result<&wgpu::TextureView, MeshError> {
        if self.targets.as_ref().map(|t| t.size) != Some((width, height)) {
            self.targets = None;
            let scope = GpuScopes::new(device);
            let targets = self.create_targets(device, width, height);
            scope.check()?;
            self.targets = Some(targets);
        }
        Ok(&self
            .targets
            .as_ref()
            .ok_or(MeshError::ReadbackUnavailable)?
            .scene)
    }

    /// Linear scene target of the current size, for radiance readback.
    pub fn scene_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.scene_texture)
    }

    fn create_targets(&self, device: &wgpu::Device, width: u32, height: u32) -> Targets {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let scene_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Linear scene radiance"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: usage | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scene = scene_texture.create_view(&Default::default());
        let count = glow_levels(width, height);
        let glow = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Glow levels"),
            size: wgpu::Extent3d {
                width: (width / 2).max(1),
                height: (height / 2).max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage,
            view_formats: &[],
        });
        let levels: Vec<_> = (0..count)
            .map(|level| {
                glow.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let sampler = wgpu::BindGroupEntry {
            binding: 5,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        };
        let group = |pipeline: &wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Development inputs"),
                layout: pipeline,
                entries,
            })
        };
        let meter_groups = [
            group(
                &self.histogram.get_bind_group_layout(0),
                &[
                    texture(0, &scene),
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.bins.as_entire_binding(),
                    },
                ],
            ),
            group(
                &self.meter.get_bind_group_layout(0),
                &[
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.bins.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.state.as_entire_binding(),
                    },
                ],
            ),
        ];
        let reduce_groups = (0..count as usize)
            .map(|i| {
                let (layout, source) = if i == 0 {
                    (self.reduce_first.get_bind_group_layout(0), &scene)
                } else {
                    (self.reduce.get_bind_group_layout(0), &levels[i - 1])
                };
                group(&layout, &[texture(0, source), sampler.clone()])
            })
            .collect();
        let expand_groups = (1..count as usize)
            .map(|i| {
                group(
                    &self.expand.get_bind_group_layout(0),
                    &[texture(0, &levels[i]), sampler.clone()],
                )
            })
            .collect();
        let develop_group = group(
            &self.develop.get_bind_group_layout(0),
            &[
                texture(0, &scene),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.params.as_entire_binding(),
                },
                texture(4, &levels[0]),
                sampler.clone(),
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.state.as_entire_binding(),
                },
            ],
        );
        Targets {
            size: (width, height),
            scene_texture,
            scene,
            levels,
            meter_groups,
            reduce_groups,
            expand_groups,
            develop_group,
        }
    }

    /// Records metering, glow and display encoding into `output`.
    pub fn record(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) -> Result<(), MeshError> {
        let targets = self
            .targets
            .as_ref()
            .ok_or(MeshError::ReadbackUnavailable)?;
        let count = targets.levels.len() as u32;
        let packed = self
            .settings
            .packed(count, self.display.is_srgb(), self.reset);
        let bytes: Vec<u8> = packed.into_iter().flat_map(f32::to_le_bytes).collect();
        queue.write_buffer(&self.params, 0, &bytes);
        self.reset = false;
        let automatic = matches!(self.settings.metering, Metering::Automatic { .. });
        if automatic {
            encoder.clear_buffer(&self.bins, 0, None);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Exposure metering"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.histogram);
            pass.set_bind_group(0, &targets.meter_groups[0], &[]);
            let (w, h) = targets.size;
            pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
            pass.set_pipeline(&self.meter);
            pass.set_bind_group(0, &targets.meter_groups[1], &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        let screen = |encoder: &mut wgpu::CommandEncoder,
                      label: &str,
                      view: &wgpu::TextureView,
                      load: wgpu::LoadOp<wgpu::Color>,
                      pipeline: &wgpu::RenderPipeline,
                      group: &wgpu::BindGroup| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        for (i, group) in targets.reduce_groups.iter().enumerate() {
            let pipeline = if i == 0 {
                &self.reduce_first
            } else {
                &self.reduce
            };
            screen(
                encoder,
                "Glow reduction",
                &targets.levels[i],
                clear,
                pipeline,
                group,
            );
        }
        for i in (1..count as usize).rev() {
            screen(
                encoder,
                "Glow expansion",
                &targets.levels[i - 1],
                wgpu::LoadOp::Load,
                &self.expand,
                &targets.expand_groups[i - 1],
            );
        }
        screen(
            encoder,
            "Display development",
            output,
            clear,
            &self.develop,
            &targets.develop_group,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_valid() {
        assert!(PostProcess::default().validate().is_ok());
    }

    #[test]
    fn invalid_settings_fail_closed() {
        let base = PostProcess::default();
        let cases = [
            PostProcess { glow: 0.6, ..base },
            PostProcess {
                saturation: f32::NAN,
                ..base
            },
            PostProcess {
                white_balance: [1.0, 0.1, 1.0],
                ..base
            },
            PostProcess {
                compensation: 9.0,
                ..base
            },
            PostProcess {
                metering: Metering::Manual {
                    stops: f32::INFINITY,
                },
                ..base
            },
            PostProcess {
                metering: Metering::Automatic {
                    min_log2: 2.0,
                    max_log2: 1.0,
                    adaptation: 1.0,
                },
                ..base
            },
            PostProcess {
                metering: Metering::Automatic {
                    min_log2: -4.0,
                    max_log2: 4.0,
                    adaptation: 0.0,
                },
                ..base
            },
        ];
        for case in cases {
            assert!(case.validate().is_err(), "{case:?}");
        }
    }

    #[test]
    fn display_curve_is_monotonic_and_bounded() {
        let mut previous = 0.0;
        for i in 0..=4000 {
            let x = i as f32 * 0.01;
            let y = film(x);
            assert!(y >= previous && (0.0..=1.0).contains(&y));
            previous = y;
        }
        assert_eq!(film(0.0), 0.0);
        assert!(film(1000.0) > 0.99);
    }

    #[test]
    fn metered_key_lands_near_display_middle_grey() {
        let settings = PostProcess::default();
        for y in [0.01, 0.2, 3.0, 40.0] {
            let gain = settings.metered_gain(y);
            let out = settings.develop_reference([y; 3], gain);
            assert!((out[0] - 0.49).abs() < 0.02, "{y}: {out:?}");
        }
    }

    #[test]
    fn compensation_and_saturation_behave() {
        let settings = PostProcess {
            compensation: 1.0,
            ..PostProcess::default()
        };
        assert!((settings.metered_gain(1.0) - 0.36).abs() < 1e-6);
        let grey = PostProcess {
            saturation: 0.0,
            ..PostProcess::default()
        }
        .develop_reference([0.5, 0.1, 0.2], 1.0);
        assert!((grey[0] - grey[1]).abs() < 1e-6 && (grey[1] - grey[2]).abs() < 1e-6);
    }

    #[test]
    fn glow_levels_fit_the_extent() {
        assert_eq!(glow_levels(1920, 1080), 6);
        assert_eq!(glow_levels(64, 64), 4);
        assert_eq!(glow_levels(4, 4), 1);
        assert_eq!(glow_levels(1, 1), 1);
    }
}
