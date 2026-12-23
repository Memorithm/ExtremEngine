//! Opt-in screen-space ambient occlusion and reflections for the main camera.
//!
//! Both read the geometry prepass. Occlusion runs before the opaque pass,
//! which scales its ambient and environment terms with it (never the sun or
//! local lights). Reflections run after the opaque pass and replace the
//! environment's specular radiance where a ray finds the scene on screen.
use crate::mesh_safety::GpuScopes;
use crate::{MeshError, geometry};
use std::borrow::Cow;

const VIEW_BYTES: u64 = 2 * 64 + 5 * 16;
/// Extent header of the visibility buffer read by the forward shader.
const HEADER_BYTES: u64 = 16;
const TRACED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Shading normal and roughness, specular weight, and the radiance it weighted.
const PLANE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const OCCLUSION_SHADER: &str = concat!(
    include_str!("screen_space/common.wgsl"),
    include_str!("screen_space/occlusion.wgsl")
);
const REFLECTION_SHADER: &str = concat!(
    include_str!("screen_space/common.wgsl"),
    include_str!("ibl/sample.wgsl"),
    include_str!("screen_space/reflection.wgsl")
);

/// Horizon-based ambient occlusion (see [`crate::MeshRenderer::set_ambient_occlusion`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientOcclusion {
    /// World distance beyond which geometry no longer occludes, in metres.
    /// Its influence fades over the second half of this distance.
    pub radius: f32,
    /// Slices through the view ray per pixel, 1 to 8. A 4x4 pattern
    /// multiplies them by sixteen after filtering.
    pub slices: u32,
    /// Depth samples on each side of a slice, 1 to 32.
    pub steps: u32,
}

impl Default for AmbientOcclusion {
    fn default() -> Self {
        Self {
            radius: 2.0,
            slices: 3,
            steps: 8,
        }
    }
}

impl AmbientOcclusion {
    /// Rejects non-finite or out-of-contract settings.
    pub fn validate(&self) -> Result<(), MeshError> {
        if !(0.01..=1000.0).contains(&self.radius)
            || !(1..=8).contains(&self.slices)
            || !(1..=32).contains(&self.steps)
        {
            return Err(MeshError::InvalidLight);
        }
        Ok(())
    }
}

/// Screen-space reflections (see [`crate::MeshRenderer::set_screen_reflections`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenReflections {
    /// Longest reflected ray in metres. Hits fade out over its last fifth.
    pub max_distance: f32,
    /// Depth given to every visible surface, in metres: a ray further behind
    /// passes without touching it.
    pub thickness: f32,
    /// Depth samples along a ray, 8 to 256, before the crossing is refined.
    pub steps: u32,
    /// Rays per pixel drawn from the specular lobe, 1 to 8.
    pub rays: u32,
    /// Roughness from which surfaces keep the environment alone, in (0, 1].
    /// Reflections fade over the last quarter below it.
    pub max_roughness: f32,
}

impl Default for ScreenReflections {
    fn default() -> Self {
        Self {
            max_distance: 40.0,
            thickness: 0.3,
            steps: 64,
            rays: 2,
            max_roughness: 0.7,
        }
    }
}

impl ScreenReflections {
    /// Rejects non-finite or out-of-contract settings.
    pub fn validate(&self) -> Result<(), MeshError> {
        if !(0.01..=10_000.0).contains(&self.max_distance)
            || !(0.001..=100.0).contains(&self.thickness)
            || !(8..=256).contains(&self.steps)
            || !(1..=8).contains(&self.rays)
            || !(0.01..=1.0).contains(&self.max_roughness)
        {
            return Err(MeshError::InvalidLight);
        }
        Ok(())
    }
}

/// Colour targets of the reflective opaque pipelines.
pub(crate) fn reflective_targets(
    scene: wgpu::TextureFormat,
) -> [Option<wgpu::ColorTargetState>; 4] {
    [scene, PLANE_FORMAT, PLANE_FORMAT, PLANE_FORMAT].map(|format| Some(format.into()))
}

