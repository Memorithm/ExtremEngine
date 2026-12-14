//! Exercise the same session and renderer used by the interactive climate panel.
use super::*;
use extrem_physics::climate::{Regime::*, Season::*};
use play::sky::Control as C;

fn start() -> Result<App> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Twilight)?;
    let mut input = Input::default();
    input.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    app.session.as_mut().unwrap().control(Action::Sky(C::Clock));
    Ok(app)
}

fn chapter(app: &mut App, i: usize) {
    let (season, hour, mode, ticks, fog) = [
        (Spring, 17, Local, 90, 2),
        (Summer, 12, Drought, 840, 1),
        (Autumn, 16, Storm, 156, 3),
        (Autumn, 14, Cyclone, 1050, 2),
        (Winter, 12, Storm, 340, 2),
        (Winter, 0, Local, 180, 1),
    ][i];
    let run = app.session.as_mut().unwrap();
    for c in [
        C::Season(season),
        C::SetHour(hour),
        C::Regime(mode),
        C::Fog(fog - run.climate.sky.fog),
    ] {
        run.control(Action::Sky(c));
    }
    for _ in 0..ticks {
        run.update(
            app.engine.world_mut(),
            &Input::default(),
            extrem_physics::environment::STEP,
            false,
        );
    }
}

fn pixels(app: &mut App) -> Result<Vec<u8>> {
    app.advance(WIDTH, HEIGHT, &Input::default(), 0.)?;
    Ok(app.engine.renderer().gpu().read_rgba()?)
}

fn save(path: &str, name: &str, frame: &[u8]) -> Result<()> {
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for p in frame.chunks_exact(4) {
        ppm.extend_from_slice(&p[..3]);
    }
    std::fs::write(
        std::path::Path::new(path).with_extension(format!("{name}.ppm")),
        ppm,
    )?;
    Ok(())
}

pub(super) fn verify(path: &str) -> Result<()> {
    let mut app = start()?;
    let mut previous = Vec::new();
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .enumerate()
            .filter(|(i, (a, b))| {
                (250..1188).contains(&(i % WIDTH as usize))
                    && (64..845).contains(&(i / WIDTH as usize))
                    && a != b
            })
            .count()
    };
    for (i, name) in ["sunset", "drought", "storm", "cyclone", "snow", "night"]
        .into_iter()
        .enumerate()
    {
        chapter(&mut app, i);
        let frame = pixels(&mut app)?;
        if i != 0 {
            assert!(changed(&frame, &previous) > 10000);
        }
        let sky = &app.session.as_ref().unwrap().climate.sky;
        if i == 1 {
            assert_eq!(sky.ground.moisture, 0.);
        }
        if i == 4 {
            assert_eq!(sky.ground.snow, 1.);
        }
        save(path, name, &frame)?;
        for (index, c, undo, x, y) in [
            (0, C::Shafts, C::Shafts, 1250., 557.),
            (0, C::Fog(-1), C::Fog(1), 1348., 517.),
            (0, C::SetHour(0), C::SetHour(17), 1360., 220.),
            (2, C::Lightning, C::Lightning, 1360., 557.),
        ] {
            if index != i {
                continue;
            }
            assert_eq!(app.ui.hit(Vec3::new(x, y, 0.)), Some(Action::Sky(c)));
            app.session.as_mut().unwrap().control(Action::Sky(c));
            let variant = pixels(&mut app)?;
            if c == C::Lightning {
                save(path, "lightning", &variant)?;
            }
            let n = changed(&frame, &variant);
            println!("Studio 10 {c:?} changes {n} world pixels at fixed time");
            assert!(n > 500);
            app.session.as_mut().unwrap().control(Action::Sky(undo));
            assert!(pixels(&mut app)? == frame);
        }
        previous = frame;
    }
    Ok(())
}

pub(super) fn reel() -> Result<()> {
    use std::io::Write;
    let mut app = start()?;
    let mut pipe = std::io::stdout().lock();
    for i in 0..6 {
        chapter(&mut app, i);
        for j in 0..32 {
            let mut input = Input::default();
            input.mouse_buttons.press(MouseButton::Right);
            input.mouse.delta = (
                if i % 2 == 0 { 1.3 } else { -1.3 },
                0.38 * (j as f32 * std::f32::consts::TAU / 32.).sin(),
            );
            app.advance(WIDTH, HEIGHT, &input, 1. / 24.)?;
            pipe.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
        }
    }
    Ok(())
}
