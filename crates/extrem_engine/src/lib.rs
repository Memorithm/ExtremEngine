#[cfg(feature = "elastic-quality")]
mod adaptive_quality;
#[cfg(feature = "elastic-quality")]
pub use adaptive_quality::{
    AdaptiveFixedStepController, AdaptiveQualityConfig, AdaptiveQualityConfigError,
    AdaptiveQualityDecision, AdaptiveQualityOutcome, FixedStepBudgetActuator, FrameTimeObservation,
};

mod quality_loop;
pub use quality_loop::QualityLoop;
mod extraction;
pub use extraction::{RenderExtractionStats, RenderExtractor, extract_transforms, select_camera};
pub mod animated_object;
mod game;
pub mod get_up;
pub mod navigation;
pub mod npc;
pub mod npc_physics;
pub mod ragdoll_rig;
pub mod skinned_character;
pub mod voxel_material;
pub mod voxel_physics;
pub mod voxel_render;
pub use extrem_nav as nav;
pub use extrem_voxel as voxel;
pub use game::{GameWindow, run_mesh_game};
mod terrain;
mod terrain_heightmap;
mod terrain_physics;
pub use extrem_terrain as terrain_data;
pub use terrain::{
    InstanceRenderStats, InstanceRenderer, TerrainInstanceTag, TerrainPatchTag, TerrainRenderError,
    TerrainRenderStats, TerrainRenderer,
};
pub use terrain_heightmap::{TerrainHeightmap, TerrainHeightmapStats};
pub use terrain_physics::{TerrainColliderError, TerrainColliderStats, TerrainColliders};
mod mesh;
pub use mesh::{
    DirectionalLight, ImportedMeshProxy, MeshData, MeshError, MeshExtractionStats, MeshExtractor,
    MeshFrameReport, MeshInstance, MeshVertex, WgpuMeshRenderer,
};

use extrem_app::{App, MinimalPlugins, UpdateReport};
use extrem_ecs::World;
use extrem_render::{
    FrameInfo, FrameStats, NullRenderer, RenderBackend, RenderCommand, RenderGraph,
    RenderPlanPreparation,
};
pub use extrem_render::{RenderGraphError, RenderPlanPreparationStats};

pub use extrem_animation as animation;
pub use extrem_app::{Stage, Time, frame, lod, quality};
pub use extrem_assets::geometry_codec::{
    GeometryCodec, GeometryDecodeError, GeometryDecoder, decode_with,
};
pub use extrem_assets::{AssetError, AssetId, AssetKey, AssetPathError, Assets, Handle};
pub use extrem_audio::{AudioBackend, AudioCommand, NullAudioBackend};
pub use extrem_ecs::{Entity, WorldError};
pub use extrem_editor::{EditorCommand, EditorError, EditorState, InspectorSnapshot};
pub use extrem_gpu::{GpuContext, GpuError, SurfaceFrameStatus, SurfaceTarget, WgpuPresenter};
pub use extrem_input::{ButtonInput, Input, KeyCode, MouseButton, MouseState};
pub use extrem_physics::{
    BodyType, BoxCollider, Gravity, PhysicsError, PhysicsPlugin, PhysicsStats, RigidBody,
};
pub use extrem_scene::{
    Camera, CameraPriority, Children, GlobalTransform, Name, Parent, Projection, Scene,
    SceneDocument, SceneFormatError, SceneInstantiationError, SceneLoadLimits, SceneNode,
    TransformPropagationStats, TransformPropagator, Velocity, Visibility,
    is_hierarchically_visible,
};
pub use extrem_web as web;
pub use extrem_web::{
    WebProbeError, WebRuntimeCapabilities, probe_web_runtime as web_capabilities,
};
pub use extrem_window::{WindowConfig, WindowError, WindowHost};

/// Adapter from the low-level WGPU presenter to ExtremEngine's backend contract.
///
/// This legacy path draws a built-in validation triangle. Use WgpuMeshRenderer and
/// Engine::with_mesh_renderer for actual world geometry.
pub struct WgpuRenderer {
    presenter: WgpuPresenter,
    submitted_commands: usize,
    last_stats: FrameStats,
    last_surface_status: Option<SurfaceFrameStatus>,
}

impl WgpuRenderer {
    pub fn new(presenter: WgpuPresenter) -> Self {
        Self {
            presenter,
            submitted_commands: 0,
            last_stats: FrameStats::default(),
            last_surface_status: None,
        }
    }

    pub fn presenter(&self) -> &WgpuPresenter {
        &self.presenter
    }