/// Visibility buffer bound by cameras without screen-space occlusion.
pub(crate) fn blank_visibility(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("No screen occlusion"),
        size: 2 * HEADER_BYTES,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

struct OcclusionPasses {
    trace: wgpu::ComputePipeline,
    filter: wgpu::ComputePipeline,
    targets: Option<OcclusionTargets>,
}

struct OcclusionTargets {
    extent: (u32, u32),
    traced: wgpu::Buffer,
    filtered: wgpu::Buffer,
}

struct ReflectionPasses {
    trace: wgpu::ComputePipeline,
    composite: wgpu::RenderPipeline,
    targets: Option<ReflectionTargets>,
}

struct ReflectionTargets {
    extent: (u32, u32),
    surface: wgpu::TextureView,
    weight: wgpu::TextureView,
    environment: wgpu::TextureView,
    traced: wgpu::TextureView,
}

/// Settings, pipelines and per-extent resources of both effects. Nothing is
/// allocated on the GPU until one of them is enabled.
#[derive(Default)]
pub(crate) struct ScreenSpace {
    pub occlusion: Option<AmbientOcclusion>,
    pub reflections: Option<ScreenReflections>,
    view: Option<wgpu::Buffer>,
    occlusion_passes: Option<OcclusionPasses>,
    reflection_passes: Option<ReflectionPasses>,
}

/// The main view of one frame, as the screen-space passes see it.
pub(crate) struct FrameView<'a> {
    pub camera: &'a [f32; 16],
    pub eye: [f32; 3],
    pub extent: (u32, u32),
    /// Frame count of a temporal accumulation, whose samples then differ from
    /// one frame to the next; zero without accumulation.
    pub frame: u64,
    /// Upper bound of the occlusion radius: a probe grid already holds what is
    /// occluded beyond its spacing.
    pub reach: f32,
}

/// Inputs of one frame's reflection pass.
pub(crate) struct ReflectionInputs<'a> {
    pub planes: &'a geometry::Planes,
    pub color: &'a wgpu::TextureView,
    pub ibl: &'a crate::ibl::gpu::IblResources,
}

