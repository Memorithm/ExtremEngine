//! Native indexed mesh pipeline shared by offscreen and existing surface targets.
use crate::mesh_data::{
    MAX_FRAME_DRAWS, MAX_GEOMETRY_BYTES, MAX_RESIDENT_MESHES, MeshData, MeshDraw, MeshError,
    MeshLight, validate_extent, validate_lit_frame,
};
use crate::mesh_safety::GpuScopes;
use crate::{GpuContext, SurfaceFrame, SurfaceFrameStatus, SurfaceTarget};
use extrem_render::{FramePass, FramePassPlan, FramePassRequest};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const INSTANCE_STRIDE: usize = 96;
const COLUMN_OFFSET: usize = 400 + crate::wear::WEAR_BYTES;
const STORM_OFFSET: usize = COLUMN_OFFSET + 16 * 16;
const BARK_OFFSET: usize = STORM_OFFSET + 1056;
const FRAME_UNIFORM_BYTES: usize = BARK_OFFSET + 48;
#[path = "channel.rs"]
mod channel;
#[path = "objective.rs"]
mod objective;
#[path = "pool.rs"]
mod pool;
#[path = "reflection.rs"]
mod reflection;
/// Bound on a frame's completion. The first draw of a pipeline can include
/// tens of seconds of shader compilation on software adapters.
const READBACK_TIMEOUT: Duration = Duration::from_secs(120);
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Previous-frame state for the geometry prepass motion plane, in draw
/// order. An empty slice treats every draw as rigid or static; a `None`
/// mesh entry reuses the draw's current vertices.
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionHistory<'a> {
    /// Each draw's model matrix of the previous frame.
    pub models: &'a [[f32; 16]],
    /// Each draw's mesh of the previous frame, for CPU-deformed geometry.
    pub meshes: &'a [Option<Arc<MeshData>>],
}

/// Submission observations, not GPU elapsed time or completed-on-screen evidence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshFrameReport {
    pub submitted: bool,
    pub surface_status: Option<SurfaceFrameStatus>,
    /// Logical mesh instances provided by the caller before frustum culling.
    pub draw_calls: usize,
    /// Caller draws rejected by conservative frustum AABB tests.
    pub culled_draw_calls: usize,
    /// Color-pass `draw_indexed` commands after culling and consecutive instancing.
    pub encoded_draw_calls: usize,
    pub triangles: usize,
    pub uploaded_meshes: usize,
    pub resident_geometry_bytes: usize,
}

// Translate after perspective division. Apply before culling and reuse
// the same off-axis frustum in the reflected pass and the particle layer.
fn shifted(mut vp: [f32; 16], offset: [f32; 2]) -> [f32; 16] {
    if offset != [0., 0.] {
        for col in vp.chunks_exact_mut(4) {
            col[0] += col[3] * offset[0];
            col[1] += col[3] * offset[1];
        }
    }
    vp
}

struct UploadedMesh {
    source: Arc<MeshData>,
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    /// Skinned meshes only: previous-frame positions for the prepass.
    previous: Option<wgpu::Buffer>,
}

/// Shadow views of the frame's local lights, in atlas order.
#[derive(Default)]
struct LocalShadowPlan {
    /// First view of each local light, `None` without a shadow.
    first: Vec<Option<u32>>,
    tiles: Vec<crate::AtlasTile>,
    matrices: Vec<[f32; 16]>,
    /// Tile origin and size in atlas UV, world texel size per metre.
    rects: Vec<[f32; 4]>,
    /// UV rectangle inset by one texel.
    clamps: Vec<[f32; 4]>,
}

