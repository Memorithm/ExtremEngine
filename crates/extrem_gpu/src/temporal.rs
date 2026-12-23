//! Opt-in temporal anti-aliasing and reconstruction for developed renderers.
//!
//! Each frame the main camera is shifted by a sub-pixel offset taken from a
//! low-discrepancy sequence. The jittered linear radiance, optionally drawn
//! at a reduced internal resolution, is accumulated into an output-resolution
//! history: the history is reprojected along the geometry buffer's motion of
//! the closest surface, clipped to the current neighbourhood's colour
//! statistics and blended with the new samples. A contrast-adaptive
//! sharpening step then feeds the lens without touching the history.
use crate::develop::SCENE_FORMAT;
use crate::mesh_data::MeshError;
use crate::mesh_safety::GpuScopes;

/// Smallest accepted internal resolution scale per axis.
pub const MIN_RENDER_SCALE: f32 = 0.5;
/// Longest accepted jitter sequence.
pub const MAX_JITTER_PHASES: u32 = 64;
const PARAM_BYTES: u64 = 48;
/// Format of the reactivity mask; only its alpha channel is written.
pub(crate) const REACTIVE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Colour target of the mask pipelines of particles, discharge arcs and
/// transparent surfaces: each pixel keeps the largest coverage drawn there.
pub(crate) fn reactive_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format: REACTIVE_FORMAT,
        blend: Some(wgpu::BlendState {
            color: wgpu::BlendComponent::REPLACE,
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
        }),
        write_mask: wgpu::ColorWrites::ALPHA,
    }
}

/// Settings of the temporal resolve. See [`crate::MeshRenderer::set_temporal`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemporalSettings {
    /// Weight of the current frame at full sample confidence, in (0, 1].
    /// Smaller values accumulate more frames; 1 disables accumulation.
    pub feedback: f32,
    /// Half extent, in standard deviations of the current 3 x 3
    /// neighbourhood, of the colour box that clips reprojected history.
    /// In [0.5, 4]; smaller values reject stale history sooner.
    pub clip_extent: f32,
    /// Strength of the contrast-adaptive sharpening in [0, 1]. Zero passes the
    /// resolved image through unchanged.
    pub sharpness: f32,
    /// Internal render resolution per axis relative to the output, in
    /// [`MIN_RENDER_SCALE`, 1]. Extents are floored and at least one pixel,
    /// as the dynamic resolution controller's own extent rule.
    pub render_scale: f32,
    /// Length of the sub-pixel jitter sequence in [1, `MAX_JITTER_PHASES`].
    /// One phase keeps the projection fixed.
    pub phases: u32,
}

impl Default for TemporalSettings {
    fn default() -> Self {
        Self {
            feedback: 0.1,
            clip_extent: 1.25,
            sharpness: 0.25,
            render_scale: 1.0,
            phases: 8,
        }
    }
}

impl TemporalSettings {
    /// Rejects non-finite or out-of-range settings with `MeshError::InvalidColor`.
    pub fn validate(&self) -> Result<(), MeshError> {
        let ok = self.feedback > 0.0
            && self.feedback <= 1.0
            && (0.5..=4.0).contains(&self.clip_extent)
            && (0.0..=1.0).contains(&self.sharpness)
            && (MIN_RENDER_SCALE..=1.0).contains(&self.render_scale)
            && (1..=MAX_JITTER_PHASES).contains(&self.phases);
        if ok {
            Ok(())
        } else {
            Err(MeshError::InvalidColor)
        }
    }

    /// Internal extent for an output extent, or `None` for an empty output.
    pub fn render_extent(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 || !self.render_scale.is_finite() || self.render_scale <= 0.0 {
            return None;
        }
        let axis = |n: u32| ((f64::from(n) * f64::from(self.render_scale)).floor() as u32).max(1);
        Some((axis(width), axis(height)))
    }
}

/// Radical inverse of `index` in `base`, in [0, 1).
pub fn radical_inverse(mut index: u32, base: u32) -> f32 {
    let mut result = 0.0f64;
    let mut fraction = 1.0 / f64::from(base);
    while index > 0 {
        result += f64::from(index % base) * fraction;
        index /= base;
        fraction /= f64::from(base);
    }
    result as f32
}

/// Sample offset of frame `frame` in render pixels, X right and Y down, each
/// in (-0.5, 0.5). Uses bases 2 and 3, skipping index zero so the sequence
/// is centred. A single phase returns the pixel centre.
pub fn jitter(frame: u64, phases: u32) -> [f32; 2] {
    if phases <= 1 {
        return [0.0, 0.0];
    }
    let index = (frame % u64::from(phases)) as u32 + 1;
    [
        radical_inverse(index, 2) - 0.5,
        radical_inverse(index, 3) - 0.5,
    ]
}

/// Normalized-device shift that makes render pixel `k` sample the unshifted
/// image at `k + 0.5 + offset` pixels.
pub(crate) fn jitter_ndc(offset: [f32; 2], extent: (u32, u32)) -> [f32; 2] {
    [
        -2.0 * offset[0] / extent.0 as f32,
        2.0 * offset[1] / extent.1 as f32,
    ]
}