fn view_of(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

impl ScreenSpace {
    pub fn is_active(&self) -> bool {
        self.occlusion.is_some() || self.reflections.is_some()
    }

    pub fn set_occlusion(
        &mut self,
        device: &wgpu::Device,
        settings: Option<AmbientOcclusion>,
    ) -> Result<(), MeshError> {
        if let Some(s) = &settings {
            s.validate()?;
            if self.occlusion_passes.is_none() {
                self.occlusion_passes = Some(OcclusionPasses::new(device)?);
            }
        } else {
            self.occlusion_passes = None;
        }
        self.occlusion = settings;
        Ok(())
    }

    pub fn set_reflections(
        &mut self,
        device: &wgpu::Device,
        settings: Option<ScreenReflections>,
    ) -> Result<(), MeshError> {
        if let Some(s) = &settings {
            s.validate()?;
            if self.reflection_passes.is_none() {
                self.reflection_passes = Some(ReflectionPasses::new(device)?);
            }
        } else {
            self.reflection_passes = None;
        }
        self.reflections = settings;
        Ok(())
    }

    /// Current visibility buffer, once occlusion has been prepared.
    pub fn visibility(&self) -> Option<&wgpu::Buffer> {
        let targets = self.occlusion_passes.as_ref()?.targets.as_ref()?;
        Some(&targets.filtered)
    }

    /// Uploads the frame's view and allocates planes for its extent. Returns
    /// true when the visibility buffer was replaced.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &FrameView<'_>,
    ) -> Result<bool, MeshError> {
        let extent = view.extent;
        let bytes = self.view_bytes(view)?;
        let scope = GpuScopes::new(device);
        let view = self.view.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Screen-space view"),
                size: VIEW_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        queue.write_buffer(view, 0, &bytes);
        let mut replaced = false;
        if let Some(passes) = &mut self.occlusion_passes {
            if passes.targets.as_ref().is_none_or(|t| t.extent != extent) {
                let size = u64::from(extent.0) * u64::from(extent.1) * 4;
                if HEADER_BYTES + size > device.limits().max_storage_buffer_binding_size {
                    return Err(MeshError::Capacity);
                }
                let buffer = |label, size| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                        mapped_at_creation: false,
                    })
                };
                passes.targets = Some(OcclusionTargets {
                    extent,
                    traced: buffer("Traced visibility", size.max(16)),
                    filtered: buffer("Ambient visibility", HEADER_BYTES + size.max(16)),
                });
                replaced = true;
            }
        }
        if let Some(passes) = &mut self.reflection_passes {
            if passes.targets.as_ref().is_none_or(|t| t.extent != extent) {
                let plane = |label, format, usage| {
                    view_of(&device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: extent.0,
                            height: extent.1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    }))
                };
                use wgpu::TextureUsages as U;
                passes.targets = Some(ReflectionTargets {
                    extent,
                    surface: plane("Reflective surface", PLANE_FORMAT, U::RENDER_ATTACHMENT),
                    weight: plane("Reflective weight", PLANE_FORMAT, U::RENDER_ATTACHMENT),
                    environment: plane("Replaced radiance", PLANE_FORMAT, U::RENDER_ATTACHMENT),
                    traced: plane("Traced reflections", TRACED_FORMAT, U::STORAGE_BINDING),
                });
            }
        }
        scope.check()?;
        Ok(replaced)
    }

    fn view_bytes(&self, view: &FrameView<'_>) -> Result<Vec<u8>, MeshError> {
        let &FrameView {
            camera,
            eye,
            extent: (width, height),
            frame,
            reach,
        } = view;
        let project = eye_relative(camera, eye);
        let inverse = crate::cascades::inverse(&project).ok_or(MeshError::InvalidMatrix)?;
        let (w, h) = (width as f32, height as f32);
        let o = self.occlusion.unwrap_or_default();
        let r = self.reflections.unwrap_or_default();
        // Two-dimensional low-discrepancy sequence, zero for frame zero.
        let turn =
            [0.754_877_666_2, 0.569_840_291].map(|step: f64| (frame as f64 * step).fract() as f32);
        let settings = [
            [w, h, 1.0 / w, 1.0 / h],
            [eye[0], eye[1], eye[2], 0.0],
            [o.radius.min(reach), o.slices as f32, o.steps as f32, 0.0],
            [r.max_distance, r.thickness, r.steps as f32, r.rays as f32],
            [r.max_roughness, turn[0], turn[1], 0.0],
        ];
        Ok(inverse
            .iter()
            .map(|&v| v as f32)
            .chain(project)
            .chain(settings.into_iter().flatten())
            .flat_map(f32::to_le_bytes)
            .collect())
    }

    /// Traces and filters the visibility buffer from the prepass planes.
    pub fn encode_occlusion(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        planes: &geometry::Planes,
    ) {
        let (Some(passes), Some(view)) = (&self.occlusion_passes, &self.view) else {
            return;
        };
        let Some(targets) = &passes.targets else {
            return;
        };
        let depth = view_of(&planes.depth);
        let normal = view_of(&planes.normal);
        let group = |pipeline: &wgpu::ComputePipeline, output: Option<&wgpu::Buffer>| {
            let mut entries = vec![
                entry(0, view.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&depth)),
                entry(2, wgpu::BindingResource::TextureView(&normal)),
                entry(3, targets.traced.as_entire_binding()),
            ];
            entries.extend(output.map(|b| entry(4, b.as_entire_binding())));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Ambient occlusion"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let trace = group(&passes.trace, None);
        let filter = group(&passes.filter, Some(&targets.filtered));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Ambient occlusion"),
            timestamp_writes: None,
        });
        let (x, y) = (targets.extent.0.div_ceil(8), targets.extent.1.div_ceil(8));
        for (pipeline, group) in [(&passes.trace, &trace), (&passes.filter, &filter)] {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// Extra colour targets of the opaque pass, once reflections are prepared.
    pub fn reflective_planes(&self) -> Option<[&wgpu::TextureView; 3]> {
        let targets = self.reflection_passes.as_ref()?.targets.as_ref()?;
        Some([&targets.surface, &targets.weight, &targets.environment])
    }

    /// Traces reflections in the finished opaque colour and adds them to it.
    pub fn encode_reflections(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        inputs: &ReflectionInputs<'_>,
    ) {
        use wgpu::BindingResource::{Sampler, TextureView};
        let (Some(passes), Some(view)) = (&self.reflection_passes, &self.view) else {
            return;
        };
        let Some(targets) = &passes.targets else {
            return;
        };
        let depth = view_of(&inputs.planes.depth);
        let normal = view_of(&inputs.planes.normal);
        let shared = [
            entry(0, view.as_entire_binding()),
            entry(1, TextureView(&depth)),
            entry(6, TextureView(&targets.surface)),
            entry(7, TextureView(&targets.weight)),
            entry(10, TextureView(&targets.environment)),
        ];
        let environment = [
            entry(20, inputs.ibl.uniforms.as_entire_binding()),
            entry(21, TextureView(&inputs.ibl.cube)),
            entry(22, Sampler(&inputs.ibl.sampler)),
        ];
        let group = |layout: wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Screen reflections"),
                layout: &layout,
                entries,
            })
        };
        let mut entries = shared.to_vec();
        entries.push(entry(2, TextureView(&normal)));
        entries.push(entry(5, TextureView(inputs.color)));
        entries.push(entry(8, TextureView(&targets.traced)));
        let trace = [
            group(passes.trace.get_bind_group_layout(0), &entries),
            group(passes.trace.get_bind_group_layout(1), &environment),
        ];
        let mut entries = shared.to_vec();
        entries.push(entry(9, TextureView(&targets.traced)));
        let composite = group(passes.composite.get_bind_group_layout(0), &entries);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Screen reflection rays"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&passes.trace);
            for (index, group) in trace.iter().enumerate() {
                pass.set_bind_group(index as u32, group, &[]);
            }
            let (x, y) = (targets.extent.0.div_ceil(8), targets.extent.1.div_ceil(8));
            pass.dispatch_workgroups(x, y, 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Screen reflections"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: inputs.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&passes.composite);
        pass.set_bind_group(0, &composite, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// `camera` applied to positions measured from `eye`.
fn eye_relative(camera: &[f32; 16], eye: [f32; 3]) -> [f32; 16] {
    let mut project = *camera;
    for row in 0..4 {
        let moved = (0..3)
            .map(|c| f64::from(camera[c * 4 + row]) * f64::from(eye[c]))
            .sum::<f64>();
        project[12 + row] = (f64::from(camera[12 + row]) + moved) as f32;
    }
    project
}

fn module(device: &wgpu::Device, label: &str, source: &'static str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)),
    })
}

