//! Relay is an original three-stage freight puzzle on ExtremEngine's native runtime.
mod puzzle;
mod view;

use extrem_engine::{
    Engine, EngineConfig, GameWindow, Input, KeyCode, Stage, WgpuMeshRenderer, WindowConfig,
    run_mesh_game,
};
use extrem_gpu::MeshRenderer;
use extrem_render::RenderBackend;
use puzzle::{LEVELS, Puzzle};
use std::error::Error;
use view::View;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;

fn caption(game: &Puzzle) -> String {
    let action = if game.won() {
        if game.stage + 1 == LEVELS.len() {
            "Livraison terminée ! Espace pour rejouer"
        } else {
            "Quai alimenté ! Espace pour continuer"
        }
    } else {
        "Pousse les batteries sur les +  •  Flèches  •  Retour arrière pour annuler  •  R pour reprendre"
    };
    format!(
        "RELAY   /   {:02}   {}   •   {}/2   •   {} pas   —   {action}",
        game.stage + 1,
        game.level().name,
        game.charged(),
        game.moves
    )
}

fn install<R: RenderBackend>(engine: &mut Engine<R>) -> Result<()> {
    let mut scene = View::new(engine.world_mut())?;
    let mut game = Puzzle::new(0);
    let mut first = true;
    engine
        .app_mut()
        .add_systems(Stage::Update, move |world, time| {
            let changed = game.handle(world.get_resource::<Input>().expect("engine input"));
            let window = world.get_resource_mut::<GameWindow>().expect("game window");
            let aspect = window.aspect();
            if first || changed {
                window.title = caption(&game);
                scene.refresh(world, &game);
            }
            let snap = first || (changed && game.moves == 0);
            let dt = if snap { 0.0 } else { time.delta_seconds };
            scene.animate(world, &game, aspect, dt);
            first = false;
        });
    Ok(())
}

fn build(mut gpu: MeshRenderer, aspect: f32) -> Result<Engine<WgpuMeshRenderer>> {
    gpu.set_background([0.038, 0.058, 0.14])?;
    let mut engine = Engine::with_mesh_renderer(
        WgpuMeshRenderer::new(gpu),
        EngineConfig {
            viewport_aspect: aspect,
            ..EngineConfig::default()
        },
    );
    install(&mut engine)?;
    Ok(engine)
}

fn window() -> GameWindow {
    GameWindow {
        width: WIDTH,
        height: HEIGHT,
        title: "RELAY".into(),
    }
}

fn press<R: RenderBackend>(engine: &mut Engine<R>, key: KeyCode) -> Result<()> {
    let mut input = Input::default();
    input.keys.press(key);
    engine.set_input_snapshot(&input);
    engine.tick(0.1)?;
    engine.set_input_snapshot(&Input::default());
    engine.tick(0.1)?;
    Ok(())
}

fn route(code: &str) -> impl Iterator<Item = KeyCode> + '_ {
    code.bytes().map(|byte| match byte {
        b'U' => KeyCode::ArrowUp,
        b'D' => KeyCode::ArrowDown,
        b'L' => KeyCode::ArrowLeft,
        b'R' => KeyCode::ArrowRight,
        _ => panic!("invalid replay"),
    })
}

const FIRST: &str = "RRRRULURR";

fn qualify(path: &str) -> Result<()> {
    let mut engine = build(MeshRenderer::headless(WIDTH, HEIGHT)?, window().aspect())?;
    engine.world_mut().insert_resource(window());
    engine.tick(0.0)?;
    let gpu = engine.renderer().gpu();
    println!("{}", gpu.adapter_description());
    let report = engine
        .renderer()
        .last_mesh_result()
        .ok_or("no frame")?
        .clone()?;
    assert!(report.submitted && report.encoded_draw_calls == 1);
    let initial = gpu.read_rgba()?;
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in initial.chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(path, ppm)?;
    for key in route(FIRST) {
        press(&mut engine, key)?;
        let frame = engine
            .renderer()
            .last_mesh_result()
            .ok_or("no replay")?
            .clone()?;
        assert!(frame.submitted && frame.uploaded_meshes == 0);
    }
    let title = &engine.world().get_resource::<GameWindow>().unwrap().title;
    assert!(title.contains("Quai alimenté"));
    let pixels = engine.renderer().gpu().read_rgba()?;
    let changed = pixels
        .chunks_exact(4)
        .zip(initial.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 1000);
    println!("relay: {title} | changed_pixels={changed} | {report:?}");
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--headless") {
        return qualify(args.next().as_deref().unwrap_or("relay.ppm"));
    }
    run_mesh_game(
        WindowConfig {
            title: "RELAY".into(),
            width: WIDTH,
            height: HEIGHT,
        },
        build,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_stages_finish_through_the_engine_and_restart_without_spawning() -> Result<()> {
        let mut engine = Engine::new();
        install(&mut engine)?;
        engine.world_mut().insert_resource(window());
        engine.tick(0.0)?;
        let entities = engine.world().entity_count();
        for (stage, moves) in [FIRST, "URUUDDRRUURUULDDDLDRR", "ULLUULURDDDRRRRUURUL"]
            .into_iter()
            .enumerate()
        {
            press(&mut engine, KeyCode::Space)?;
            let title = &engine.world().get_resource::<GameWindow>().unwrap().title;
            assert!(title.contains(LEVELS[stage].name));
            for key in route(moves) {
                press(&mut engine, key)?;
            }
            let title = &engine.world().get_resource::<GameWindow>().unwrap().title;
            assert!(title.contains("2/2"));
            assert!(title.contains(&format!("{} pas", moves.len())));
            press(&mut engine, KeyCode::Space)?;
            assert_eq!(entities, engine.world().entity_count());
        }
        let title = &engine.world().get_resource::<GameWindow>().unwrap().title;
        assert!(title.contains(LEVELS[0].name) && title.contains("0/2"));
        Ok(())
    }
}