impl LocalShadowPlan {
    /// Uniform block read by `local.wgsl`: header, then one slot per view.
    fn uniform(&self, layer: u32, side: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; crate::cascades::LOCAL_SHADOW_UNIFORM_BYTES];
        for (i, v) in [layer, self.tiles.len() as u32, side, 0].iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (n, ((m, r), c)) in self
            .matrices
            .iter()
            .zip(&self.rects)
            .zip(&self.clamps)
            .enumerate()
        {
            let at = 16 + n * 96;
            for (k, v) in m.iter().chain(r).chain(c).enumerate() {
                bytes[at + k * 4..at + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        bytes
    }
}

/// Opaque indexed renderer with Lambert, Blinn-Phong or direct GGX shading.
/// Uses GpuContext/SurfaceTarget rather than a second device/surface implementation.
pub struct MeshRenderer {
    context: GpuContext,
    surface: Option<SurfaceTarget>,
    format: wgpu::TextureFormat,
    /// Format of the main, reflected and submerged colour passes.
    scene_format: wgpu::TextureFormat,
    develop: Option<crate::develop::Development>,
    width: u32,
    height: u32,
    color: Option<wgpu::Texture>,
    capture_requested: bool,
    captured_color: Option<wgpu::Texture>,
    depth: wgpu::Texture,
    pipeline: wgpu::RenderPipeline,
    shader: wgpu::ShaderModule,
    forward_layout: wgpu::PipelineLayout,
    /// Opaque pipeline that also fills the reflection planes, built when
    /// screen reflections are first enabled.
    reflective_pipeline: Option<wgpu::RenderPipeline>,
    screen: crate::screen_space::ScreenSpace,
    /// Visibility buffer of cameras without screen-space occlusion.
    open_sky: wgpu::Buffer,
    sensor_offset: [f32; 2],
    frame_uniforms: wgpu::Buffer,
    frame_bind: wgpu::BindGroup,
    sun_pipeline: wgpu::RenderPipeline,
    sun_bind: wgpu::BindGroup,
    maps: crate::surface_light::Maps,
    cascades: crate::cascades::CascadeMaps,
    scans: wgpu::TextureView,
    mirror: reflection::Mirror,
    optics: pool::Optics,
    bounce: bool,
    sway: bool,
    atmosphere: [f32; 24],
    objective: Option<objective::Objective>,
    arcs: Option<channel::Layer>,
    storm: [u8; 1056],
    bark: [u8; 48],
    column: [[f32; 4]; 16],
    wear: [u8; crate::wear::WEAR_BYTES],
    instances: wgpu::Buffer,
    instance_bytes: Vec<u8>,
    cached: Vec<UploadedMesh>,
    /// Meshes whose vertices come from a GPU skin each frame.
    skins: Vec<(Arc<MeshData>, crate::skinned_mesh::SkinSource)>,
    repack: Option<crate::skinned_mesh::Repack>,
    has_frame: bool,
    clear: wgpu::Color,
    overlay: Option<crate::overlay::Overlay>,
    weather: Option<crate::Weather>,
    particles: Option<crate::weather::Layer>,
    geometry: Option<crate::geometry::Geometry>,
    /// The caller asked for the geometry planes; the temporal resolve and the
    /// screen-space effects may keep them allocated on their own.
    geometry_requested: bool,
    temporal: Option<crate::temporal::Temporal>,
    imported: Option<crate::imported::Imported>,
    heightmap: Option<crate::heightmap::Heightmap>,
    plan: Option<FramePassPlan>,
    sky: crate::sky::gpu::SkyTables,
    physical: Option<crate::PhysicalSky>,
    sky_tables: Option<std::sync::Arc<crate::sky::reference::Tables>>,
    ibl: crate::ibl::gpu::IblResources,
    environment: Option<crate::EnvironmentLighting>,
    environment_stale: bool,
    /// Counts bakes, so that the probe grid notices a new environment.
    environment_version: u64,
    /// Counts changes of the participating media, for the same purpose.
    media_version: u64,
    probes: crate::gi::gpu::ProbeGrid,
    clusters: crate::light_clusters::Clusters,
    media: crate::volumetric::gpu::MediaResources,
    volumetrics: Option<crate::Volumetrics>,
    local: Option<crate::LocalLights>,
    /// Tile planner of the local shadow atlas and the side it plans for.
    shadow_atlas: Option<(u32, crate::ShadowAtlas)>,
}

impl MeshRenderer {
    /// Optional photographic capture on RGBA8 offscreen targets with a
    /// perspective camera (clip distances 0.045 and 900). Reset on resize.
    pub fn set_capture_lens(
        &mut self,
        focus: f32,
        blur: f32,
        exposure: f32,
        phase: f32,
    ) -> Result<(), MeshError> {
        if self.surface.is_some()
            || !(0.1..=900.).contains(&focus)
            || !(0.0..=96.).contains(&blur)
            || !(0.0..=4.).contains(&exposure)
            || !phase.is_finite()
        {
            return Err(MeshError::InvalidMatrix);
        }
        if self.objective.is_none() {
            self.objective = Some(objective::Objective::new(
                self.context.device(),
                self.width,
                self.height,
                &self.depth,
                self.format,
            )?);
        }
        if let Some(lens) = &self.objective {
            lens.adjust(self.context.queue(), [focus, blur, exposure, phase.fract()]);
        }
        Ok(())
    }
    pub fn clear_capture_lens(&mut self) {
        self.objective = None;
    }
    /// Persistent projection shift in normalized device coordinates. Positive
    /// offsets move the image right and up. [0, 0] restores the optical axis.
    pub fn set_sensor_offset(&mut self, offset: [f32; 2]) -> Result<(), MeshError> {
        if offset.iter().any(|d| !(-0.25..=0.25).contains(d)) {
            return Err(MeshError::InvalidMatrix);
        }
        self.sensor_offset = offset;
        Ok(())
    }

    /// Creates a readable RGBA8 offscreen target. A missing adapter returns an error.
    pub fn headless(width: u32, height: u32) -> Result<Self, MeshError> {
        validate_extent(width, height, 4096)?;
        let context = GpuContext::headless().map_err(|error| MeshError::Gpu(error.to_string()))?;
        Self::new(context, None, width, height, None)
    }

    /// Offscreen renderer drawing linear radiance and developing it with `settings`.
    pub fn headless_developed(
        width: u32,
        height: u32,
        settings: crate::PostProcess,
    ) -> Result<Self, MeshError> {
        settings.validate()?;
        validate_extent(width, height, 4096)?;
        let context = GpuContext::headless().map_err(|error| MeshError::Gpu(error.to_string()))?;
        Self::new(context, None, width, height, Some(settings))
    }

    /// Surface renderer drawing linear radiance and developing it with `settings`.
    pub fn for_surface_developed(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
        settings: crate::PostProcess,
    ) -> Result<Self, MeshError> {
        settings.validate()?;
        validate_extent(width, height, 4096)?;
        let (context, surface) = GpuContext::for_surface(target, width, height)
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        Self::new(context, Some(surface), width, height, Some(settings))
    }

    /// Current development settings, or `None` for a renderer that encodes
    /// its display colours directly in the scene pass.
    pub fn post_process(&self) -> Option<crate::PostProcess> {
        self.develop
            .as_ref()
            .map(crate::develop::Development::settings)
    }

    /// Replaces the development settings of a developed renderer.
    ///
    /// Renderers created without development return `MeshError::InvalidColor`.
    pub fn set_post_process(&mut self, settings: crate::PostProcess) -> Result<(), MeshError> {
        self.develop
            .as_mut()
            .ok_or(MeshError::InvalidColor)?
            .configure(settings)
    }

    /// The next developed frame adopts its metered exposure without adaptation.
    pub fn reset_exposure(&mut self) {
        if let Some(develop) = &mut self.develop {
            develop.reset_adaptation();
        }
    }

    /// Uses the existing surface-compatible adapter selection.
    pub fn for_surface(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, MeshError> {
        validate_extent(width, height, 4096)?;
        let (context, surface) = GpuContext::for_surface(target, width, height)
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        Self::new(context, Some(surface), width, height, None)
    }

    fn new(
        context: GpuContext,
        surface: Option<SurfaceTarget>,
        width: u32,
        height: u32,
        development: Option<crate::PostProcess>,
    ) -> Result<Self, MeshError> {
        let device = context.device();
        validate_extent(width, height, device.limits().max_texture_dimension_2d)?;
        let format = surface
            .as_ref()
            .map_or(wgpu::TextureFormat::Rgba8Unorm, SurfaceTarget::format);
        let scene_format = if development.is_some() {
            crate::develop::SCENE_FORMAT
        } else {
            format
        };
        let develop = development
            .map(|settings| crate::develop::Development::new(device, format, settings))
            .transpose()?;
        let scope = GpuScopes::new(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ExtremEngine lit indexed mesh shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(crate::mesh_shader::FORWARD)),
        });
        let buffers = mesh_buffers();
        let targets = [Some(wgpu::ColorTargetState {
            format: scene_format,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let forward_layout = crate::mesh_shader::forward_layout(device);
        let pipeline = forward_pipeline(
            device,
            &shader,
            &forward_layout,
            "ExtremEngine lit opaque indexed mesh pipeline",
            "fs_main",
            &targets,
        );
        let sun_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Sun shadow depth"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sun"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.75,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sun"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        scope.check()?;
        let scope = GpuScopes::new(device);
        let frame_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine mesh camera and light"),
            size: FRAME_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let clusters = crate::light_clusters::Clusters::new(device);
        let open_sky = crate::screen_space::blank_visibility(device);
        let media = crate::volumetric::gpu::MediaResources::new(device);
        let frame_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ExtremEngine mesh frame binding"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &crate::light_clusters::frame_group(
                &frame_uniforms,
                &clusters,
                &media,
                &open_sky,
            ),
        });
        let sun_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sun uniforms"),
            layout: &sun_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniforms.as_entire_binding(),
            }],
        });
        let scans = crate::surface_light::scans::upload(device, context.queue())?;
        let sky = crate::sky::gpu::SkyTables::new(device);
        let ibl = crate::ibl::gpu::IblResources::new(device, context.queue());
        let cascades = crate::cascades::CascadeMaps::disabled(device);
        let probes = crate::gi::gpu::ProbeGrid::disabled(device);
        let maps = crate::surface_light::Maps::create(
            device,
            context.queue(),
            &pipeline,
            (&frame_uniforms, &scans, &sky, &ibl, &probes.storage),
            None,
            None,
            false,
            std::array::from_fn(|_| None),
            &cascades,
        );
        let optics = pool::Optics::new(
            device,
            &pipeline,
            scene_format,
            &clusters,
            &media,
            &open_sky,
        );
        let mirror = reflection::Mirror::new(
            device,
            &pipeline,
            scene_format,
            &clusters,
            &media,
            &open_sky,
        );
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine bounded mesh instances"),
            size: ((MAX_FRAME_DRAWS + 1 + crate::MAX_IMPORTED_DRAWS) * INSTANCE_STRIDE) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let color = surface
            .is_none()
            .then(|| target(device, width, height, format, true));
        let depth = target(device, width, height, DEPTH_FORMAT, color.is_some());
        scope.check()?;
        Ok(Self {
            sensor_offset: [0.; 2],
            context,
            surface,
            format,
            scene_format,
            develop,
            width,
            height,
            color,
            capture_requested: false,
            captured_color: None,
            depth,
            pipeline,
            shader,
            forward_layout,
            reflective_pipeline: None,
            screen: Default::default(),
            open_sky,
            frame_uniforms,
            frame_bind,
            sun_pipeline,
            sun_bind,
            maps,
            cascades,
            scans,
            mirror,
            optics,
            bounce: false,
            sway: true,
            atmosphere: [0.; 24],
            objective: None,
            arcs: None,
            storm: [0; 1056],
            bark: [0; 48],
            column: [[0.; 4]; 16],
            wear: [0; crate::wear::WEAR_BYTES],
            instances,
            instance_bytes: Vec::new(),
            cached: Vec::new(),
            skins: Vec::new(),
            repack: None,
            has_frame: false,
            clear: wgpu::Color::WHITE,
            overlay: None,
            weather: None,
            particles: None,
            geometry: None,
            geometry_requested: false,
            temporal: None,
            imported: None,
            heightmap: None,
            plan: None,
            sky,
            physical: None,
            sky_tables: None,
            ibl,
            environment: None,
            environment_stale: false,
            environment_version: 0,
            media_version: 0,
            probes,
            clusters,
            media,
            volumetrics: None,
            local: None,
            shadow_atlas: None,
        })
    }

    /// Opt-in photometric local lights, binned into view clusters each frame.
    /// `None` or an empty set leaves every shaded pixel unchanged.
    pub fn set_local_lights(
        &mut self,
        lights: Option<crate::LocalLights>,
    ) -> Result<(), MeshError> {
        if let Some(lights) = &lights {
            lights.validate()?;
        }
        self.local = lights.filter(|l| !l.lights.is_empty());
        Ok(())
    }

    /// Plans the atlas tiles of every shadowed local light for this frame.
    /// Lights that find no room, or exceed the view budget, cast no shadow.
    fn plan_local_shadows(&mut self, eye: [f32; 3]) -> Result<Option<LocalShadowPlan>, MeshError> {
        let Some(lights) = &self.local else {
            return Ok(None);
        };
        let shadowed: Vec<usize> = (0..lights.lights.len())
            .filter(|&i| lights.lights[i].shadow.is_some())
            .collect();
        if shadowed.is_empty() {
            return Ok(None);
        }
        let side = self
            .cascades
            .settings
            .map_or(crate::cascades::LOCAL_ATLAS_SIDE, |s| s.resolution);
        let planned = 1u32 << (31 - side.leading_zeros());
        if self
            .shadow_atlas
            .as_ref()
            .is_none_or(|(s, _)| *s != planned)
        {
            let max_tile = planned.min(1024);
            let atlas = crate::ShadowAtlas::new(planned, max_tile.min(128), max_tile)?;
            self.shadow_atlas = Some((planned, atlas));
        }
        let requests: Vec<crate::LocalShadowRequest> = shadowed
            .iter()
            .map(|&i| {
                let light = &lights.lights[i];
                let d = (0..3)
                    .map(|c| (light.position[c] - eye[c]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                crate::LocalShadowRequest {
                    id: u64::from(light.shadow.unwrap_or(0)),
                    kind: light.shadow_kind(),
                    position: light.position,
                    range: light.range,
                    importance: (0.5 * light.range / d.max(1e-3)).clamp(0.0, 1.0),
                }
            })
            .collect();
        let Some((_, atlas)) = self.shadow_atlas.as_mut() else {
            return Ok(None);
        };
        // The layer is `side` texels wide even when the planner uses only
        // its largest power-of-two corner: normalise against the layer.
        let layer_side = side as f32;
        let mut plan = LocalShadowPlan {
            first: vec![None; lights.lights.len()],
            ..LocalShadowPlan::default()
        };
        for (&i, shadow) in shadowed.iter().zip(atlas.update(&requests)?) {
            let n = shadow.views.len();
            if n == 0 || plan.tiles.len() + n > crate::cascades::MAX_LOCAL_SHADOW_VIEWS {
                continue;
            }
            plan.first[i] = Some(plan.tiles.len() as u32);
            for view in shadow.views {
                let m = view.matrix;
                let focal = (m[1] * m[1] + m[5] * m[5] + m[9] * m[9]).sqrt();
                let t = view.tile;
                plan.tiles.push(t);
                plan.matrices.push(m);
                plan.rects.push([
                    t.x as f32 / layer_side,
                    t.y as f32 / layer_side,
                    t.size as f32 / layer_side,
                    2.0 / (focal * t.size as f32),
                ]);
                plan.clamps.push([
                    (t.x + 1) as f32 / layer_side,
                    (t.y + 1) as f32 / layer_side,
                    (t.x + t.size - 1) as f32 / layer_side,
                    (t.y + t.size - 1) as f32 / layer_side,
                ]);
            }
        }
        Ok((!plan.tiles.is_empty()).then_some(plan))
    }

    /// Per-cluster light counts and lists of the last binning pass, for
    /// qualification against [`crate::local_light::bin_reference`].
    pub fn read_light_clusters(&self) -> Result<(Vec<u32>, Vec<Vec<u32>>), MeshError> {
        self.clusters
            .read(self.context.device(), self.context.queue())
    }

    /// Optional shared albedo and shadow target. Unchanged settings reuse GPU resources.
    pub fn set_surface_maps(
        &mut self,
        source: Option<Arc<crate::TextureData>>,
        shadows: bool,
    ) -> Result<(), MeshError> {
        self.set_material_maps(source, None, shadows)
    }

    pub fn set_surface_marks(&mut self, marks: &[crate::SurfaceMark]) -> Result<(), MeshError> {
        self.wear = crate::wear::encode(marks)?;
        Ok(())
    }
    /// Commit marks and oriented contact patches together after validation.
    pub fn set_surface_history(
        &mut self,
        marks: &[crate::SurfaceMark],
        contacts: &[crate::SurfaceContact],
    ) -> Result<(), MeshError> {
        self.wear = crate::wear::scene(marks, contacts)?;
        Ok(())
    }
    /// Update sky and aerial scattering for the weather pass. Invalid input
    /// leaves the previous frame intact. None restores the authored light path.
    pub fn set_atmosphere(&mut self, state: Option<crate::Atmosphere>) -> Result<(), MeshError> {
        self.atmosphere = state
            .map(crate::Atmosphere::packed)
            .transpose()?
            .unwrap_or([0.; 24]);
        Ok(())
    }
    /// Opt-in physical sky and aerial perspective. While set, the sky,
    /// reflections and surface lighting use pre-exposed photometric values
    /// derived from it, and the frame light's direction, colour, intensity
    /// and ambient are replaced; its specular intensity is kept. None
    /// restores the authored sky and the caller's light unchanged.
    pub fn set_physical_sky(&mut self, sky: Option<crate::PhysicalSky>) -> Result<(), MeshError> {
        if let Some(s) = &sky {
            s.validate()?;
            if self.sky_tables.as_ref().is_none_or(|t| t.model != s.model) {
                self.sky_tables = Some(std::sync::Arc::new(crate::sky::reference::Tables::coarse(
                    &s.model,
                )));
            }
        } else {
            self.sky.disable(self.context.queue());
        }
        self.physical = sky;
        Ok(())
    }

    /// Photometric state used by the latest physical frame at this eye height.
    pub fn physical_sky_state(&self, eye_y: f32) -> Option<crate::SkyState> {
        let (sky, tables) = (self.physical.as_ref()?, self.sky_tables.as_ref()?);
        let state = sky.evaluate_with(tables, eye_y).ok()?;
        Some(match self.clouds() {
            Some(layer) => state.under_clouds(sky, layer, eye_y),
            None => state,
        })
    }

    /// Opt-in fog and clouds (see [`crate::volumetric`]). The fog scatters the
    /// sun, its cascaded or scene-fitted shadows, the clouds' shadow and every
    /// local light. Clouds need the physical sky and are ignored without it;
    /// they shade surfaces, dim the frame light and appear in reflections and
    /// in physical-sky environment lighting. Requires perspective cameras for
    /// the fog volume and the cloud view. `None` restores every image exactly.
    pub fn set_volumetrics(
        &mut self,
        volumetrics: Option<crate::Volumetrics>,
    ) -> Result<(), MeshError> {
        if let Some(v) = &volumetrics {
            v.validate()?;
        }
        let active = volumetrics.filter(|v| v.fog.is_some() || v.clouds.is_some());
        if active.is_none() && self.volumetrics.is_some() {
            self.media.disable(self.context.queue());
            self.environment_stale = true;
        }
        // The clock alone changes nothing until the maps are refreshed.
        let still = |v: crate::Volumetrics| crate::Volumetrics { time_s: 0.0, ..v };
        if active.map(still) != self.volumetrics.map(still) {
            self.media_version += 1;
        }
        self.volumetrics = active;
        Ok(())
    }

    fn clouds(&self) -> Option<&crate::CloudLayer> {
        self.volumetrics
            .as_ref()?
            .active_clouds(self.physical.is_some())
    }

    /// Uploads the media of this frame, refreshes their maps and returns the
    /// light with the diffuse part scattered by the fog.
    fn prepare_media(
        &mut self,
        camera: [f32; 16],
        eye: [f32; 3],
        mut light: MeshLight,
        ambient: Option<([f32; 3], [f32; 3])>,
        sky_changed: bool,
    ) -> Result<MeshLight, MeshError> {
        let Some(settings) = &self.volumetrics else {
            return Ok(light);
        };
        let d = light.direction_to_light;
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
        let direction = d.map(|v| v / length);
        let sky = self.physical.as_ref();
        let metres = sky.map_or(1.0, |s| s.metres_per_unit);
        // Without a photometric sky the ambient takes the authored sky tint.
        let (above, under) = ambient.unwrap_or_else(|| {
            let tint = [0.75, 0.88, 1.0].map(|t| t * light.ambient);
            (tint, tint)
        });
        let inputs = crate::volumetric::FrameInputs {
            camera,
            eye,
            extent: self.render_extent(),
            light: (direction, light.color.map(|c| c * light.intensity)),
            sky: above,
            under,
            metres_per_unit: metres,
            origin_altitude_m: sky.map_or(0.0, |s| s.origin_altitude_m),
            planet_radius_m: sky.map_or(6.36e6, |s| s.model.bottom_radius_km * 1e3),
            physical: sky.is_some(),
        };
        light.ambient = (light.ambient
            + settings.fog_fill((direction, light.intensity), eye[1] * metres))
        .min(1.0);
        let device = self.context.device();
        let (replaced, refreshed) = self.media.prepare(
            device,
            self.context.queue(),
            settings,
            &inputs,
            &self.sky,
            sky_changed,
        )?;
        if replaced {
            let (clusters, media) = (&self.clusters, &self.media);
            self.mirror
                .rebind(device, &self.pipeline, clusters, media, &self.open_sky);
            self.optics
                .rebind(device, &self.pipeline, clusters, media, &self.open_sky);
            self.rebind_main_view();
        }
        if refreshed {
            self.media_version += 1;
            self.environment_stale = true;
        }
        Ok(light)
    }

    /// Set after atmosphere. Negative values advance a freezing front,
    /// positive values control nucleation. Zero disables both effects.
    pub fn set_water_phase(&mut self, phase: f32) -> Result<(), MeshError> {
        if !(-1.0..=1.0).contains(&phase) {
            return Err(MeshError::InvalidColor);
        }
        self.atmosphere[22] = phase;
        Ok(())
    }

    /// Bounded lateral displacement, heat and fluctuation, from base to tip.
    pub fn set_flame_column(
        &mut self,
        rows: &[[f32; 4]; 16],
        residual: f32,
    ) -> Result<(), MeshError> {
        if !(0.0..=1.).contains(&residual)
            || rows
                .iter()
                .any(|r| r[2] < 0. || !r.iter().all(|v| v.abs() <= 1.))
        {
            return Err(MeshError::InvalidColor);
        }
        self.column = *rows;
        self.atmosphere[23] = residual;
        Ok(())
    }

    /// One bark scar with 32 damage samples and a bounded gas source index.
    /// Calling set_reactive_scene resets this optional profile every frame.
    pub fn set_bark_profile(&mut self, profile: Option<([u8; 32], u8)>) -> Result<(), MeshError> {
        self.bark.fill(0);
        if let Some((charred, src)) = profile {
            if src >= 32 {
                return Err(MeshError::InvalidColor);
            }
            self.bark[0..4].copy_from_slice(&1u32.to_le_bytes());
            self.bark[4..8].copy_from_slice(&u32::from(src).to_le_bytes());
            self.bark[16..].copy_from_slice(&charred);
        }
        Ok(())
    }

    /// Impact XYZ, flash intensity, ground elevation, elapsed seconds,
    /// thermal display and presence of a volume. The map stores sqrt(potential).
    pub fn set_reactive_scene(
        &mut self,
        gas: Option<&[u8]>,
        strike: [f32; 4],
        floor: f32,
        age: f32,
        thermal: bool,
        map: &[u8; 1024],
    ) -> Result<(), MeshError> {
        if !strike.iter().all(|v| v.abs() <= 1e5)
            || !(0.0..=1.).contains(&strike[3])
            || !(0.0..=100.).contains(&age)
            || !(-1e5..=1e5).contains(&floor)
        {
            return Err(MeshError::InvalidColor);
        }
        if let Some(data) = gas {
            let grid = reflection::REACTOR;
            if data.len() != (grid.width * grid.height * grid.depth_or_array_layers * 4) as usize {
                return Err(MeshError::Capacity);
            }
            self.context.queue().write_texture(
                self.mirror.reactor.as_image_copy(),
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * grid.width),
                    rows_per_image: Some(grid.height),
                },
                reflection::REACTOR,
            );
        }
        if strike[3] > 0. && self.arcs.is_none() {
            self.arcs = Some(channel::Layer::new(
                self.context.device(),
                self.scene_format,
                [&self.frame_uniforms, &self.mirror.camera],
            )?);
        }
        if let Some(arcs) = &mut self.arcs {
            let seed = strike[0].to_bits().rotate_left(7) ^ strike[2].to_bits() ^ 0x87132da5;
            arcs.upload(self.context.queue(), strike, age, seed);
        }
        let params = [
            strike[0],
            strike[1],
            strike[2],
            strike[3],
            floor,
            age,
            f32::from(thermal),
            f32::from(gas.is_some()),
        ];
        for (dst, n) in self.storm.chunks_exact_mut(4).zip(params) {
            dst.copy_from_slice(&n.to_le_bytes());
        }
        self.storm[32..].copy_from_slice(map);
        self.bark.fill(0);
        Ok(())
    }

    /// Opt in to one diffuse bounce from the sun map and vegetation sway.
    pub fn set_landscape(&mut self, bounce: bool, sway: bool) {
        self.bounce = bounce;
        self.sway = sway;
    }

    /// The optional linear detail texture packs tangent X/Y and roughness
    /// into RGB. Both textures use the same local box projection.
    pub fn set_material_maps(
        &mut self,
        source: Option<Arc<crate::TextureData>>,
        detail: Option<Arc<crate::TextureData>>,
        shadows: bool,
    ) -> Result<(), MeshError> {
        if let Some(t) = &detail {
            if t.color_space() != crate::TextureColorSpace::Linear
                || source
                    .as_ref()
                    .is_none_or(|a| a.width() != t.width() || a.height() != t.height())
            {
                return Err(MeshError::InvalidColor);
            }
        }
        let same =
            |a: &Option<Arc<crate::TextureData>>, b: &Option<Arc<crate::TextureData>>| match (a, b)
            {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
        if same(&source, &self.maps.source)
            && same(&detail, &self.maps.detail)
            && self.maps.shadows == shadows
        {
            return Ok(());
        }
        let device = self.context.device();
        if let Some(texture) = &source {
            validate_extent(
                texture.width(),
                texture.height(),
                device.limits().max_texture_dimension_2d,
            )?;
        }
        let scope = GpuScopes::new(device);
        crate::surface_light::validate_atlas(
            device,
            source.as_deref(),
            detail.as_deref(),
            &self.maps.procedural,
        )?;
        let maps = crate::surface_light::Maps::create(
            device,
            self.context.queue(),
            &self.pipeline,
            (
                &self.frame_uniforms,
                &self.scans,
                &self.sky,
                &self.ibl,
                &self.probes.storage,
            ),
            source,
            detail,
            shadows,
            self.maps.procedural.clone(),
            &self.cascades,
        );
        scope.check()?;
        self.maps = maps;
        self.refresh_irradiance_probes();
        Ok(())
    }

    /// Update the reusable material texture arrays only when their inputs change.
    pub fn set_procedural_materials(
        &mut self,
        maps: &[Option<crate::ProceduralMaps>; crate::PROCEDURAL_SLOTS],
    ) -> Result<(), MeshError> {
        let same = self
            .maps
            .procedural
            .iter()
            .zip(maps)
            .all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => {
                    Arc::ptr_eq(&a.albedo, &b.albedo) && Arc::ptr_eq(&a.detail, &b.detail)
                }
                (None, None) => true,
                _ => false,
            });
        if !same {
            self.maps
                .set_procedural(&self.context, maps, &self.pipeline, &self.cascades)?;
            self.refresh_irradiance_probes();
        }
        Ok(())
    }

    /// Retained preview state. Supply 128×64 RGBA8 displacement data or an empty field.
    /// Call after changing the shared surface maps. Sort sprites back-to-front.
    pub fn set_weather(
        &mut self,
        weather: Option<crate::Weather>,
        water: &[u8],
        particles: &[crate::Particle],
    ) -> Result<(), MeshError> {
        if let Some(state) = weather {
            state.validate(water, particles)?;
            if self.particles.is_none() && !particles.is_empty() {
                self.particles = Some(crate::weather::Layer::new(
                    self.context.device(),
                    self.scene_format,
                    &self.frame_uniforms,
                )?);
            }
            if let Some(layer) = self.particles.as_mut() {
                layer.upload(self.context.queue(), particles)
            }
            if !water.is_empty() {
                self.context.queue().write_texture(
                    self.maps.water.as_image_copy(),
                    water,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(128 * 4),
                        rows_per_image: Some(64),
                    },
                    wgpu::Extent3d {
                        width: 128,
                        height: 64,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        if weather.is_none() {
            self.mirror.active = false;
            self.mirror.wet = 0.;
            self.mirror.mapping = None;
            self.atmosphere = [0.; 24];
            self.wear.fill(0);
            self.storm.fill(0);
            self.bark.fill(0);
            self.arcs = None;
            self.column.fill([0.; 4]);
            self.mirror.current = None;
            self.optics.current = None;
        }
        self.weather = weather;
        Ok(())
    }
    /// Colour and depth transmission from the first horizontal pool. Turbidity
    /// is an artistic coefficient in `0..=1`, independent of the wave simulation.
    pub fn set_pool_optics(
        &mut self,
        refraction: bool,
        foam: bool,
        turbidity: f32,
    ) -> Result<(), MeshError> {
        if !(0.0..=1.0).contains(&turbidity) {
            return Err(MeshError::InvalidColor);
        }
        self.optics.enabled = refraction;
        self.optics.foam = foam;
        self.optics.turbidity = turbidity;
        if !refraction {
            self.optics.current = None;
        }
        Ok(())
    }
    /// Optional 128² RGBA8 film. RG encodes unsigned height in 1/128 m
    /// (high byte first), B stores depth up to 1 mm and A the impact envelope.
    /// Mapping is [origin X, origin Z, metres per texel]. Empty disables it.
    pub fn set_rain_film(&mut self, mapping: [f32; 3], field: &[u8]) -> Result<(), MeshError> {
        if field.is_empty() {
            self.mirror.mapping = None;
            return Ok(());
        }
        let extent = reflection::FILM;
        if field.len() != (extent.width * extent.height * 4) as usize {
            return Err(MeshError::Capacity);
        }
        if !((1.0 / 128.0)..=8.0).contains(&mapping[2])
            || mapping[..2]
                .iter()
                .any(|x| !x.is_finite() || x.abs() > 4096.)
        {
            return Err(MeshError::InvalidMatrix);
        }
        self.context
            .queue()
            .write_buffer(&self.mirror.film, 0, field);
        self.mirror.mapping = Some(mapping);
        Ok(())
    }
    /// One horizontal pool, accumulated surface wetness, and an optional
    /// 96×80×64 density / heat field (interleaved RG8, X fastest).
    pub fn set_environment(
        &mut self,
        reflections: bool,
        wetness: f32,
        field: &[u8],
    ) -> Result<(), MeshError> {
        let extent = reflection::VOLUME;
        if !(0.0..=1.0).contains(&wetness) {
            return Err(MeshError::InvalidColor);
        }
        if !field.is_empty() {
            if field.len()
                != (extent.width * extent.height * extent.depth_or_array_layers * 2) as usize
            {
                return Err(MeshError::Capacity);
            }
            self.context.queue().write_texture(
                self.mirror.volume.as_image_copy(),
                field,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(2 * extent.width),
                    rows_per_image: Some(extent.height),
                },
                extent,
            );
        }
        self.mirror.wet = wetness;
        self.mirror.enabled = reflections;
        self.mirror.active = !field.is_empty();
        Ok(())
    }
    /// Replaces the retained overlay. Supply new pixel positions after resize.
    /// Empty input disables it. Mesh statistics exclude the optional overlay.
    pub fn set_overlay(&mut self, rects: &[crate::OverlayRect]) -> Result<(), MeshError> {
        if self.overlay.is_none() && !rects.is_empty() {
            self.overlay = Some(crate::overlay::Overlay::new(
                self.context.device(),
                self.format,
            )?);
        }
        if let Some(layer) = &mut self.overlay {
            layer.upload(self.context.queue(), self.width, self.height, rects)?;
        }
        Ok(())
    }

    /// Sets the opaque linear background for both offscreen and surface frames.
    pub fn set_background(&mut self, rgb: [f32; 3]) -> Result<(), MeshError> {
        if rgb.iter().any(|v| !(0.0..=1.0).contains(v)) {
            return Err(MeshError::InvalidColor);
        }
        let [r, g, b] = rgb.map(f64::from);
        self.clear = wgpu::Color { r, g, b, a: 1.0 };
        Ok(())
    }

    /// Opt in to the geometry prepass. Its planes (see [`crate::GeometryPlane`])
    /// are written for the main camera only, before and independently of the
    /// shaded passes, which neither read them nor change when they are enabled.
    /// Disabling releases the planes and the motion history. While the
    /// temporal resolve, screen-space occlusion or reflections are active the
    /// planes stay allocated, since those read them.
    pub fn set_geometry_buffers(&mut self, enabled: bool) -> Result<(), MeshError> {
        self.geometry_requested = enabled;
        self.ensure_geometry()
    }

    fn ensure_geometry(&mut self) -> Result<(), MeshError> {
        if !self.geometry_requested && self.temporal.is_none() && !self.screen.is_active() {
            self.geometry = None;
        } else if self.geometry.is_none() {
            self.geometry = Some(crate::geometry::Geometry::new(
                self.context.device(),
                &self.frame_uniforms,
            )?);
        }
        Ok(())
    }

    /// Opt in to horizon-based ambient occlusion of the main camera. It
    /// scales the ambient and environment light of opaque surfaces, never the
    /// sun, local lights or the sun's bounce, and brings its own geometry
    /// prepass. `None` restores the exact previous images.
    pub fn set_ambient_occlusion(
        &mut self,
        settings: Option<crate::AmbientOcclusion>,
    ) -> Result<(), MeshError> {
        self.screen.set_occlusion(self.context.device(), settings)?;
        self.ensure_geometry()?;
        if settings.is_none() {
            self.rebind_visibility()?;
        }
        Ok(())
    }

    /// Current ambient occlusion settings, or `None` when it is off.
    pub fn ambient_occlusion(&self) -> Option<crate::AmbientOcclusion> {
        self.screen.occlusion
    }

    /// Opt in to screen-space reflections of the main camera on a developed
    /// renderer; others return `MeshError::InvalidColor`. They take effect
    /// while [`Self::set_environment_lighting`] is active: rays that find the
    /// scene on screen replace the environment's specular radiance, the
    /// others keep it. Imported surfaces and terrain are reflected but do not
    /// reflect. `None` restores the exact previous images.
    pub fn set_screen_reflections(
        &mut self,
        settings: Option<crate::ScreenReflections>,
    ) -> Result<(), MeshError> {
        if self.develop.is_none() && settings.is_some() {
            return Err(MeshError::InvalidColor);
        }
        let device = self.context.device();
        self.screen.set_reflections(device, settings)?;
        if settings.is_some() && self.reflective_pipeline.is_none() {
            let scope = GpuScopes::new(device);
            let pipeline = forward_pipeline(
                device,
                &self.shader,
                &self.forward_layout,
                "ExtremEngine lit opaque meshes with reflection planes",
                "fs_reflective",
                &crate::screen_space::reflective_targets(self.scene_format),
            );
            scope.check()?;
            self.reflective_pipeline = Some(pipeline);
        }
        self.ensure_geometry()
    }

    /// Current screen reflection settings, or `None` when they are off.
    pub fn screen_reflections(&self) -> Option<crate::ScreenReflections> {
        self.screen.reflections
    }

    /// Points the main camera's frame groups at the current participating
    /// media and visibility buffer.
    fn rebind_main_view(&mut self) {
        let device = self.context.device();
        let visibility = self.screen.visibility().unwrap_or(&self.open_sky);
        self.frame_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ExtremEngine mesh frame binding"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &crate::light_clusters::frame_group(
                &self.frame_uniforms,
                &self.clusters,
                &self.media,
                visibility,
            ),
        });
    }

    fn rebind_visibility(&mut self) -> Result<(), MeshError> {
        let scope = GpuScopes::new(self.context.device());
        self.rebind_main_view();
        scope.check()
    }

    /// Reads the ambient visibility of the last submitted frame, one value in
    /// `[0, 1]` per pixel in top-to-bottom rows. Fails while occlusion is off.
    pub fn read_ambient_visibility(&self) -> Result<Vec<f32>, MeshError> {
        let buffer = self
            .screen
            .visibility()
            .filter(|_| self.has_frame)
            .ok_or(MeshError::ReadbackUnavailable)?;
        let bytes = crate::ibl::gpu::read_buffer(
            self.context.device(),
            self.context.queue(),
            buffer.size(),
            |encoder, staging| {
                encoder.copy_buffer_to_buffer(buffer, 0, staging, 0, buffer.size());
            },
        )?;
        let mut values = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        // The header holds the extent the buffer was traced at.
        let width = values.next().unwrap_or(0.0) as usize;
        let height = values.next().unwrap_or(0.0) as usize;
        Ok(values.skip(2).take(width * height).collect())
    }

    /// Opt in to cascaded sun shadows (see [`crate::ShadowCascades`]). They
    /// take effect only while the surface maps enable shadows and the frame
    /// has materials; `None` restores the scene-fitted sun map alone, with
    /// images identical to a renderer that never enabled cascades.
    pub fn set_shadow_cascades(
        &mut self,
        settings: Option<crate::ShadowCascades>,
    ) -> Result<(), MeshError> {
        if let Some(s) = &settings {
            s.validate()?;
            let limit = self.context.device().limits().max_texture_array_layers;
            if s.count > limit {
                return Err(MeshError::InvalidLight);
            }
        }
        if settings == self.cascades.settings {
            return Ok(());
        }
        let device = self.context.device();
        let scope = GpuScopes::new(device);
        self.cascades
            .configure(device, &self.frame_uniforms, settings);
        if settings.is_none() {
            self.cascades.ensure_contact(device, None);
        }
        self.maps.rebind(device, &self.pipeline, &self.cascades);
        self.context.queue().write_buffer(
            &self.cascades.uniforms,
            0,
            &[0u8; crate::cascades::UNIFORM_BYTES],
        );
        scope.check()
    }

    /// Cascades fitted by the last submitted frame, if any were rendered.
    pub fn last_shadow_cascades(&self) -> Option<crate::CascadeFrame> {
        self.cascades.last
    }

    /// Imported glTF surfaces drawn in every following frame, after the regular draws of the
    /// main opaque pass, and into the geometry prepass when it is enabled. Meshes and materials
    /// stay resident while a later list still references the same `Arc`s; models at the same
    /// index in the previous list provide motion. An empty slice removes every imported draw.
    pub fn set_imported_draws(&mut self, draws: &[crate::ImportedDraw]) -> Result<(), MeshError> {
        if draws.is_empty() && self.imported.is_none() {
            return Ok(());
        }
        if self.imported.is_none() {
            self.imported = Some(crate::imported::Imported::new(
                self.context.device(),
                self.context.queue(),
                self.scene_format,
            )?);
        }
        if let Some(imported) = &mut self.imported {
            imported.set_draws(self.context.device(), self.context.queue(), draws)?;
        }
        Ok(())
    }

    /// Opt-in heightmap terrain drawn in every following frame. A compute pass expands the
    /// selected patches into a regular vertex and index buffer, drawn as one more instance by
    /// the mesh pipelines of every pass: main, reflected and submerged views, geometry
    /// prepass, sun and spot shadow maps. With a material it is lit like a draw carrying that
    /// material (cascaded shadows cast and received, image-based and clustered local light).
    /// `None` or a layer without patches stops drawing it; GPU resources are created on first
    /// use only, so renderers that never call this keep their exact frames. Tiles stay
    /// resident while a later layer still references the same `Arc`.
    pub fn set_heightmap(
        &mut self,
        layer: Option<&crate::HeightmapLayer>,
    ) -> Result<(), MeshError> {
        let empty = crate::HeightmapLayer::default();
        let layer = match layer {
            Some(layer) => layer,
            None if self.heightmap.is_none() => return Ok(()),
            None => &empty,
        };
        layer.validate()?;
        if self.heightmap.is_none() {
            if layer.patches.is_empty() {
                return Ok(());
            }
            self.heightmap = Some(crate::heightmap::Heightmap::new(self.context.device())?);
        }
        if let Some(heightmap) = &mut self.heightmap {
            heightmap.set_layer(self.context.device(), self.context.queue(), layer)?;
        }
        Ok(())
    }

    /// Forgets the previous camera, so the next frame reports only object
    /// motion. Use after a camera cut. Resizing also clears the history.
    /// The temporal resolve also forgets its accumulated image.
    pub fn reset_motion_history(&mut self) {
        if let Some(geometry) = &mut self.geometry {
            geometry.history = None;
        }
        self.reset_temporal_history();
    }

    /// Opt in to temporal anti-aliasing on a developed renderer, or turn it
    /// off with `None`. The main camera is jittered by a sub-pixel sequence,
    /// drawn at `render_scale` of the output extent, and accumulated at the
    /// output extent before the lens, reprojected by the geometry prepass's
    /// motion. Without this call every image is unchanged.
    ///
    /// Renderers without development return `MeshError::InvalidColor`, as do
    /// invalid settings. Changing settings, including the render scale chosen
    /// by a dynamic resolution controller, keeps the accumulated history.
    /// While the capture lens is active the render scale is treated as 1,
    /// because the lens reads the output-resolution depth.
    pub fn set_temporal(
        &mut self,
        settings: Option<crate::TemporalSettings>,
    ) -> Result<(), MeshError> {
        if self.develop.is_none() {
            return Err(MeshError::InvalidColor);
        }
        match (settings, &mut self.temporal) {
            (None, _) => self.temporal = None,
            (Some(settings), Some(temporal)) => temporal.configure(settings)?,
            (Some(settings), None) => {
                self.temporal = Some(crate::temporal::Temporal::new(
                    self.context.device(),
                    settings,
                )?);
            }
        }
        self.ensure_geometry()
    }

    /// Current temporal settings, or `None` when the resolve is off.
    pub fn temporal(&self) -> Option<crate::TemporalSettings> {
        self.temporal
            .as_ref()
            .map(crate::temporal::Temporal::settings)
    }

    /// The next frame starts a new accumulation from its own samples. Use
    /// after a camera cut or a scene change that motion cannot describe.
    pub fn reset_temporal_history(&mut self) {
        if let Some(temporal) = &mut self.temporal {
            temporal.reset();
        }
    }

    /// Sub-pixel offset, in render pixels (X right, Y down), of the main view
    /// of the last submitted frame. Zero without the temporal resolve.
    pub fn last_jitter(&self) -> [f32; 2] {
        match (&self.temporal, self.has_frame) {
            (Some(temporal), true) => temporal.jitter(),
            _ => [0.0, 0.0],
        }
    }

    /// Extent at which the main view is shaded: the output extent, or its
    /// scaled internal extent while the temporal resolve is active.
    pub fn render_extent(&self) -> (u32, u32) {
        let full = (self.width, self.height);
        match &self.temporal {
            Some(t) if self.objective.is_none() => t
                .settings()
                .render_extent(self.width, self.height)
                .unwrap_or(full),
            _ => full,
        }
    }

    /// Passes encoded by the last submitted frame, in execution order.
    pub fn last_frame_passes(&self) -> &[FramePass] {
        match (&self.plan, self.has_frame) {
            (Some(plan), true) => plan.passes(),
            _ => &[],
        }
    }

    /// Describes the adapter actually selected, including backend and device type.
    pub fn adapter_description(&self) -> String {
        format!("{:?}", self.context.adapter().get_info())
    }

    /// Opt-in image-based lighting. While set, the ambient term of shaded
    /// surfaces becomes the split-sum response to the environment (spherical
    /// harmonics irradiance, GGX-prefiltered specular, local probes with
    /// parallax correction) and the plain material path takes the irradiance
    /// as its ambient light. `None` restores the previous shading exactly.
    /// Cubes are baked here; a physical-sky source is captured again whenever
    /// the sky tables change.
    pub fn set_environment_lighting(
        &mut self,
        lighting: Option<crate::EnvironmentLighting>,
    ) -> Result<(), MeshError> {
        let Some(lighting) = lighting else {
            self.ibl.disable(self.context.queue());
            self.environment = None;
            return Ok(());
        };
        lighting.validate()?;
        let (device, queue) = (self.context.device(), self.context.queue());
        let scope = GpuScopes::new(device);
        if let crate::EnvironmentSource::Cube(cube) = &lighting.source {
            let unchanged = self.environment.as_ref().is_some_and(|e| match &e.source {
                crate::EnvironmentSource::Cube(c) => Arc::ptr_eq(c, cube),
                crate::EnvironmentSource::PhysicalSky => false,
            });
            if !unchanged {
                self.ibl.upload(device, queue, cube, 0)?;
            }
        }
        for (slot, (_, cube)) in lighting.probes.iter().enumerate() {
            let unchanged = self
                .environment
                .as_ref()
                .and_then(|e| e.probes.get(slot))
                .is_some_and(|(_, c)| Arc::ptr_eq(c, cube));
            if !unchanged {
                self.ibl.upload(device, queue, cube, slot as u32 + 1)?;
            }
        }
        scope.check()?;
        self.environment_stale = true;
        self.environment = Some(lighting);
        self.ibl.disable(queue);
        Ok(())
    }

    pub fn environment_lighting(&self) -> Option<&crate::EnvironmentLighting> {
        self.environment.as_ref()
    }

    fn refresh_environment(&mut self) -> Result<(), MeshError> {
        let Some(lighting) = &self.environment else {
            return Ok(());
        };
        let (device, queue) = (self.context.device(), self.context.queue());
        let sky_source = lighting.source == crate::EnvironmentSource::PhysicalSky;
        if sky_source && self.physical.is_none() {
            self.ibl.disable(queue);
            self.environment_stale = true;
            return Ok(());
        }
        if !self.environment_stale {
            return Ok(());
        }
        let scope = GpuScopes::new(device);
        if sky_source {
            self.ibl
                .capture_sky(device, queue, &self.sky, &self.media, 0);
        }
        let probes: Vec<crate::ReflectionProbe> = lighting.probes.iter().map(|(p, _)| *p).collect();
        self.ibl.configure(queue, lighting.intensity, &probes);
        scope.check()?;
        self.environment_stale = false;
        self.environment_version += 1;
        Ok(())
    }

    /// Opt-in global illumination by a grid of irradiance probes. Inside the
    /// grid, the ambient term of every mesh surface becomes the light that
    /// arrives there: sky seen through openings and light of the sun and of
    /// the local lights bounced by the surrounding surfaces. The grid follows
    /// scene changes over the next frames, `probes_per_frame` at a time, and
    /// costs no pass once settled. `None` restores the previous shading
    /// exactly. Changing the lattice discards the captured light.
    pub fn set_irradiance_probes(
        &mut self,
        settings: Option<crate::IrradianceProbes>,
    ) -> Result<(), MeshError> {
        if let Some(settings) = &settings {
            settings.validate()?;
        }
        let device = self.context.device();
        if crate::gi::gpu::configure_checked(
            &mut self.probes,
            device,
            self.context.queue(),
            settings,
        )? {
            let scope = GpuScopes::new(device);
            self.maps.set_probe_grid(&self.probes.storage);
            self.maps.rebind(device, &self.pipeline, &self.cascades);
            scope.check()?;
        }
        Ok(())
    }

    /// Settings of the probe grid, if one is active.
    pub fn irradiance_probes(&self) -> Option<crate::IrradianceProbes> {
        self.probes.active.as_ref().map(|grid| grid.settings)
    }

    /// Whether the probe grid has converged for the last submitted scene.
    /// True without a grid.
    pub fn irradiance_probes_settled(&self) -> bool {
        self.probes
            .active
            .as_ref()
            .is_none_or(|grid| grid.schedule.settled())
    }

    /// Refreshes the whole grid again. Needed only after changes the
    /// renderer does not track: animated water, wind, fire and wear.
    pub fn refresh_irradiance_probes(&mut self) {
        if let Some(grid) = &mut self.probes.active {
            grid.schedule.restart();
        }
    }

    /// Reads every probe back, X fastest. Empty without a grid.
    pub fn read_irradiance_probes(&self) -> Result<Vec<crate::IrradianceProbe>, MeshError> {
        self.probes
            .read(self.context.device(), self.context.queue())
    }

    /// Fingerprint of everything that lights or shapes the probe captures.
    fn probe_signature(
        &self,
        light: &MeshLight,
        draws: &[MeshDraw],
        materials: &[Option<crate::PbrMaterial>],
        stand_ins: &[(MeshDraw, crate::PbrMaterial)],
        shadows: bool,
        exposure: f32,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        let mut floats = |values: &[f32]| {
            for v in values {
                v.to_bits().hash(&mut hash);
            }
        };
        floats(&light.direction_to_light);
        floats(&light.color);
        floats(&[light.intensity, light.ambient, exposure]);
        for (index, draw) in draws.iter().enumerate() {
            floats(&draw.model);
            floats(&draw.color);
            if let Some(material) = materials.get(index).copied().flatten() {
                floats(&material.packed());
            }
        }
        for light in self.local.iter().flat_map(|l| &l.lights) {
            floats(&light.packed_with_shadow(light.shadow.map(u32::from)));
        }
        for draw in draws {
            Arc::as_ptr(&draw.mesh).hash(&mut hash);
        }
        (
            shadows,
            self.environment.is_some(),
            self.environment_version,
            self.media_version,
        )
            .hash(&mut hash);
        self.physical.is_some().hash(&mut hash);
        self.heightmap
            .as_ref()
            .filter(|h| !h.is_empty())
            .map(|h| h.signature())
            .hash(&mut hash);
        for (draw, material) in stand_ins {
            Arc::as_ptr(&draw.mesh).hash(&mut hash);
            let values = draw.model.iter().chain(&draw.color);
            for value in values.chain(&material.packed()) {
                value.to_bits().hash(&mut hash);
            }
        }
        hash.finish()
    }

    /// Renders the six faces of a cube from `position` with the current
    /// settings and reads their linear radiance. Requires a square developed
    /// offscreen renderer ([`Self::headless_developed`]); the face size is its width.
    /// Use the result as a reflection probe or a distant environment.
    pub fn capture_environment(
        &mut self,
        position: [f32; 3],
        light: MeshLight,
        draws: &[MeshDraw],
        materials: &[Option<crate::PbrMaterial>],
    ) -> Result<crate::EnvironmentCube, MeshError> {
        if self.width != self.height || !self.width.is_power_of_two() || self.develop.is_none() {
            return Err(MeshError::InvalidExtent);
        }
        let saved = std::mem::replace(&mut self.sensor_offset, [0.0; 2]);
        let mut texels = Vec::with_capacity(6 * (self.width * self.width) as usize);
        let mut result = Ok(());
        for face in 0..crate::ibl::FACE_COUNT {
            let camera = crate::ibl::cube_face_view_projection(face, position, 0.02, 900.0);
            result = self
                .render_materials(Some(camera), position, light, draws, materials)
                .and_then(|_| self.read_radiance())
                .map(|rgba| texels.extend(rgba.into_iter().map(|c| [c[0], c[1], c[2]])));
            if result.is_err() {
                break;
            }
        }
        self.sensor_offset = saved;
        result?;
        crate::EnvironmentCube::new(
            self.width,
            texels
                .into_iter()
                .map(|c| c.map(|v| v.clamp(0.0, crate::ibl::MAX_RADIANCE)))
                .collect(),
        )
    }

    /// Reads the linear scene radiance of the last offscreen frame of a
    /// developed renderer, before development, top-to-bottom rows of RGBA.
    pub fn read_radiance(&self) -> Result<Vec<[f32; 4]>, MeshError> {
        self.offscreen_frame()?;
        let develop = self
            .develop
            .as_ref()
            .ok_or(MeshError::ReadbackUnavailable)?;
        let texture = develop
            .scene_texture()
            .filter(|_| self.has_frame)
            .ok_or(MeshError::ReadbackUnavailable)?;
        let mut values = Vec::with_capacity((self.width * self.height) as usize);
        self.read_texels(texture, wgpu::TextureAspect::All, 8, |row| {
            values.extend(row.chunks_exact(8).map(|t| {
                std::array::from_fn(|c| {
                    crate::geometry::half_to_f32(u16::from_le_bytes([t[2 * c], t[2 * c + 1]]))
                })
            }));
        })?;
        Ok(values)
    }

    /// Zero size suspends submission without configuring an invalid GPU surface.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<bool, MeshError> {
        if self.width == width && self.height == height {
            return Ok(false);
        }
        if width == 0 || height == 0 {
            self.width = width;
            self.height = height;
            self.has_frame = false;
            return Ok(true);
        }
        let device = self.context.device();
        validate_extent(width, height, device.limits().max_texture_dimension_2d)?;
        let scope = GpuScopes::new(device);
        let color = self
            .surface
            .is_none()
            .then(|| target(device, width, height, self.format, true));
        let depth = target(device, width, height, DEPTH_FORMAT, color.is_some());
        scope.check()?;
        if let Some(surface) = &mut self.surface {
            let scope = GpuScopes::new(device);
            surface.resize(device, width, height);
            if let Err(error) = scope.check() {
                self.has_frame = false;
                return Err(error);
            }
        }
        self.color = color;
        self.objective = None;
        if let Some(geometry) = &mut self.geometry {
            geometry.history = None;
        }
        self.depth = depth;
        self.width = width;
        self.height = height;
        self.has_frame = false;
        Ok(true)
    }

    /// Compatibility entry point: ambient-only lighting reproduces the previous colors.
    pub fn render(
        &mut self,
        camera: Option<[f32; 16]>,
        draws: &[MeshDraw],
    ) -> Result<MeshFrameReport, MeshError> {
        self.render_lit(camera, [0.0, 0.0, 0.0], MeshLight::default(), draws)
    }

    /// Validates a whole lit frame before upload/encoding.
    ///
    /// `camera_position` is the world-space camera origin used for Blinn-Phong specular.
    /// Lambert-compatible frames may pass the origin when `specular_intensity` is zero.
    pub fn render_lit(
        &mut self,
        camera: Option<[f32; 16]>,
        camera_position: [f32; 3],
        light: MeshLight,
        draws: &[MeshDraw],
    ) -> Result<MeshFrameReport, MeshError> {
        self.render_materials(camera, camera_position, light, draws, &[])
    }

    /// Material entries follow draw order. An empty slice preserves legacy shading.
    pub fn render_materials(
        &mut self,
        camera: Option<[f32; 16]>,
        camera_position: [f32; 3],
        light: MeshLight,
        draws: &[MeshDraw],
        materials: &[Option<crate::PbrMaterial>],
    ) -> Result<MeshFrameReport, MeshError> {
        self.render_with_motion(camera, camera_position, light, draws, materials, &[])
    }

    /// The GPU context of this renderer. Resources the renderer reads, such
    /// as a [`crate::skinning::GpuSkin`], must be created on its device.
    pub fn context(&self) -> &GpuContext {
        &self.context
    }

    /// Draws `mesh` with the vertices of `skin` from now on, or with its own
    /// vertices again when `skin` is `None`. The skin must have been created
    /// on [`Self::context`] and have one vertex per mesh vertex, in the same
    /// order, and a palette already uploaded (else `InvalidVertex`); the mesh
    /// keeps its colours, indices and bounds (give it the reach of the
    /// animation with [`MeshData::with_envelope`]).
    ///
    /// Each frame, encode and submit the skin's pass before rendering: the
    /// renderer copies the skinned positions and normals into the mesh, and
    /// the skin's previous output feeds the geometry prepass motion.
    pub fn set_skinned_mesh(
        &mut self,
        mesh: &Arc<MeshData>,
        skin: Option<&crate::skinning::GpuSkin>,
    ) -> Result<(), MeshError> {
        if let Some(skin) = skin {
            if skin.method().is_none() || skin.vertex_count() as usize != mesh.vertices().len() {
                return Err(MeshError::InvalidVertex);
            }
            let known = self.skins.iter().any(|(m, _)| Arc::ptr_eq(m, mesh));
            if !known && self.skins.len() >= MAX_RESIDENT_MESHES {
                return Err(MeshError::Capacity);
            }
        }
        self.skins.retain(|(m, _)| !Arc::ptr_eq(m, mesh));
        // The cached upload changes buffer usage: upload again on next use.
        self.cached
            .retain(|entry| !Arc::ptr_eq(&entry.source, mesh));
        if let Some(skin) = skin {
            let source = crate::skinned_mesh::SkinSource {
                output: skin.output().clone(),
                previous: skin.previous_output().clone(),
            };
            self.skins.push((Arc::clone(mesh), source));
            if self.repack.is_none() {
                self.repack = Some(crate::skinned_mesh::Repack::new(self.context.device()));
            }
        }
        Ok(())
    }

    /// Like [`Self::render_materials`], with each draw's model matrix of the
    /// previous frame for the geometry prepass motion plane. An empty slice
    /// treats every draw as static. Shaded output does not depend on it.
    pub fn render_with_motion(
        &mut self,
        camera: Option<[f32; 16]>,
        camera_position: [f32; 3],
        light: MeshLight,
        draws: &[MeshDraw],
        materials: &[Option<crate::PbrMaterial>],
        previous_models: &[[f32; 16]],
    ) -> Result<MeshFrameReport, MeshError> {
        let history = MotionHistory {
            models: previous_models,
            meshes: &[],
        };
        self.render_with_history(camera, camera_position, light, draws, materials, history)
    }

    /// Like [`Self::render_with_motion`], with the previous frame's vertices
    /// of meshes deformed on the CPU (skinned characters, cloth). A previous
    /// mesh must have as many vertices as the draw's mesh, in the same order;
    /// it only feeds the motion plane and stays resident for this frame.
    pub fn render_with_history(
        &mut self,
        camera: Option<[f32; 16]>,
        camera_position: [f32; 3],
        light: MeshLight,
        draws: &[MeshDraw],
        materials: &[Option<crate::PbrMaterial>],
        history: MotionHistory<'_>,
    ) -> Result<MeshFrameReport, MeshError> {
        let MotionHistory {
            models: previous_models,
            meshes: previous_meshes,
        } = history;
        if !materials.is_empty() && materials.len() != draws.len() {
            return Err(MeshError::InvalidColor);
        }
        if !previous_models.is_empty() && previous_models.len() != draws.len() {
            return Err(MeshError::InvalidMatrix);
        }
        for model in previous_models {
            crate::mesh_data::validate_matrix(model)?;
        }
        if !previous_meshes.is_empty() && previous_meshes.len() != draws.len() {
            return Err(MeshError::InvalidVertex);
        }
        for (draw, before) in draws.iter().zip(previous_meshes) {
            if let Some(before) = before {
                if before.vertices().len() != draw.mesh.vertices().len() {
                    return Err(MeshError::InvalidVertex);
                }
            }
        }
        for mat in materials.iter().flatten() {
            mat.validate()?;
        }
        let camera = match camera {
            Some(camera) => camera,
            None if draws.is_empty() => IDENTITY,
            None => return Err(MeshError::MissingCamera),
        };
        if !camera_position.iter().all(|value| value.is_finite()) {
            return Err(MeshError::InvalidMatrix);
        }
        let unjittered = shifted(camera, self.sensor_offset);
        validate_lit_frame(&unjittered, light, draws)?;
        let extent = self.render_extent();
        let camera = match &mut self.temporal {
            Some(temporal) if self.width > 0 && self.height > 0 => {
                let [x, y] = crate::temporal::jitter_ndc(temporal.next_jitter(), extent);
                let o = self.sensor_offset;
                shifted(camera, [o[0] + x, o[1] + y])
            }
            _ => unjittered,
        };
        let mut sky_exposure = None;
        let mut sky_ambient = None;
        let mut sky_changed = false;
        let light = match (&self.physical, &self.sky_tables) {
            (Some(sky), Some(tables)) => {
                let mut state = sky.evaluate_with(tables, camera_position[1])?;
                let clear = state.sky_illuminance;
                if let Some(layer) = self.clouds() {
                    state = state.under_clouds(sky, layer, camera_position[1]);
                }
                let radiance = |e: [f32; 3]| e.map(|v| v / std::f32::consts::PI * state.exposure);
                sky_ambient = Some((radiance(clear), radiance(state.sky_illuminance)));
                let device = self.context.device();
                let scope = GpuScopes::new(device);
                sky_changed = self.sky.update(
                    device,
                    self.context.queue(),
                    state.uniforms(sky, camera_position[1]),
                );
                if sky_changed {
                    self.environment_stale = true;
                }
                scope.check()?;
                sky_exposure = Some(state.exposure);
                state.light(sky, light)
            }
            _ => light,
        };
        let light = if self.width > 0 && self.height > 0 {
            self.prepare_media(camera, camera_position, light, sky_ambient, sky_changed)?
        } else {
            light
        };
        self.refresh_environment()?;
        let mut kept_indices = crate::frustum::retain_materials(&camera, draws, materials)?;
        let culled_draw_calls = draws.len() - kept_indices.len();
        let kept: Vec<&MeshDraw> = kept_indices.iter().map(|&index| &draws[index]).collect();
        let terrain = self.heightmap.as_ref().filter(|h| !h.is_empty());
        let terrain_values = terrain.map(|h| *h.instance());
        // Heightmap terrain with a material casts and receives shadows like a draw.
        let mut extra_casters = terrain
            .filter(|h| h.material().is_some())
            .and_then(|h| h.bounds());
        // Probes capture surfaces the camera does not see.
        let grid = self.probes.active.is_some();
        // Imported surfaces take part in every light pass as plain stand-ins.
        let local_shadows = self
            .local
            .as_ref()
            .is_some_and(|l| l.lights.iter().any(|light| light.shadow.is_some()));
        let stand_ins = match &self.imported {
            Some(imported) if grid || self.maps.shadows || local_shadows => imported.stand_ins(),
            _ => Vec::new(),
        };
        let mut stand_in_bounds = Vec::with_capacity(stand_ins.len());
        for (draw, material) in &stand_ins {
            let bounds = crate::frustum::animated_bounds(draw, Some(*material))?;
            extra_casters = Some(extra_casters.map_or(bounds, |b| crate::Aabb {
                min: std::array::from_fn(|c| b.min[c].min(bounds.min[c])),
                max: std::array::from_fn(|c| b.max[c].max(bounds.max[c])),
            }));
            stand_in_bounds.push(bounds);
        }
        let casts = |i: &usize| {
            materials
                .get(*i)
                .copied()
                .flatten()
                .is_some_and(|m| m.pattern != crate::SurfacePattern::Sky)
        };
        let shadows = self.maps.shadows
            && (extra_casters.is_some()
                || if grid {
                    (0..draws.len()).any(|i| casts(&i))
                } else {
                    kept_indices.iter().any(casts)
                });
        let pool_index = kept_indices.iter().copied().find(|&i| {
            materials
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|m| m.pattern == crate::SurfacePattern::Pool)
        });
        // A submerged eye can look straight down with the surface behind it.
        // Discover the medium independently of surface visibility.
        let medium = materials.iter().zip(draws).find_map(|(mat, draw)| {
            if !mat.is_some_and(|m| m.pattern == crate::SurfacePattern::Pool)
                || self.weather.is_none()
            {
                return None;
            }
            let m = &draw.model;
            let [x, z, u, v] = pool::Projection::from_model(m)?.bounds;
            (camera_position[1] < m[13]
                && (camera_position[0] - x).abs() * u < 0.5
                && (camera_position[2] - z).abs() * v < 0.5)
                .then_some(m[13])
        });
        let level = pool_index.map(|i| draws[i].model[13]);
        let bed = pool_index
            .filter(|&i| {
                self.weather.is_some()
                    && self.optics.enabled
                    && camera_position[1] > draws[i].model[13]
            })
            .and_then(|i| pool::Projection::from_model(&draws[i].model));
        let reflected = level
            .filter(|h| self.weather.is_some() && self.mirror.enabled && camera_position[1] > *h)
            .map(|h| reflection::reflect(camera, h));
        let local_plan = self.plan_local_shadows(camera_position)?;
        if grid || shadows || local_plan.is_some() || reflected.is_some() || bed.is_some() {
            let mut visible = vec![false; draws.len()];
            for &i in &kept_indices {
                visible[i] = true;
            }
            for vp in reflected.into_iter().chain(bed.map(|p| p.matrix)) {
                for i in crate::frustum::retain_materials(&vp, draws, materials)? {
                    if !visible[i] {
                        kept_indices.push(i);
                        visible[i] = true;
                    }
                }
            }
            if grid || shadows || local_plan.is_some() {
                kept_indices.extend((0..draws.len()).filter(|&i| {
                    !visible[i] && (grid || materials.get(i).is_some_and(Option::is_some))
                }));
            }
        }
        let sun_matrix = if shadows {
            crate::surface_light::projection(
                draws,
                materials,
                extra_casters,
                light.direction_to_light,
            )?
        } else {
            IDENTITY
        };
        let cascade_frame = match (&self.cascades.settings, shadows) {
            (Some(settings), true) => crate::cascades::fit(
                settings,
                &camera,
                camera_position,
                &crate::surface_light::light_frame(
                    draws,
                    materials,
                    extra_casters,
                    light.direction_to_light,
                )?,
            ),
            _ => None,
        };
        let mut seen = HashSet::new();
        let mut bytes = 0usize;
        let previous = previous_meshes.iter().flatten();
        for mesh in draws.iter().map(|draw| &draw.mesh).chain(previous) {
            if seen.insert(Arc::as_ptr(mesh)) {
                bytes = bytes
                    .checked_add(mesh.payload_bytes())
                    .ok_or(MeshError::Capacity)?;
                if seen.len() > MAX_RESIDENT_MESHES || bytes > MAX_GEOMETRY_BYTES {
                    return Err(MeshError::Capacity);
                }
            }
        }
        // Imported surfaces have their own limit, `MAX_IMPORTED_DRAWS`.
        seen.extend(stand_ins.iter().map(|(draw, _)| Arc::as_ptr(&draw.mesh)));
        if self.width == 0 || self.height == 0 {
            return Ok(MeshFrameReport {
                surface_status: Some(SurfaceFrameStatus::Occluded),
                ..MeshFrameReport::default()
            });
        }
        if self.screen.is_active() {
            let spacing = self
                .probes
                .active
                .as_ref()
                .map(|grid| grid.settings.spacing);
            let view = crate::screen_space::FrameView {
                camera: &camera,
                eye: camera_position,
                extent,
                frame: self.temporal.as_ref().map_or(0, |t| t.frame()),
                reach: spacing.map_or(f32::INFINITY, |s| s[0].min(s[1]).min(s[2])),
            };
            let (device, queue) = (self.context.device(), self.context.queue());
            if self.screen.prepare(device, queue, &view)? {
                self.rebind_visibility()?;
            }
        }
        let scope = GpuScopes::new(self.context.device());
        let acquired = self.surface.as_ref().map(|surface| {
            let mut frame = surface.acquire_frame();
            if matches!(
                frame,
                SurfaceFrame::Unavailable(SurfaceFrameStatus::Lost | SurfaceFrameStatus::Outdated)
            ) {
                surface.reconfigure(self.context.device());
                frame = surface.acquire_frame();
            }
            frame
        });
        let (surface_texture, status) = match acquired {
            Some(SurfaceFrame::Renderable { texture, status }) => (Some(texture), Some(status)),
            Some(SurfaceFrame::Unavailable(status)) => {
                scope.check()?;
                return Ok(MeshFrameReport {
                    surface_status: Some(status),
                    ..MeshFrameReport::default()
                });
            }
            None => (None, None),
        };
        let texture = surface_texture
            .as_ref()
            .map(|frame| &frame.texture)
            .or(self.color.as_ref())
            .ok_or(MeshError::ReadbackUnavailable)?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = self
            .depth
            .create_view(&wgpu::TextureViewDescriptor::default());
        let scene_view = match &mut self.develop {
            Some(develop) => Some(
                develop
                    .scene(self.context.device(), self.width, self.height)?
                    .clone(),
            ),
            None => None,
        };
        if let Some(temporal) = &mut self.temporal {
            temporal.prepare(self.context.device(), (self.width, self.height), extent)?;
        }
        let jittered = self
            .temporal
            .as_ref()
            .and_then(|t| Some((t.input()?.clone(), t.depth()?.clone())));
        // Below the output extent annotations cannot share the scene depth.
        let scaled = extent != (self.width, self.height);
        self.cached
            .retain(|entry| seen.contains(&Arc::as_ptr(&entry.source)));
        let mut uploaded = 0;
        let mut slots = Vec::with_capacity(kept_indices.len());
        let mut previous_slots = Vec::with_capacity(kept_indices.len());
        self.instance_bytes.clear();
        for &index in &kept_indices {
            let draw = &draws[index];
            let packed = materials
                .get(index)
                .copied()
                .flatten()
                .map_or([draw.shininess, 0.0, 0.0, 0.0], crate::PbrMaterial::packed);
            let slot = resident_slot(
                &mut self.cached,
                &self.skins,
                &self.context,
                &draw.mesh,
                &mut uploaded,
            );
            slots.push(slot);
            let before = previous_meshes.get(index).and_then(Option::as_ref);
            let before = match before {
                None => slot,
                Some(mesh) => match self
                    .cached
                    .iter()
                    .position(|entry| Arc::ptr_eq(&entry.source, mesh))
                {
                    Some(slot) => slot,
                    None => {
                        // Uploaded as a history first, it may still be drawn
                        // later with its skin: keep the registration.
                        let skinned = self.skins.iter().any(|(m, _)| Arc::ptr_eq(m, mesh));
                        let entry = upload(
                            self.context.device(),
                            self.context.queue(),
                            Arc::clone(mesh),
                            skinned,
                        );
                        self.cached.push(entry);
                        uploaded += 1;
                        self.cached.len() - 1
                    }
                },
            };
            previous_slots.push((slot, before));
            for value in draw.model.iter().chain(draw.color.iter()).chain(&packed) {
                self.instance_bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        // Heightmap terrain is one more instance after every regular one.
        let terrain_instance = terrain_values.map(|values| {
            for value in values {
                self.instance_bytes.extend_from_slice(&value.to_le_bytes());
            }
            slots.len() as u32
        });
        // Stand-ins of imported surfaces follow, for the light passes only.
        let mut extras = ExtraCasters {
            terrain: terrain_instance,
            first: (self.instance_bytes.len() / INSTANCE_STRIDE) as u32,
            slots: Vec::with_capacity(stand_ins.len()),
        };
        for (draw, material) in &stand_ins {
            let slot = resident_slot(
                &mut self.cached,
                &self.skins,
                &self.context,
                &draw.mesh,
                &mut uploaded,
            );
            extras.slots.push(slot);
            let packed = material.packed();
            for value in draw.model.iter().chain(&draw.color).chain(&packed) {
                self.instance_bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let mut frame_bytes = [0_u8; FRAME_UNIFORM_BYTES];
        for (chunk, value) in frame_bytes[..64].chunks_exact_mut(4).zip(camera) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        // 0: gamma-encoded storage, 1: hardware sRGB storage, 2: linear radiance.
        let storage = if self.develop.is_some() {
            2.0f32
        } else if self.format.is_srgb() {
            1.0
        } else {
            0.0
        };
        frame_bytes[116..120].copy_from_slice(&storage.to_le_bytes());
        frame_bytes[112..116].copy_from_slice(&(if shadows { 1.0_f32 } else { 0.0 }).to_le_bytes());
        for (chunk, value) in frame_bytes[128..].chunks_exact_mut(4).zip(sun_matrix) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        if let Some(w) = self.weather {
            frame_bytes[STORM_OFFSET..BARK_OFFSET].copy_from_slice(&self.storm);
            frame_bytes[BARK_OFFSET..].copy_from_slice(&self.bark);
            frame_bytes[400..COLUMN_OFFSET].copy_from_slice(&self.wear);
            for (dst, v) in frame_bytes[COLUMN_OFFSET..]
                .chunks_exact_mut(4)
                .zip(self.column.iter().flatten())
            {
                dst.copy_from_slice(&v.to_le_bytes());
            }
            for (dst, n) in frame_bytes[304..].chunks_exact_mut(4).zip(self.atmosphere) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            if let Some([x, z, cell]) = self.mirror.mapping {
                for (dst, n) in frame_bytes[288..]
                    .chunks_exact_mut(4)
                    .zip([x, z, 1. / cell, 1.])
                {
                    dst.copy_from_slice(&n.to_le_bytes());
                }
            }
            let scene = [
                extent.0 as f32,
                extent.1 as f32,
                if reflected.is_some() { 1.0 } else { 0.0 },
                self.mirror.wet,
                if self.mirror.active { 1.0 } else { 0.0 },
                self.optics.turbidity,
                if self.optics.foam { 1.0 } else { 0.0 },
                if bed.is_some() { 1.0 } else { 0.0 },
            ];
            for (dst, n) in frame_bytes[224..].chunks_exact_mut(4).zip(scene) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            let values = [
                w.seconds,
                w.rain,
                w.wind,
                medium.or(level).unwrap_or(0.),
                w.flame[0],
                w.flame[1],
                w.flame[2],
                w.intensity,
            ];
            for (dst, n) in frame_bytes[192..224].chunks_exact_mut(4).zip(values) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            frame_bytes[120..124].copy_from_slice(&1f32.to_le_bytes());
        }
        // Crown clipping also needs the water rectangle when transmission is off.
        if let Some(p) = pool_index.and_then(|i| pool::Projection::from_model(&draws[i].model)) {
            for (dst, n) in frame_bytes[256..].chunks_exact_mut(4).zip(p.bounds) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
        }
        let landscape = [
            self.bounce && shadows,
            self.sway,
            self.maps.detail.is_some(),
            level.is_some() && self.weather.is_some(),
        ];
        for (dst, flag) in frame_bytes[272..].chunks_exact_mut(4).zip(landscape) {
            dst.copy_from_slice(&(if flag { 1.0f32 } else { 0.0 }).to_le_bytes());
        }
        if medium.is_some() {
            frame_bytes[284..288].copy_from_slice(&2f32.to_le_bytes());
        }
        let light_values = [
            light.direction_to_light[0],
            light.direction_to_light[1],
            light.direction_to_light[2],
            light.intensity,
            light.color[0],
            light.color[1],
            light.color[2],
            light.ambient,
            camera_position[0],
            camera_position[1],
            camera_position[2],
            light.specular_intensity,
        ];
        for (chunk, value) in frame_bytes[64..112].chunks_exact_mut(4).zip(light_values) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        self.context
            .queue()
            .write_buffer(&self.frame_uniforms, 0, &frame_bytes);
        let local_exposure = self
            .local
            .as_ref()
            .map_or(1.0, |l| crate::local_light::exposure(l, sky_exposure));
        self.clusters.upload(
            self.context.queue(),
            self.local.as_ref(),
            camera,
            local_exposure,
            local_plan.as_ref().map_or(&[][..], |p| &p.first[..]),
        );
        let mut probe_batch = crate::gi::Batch::default();
        let mut probe_bounds = Vec::new();
        if grid {
            let signature = self.probe_signature(
                &light,
                draws,
                materials,
                &stand_ins,
                shadows,
                local_exposure,
            );
            if let Some(active) = &mut self.probes.active {
                // A new mesh may reuse the address of a released one.
                if uploaded > 0 {
                    active.schedule.restart();
                }
                probe_batch = active.schedule.next(&active.settings, signature);
                active.prepare(self.context.queue(), &probe_batch);
            }
            if !probe_batch.probes.is_empty() {
                for &i in &kept_indices {
                    let material = materials.get(i).copied().flatten();
                    probe_bounds.push(crate::frustum::animated_bounds(&draws[i], material)?);
                }
            }
        }
        if let Some(vp) = reflected {
            self.mirror.prepare(
                self.context.device(),
                &self.pipeline,
                self.scene_format,
                extent,
            );
            let mut bytes = frame_bytes;
            for (chunk, n) in bytes[..64].chunks_exact_mut(4).zip(vp) {
                chunk.copy_from_slice(&n.to_le_bytes())
            }
            bytes[100..104]
                .copy_from_slice(&(2. * level.unwrap() - camera_position[1]).to_le_bytes());
            bytes[124..128].copy_from_slice(&1f32.to_le_bytes());
            self.context
                .queue()
                .write_buffer(&self.mirror.camera, 0, &bytes);
        }
        if let Some(p) = bed {
            self.optics
                .prepare(self.context.device(), &self.pipeline, self.scene_format, p);
            let mut bytes = frame_bytes;
            for (dst, n) in bytes[..64].chunks_exact_mut(4).zip(p.matrix) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            bytes[124..128].copy_from_slice(&(-1f32).to_le_bytes());
            self.context
                .queue()
                .write_buffer(&self.optics.camera, 0, &bytes);
        }
        if !self.instance_bytes.is_empty() {
            self.context
                .queue()
                .write_buffer(&self.instances, 0, &self.instance_bytes);
        }
        let contact = cascade_frame.is_some()
            && (self.geometry_requested || self.temporal.is_some())
            && self.cascades.settings.is_some_and(|s| s.contact.is_some());
        if self.cascades.configure_local(
            self.context.device(),
            &self.frame_uniforms,
            local_plan.is_some(),
        ) {
            self.maps
                .rebind(self.context.device(), &self.pipeline, &self.cascades);
        }
        if let Some(plan) = &local_plan {
            let queue = self.context.queue();
            self.cascades.write_local_casters(queue, &plan.matrices);
            queue.write_buffer(
                &self.cascades.local_uniform,
                0,
                &plan.uniform(self.cascades.local_layer(), self.cascades.local_side()),
            );
        }
        if self
            .cascades
            .ensure_contact(self.context.device(), contact.then_some(extent))
        {
            self.maps
                .rebind(self.context.device(), &self.pipeline, &self.cascades);
        }
        let (_, _, pitch) = self.cascades.contact_layout;
        let cascade_bytes = crate::cascades::uniform_bytes(
            self.cascades.settings.as_ref(),
            cascade_frame.as_ref(),
            camera_position,
            (extent.0, extent.1, pitch, contact),
        );
        self.context
            .queue()
            .write_buffer(&self.cascades.uniforms, 0, &cascade_bytes);
        if let Some(frame) = &cascade_frame {
            self.cascades.write_casters(self.context.queue(), frame);
        }
        self.cascades.last = cascade_frame;
        if let Some(geometry) = &mut self.geometry {
            geometry.ensure_planes(self.context.device(), extent.0, extent.1)?;
            let mut previous: Vec<[f32; 16]> = kept_indices[..kept.len()]
                .iter()
                .map(|&i| previous_models.get(i).copied().unwrap_or(draws[i].model))
                .collect();
            // Static terrain: its previous model is its current, identity model.
            if let Some(index) = terrain_instance {
                previous.resize(index as usize + 1, IDENTITY);
            }
            let weather = self.weather.map_or([0.0; 2], |w| [w.seconds, w.wind]);
            geometry.upload(self.context.queue(), &unjittered, &previous, weather);
        }
        let reflective = self.screen.reflections.is_some() && self.environment.is_some();
        let history = self
            .geometry
            .as_ref()
            .and_then(|g| g.history)
            .unwrap_or(unjittered);
        if let Some(imported) = &mut self.imported {
            imported.prepare(
                &self.context,
                &history,
                &unjittered,
                camera_position,
                &crate::light_clusters::frame_group(
                    &self.frame_uniforms,
                    &self.clusters,
                    &self.media,
                    self.screen.visibility().unwrap_or(&self.open_sky),
                ),
                &self.maps.imported_entries(&self.cascades),
            );
        }
        let mut encoder =
            self.context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ExtremEngine lit mesh frame"),
                });
        // Posed vertices of GPU-skinned meshes, before any pass draws them.
        if let Some(repack) = &self.repack {
            let mut done = Vec::new();
            for &slot in &slots {
                let mesh = &self.cached[slot];
                if done.contains(&slot) {
                    continue;
                }
                done.push(slot);
                let skin = self
                    .skins
                    .iter()
                    .find(|(source, _)| Arc::ptr_eq(source, &mesh.source));
                if let (Some((_, skin)), Some(previous)) = (skin, &mesh.previous) {
                    repack.encode(
                        self.context.device(),
                        &mut encoder,
                        skin,
                        &mesh.vertex,
                        previous,
                        mesh.source.vertices().len() as u32,
                    );
                }
            }
        }
        // The two auxiliary cameras use disjoint placeholder textures so no
        // attachment can ever be sampled in the pass producing it.
        let mirror = self.mirror.current.as_ref().filter(|_| reflected.is_some());
        let bottom = self.optics.current.as_ref().filter(|_| bed.is_some());
        let request = FramePassRequest {
            light_clusters: self.clusters.needs_binning(),
            sun_shadow: shadows,
            local_shadows: local_plan.is_some(),
            light_transport: self.bounce,
            irradiance_probes: !probe_batch.probes.is_empty(),
            pool_reflection: mirror.is_some(),
            submerged_surfaces: bottom.is_some(),
            cloud_view: self.clouds().is_some(),
            fog_volume: self.volumetrics.is_some_and(|v| v.fog.is_some()),
            geometry_prepass: self.geometry_requested,
            ambient_occlusion: self.screen.occlusion.is_some(),
            screen_reflections: reflective,
            temporal_resolve: self.temporal.is_some(),
            lens: self.objective.is_some() || self.develop.is_some(),
            annotations: self.overlay.is_some(),
        };
        let plan = match self.plan.take() {
            Some(plan) if plan.request() == request => plan,
            _ => FramePassPlan::new(request).map_err(|error| MeshError::Gpu(error.to_string()))?,
        };
        let layers = self.weather.is_some() && medium.is_none();
        let mut encoded_draw_calls = 0;
        for &pass in plan.passes() {
            match pass {
                FramePass::LightClusters => self.clusters.encode(&mut encoder),
                FramePass::LocalShadows => {
                    let tiles = local_plan.as_ref().map_or(&[][..], |p| &p.tiles[..]);
                    self.cascades
                        .encode_local(&mut encoder, &self.instances, tiles, |pass| {
                            visit_consecutive_batches(&slots, |slot, instances| {
                                let mesh = &self.cached[slot];
                                pass.set_vertex_buffer(0, mesh.vertex.slice(..));
                                pass.set_index_buffer(
                                    mesh.index.slice(..),
                                    wgpu::IndexFormat::Uint32,
                                );
                                pass.draw_indexed(
                                    0..mesh.source.indices().len() as u32,
                                    0,
                                    instances,
                                );
                            });
                            self.draw_extras(pass, &extras);
                        });
                }
                FramePass::SunShadow => {
                    self.encode_sun(&mut encoder, &slots, &extras);
                    if let Some(frame) = &cascade_frame {
                        self.cascades
                            .encode(&mut encoder, frame.count, &self.instances, |pass| {
                                visit_consecutive_batches(&slots, |slot, instances| {
                                    let mesh = &self.cached[slot];
                                    pass.set_vertex_buffer(0, mesh.vertex.slice(..));
                                    pass.set_index_buffer(
                                        mesh.index.slice(..),
                                        wgpu::IndexFormat::Uint32,
                                    );
                                    pass.draw_indexed(
                                        0..mesh.source.indices().len() as u32,
                                        0,
                                        instances,
                                    );
                                });
                                self.draw_extras(pass, &extras);
                            });
                    }
                }
                FramePass::LightTransport => self.maps.transport.gather(&mut encoder),
                FramePass::IrradianceProbes => {
                    self.encode_probes(
                        &mut encoder,
                        &probe_batch,
                        &slots,
                        &probe_bounds,
                        (&extras, &stand_in_bounds),
                    )?;
                }
                FramePass::PoolReflection => {
                    if let Some(t) = mirror {
                        let view = SceneView {
                            label: "Pool reflection",
                            color: &t.view,
                            depth: &t.depth,
                            uniforms: &self.mirror.bind,
                            groups: [&self.mirror.blank.group, &self.optics.blank.group],
                            slots: &slots,
                            camera: SceneCamera::Reflection,
                            terrain: terrain_instance,
                        };
                        self.encode_scene(&mut encoder, view, layers, None);
                    }
                }
                FramePass::SubmergedSurfaces => {
                    if let Some(t) = bottom {
                        let view = SceneView {
                            label: "Submerged surfaces",
                            color: &t.color,
                            depth: &t.depth,
                            uniforms: &self.optics.bind,
                            groups: [&self.mirror.blank.group, &self.optics.blank.group],
                            slots: &slots,
                            camera: SceneCamera::Submerged,
                            terrain: terrain_instance,
                        };
                        self.encode_scene(&mut encoder, view, layers, None);
                    }
                }
                FramePass::GeometryPrepass => {
                    if let Some(geometry) = &self.geometry {
                        geometry.encode(
                            self.context.device(),
                            &mut encoder,
                            &self.maps.water,
                            &self.instances,
                            |pass| {
                                let pairs = &previous_slots[..kept.len()];
                                visit_consecutive_batches(pairs, |(slot, before), range| {
                                    let mesh = &self.cached[slot];
                                    pass.set_vertex_buffer(0, mesh.vertex.slice(..));
                                    let before = match &mesh.previous {
                                        Some(previous) if before == slot => previous,
                                        _ => &self.cached[before].vertex,
                                    };
                                    pass.set_vertex_buffer(3, before.slice(..));
                                    pass.set_index_buffer(
                                        mesh.index.slice(..),
                                        wgpu::IndexFormat::Uint32,
                                    );
                                    pass.draw_indexed(
                                        0..mesh.source.indices().len() as u32,
                                        0,
                                        range,
                                    );
                                });
                                // Terrain uses the regular pipeline state, which the
                                // imported draws replace: draw it first.
                                if let Some(vertices) =
                                    self.heightmap.as_ref().and_then(|h| h.vertices())
                                {
                                    pass.set_vertex_buffer(3, vertices.slice(..));
                                }
                                self.draw_terrain(pass, terrain_instance);
                                if let Some(imported) = &self.imported {
                                    imported.draw_geometry(pass);
                                }
                            },
                        );
                        if let (true, Some(planes)) = (contact, geometry.planes()) {
                            let (width, height, pitch) = self.cascades.contact_layout;
                            encoder.copy_texture_to_buffer(
                                wgpu::TexelCopyTextureInfo {
                                    texture: &planes.depth,
                                    mip_level: 0,
                                    origin: wgpu::Origin3d::ZERO,
                                    aspect: wgpu::TextureAspect::DepthOnly,
                                },
                                wgpu::TexelCopyBufferInfo {
                                    buffer: &self.cascades.contact,
                                    layout: wgpu::TexelCopyBufferLayout {
                                        offset: 0,
                                        bytes_per_row: Some(pitch * 4),
                                        rows_per_image: Some(height),
                                    },
                                },
                                wgpu::Extent3d {
                                    width,
                                    height,
                                    depth_or_array_layers: 1,
                                },
                            );
                        }
                    }
                }
                FramePass::AmbientOcclusion => {
                    if let Some(planes) = self.geometry.as_ref().and_then(|g| g.planes()) {
                        self.screen
                            .encode_occlusion(self.context.device(), &mut encoder, planes);
                    }
                }
                FramePass::CloudView => {
                    self.media
                        .encode_clouds(self.context.device(), &mut encoder, &self.sky)
                }
                FramePass::FogVolume => self.media.encode_fog(
                    self.context.device(),
                    &mut encoder,
                    &crate::volumetric::gpu::FogScene {
                        frame: &self.frame_uniforms,
                        lights: self.clusters.frame_entries(),
                        sun_depth: &self.maps.depth,
                        cascades: &self.cascades,
                    },
                ),
                FramePass::Opaque | FramePass::ScreenReflections => {
                    let color = jittered
                        .as_ref()
                        .map(|j| &j.0)
                        .or(scene_view.as_ref())
                        .or(self.objective.as_ref().map(|o| &o.eye))
                        .unwrap_or(&view);
                    // The lens reads the output depth, which keeps the output
                    // extent whenever the lens is active.
                    let depth = jittered
                        .as_ref()
                        .filter(|_| scaled)
                        .map_or(&depth_view, |j| &j.1);
                    let view = SceneView {
                        label: "ExtremEngine lit opaque meshes",
                        color,
                        depth,
                        uniforms: &self.frame_bind,
                        groups: [
                            &mirror.unwrap_or(&self.mirror.blank).group,
                            &bottom.unwrap_or(&self.optics.blank).group,
                        ],
                        slots: &slots[..kept.len()],
                        camera: SceneCamera::Main,
                        terrain: terrain_instance,
                    };
                    let planes = self.screen.reflective_planes().filter(|_| reflective);
                    if pass == FramePass::Opaque {
                        encoded_draw_calls = self.encode_scene(&mut encoder, view, layers, planes);
                    } else if let Some(planes) = self.geometry.as_ref().and_then(|g| g.planes()) {
                        let inputs = crate::screen_space::ReflectionInputs {
                            planes,
                            color,
                            ibl: &self.ibl,
                        };
                        let device = self.context.device();
                        self.screen
                            .encode_reflections(device, &mut encoder, &inputs);
                        if layers {
                            self.encode_layers(&mut encoder, color, depth);
                        }
                    }
                    // Blended surfaces cover the finished opaque image.
                    if pass == FramePass::Opaque && planes.is_some() {
                        continue;
                    }
                    // Every intermediate and offscreen target is sampleable; a presented frame
                    // only where the surface allows it.
                    let sampleable = surface_texture.is_none()
                        || scene_view.is_some()
                        || self.objective.is_some()
                        || self.surface.as_ref().is_some_and(|s| s.is_sampleable());
                    if let Some(imported) = self.imported.as_mut().filter(|i| i.has_transparent()) {
                        encoded_draw_calls += imported.encode_transparent(
                            &self.context,
                            &mut encoder,
                            [color, depth],
                            sampleable.then_some(color),
                            extent,
                            &self.maps.imported_entries(&self.cascades),
                        );
                    }
                }
                FramePass::TemporalResolve => {
                    let depth = jittered
                        .as_ref()
                        .filter(|_| scaled)
                        .map_or(&depth_view, |j| &j.1);
                    if let Some(mask) = self.temporal.as_ref().and_then(|t| t.reactive()) {
                        self.encode_reactive(&mut encoder, mask, depth, layers);
                    }
                    let planes = self
                        .geometry
                        .as_ref()
                        .and_then(crate::geometry::Geometry::planes);
                    if let (Some(temporal), Some(planes), Some(output)) =
                        (&mut self.temporal, planes, scene_view.as_ref())
                    {
                        temporal.record(
                            self.context.device(),
                            self.context.queue(),
                            &mut encoder,
                            planes,
                            output,
                        )?;
                    }
                }
                FramePass::Lens => {
                    if let Some(develop) = &mut self.develop {
                        let output = self.objective.as_ref().map_or(&view, |o| &o.eye);
                        develop.record(self.context.queue(), &mut encoder, output)?;
                    }
                    if let Some(o) = &self.objective {
                        o.develop(&mut encoder, &view);
                    }
                }
                // Keep diagnostics sharp and out of the optical neighbourhood.
                FramePass::Annotations => {
                    if let Some(layer) = &self.overlay {
                        annotate(&mut encoder, &view, &depth_view, layer, scaled);
                    }
                }
            }
        }
        if std::mem::take(&mut self.capture_requested) {
            let capture = self
                .context
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Studio viewport capture"),
                    size: texture.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
            encoder.copy_texture_to_texture(
                texture.as_image_copy(),
                capture.as_image_copy(),
                capture.size(),
            );
            self.captured_color = Some(capture);
        }
        self.plan = Some(plan);
        let submission = self.context.queue().submit(Some(encoder.finish()));
        if let Err(error) = scope.check() {
            self.cached.clear();
            self.has_frame = false;
            return Err(error);
        }
        // Offscreen frames wait, so that they settle after the same number of
        // refreshes everywhere; presented frames never block on the grid.
        let offscreen = surface_texture.is_none();
        if let Some(active) = &mut self.probes.active {
            active.collect(self.context.device(), submission, &probe_batch, offscreen)?;
        }
        if let Some(texture) = surface_texture {
            self.context.queue().present(texture);
            if status == Some(SurfaceFrameStatus::Suboptimal) {
                if let Some(surface) = &self.surface {
                    let scope = GpuScopes::new(self.context.device());
                    surface.reconfigure(self.context.device());
                    if let Err(error) = scope.check() {
                        self.has_frame = false;
                        return Err(error);
                    }
                }
            }
        }
        if let Some(geometry) = &mut self.geometry {
            geometry.history = Some(unjittered);
            geometry.past = Some(self.weather.map_or([0.0; 2], |w| [w.seconds, w.wind]));
        }
        self.has_frame = true;
        Ok(MeshFrameReport {
            submitted: true,
            surface_status: status,
            draw_calls: draws.len(),
            culled_draw_calls,
            encoded_draw_calls,
            triangles: kept.iter().map(|draw| draw.mesh.indices().len() / 3).sum(),
            uploaded_meshes: uploaded,
            resident_geometry_bytes: bytes,
        })
    }

    /// Clears the temporal reactivity mask and draws into it the coverage of
    /// what the geometry prepass cannot describe: particles, discharge arcs
    /// and transparent imported surfaces, tested against the main depth.
    fn encode_reactive(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mask: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        layers: bool,
    ) {
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Temporal reactivity"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if layers {
                if let Some(arcs) = &self.arcs {
                    arcs.draw_reactive(&mut pass);
                }
                if let Some(particles) = &self.particles {
                    particles.draw_reactive(&mut pass);
                }
            }
        }
        if let Some(imported) = self.imported.as_ref().filter(|i| i.has_transparent()) {
            imported.encode_reactive(encoder, mask, depth);
        }
    }

    /// Captures and integrates a batch of irradiance probes. `bounds` holds
    /// the world bounds of every instance in `slots`.
    fn encode_probes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        batch: &crate::gi::Batch,
        slots: &[usize],
        bounds: &[crate::Aabb],
        (extras, extra_bounds): (&ExtraCasters, &[crate::Aabb]),
    ) -> Result<(), MeshError> {
        let Some(grid) = &self.probes.active else {
            return Ok(());
        };
        let camera = wgpu::BindGroupEntry {
            binding: 0,
            resource: self.frame_uniforms.as_entire_binding(),
        };
        let mut frame = vec![camera.clone()];
        frame.extend(self.clusters.frame_entries());
        frame.extend(self.media.frame_entries());
        let mut integration = vec![camera];
        integration.extend(self.media.frame_entries());
        let inputs = crate::gi::gpu::CaptureInputs {
            frame: &frame,
            integration: &integration,
            maps: &self.maps.capture_entries(&self.cascades),
            sky: &self.maps.sky_entries(),
            instances: &self.instances,
        };
        let mut failure = None;
        grid.encode(
            self.context.device(),
            encoder,
            &self.probes.storage,
            &inputs,
            batch,
            |pass, view, reach| {
                let frustum = match crate::Frustum::from_view_projection(view) {
                    Ok(frustum) => frustum,
                    Err(error) => {
                        failure = Some(error);
                        return;
                    }
                };
                // The probe may stand anywhere within `reach` of its lattice
                // point: widen the bounds instead of moving the frustum.
                let reached = |b: &crate::Aabb| {
                    frustum.intersects_aabb(crate::Aabb {
                        min: std::array::from_fn(|c| b.min[c] - reach[c]),
                        max: std::array::from_fn(|c| b.max[c] + reach[c]),
                    })
                };
                let seen = |i: usize| reached(&bounds[i]);
                let mut start = 0;
                while start < slots.len() {
                    if !seen(start) {
                        start += 1;
                        continue;
                    }
                    let mut end = start + 1;
                    while end < slots.len() && slots[end] == slots[start] && seen(end) {
                        end += 1;
                    }
                    let mesh = &self.cached[slots[start]];
                    pass.set_vertex_buffer(0, mesh.vertex.slice(..));
                    pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(
                        0..mesh.source.indices().len() as u32,
                        0,
                        start as u32..end as u32,
                    );
                    start = end;
                }
                if let (Some(heightmap), Some(instance)) = (&self.heightmap, extras.terrain) {
                    heightmap.draw_seen(pass, instance, reached);
                }
                for (i, bounds) in extra_bounds.iter().enumerate() {
                    if reached(bounds) {
                        self.draw_stand_in(pass, extras, i);
                    }
                }
            },
        );
        failure.map_or(Ok(()), Err)
    }

    /// Draws heightmap terrain, if any, with the pipeline bound in `pass`.
    fn draw_terrain(&self, pass: &mut wgpu::RenderPass<'_>, instance: Option<u32>) -> usize {
        match (self.heightmap.as_ref(), instance) {
            (Some(heightmap), Some(instance)) => heightmap.draw(pass, instance),
            _ => 0,
        }
    }

    /// Draws the stand-in of one imported surface with the pipeline bound in `pass`.
    fn draw_stand_in(&self, pass: &mut wgpu::RenderPass<'_>, extras: &ExtraCasters, i: usize) {
        let mesh = &self.cached[extras.slots[i]];
        let instance = extras.first + i as u32;
        pass.set_vertex_buffer(0, mesh.vertex.slice(..));
        pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(
            0..mesh.source.indices().len() as u32,
            0,
            instance..instance + 1,
        );
    }

    /// Draws terrain and imported stand-ins into a light pass.
    fn draw_extras(&self, pass: &mut wgpu::RenderPass<'_>, extras: &ExtraCasters) {
        self.draw_terrain(pass, extras.terrain);
        for i in 0..extras.slots.len() {
            self.draw_stand_in(pass, extras, i);
        }
    }

    fn encode_sun(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        slots: &[usize],
        extras: &ExtraCasters,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Directional shadow map"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.maps.flux,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.maps.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.sun_pipeline);
        pass.set_bind_group(0, &self.sun_bind, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        visit_consecutive_batches(slots, |slot, instances| {
            let mesh = &self.cached[slot];
            pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.source.indices().len() as u32, 0, instances);
        });
        self.draw_extras(&mut pass, extras);
    }

    /// Encodes one forward-shaded camera view and returns its mesh draw calls.
    /// `layers` enables lightning arcs and weather particles for this frame.
    /// `reflective` adds the planes read by the screen reflection pass.
    fn encode_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: SceneView<'_>,
        layers: bool,
        reflective: Option<[&wgpu::TextureView; 3]>,
    ) -> usize {
        let attachment = |view, clear| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut attachments = vec![attachment(view.color, self.clear)];
        for plane in reflective.into_iter().flatten() {
            attachments.push(attachment(plane, wgpu::Color::TRANSPARENT));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(view.label),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: view.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let reflective = reflective.is_some();
        pass.set_pipeline(match &self.reflective_pipeline {
            Some(pipeline) if reflective => pipeline,
            _ => &self.pipeline,
        });
        pass.set_bind_group(0, view.uniforms, &[]);
        pass.set_bind_group(2, view.groups[0], &[]);
        pass.set_bind_group(3, view.groups[1], &[]);
        pass.set_bind_group(1, &self.maps.group, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let calls = visit_consecutive_batches(view.slots, |slot, instances| {
            let mesh = &self.cached[slot];
            pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.source.indices().len() as u32, 0, instances);
        });
        let main = view.camera == SceneCamera::Main;
        // Terrain uses the regular pipeline state, which the imported draws replace.
        let mut calls = calls + self.draw_terrain(&mut pass, view.terrain);
        if let Some(imported) = self.imported.as_ref().filter(|i| main && !i.is_empty()) {
            calls += imported.draw_forward(&mut pass, reflective);
        }
        // With reflection planes these layers follow the reflection pass.
        if reflective {
            return calls;
        }
        if let Some(arcs) = self
            .arcs
            .as_ref()
            .filter(|_| view.camera != SceneCamera::Submerged && layers)
        {
            arcs.draw(&mut pass, !main);
        }
        if main {
            if let Some(layer) = self.particles.as_ref().filter(|_| layers) {
                layer.draw(&mut pass)
            }
            if let (None, None, Some(layer)) = (&self.objective, &self.develop, &self.overlay) {
                layer.draw(&mut pass);
            }
        }
        calls
    }

    /// Draws lightning arcs and weather particles over a finished main view.
    fn encode_layers(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        if self.arcs.is_none() && self.particles.is_none() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ExtremEngine layers over reflections"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(arcs) = &self.arcs {
            arcs.draw(&mut pass, false);
        }
        if let Some(layer) = &self.particles {
            layer.draw(&mut pass);
        }
    }

    /// Arms a bounded, single-frame copy before the surface frame is presented.
    pub fn request_viewport_capture(&mut self) -> Result<(), MeshError> {
        self.captured_color = None;
        self.capture_requested = false;
        if self.width == 0
            || self.height == 0
            || self.width > 4096
            || self.height > 4096
            || self.surface.as_ref().is_some_and(|s| !s.is_copyable())
            || !matches!(
                self.format,
                wgpu::TextureFormat::Rgba8Unorm
                    | wgpu::TextureFormat::Rgba8UnormSrgb
                    | wgpu::TextureFormat::Bgra8Unorm
                    | wgpu::TextureFormat::Bgra8UnormSrgb
            )
        {
            return Err(MeshError::ReadbackUnavailable);
        }
        self.capture_requested = true;
        Ok(())
    }

    /// Takes the requested frame, returning top-to-bottom RGBA8 pixels.
    pub fn take_viewport_capture(&mut self) -> Result<Vec<u8>, MeshError> {
        self.capture_requested = false;
        let texture = self
            .captured_color
            .take()
            .ok_or(MeshError::ReadbackUnavailable)?;
        if !self.has_frame || texture.width() != self.width || texture.height() != self.height {
            return Err(MeshError::ReadbackUnavailable);
        }
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize * 4);
        self.read_rows(&texture, wgpu::TextureAspect::All, |row| {
            pixels.extend_from_slice(row)
        })?;
        if matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        Ok(pixels)
    }

    /// Reads the last submitted offscreen RGBA8 image with padded GPU rows removed.
    pub fn read_rgba(&self) -> Result<Vec<u8>, MeshError> {
        let texture = self.offscreen_frame()?;
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize * 4);
        self.read_rows(texture, wgpu::TextureAspect::All, |row| {
            pixels.extend_from_slice(row);
        })?;
        Ok(pixels)
    }

    /// Reads the last submitted offscreen main view in top-to-bottom row order.
    /// Each value is projected depth in [0, 1], with 1 for untouched pixels.
    /// This is the depth attachment before lens processing, not a metric distance.
    /// Reading does not draw, present or advance the simulation.
    ///
    /// While the temporal resolve shades below the output extent there is no
    /// output depth and this returns `MeshError::ReadbackUnavailable`.
    pub fn read_depth(&self) -> Result<Vec<f32>, MeshError> {
        self.offscreen_frame()?;
        if self.render_extent() != (self.width, self.height) {
            return Err(MeshError::ReadbackUnavailable);
        }
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize);
        self.read_rows(&self.depth, wgpu::TextureAspect::DepthOnly, |row| {
            for p in row.chunks_exact(4) {
                pixels.push(f32::from_le_bytes([p[0], p[1], p[2], p[3]]));
            }
        })?;
        Ok(pixels)
    }

    /// Reads one plane of the last submitted geometry prepass in top-to-bottom
    /// row order, as `f32` values (see [`crate::GeometryPlane`] for channel
    /// counts). Base colour is returned in `[0, 1]`. Works for surface and
    /// offscreen renderers alike; fails without a submitted prepass.
    pub fn read_geometry(&self, plane: crate::GeometryPlane) -> Result<Vec<f32>, MeshError> {
        let planes = self
            .geometry
            .as_ref()
            .and_then(crate::geometry::Geometry::planes)
            .filter(|p| self.has_frame && p.extent == self.render_extent())
            .ok_or(MeshError::ReadbackUnavailable)?;
        let texture = planes.texture(plane);
        let mut values = Vec::new();
        let format = plane.format();
        let aspect = if format == DEPTH_FORMAT {
            wgpu::TextureAspect::DepthOnly
        } else {
            wgpu::TextureAspect::All
        };
        let texel = format.block_copy_size(Some(aspect)).unwrap_or(4);
        self.read_texels(texture, aspect, texel, |row| match plane {
            crate::GeometryPlane::Depth => values.extend(
                row.chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ),
            crate::GeometryPlane::Albedo => {
                values.extend(row.iter().map(|&b| f32::from(b) / 255.0));
            }
            crate::GeometryPlane::Normal | crate::GeometryPlane::Motion => values.extend(
                row.chunks_exact(2)
                    .map(|b| crate::geometry::half_to_f32(u16::from_le_bytes([b[0], b[1]]))),
            ),
        })?;
        Ok(values)
    }

    fn offscreen_frame(&self) -> Result<&wgpu::Texture, MeshError> {
        if !self.has_frame || self.width == 0 || self.height == 0 {
            return Err(MeshError::ReadbackUnavailable);
        }
        self.color.as_ref().ok_or(MeshError::ReadbackUnavailable)
    }

    // Colour and depth planes have exactly four bytes per texel.
    fn read_rows(
        &self,
        texture: &wgpu::Texture,
        aspect: wgpu::TextureAspect,
        consume: impl FnMut(&[u8]),
    ) -> Result<(), MeshError> {
        self.read_texels(texture, aspect, 4, consume)
    }

    /// Transmittance texels of the cloud shadow map.
    #[cfg(test)]
    pub(crate) fn cloud_shadow_map(&self) -> Result<Vec<f32>, MeshError> {
        let mut values = Vec::new();
        self.read_texels(
            self.media.shadow_texture(),
            wgpu::TextureAspect::All,
            8,
            |row| {
                values.extend(
                    row.chunks_exact(8)
                        .map(|t| crate::geometry::half_to_f32(u16::from_le_bytes([t[0], t[1]]))),
                );
            },
        )?;
        Ok(values)
    }

    fn read_texels(
        &self,
        texture: &wgpu::Texture,
        aspect: wgpu::TextureAspect,
        texel: u32,
        mut consume: impl FnMut(&[u8]),
    ) -> Result<(), MeshError> {
        let (width, height) = (texture.width(), texture.height());
        let row = width.checked_mul(texel).ok_or(MeshError::Capacity)?;
        let padded = row.div_ceil(256) * 256;
        let device = self.context.device();
        let scope = GpuScopes::new(device);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine mesh readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ExtremEngine mesh readback copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                aspect,
                ..texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.context.queue().submit(Some(encoder.finish()));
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
                timeout: Some(READBACK_TIMEOUT),
            })
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        receiver
            .recv_timeout(READBACK_TIMEOUT)
            .map_err(|error| MeshError::Gpu(error.to_string()))?
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| MeshError::Gpu(error.to_string()))?;
        for bytes in mapped.chunks_exact(padded as usize) {
            consume(&bytes[..row as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SceneCamera {
    Reflection,
    Submerged,
    Main,
}

/// Targets and bindings of one forward-shaded camera view.
/// Casters drawn after the regular instances by the shadow and probe passes.
struct ExtraCasters {
    terrain: Option<u32>,
    /// Instance of the first imported stand-in; the others follow.
    first: u32,
    slots: Vec<usize>,
}

/// Slot of a mesh in the resident list, uploading it on first use.
fn resident_slot(
    cached: &mut Vec<UploadedMesh>,
    skins: &[(Arc<MeshData>, crate::skinned_mesh::SkinSource)],
    context: &GpuContext,
    mesh: &Arc<MeshData>,
    uploaded: &mut usize,
) -> usize {
    if let Some(slot) = cached.iter().position(|e| Arc::ptr_eq(&e.source, mesh)) {
        return slot;
    }
    let skinned = skins.iter().any(|(m, _)| Arc::ptr_eq(m, mesh));
    cached.push(upload(
        context.device(),
        context.queue(),
        Arc::clone(mesh),
        skinned,
    ));
    *uploaded += 1;
    cached.len() - 1
}

struct SceneView<'a> {
    label: &'static str,
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    uniforms: &'a wgpu::BindGroup,
    /// Reflection (group 2) and pool bed (group 3) inputs.
    groups: [&'a wgpu::BindGroup; 2],
    slots: &'a [usize],
    camera: SceneCamera,
    /// Instance index of heightmap terrain drawn after the regular meshes.
    terrain: Option<u32>,
}

/// Visits maximal consecutive runs with the same uploaded mesh slot.
///
/// This deliberately does not reorder slots: opaque equal-depth behavior remains identical to
/// the caller's entity order, while adjacent instances of one geometry can share one GPU draw.
fn visit_consecutive_batches<T: Copy + PartialEq>(
    slots: &[T],
    mut visit: impl FnMut(T, Range<u32>),
) -> usize {
    let mut start = 0usize;
    let mut batches = 0usize;
    while start < slots.len() {
        let slot = slots[start];
        let mut end = start + 1;
        while end < slots.len() && slots[end] == slot {
            end += 1;
        }
        visit(slot, start as u32..end as u32);
        batches += 1;
        start = end;
    }
    batches
}

/// Vertex and instance layouts of [`MeshData`] draws.
fn mesh_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    const VERTICES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x3
    ];
    const INSTANCES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
        6 => Float32x4, 7 => Float32x4, 8 => Float32x4
    ];
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: 36,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTICES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: INSTANCE_STRIDE as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCES,
        }),
    ]
}

