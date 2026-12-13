//! Native runtime shared by interactive products using the world mesh renderer.
use crate::{Engine, WgpuMeshRenderer, WindowConfig, WindowError, WindowHost};
use extrem_gpu::MeshRenderer;
use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

/// Per-frame ECS resource. The runtime owns the extent, the game owns the title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameWindow {
    pub width: u32,
    pub height: u32,
    pub title: String,
}

impl GameWindow {
    pub fn aspect(&self) -> f32 {
        self.width.max(1) as f32 / self.height.max(1) as f32
    }
}

/// Creates the GPU only after a drawable window exists. The builder installs
/// normal ECS systems and can also be called directly with a headless target.
/// Suspended windows do not accumulate simulation time. A failed tick or mesh
/// submission leaves the event loop with the original error.
pub fn run_mesh_game(
    config: WindowConfig,
    build: impl FnOnce(MeshRenderer, f32) -> Result<Engine<WgpuMeshRenderer>, Box<dyn Error>> + 'static,
) -> Result<(), WindowError> {
    let mut build = Some(build);
    let mut engine = None;
    let mut title = config.title.clone();
    let mut previous = None;
    WindowHost::try_run_with_input(config, move |window, input| {
        let size = window.inner_size();
        let (width, height) = (size.width, size.height);
        if width == 0 || height == 0 {
            previous = None;
            return Ok(());
        }
        let aspect = width as f32 / height as f32;
        if let Some(init) = build.take() {
            let gpu = MeshRenderer::for_surface(Arc::clone(window), width, height)?;
            let mut game = init(gpu, aspect)?;
            game.world_mut().insert_resource(GameWindow {
                width,
                height,
                title: title.clone(),
            });
            engine = Some(game);
        }
        let game = engine.as_mut().ok_or("game initialization failed")?;
        game.renderer_mut().gpu_mut().resize(width, height)?;
        game.set_viewport_aspect(aspect);
        game.set_input_snapshot(input);
        let view = game
            .world_mut()
            .get_resource_mut::<GameWindow>()
            .ok_or("missing GameWindow")?;
        view.width = width;
        view.height = height;
        let now = Instant::now();
        let delta = previous
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        game.tick(delta.min(0.1))?;
        game.renderer()
            .last_mesh_result()
            .ok_or("missing mesh frame")?
            .clone()?;
        let view = game
            .world()
            .get_resource::<GameWindow>()
            .ok_or("missing GameWindow")?;
        if title != view.title {
            title.clone_from(&view.title);
            window.set_title(&title);
        }
        Ok(())
    })
}