    pub fn presenter_mut(&mut self) -> &mut WgpuPresenter {
        &mut self.presenter
    }

    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        self.presenter.resize(width, height)
    }

    /// Resizes the surface to the DRS-scaled internal extent.
    pub fn resize_to_scale(&mut self, width: u32, height: u32, scale: f32) -> bool {
        match quality::scaled_extent(width, height, scale) {
            Some((width, height)) => self.resize(width, height),
            None => false,
        }
    }

    pub fn last_surface_status(&self) -> Option<SurfaceFrameStatus> {
        self.last_surface_status
    }
}

impl RenderBackend for WgpuRenderer {
    fn begin_frame(&mut self, _info: FrameInfo) {
        self.submitted_commands = 0;
    }

    fn submit(&mut self, _command: RenderCommand) {
        self.submitted_commands = self.submitted_commands.saturating_add(1);
    }

    fn end_frame(&mut self) -> FrameStats {
        self.last_surface_status = Some(self.presenter.render_validation_frame());
        self.last_stats = FrameStats {
            submitted_commands: self.submitted_commands,
            drawn_pixels: 0,
        };
        self.last_stats
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineConfig {
    pub target_delta_seconds: f32,
    pub fixed_delta_seconds: f32,
    pub max_fixed_steps_per_frame: u32,
    pub viewport_aspect: f32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            target_delta_seconds: 1.0 / 60.0,
            fixed_delta_seconds: 1.0 / 60.0,
            max_fixed_steps_per_frame: 8,
            viewport_aspect: 16.0 / 9.0,
        }
    }
}

/// The engine owns the application lifecycle, persistent render graph and a replaceable renderer.
pub struct Engine<R: RenderBackend = NullRenderer> {
    app: App,
    renderer: R,
    config: EngineConfig,
    render_graph: RenderGraph,
    last_frame_stats: FrameStats,
    render_plan: RenderPlanPreparation,
    last_plan_preparation_stats: RenderPlanPreparationStats,
    extractor: RenderExtractor,
    last_extraction_stats: RenderExtractionStats,
    quality: QualityLoop,
    include_hidden_transforms: bool,
    backend_extractor: Option<fn(&World, &mut R)>,
}

impl Engine<NullRenderer> {
    pub fn new() -> Self {
        Self::with_renderer(NullRenderer::default(), EngineConfig::default())
    }
}

impl Default for Engine<NullRenderer> {
    fn default() -> Self {
        Self::new()
    }
}

fn default_render_graph() -> RenderGraph {
    let mut graph = RenderGraph::new();
    let clear = graph.add_pass("clear");
    let main = graph.add_pass("main");
    let ui = graph.add_pass("ui");
    graph
        .add_dependency(main, clear)
        .expect("default graph pass IDs are valid");
    graph
        .add_dependency(ui, main)
        .expect("default graph pass IDs are valid");
    graph
}