/// Opaque mesh pipeline over the shared forward layout.
fn forward_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    entry: &str,
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &mesh_buffers(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Draws the overlay over a finished display image, sharing the scene depth.
fn annotate(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    layer: &crate::overlay::Overlay,
    unoccluded: bool,
) {
    let keep = wgpu::Operations {
        load: wgpu::LoadOp::Load,
        store: wgpu::StoreOp::Store,
    };
    // A main view shaded below the output extent leaves no output depth.
    let depth_load = if unoccluded {
        wgpu::LoadOp::Clear(1.0)
    } else {
        wgpu::LoadOp::Load
    };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Studio capture annotations"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: keep,
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: depth_load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    layer.draw(&mut pass);
}

fn target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    readable: bool,
) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if readable {
        usage |= wgpu::TextureUsages::COPY_SRC;
    }
    // Intermediate colour is sampled by the lens, readable colour by the transparent pass
    // capture, and depth may be copied out.
    usage |= wgpu::TextureUsages::TEXTURE_BINDING;
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ExtremEngine bounded mesh target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: Arc<MeshData>,
    skinned: bool,
) -> UploadedMesh {
    let mut vertices = Vec::with_capacity(source.vertices().len() * 36);
    for (vertex, normal) in source.vertices().iter().zip(source.normals()) {
        for value in vertex.position.iter().chain(&vertex.color).chain(normal) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::with_capacity(source.indices().len() * 4);
    for index in source.indices() {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    // A skinned mesh's positions and normals are rewritten on the GPU.
    let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
    let usage = if skinned {
        usage | wgpu::BufferUsages::STORAGE
    } else {
        usage
    };
    let vertex = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ExtremEngine lit mesh vertices"),
        size: vertices.len() as u64,
        usage,
        mapped_at_creation: false,
    });
    let previous = skinned.then(|| {
        let previous = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ExtremEngine skinned mesh previous vertices"),
            size: vertices.len() as u64,
            usage,
            mapped_at_creation: false,
        });
        queue.write_buffer(&previous, 0, &vertices);
        previous
    });
    let index = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ExtremEngine mesh indices"),
        size: indices.len() as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&vertex, 0, &vertices);
    queue.write_buffer(&index, 0, &indices);
    UploadedMesh {
        source,
        vertex,
        index,
        previous,
    }
}