struct Targets {
    output: (u32, u32),
    render: (u32, u32),
    input_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    reactive_view: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
}

/// GPU state of the temporal resolve owned by a developed `MeshRenderer`.
pub(crate) struct Temporal {
    settings: TemporalSettings,
    resolve: wgpu::RenderPipeline,
    sharpen: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    targets: Option<Targets>,
    /// Index of the history slot written by the last frame.
    latest: usize,
    valid: bool,
    frame: u64,
    jitter: [f32; 2],
}

impl Temporal {
    pub(crate) fn new(
        device: &wgpu::Device,
        settings: TemporalSettings,
    ) -> Result<Self, MeshError> {
        settings.validate()?;
        let scope = GpuScopes::new(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Temporal resolve"),
            source: wgpu::ShaderSource::Wgsl(include_str!("temporal.wgsl").into()),
        });
        let screen = |entry: &str| {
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
                        format: SCENE_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let resolve = screen("fs_resolve");
        let sharpen = screen("fs_sharpen");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Temporal history filter"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Temporal resolve settings"),
            size: PARAM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        scope.check()?;
        Ok(Self {
            settings,
            resolve,
            sharpen,
            sampler,
            params,
            targets: None,
            latest: 0,
            valid: false,
            frame: 0,
            jitter: [0.0, 0.0],
        })
    }

    pub(crate) fn settings(&self) -> TemporalSettings {
        self.settings
    }

    /// Replaces the settings. History survives a change of render scale:
    /// it lives at the output resolution and is reprojected, not resampled.
    pub(crate) fn configure(&mut self, settings: TemporalSettings) -> Result<(), MeshError> {
        settings.validate()?;
        self.settings = settings;
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.valid = false;
    }

    /// Offset, in render pixels, of the last prepared frame.
    pub(crate) fn jitter(&self) -> [f32; 2] {
        self.jitter
    }

    /// Number of frames prepared so far.
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// Advances the jitter sequence and returns the offset for this frame.
    pub(crate) fn next_jitter(&mut self) -> [f32; 2] {
        self.jitter = jitter(self.frame, self.settings.phases);
        self.frame = self.frame.wrapping_add(1);
        self.jitter
    }

    /// Allocates the render-resolution input and depth and the two
    /// output-resolution history slots. A new output extent drops history.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        output: (u32, u32),
        render: (u32, u32),
    ) -> Result<(), MeshError> {
        let current = self.targets.as_ref().map(|t| (t.output, t.render));
        if current == Some((output, render)) {
            return Ok(());
        }
        let scope = GpuScopes::new(device);
        let texture = |size: (u32, u32), format, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let keep_history = current.is_some_and(|(o, _)| o == output);
        let history = match self.targets.take() {
            Some(t) if keep_history => t.history,
            _ => {
                self.valid = false;
                [0, 1].map(|_| {
                    texture(output, SCENE_FORMAT, "Temporal history")
                        .create_view(&Default::default())
                })
            }
        };
        let input_view = texture(render, SCENE_FORMAT, "Jittered scene radiance")
            .create_view(&Default::default());
        let reactive_view = texture(render, REACTIVE_FORMAT, "Temporal reactivity")
            .create_view(&Default::default());
        let depth_view = texture(
            render,
            crate::mesh_renderer::DEPTH_FORMAT,
            "Jittered scene depth",
        )
        .create_view(&Default::default());
        scope.check()?;
        self.targets = Some(Targets {
            output,
            render,
            input_view,
            depth_view,
            reactive_view,
            history,
        });
        Ok(())
    }

    /// Jittered scene colour target at the render resolution.
    pub(crate) fn input(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.input_view)
    }

    /// Reactivity mask at the render resolution: alpha is the coverage of
    /// particles, arcs and transparent surfaces, which carry no motion of
    /// their own and lean on the current frame where they are drawn.
    pub(crate) fn reactive(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.reactive_view)
    }

    /// Depth attachment for the jittered main view at the render resolution.
    pub(crate) fn depth(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.depth_view)
    }

    /// Records the resolve into the next history slot and the sharpened copy
    /// into `output`, the lens input.
    pub(crate) fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        planes: &crate::geometry::Planes,
        output: &wgpu::TextureView,
    ) -> Result<(), MeshError> {
        let targets = self
            .targets
            .as_ref()
            .ok_or(MeshError::ReadbackUnavailable)?;
        if planes.extent != targets.render {
            return Err(MeshError::ReadbackUnavailable);
        }
        let s = self.settings;
        let values = [
            targets.output.0 as f32,
            targets.output.1 as f32,
            targets.render.0 as f32,
            targets.render.1 as f32,
            self.jitter[0],
            self.jitter[1],
            s.feedback,
            s.clip_extent,
            if self.valid { 1.0 } else { 0.0 },
            s.sharpness,
            0.0,
            0.0,
        ];
        let bytes: Vec<u8> = values.into_iter().flat_map(f32::to_le_bytes).collect();
        queue.write_buffer(&self.params, 0, &bytes);
        let previous = self.latest;
        let next = 1 - previous;
        let motion = planes.motion.create_view(&Default::default());
        let depth = planes.depth.create_view(&Default::default());
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let resolve_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Temporal resolve inputs"),
            layout: &self.resolve.get_bind_group_layout(0),
            entries: &[
                texture(0, &targets.input_view),
                texture(1, &targets.history[previous]),
                texture(2, &motion),
                texture(3, &depth),
                texture(6, &targets.reactive_view),
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.params.as_entire_binding(),
                },
            ],
        });
        let sharpen_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Temporal sharpening inputs"),
            layout: &self.sharpen.get_bind_group_layout(0),
            entries: &[
                texture(1, &targets.history[next]),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.params.as_entire_binding(),
                },
            ],
        });
        for (label, view, pipeline, group) in [
            (
                "Temporal resolve",
                &targets.history[next],
                &self.resolve,
                &resolve_group,
            ),
            ("Temporal sharpening", output, &self.sharpen, &sharpen_group),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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
        }
        self.latest = next;
        self.valid = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radical_inverse_matches_the_low_discrepancy_sequence() {
        let base2: Vec<f32> = (1..5).map(|i| radical_inverse(i, 2)).collect();
        assert_eq!(base2, [0.5, 0.25, 0.75, 0.125]);
        let base3: Vec<f32> = (1..4).map(|i| radical_inverse(i, 3)).collect();
        assert!((base3[0] - 1.0 / 3.0).abs() < 1e-7);
        assert!((base3[1] - 2.0 / 3.0).abs() < 1e-7);
        assert!((base3[2] - 1.0 / 9.0).abs() < 1e-7);
    }

    #[test]
    fn jitter_stays_inside_the_pixel_and_cycles() {
        for phases in [2, 8, 16, MAX_JITTER_PHASES] {
            let mut mean = [0.0f64; 2];
            for frame in 0..u64::from(phases) {
                let j = jitter(frame, phases);
                assert!(j.iter().all(|v| v.abs() < 0.5), "{j:?}");
                assert_eq!(j, jitter(frame + u64::from(phases), phases));
                mean[0] += f64::from(j[0]);
                mean[1] += f64::from(j[1]);
            }
            // Long enough sequences are roughly centred on the pixel.
            for m in mean.into_iter().filter(|_| phases >= 8) {
                assert!((m / f64::from(phases)).abs() < 0.1, "{phases}: {mean:?}");
            }
        }
        assert_eq!(jitter(7, 1), [0.0, 0.0]);
    }

    #[test]
    fn ndc_shift_moves_samples_by_the_requested_pixels() {
        // A point at NDC x maps to pixel (x + 1) / 2 * width; shifting the
        // image by s moves it s * width / 2 pixels. Sampling at +offset means
        // the image moves by -offset.
        let shift = jitter_ndc([0.25, -0.125], (200, 100));
        assert!((shift[0] * 200.0 / 2.0 + 0.25).abs() < 1e-6);
        // NDC Y is up while pixels grow down: the image moves 0.125 px down.
        assert!((-shift[1] * 100.0 / 2.0 - 0.125).abs() < 1e-6);
    }

    #[test]
    fn extents_follow_the_dynamic_resolution_rule() {
        let mut s = TemporalSettings::default();
        assert_eq!(s.render_extent(1280, 720), Some((1280, 720)));
        s.render_scale = 0.75;
        assert_eq!(s.render_extent(1280, 720), Some((960, 540)));
        s.render_scale = 0.5;
        assert_eq!(s.render_extent(3, 1), Some((1, 1)));
        assert_eq!(s.render_extent(0, 10), None);
    }

    #[test]
    fn invalid_settings_fail_closed() {
        let base = TemporalSettings::default();
        assert!(base.validate().is_ok());
        let bad = [
            TemporalSettings {
                feedback: 0.0,
                ..base
            },
            TemporalSettings {
                feedback: 1.5,
                ..base
            },
            TemporalSettings {
                feedback: f32::NAN,
                ..base
            },
            TemporalSettings {
                clip_extent: 0.1,
                ..base
            },
            TemporalSettings {
                sharpness: -0.1,
                ..base
            },
            TemporalSettings {
                sharpness: f32::INFINITY,
                ..base
            },
            TemporalSettings {
                render_scale: 0.25,
                ..base
            },
            TemporalSettings {
                render_scale: 1.01,
                ..base
            },
            TemporalSettings { phases: 0, ..base },
            TemporalSettings {
                phases: MAX_JITTER_PHASES + 1,
                ..base
            },
        ];
        for settings in bad {
            assert_eq!(
                settings.validate(),
                Err(MeshError::InvalidColor),
                "{settings:?}"
            );
        }
    }
}