impl<R: RenderBackend> Engine<R> {
    pub fn with_renderer(renderer: R, config: EngineConfig) -> Self {
        let mut app = App::new();
        app.add_plugin(MinimalPlugins);
        app.add_plugin(extrem_physics::PhysicsPlugin);
        let mut propagator = TransformPropagator::default();
        app.world_mut()
            .insert_resource(TransformPropagationStats::default());
        app.set_fixed_timestep(config.fixed_delta_seconds)
            .set_max_fixed_steps_per_frame(config.max_fixed_steps_per_frame)
            .add_systems(extrem_app::Stage::PostUpdate, move |world, _| {
                let report = propagator.propagate(world);
                if let Some(stats) = world.get_resource_mut::<TransformPropagationStats>() {
                    *stats = report;
                } else {
                    // App permits replacing its World. Recreate diagnostics, not cached transforms.
                    world.insert_resource(report);
                }
            });
        app.world_mut().insert_resource(Input::default());

        Self {
            app,
            renderer,
            config,
            render_graph: default_render_graph(),
            last_frame_stats: FrameStats::default(),
            render_plan: RenderPlanPreparation::default(),
            last_plan_preparation_stats: RenderPlanPreparationStats::default(),
            extractor: RenderExtractor::default(),
            last_extraction_stats: RenderExtractionStats::default(),
            quality: QualityLoop::from_target_delta(config.target_delta_seconds),
            backend_extractor: None,
            include_hidden_transforms: false,
        }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    pub fn world(&self) -> &World {
        self.app.world()
    }

    pub fn world_mut(&mut self) -> &mut World {
        self.app.world_mut()
    }

    pub fn renderer(&self) -> &R {
        &self.renderer
    }

    pub fn renderer_mut(&mut self) -> &mut R {
        &mut self.renderer
    }

    pub fn config(&self) -> EngineConfig {
        self.config
    }

    /// Current cap on fixed simulation steps executed during one rendered frame.
    pub fn max_fixed_steps_per_frame(&self) -> u32 {
        self.app.max_fixed_steps_per_frame()
    }

    /// Updates the fixed-step cap while keeping the public engine configuration synchronized.
    /// Values below one are clamped to one, matching the application scheduler contract.
    pub fn set_max_fixed_steps_per_frame(&mut self, max_steps: u32) {
        let max_steps = max_steps.max(1);
        self.app.set_max_fixed_steps_per_frame(max_steps);
        self.config.max_fixed_steps_per_frame = max_steps;
    }

    /// Updates camera aspect only for finite positive values, preserving it on error.
    pub fn set_viewport_aspect(&mut self, aspect: f32) -> bool {
        if !aspect.is_finite() || aspect <= 0.0 {
            return false;
        }
        self.config.viewport_aspect = aspect;
        true
    }

    /// Installs a read-only world extraction hook, called after begin_frame and App
    /// stages, before camera/translation submission. Replaces any previous hook.
    /// The hook is never invoked on a rejected render graph. It must expose its own
    /// backend failures; user hook panics are not intercepted by Engine.
    pub fn set_backend_extractor(&mut self, extract: fn(&World, &mut R)) {
        self.backend_extractor = Some(extract);
    }

    pub fn render_graph(&self) -> &RenderGraph {
        &self.render_graph
    }

    pub fn render_graph_mut(&mut self) -> &mut RenderGraph {
        &mut self.render_graph
    }

    /// Include hidden entities in diagnostic transform commands, for tools
    /// that inspect the complete world. Mesh visibility is unaffected.
    pub fn set_include_hidden_transforms(&mut self, include: bool) {
        self.include_hidden_transforms = include;
    }

    pub fn quality(&self) -> QualityLoop {
        self.quality
    }

    pub fn resolution_scale(&self) -> f32 {
        self.quality.scale()
    }

    pub fn scaled_extent(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        self.quality.scaled_extent(width, height)
    }

    /// Copies the current native input snapshot into the ECS before a frame update.
    pub fn set_input_snapshot(&mut self, input: &Input) {
        self.world_mut().insert_resource(input.clone());
    }

    /// Validates the graph, then advances simulation and renders one frame.
    ///
    /// # Errors
    /// Returns a graph compilation error before running any application system or
    /// backend callback. On this error, time, world, input transitions, extraction
    /// scratch and all last-successful-frame diagnostics are unchanged. Fix the
    /// graph and retry; the rejected delta was not added to simulation time.
    /// System/backend panics and allocation failure are not intercepted or rolled back.
    ///
    /// # Examples
    /// ```
    /// use extrem_engine::{Engine, RenderGraphError};
    /// let mut engine = Engine::new();
    /// let bad = engine.render_graph_mut().add_pass("bad");
    /// engine.render_graph_mut().add_dependency(bad, bad)?;
    /// assert_eq!(engine.tick(0.1), Err(RenderGraphError::Cycle(bad)));
    /// assert_eq!(engine.app().time().frame, 0);
    /// engine.render_graph_mut().remove_dependency(bad, bad)?;
    /// assert_eq!(engine.tick(0.1)?.frame, 1);
    /// # Ok::<(), RenderGraphError>(())
    /// ```
    pub fn tick(&mut self, delta_seconds: f32) -> Result<UpdateReport, RenderGraphError> {
        // Always validate the CURRENT graph, even when names from a previous frame exist.
        let preparation = self.render_plan.prepare(&mut self.render_graph)?;
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        let report = self.app.update(delta_seconds);
        self.renderer.begin_frame(FrameInfo {
            index: report.frame,
            delta_seconds: report.delta_seconds,
        });
        if let Some(extract) = self.backend_extractor {
            extract(self.app.world(), &mut self.renderer);
        }
        self.last_extraction_stats = self.extractor.submit_filtered(
            self.app.world(),
            self.config.viewport_aspect,
            &mut self.renderer,
            !self.include_hidden_transforms,
        );

        self.last_frame_stats = self.renderer.end_frame();
        #[cfg(not(target_arch = "wasm32"))]
        self.quality.observe_cpu(started.elapsed());
        self.last_plan_preparation_stats = preparation;
        if let Some(input) = self.world_mut().get_resource_mut::<Input>() {
            input.end_frame();
        }
        Ok(report)
    }

    /// Runs the requested number of frames, stopping at the first rejected frame.
    ///
    /// # Errors
    /// Propagates the first `tick` error. This is not a transaction over earlier
    /// successful frames. Zero frames is a no-op returning an empty successful list,
    /// even when the graph is invalid; use `RenderGraph::compile` for explicit validation.
    ///
    /// # Examples
    /// ```
    /// use extrem_engine::{Engine, RenderGraphError};
    /// let mut engine = Engine::new();
    /// let reports = engine.run_for(3)?;
    /// assert_eq!(reports.len(), 3);
    /// assert_eq!(reports[2].frame, 3);
    /// # Ok::<(), RenderGraphError>(())
    /// ```
    pub fn run_for(&mut self, frames: usize) -> Result<Vec<UpdateReport>, RenderGraphError> {
        (0..frames)
            .map(|_| self.tick(self.config.target_delta_seconds))
            .collect()
    }

    pub fn last_frame_stats(&self) -> FrameStats {
        self.last_frame_stats
    }

    pub fn last_render_passes(&self) -> &[String] {
        self.render_plan.pass_names()
    }

    /// Work observed during the last successful frame's plan preparation.
    ///
    /// A rejected frame leaves this value unchanged. Copied-name bytes are payload
    /// bytes only; they are not allocator counts, RSS or a zero-allocation claim.
    pub fn last_plan_preparation_stats(&self) -> RenderPlanPreparationStats {
        self.last_plan_preparation_stats
    }

    /// Observations from the last completed extraction, initially empty.
    pub fn last_extraction_stats(&self) -> RenderExtractionStats {
        self.last_extraction_stats
    }

    /// Releases extraction scratch; previous-frame diagnostics remain unchanged.
    ///
    /// Does not release propagation scratch, render-graph cache or backend buffers.
    pub fn release_render_scratch(&mut self) {
        self.extractor.release_memory();
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, Engine, Input, KeyCode, Stage};
    use extrem_math::{Transform, Vec3};
    use extrem_scene::Velocity;

    #[test]
    fn engine_updates_and_extracts_transforms() {
        let mut engine = Engine::new();
        let entity = engine.world_mut().spawn_empty();
        engine
            .world_mut()
            .insert(entity, Transform::default())
            .expect("entity is alive");
        engine
            .world_mut()
            .insert(entity, Velocity(Vec3::new(1.0, 0.0, 0.0)))
            .expect("entity is alive");
        engine.app_mut().add_systems(Stage::Update, |world, time| {
            let entities: Vec<_> = world.iter::<Velocity>().map(|(entity, _)| entity).collect();
            for entity in entities {
                let velocity = world.get::<Velocity>(entity).expect("velocity").0;
                if let Some(transform) = world.get_mut::<Transform>(entity) {
                    transform.translation += velocity * time.delta_seconds;
                }
            }
        });

        engine.run_for(2).expect("valid graph");
        let position = engine
            .world()
            .get::<Transform>(entity)
            .expect("transform")
            .translation;
        assert!((position.x - 2.0 / 60.0).abs() < 0.000_01);
        assert_eq!(engine.last_frame_stats().submitted_commands, 1);
    }

    #[test]
    fn engine_extracts_active_camera_and_closes_input_frame() {
        let mut engine = Engine::new();
        let entity = engine.world_mut().spawn_empty();
        engine
            .world_mut()
            .insert(entity, Transform::default())
            .expect("entity is alive");
        engine
            .world_mut()
            .insert(entity, Camera::default())
            .expect("entity is alive");
        let mut input = Input::default();
        input.keys.press(KeyCode::Space);
        engine.set_input_snapshot(&input);
        engine.app_mut().add_systems(Stage::Update, |world, _| {
            assert!(
                world
                    .get_resource::<Input>()
                    .expect("input resource")
                    .keys
                    .just_pressed(KeyCode::Space)
            );
        });

        engine.tick(1.0 / 60.0).expect("valid graph");
        assert_eq!(engine.last_frame_stats().submitted_commands, 2);
        assert_eq!(engine.last_render_passes(), ["clear", "main", "ui"]);
        assert!(
            !engine
                .world()
                .get_resource::<Input>()
                .expect("input resource")
                .keys
                .just_pressed(KeyCode::Space)
        );
    }

    #[test]
    fn default_render_graph_is_persistent_across_ticks() {
        let mut engine = Engine::new();
        let version = engine.render_graph().version();
        assert!(engine.render_graph().cached_plan().is_none());
        engine.tick(1.0 / 60.0).expect("valid graph");
        assert!(engine.render_graph().cached_plan().is_some());
        engine.tick(1.0 / 60.0).expect("valid graph");
        assert_eq!(engine.render_graph().version(), version);
    }

    #[test]
    fn camera_selection_uses_lowest_entity_as_deterministic_tie_break() {
        let mut engine = Engine::new();
        let first = engine.world_mut().spawn(Transform::IDENTITY);
        let second = engine.world_mut().spawn(Transform::IDENTITY);
        engine
            .world_mut()
            .insert(second, Camera::default())
            .expect("camera");
        engine
            .world_mut()
            .insert(first, Camera::default())
            .expect("camera");
        engine.tick(1.0 / 60.0).expect("valid graph");
        assert!(first < second);
        assert_eq!(engine.last_frame_stats().submitted_commands, 3);
    }
}