#[cfg(test)]
mod tests {
    use super::visit_consecutive_batches;

    #[test]
    fn shift_is_in_ndc_for_every_depth() {
        let vp = [
            3., 1., 2., -1., 0., 1., 0., 0., 0., 0., 2., 0.5, 1., 0., 1., 4.,
        ];
        let shifted = super::shifted(vp, [0.125, -0.25]);
        for (src, dst) in vp.chunks_exact(4).zip(shifted.chunks_exact(4)) {
            assert_eq!(dst[0] - src[0], src[3] * 0.125);
            assert_eq!(dst[1] - src[1], -src[3] * 0.25);
            assert_eq!(dst[2..], src[2..]);
        }
        assert_eq!(super::shifted(vp, [0., 0.]), vp);
    }

    fn collect(slots: &[usize]) -> (usize, Vec<(usize, std::ops::Range<u32>)>) {
        let mut batches = Vec::new();
        let count = visit_consecutive_batches(slots, |slot, range| batches.push((slot, range)));
        (count, batches)
    }

    #[test]
    fn empty_input_encodes_no_draws() {
        assert_eq!(collect(&[]), (0, Vec::new()));
    }

    #[test]
    fn repeated_geometry_collapses_to_one_instanced_draw() {
        assert_eq!(collect(&[4, 4, 4]), (1, vec![(4, 0..3)]));
    }