fn compute(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &'static str,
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

impl OcclusionPasses {
    fn new(device: &wgpu::Device) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let module = module(device, "Ambient occlusion", OCCLUSION_SHADER);
        let passes = Self {
            trace: compute(device, &module, "trace_occlusion"),
            filter: compute(device, &module, "filter_occlusion"),
            targets: None,
        };
        scope.check()?;
        Ok(passes)
    }
}

impl ReflectionPasses {
    fn new(device: &wgpu::Device) -> Result<Self, MeshError> {
        let scope = GpuScopes::new(device);
        let module = module(device, "Screen reflections", REFLECTION_SHADER);
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Screen reflections"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_composite"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_composite"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::develop::SCENE_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let passes = Self {
            trace: compute(device, &module, "trace_reflections"),
            composite,
            targets: None,
        };
        scope.check()?;
        Ok(passes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_outside_the_contract_are_refused() {
        assert!(AmbientOcclusion::default().validate().is_ok());
        assert!(ScreenReflections::default().validate().is_ok());
        for bad in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            let occlusion = AmbientOcclusion {
                radius: bad,
                ..Default::default()
            };
            assert!(occlusion.validate().is_err(), "radius {bad}");
            for i in 0..3 {
                let mut r = ScreenReflections::default();
                match i {
                    0 => r.max_distance = bad,
                    1 => r.thickness = bad,
                    _ => r.max_roughness = bad,
                }
                assert!(r.validate().is_err(), "field {i} {bad}");
            }
        }
        for (slices, steps) in [(0, 4), (9, 4), (2, 0), (2, 33)] {
            let occlusion = AmbientOcclusion {
                radius: 1.0,
                slices,
                steps,
            };
            assert!(occlusion.validate().is_err());
        }
        for (steps, rays) in [(7, 1), (257, 1), (64, 0), (64, 9)] {
            let reflections = ScreenReflections {
                steps,
                rays,
                ..Default::default()
            };
            assert!(reflections.validate().is_err());
        }
    }

    #[test]
    fn eye_relative_camera_moves_the_origin_to_the_eye() {
        let camera: [f32; 16] = [
            1.0, 0.2, 0.0, 0.1, 0.0, 1.5, 0.3, 0.0, 0.4, 0.0, -1.0, -1.0, 2.0, 3.0, 4.0, 5.0,
        ];
        let eye = [10.0, -4.0, 7.0];
        let offset = [0.5, 0.25, -2.0];
        let project = |m: &[f32; 16], p: [f32; 3]| -> [f32; 4] {
            std::array::from_fn(|r| (0..3).map(|c| m[c * 4 + r] * p[c]).sum::<f32>() + m[12 + r])
        };
        let world = std::array::from_fn(|i| eye[i] + offset[i]);
        let a = project(&camera, world);
        let b = project(&eye_relative(&camera, eye), offset);
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-5, "{a:?} {b:?}");
        }
    }

    #[test]
    fn shaders_validate() {
        use wgpu::naga;
        for source in [OCCLUSION_SHADER, REFLECTION_SHADER] {
            let module = naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        }
    }
}