    #[test]
    fn separated_geometry_is_never_reordered_for_batching() {
        assert_eq!(
            collect(&[0, 1, 0, 0, 1]),
            (4, vec![(0, 0..1), (1, 1..2), (0, 2..4), (1, 4..5)])
        );
    }

    #[test]
    fn maximal_consecutive_runs_keep_original_instance_ranges() {
        assert_eq!(
            collect(&[2, 2, 1, 1, 1, 2]),
            (3, vec![(2, 0..2), (1, 2..5), (2, 5..6)])
        );
    }
}

#[cfg(test)]
mod viewport_capture_tests {
    use super::*;

    #[test]
    fn viewport_capture_is_exact_one_shot_at_non_aligned_width() {
        let mut renderer = match MeshRenderer::headless(17, 9) {
            Ok(renderer) => renderer,
            Err(error) => {
                assert!(
                    std::env::var_os("EXTREM_REQUIRE_VIEWPORT_ADAPTER").is_none(),
                    "{error}"
                );
                eprintln!("No GPU adapter for viewport capture: {error}");
                return;
            }
        };
        assert!(renderer.take_viewport_capture().is_err());
        renderer.set_background([0.75, 0.125, 0.25]).unwrap();
        renderer.request_viewport_capture().unwrap();
        assert!(renderer.render(None, &[]).unwrap().submitted);
        let reference = renderer.read_rgba().unwrap();
        assert_eq!(reference.len(), 17 * 9 * 4);
        assert!(reference[0] > reference[2] && reference[2] > reference[1]);
        assert_eq!(renderer.take_viewport_capture().unwrap(), reference);
        assert!(renderer.take_viewport_capture().is_err());
        renderer.resize(0, 0).unwrap();
        assert!(renderer.request_viewport_capture().is_err());
    }
}
