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
            (0, C::SetHour(20), C::SetHour(17), 1360., 220.),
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
        if i == 0 || i == 5 {
            media(&mut app, path, i == 5, &changed)?;
            assert!(pixels(&mut app)? == frame);
        }
        previous = frame;
    }
    Ok(())
}

/// Toggles the clouds, then the fog, from the panel at fixed time.
fn media(
    app: &mut App,
    path: &str,
    night: bool,
    changed: &dyn Fn(&[u8], &[u8]) -> usize,
) -> Result<()> {
    app.session
        .as_mut()
        .ok_or("session absent")?
        .control(Action::Sky(C::Physical));
    let clear = pixels(app)?;
    for (x, c, name) in [
        (1250., C::Clouds, "clouds"),
        (1360., C::Mist, "volumetric-fog"),
    ] {
        assert_eq!(app.ui.hit(Vec3::new(x, 593., 0.)), Some(Action::Sky(c)));
        app.session.as_mut().unwrap().control(Action::Sky(c));
        let variant = pixels(app)?;
        let name = if night {
            format!("night-{name}")
        } else {
            name.into()
        };
        save(path, &name, &variant)?;
        let n = changed(&clear, &variant);
        println!("Studio 15 {c:?} changes {n} world pixels at fixed time");
        assert!(n > 10_000);
        app.session.as_mut().unwrap().control(Action::Sky(c));
        assert!(pixels(app)? == clear);
    }
    app.session
        .as_mut()
        .unwrap()
        .control(Action::Sky(C::Physical));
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

fn bay() -> Result<App> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Moon)?;
    let mut input = Input::default();
    input.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    let run = app.session.as_mut().ok_or("moonlit bay absent")?;
    for _ in 0..120 {
        run.update(
            app.engine.world_mut(),
            &Input::default(),
            extrem_physics::environment::STEP,
            false,
        );
    }
    Ok(app)
}

fn photo(app: &mut App) -> Result<()> {
    let mut input = Input::default();
    input.keys.press(KeyCode::R);
    app.advance(WIDTH, HEIGHT, &input, 0.)
}

pub(super) fn moon_checks(path: &str) -> Result<()> {
    let mut app = bay()?;
    let panel = pixels(&mut app)?;
    save(path, "moon-ui", &panel)?;
    assert_eq!(
        app.ui.hit(Vec3::new(198., 135., 0.)),
        Some(Action::Sky(C::Phase(1)))
    );
    photo(&mut app)?;
    assert!(app.ui.hit(Vec3::new(198., 135., 0.)).is_none());
    let full = pixels(&mut app)?;
    save(path, "moon", &full)?;
    let heat = app.session.as_ref().unwrap().climate.heat;
    app.session.as_mut().unwrap().climate.heat = 0.;
    let cold = pixels(&mut app)?;
    save(path, "cold", &cold)?;
    let flames = full
        .chunks_exact(4)
        .zip(cold.chunks_exact(4))
        .enumerate()
        .filter(|(i, (hot, off))| {
            let x = i % WIDTH as usize;
            let y = i / WIDTH as usize;
            (270..500).contains(&x)
                && (355..545).contains(&y)
                && hot[0].saturating_sub(off[0]) > 70
                && hot[0] > 175
        })
        .count();
    println!("Studio 14: {flames} hot pixels at the hearth");
    assert!(flames > 800);
    app.session.as_mut().unwrap().climate.heat = heat;
    assert!(pixels(&mut app)? == full);

    for (name, c, undo) in [
        ("matte", C::Glints, C::Glints),
        ("starless", C::Stars, C::Stars),
        ("new", C::Phase(4), C::Phase(4)),
        ("crescent", C::Phase(-3), C::Phase(3)),
        ("quarter", C::Phase(-2), C::Phase(2)),
        ("gold", C::SetHour(17), C::SetHour(20)),
    ] {
        app.session.as_mut().unwrap().control(Action::Sky(c));
        let alt = pixels(&mut app)?;
        save(path, name, &alt)?;
        let mut sky = 0;
        let mut water = 0;
        for (i, (a, b)) in full.chunks_exact(4).zip(alt.chunks_exact(4)).enumerate() {
            let y = i / WIDTH as usize;
            if a[2].abs_diff(b[2]) > 8 {
                if y < 350 {
                    sky += 1;
                }
                // Open water between the jetty posts and the far shore.
                if (520..635).contains(&y) && (755..981).contains(&(i % WIDTH as usize)) {
                    water += 1;
                }
            }
        }
        println!("Studio 11 {name}: sky {sky} water {water}");
        match name {
            "matte" => assert!(sky == 0 && water > 1000),
            "starless" => assert!(sky > 1000),
            _ => assert!(sky > 1000 && water > 500),
        }
        app.session.as_mut().unwrap().control(Action::Sky(undo));
        assert!(pixels(&mut app)? == full);
    }
    // Keep the time and camera fixed while switching off the mirror pass.
    app.session.as_mut().unwrap().control(Action::Weather(6, 1));
    let fallback = pixels(&mut app)?;
    app.session
        .as_mut()
        .unwrap()
        .control(Action::Sky(C::Glints));
    assert!(pixels(&mut app)? != fallback);
    app.session
        .as_mut()
        .unwrap()
        .control(Action::Sky(C::Glints));
    app.session.as_mut().unwrap().control(Action::Weather(6, 1));
    photo(&mut app)?;
    assert!(pixels(&mut app)? == panel);
    Ok(())
}

pub(super) fn moon_reel() -> Result<()> {
    use std::io::Write;
    let mut app = bay()?;
    photo(&mut app)?;
    let mut pipe = std::io::stdout().lock();
    for i in 0..192 {
        let run = app.session.as_mut().unwrap();
        let minutes = if i < 112 {
            990 + i * 2
        } else {
            1214 + (i - 112) / 3
        };
        run.climate.sky.clock.set_minutes(minutes);
        match i {
            120 => run.control(Action::Sky(C::Phase(-3))),
            144 => run.control(Action::Sky(C::Phase(1))),
            168 => run.control(Action::Sky(C::Phase(2))),
            _ => {}
        }
        app.advance(WIDTH, HEIGHT, &Input::default(), 1. / 24.)?;
        pipe.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
    }
    Ok(())
}

fn yard() -> Result<App> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Workshop)?;
    let mut input = Input::default();
    input.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    assert!(app.session.is_some());
    Ok(app)
}

fn simulate(app: &mut App, steps: usize) {
    advance_steps(app, steps, &Input::default());
}
fn advance_steps(app: &mut App, steps: usize, input: &Input) {
    let run = app.session.as_mut().unwrap();
    for _ in 0..steps {
        run.update(
            app.engine.world_mut(),
            input,
            extrem_physics::environment::STEP,
            false,
        );
    }
}

fn walk_to_sand(app: &mut App) {
    let mut input = Input::default();
    input.keys.press(KeyCode::A);
    advance_steps(app, 143, &input);
    let mut tilt = Input::default();
    tilt.mouse_buttons.press(MouseButton::Right);
    tilt.mouse.delta = (0., 201.);
    tilt.mouse.wheel = -2.8;
    advance_steps(app, 1, &tilt);
}
fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}
pub(super) fn yard_checks(path: &str) -> Result<()> {
    let mut app = yard()?;
    assert_eq!(app.ui.hit(Vec3::new(78., 870., 0.)), Some(Action::Again));
    photo(&mut app)?;
    simulate(&mut app, 104);
    let impact = pixels(&mut app)?;
    save(path, "impact", &impact)?;
    let map = depth::encode(&app)?;
    let header = format!("P5\n{WIDTH} {HEIGHT}\n65535\n");
    assert!(map.starts_with(header.as_bytes()));
    let data = &map[header.len()..];
    assert_eq!(data.len(), (WIDTH * HEIGHT * 2) as usize);
    assert!(data.chunks_exact(2).any(|p| p != [0, 0] && p != [255, 255]));
    assert_eq!(app.engine.renderer().gpu().read_rgba()?, impact);
    assert_eq!(app.session.as_ref().unwrap().tick, 104);
    let output = std::path::Path::new(path).with_extension("impact-depth.pgm");
    std::fs::write(output, map)?;
    println!("PASS workshop depth map and unchanged color at step 104");
    let run = app.session.as_ref().unwrap();
    println!(
        "Studio 14 at tick {}: {} landings, {} entries, {} marks, {} airborne",
        run.tick,
        run.impacts.landed,
        run.impacts.water,
        run.impacts.marks.len(),
        run.airborne.count()
    );
    assert!(run.impacts.water >= 2 && run.impacts.landed >= 3);
    app.session.as_mut().unwrap().impacts.hide_sheets = true;
    let flat = pixels(&mut app)?;
    save(path, "flat", &flat)?;
    let crown = changed(&impact, &flat);
    assert!(crown > 900, "water sheet only affected {crown} pixels");
    app.session.as_mut().unwrap().impacts.hide_sheets = false;
    assert!(impact == pixels(&mut app)?);
    simulate(&mut app, 204);
    let returns = app.session.as_ref().unwrap().impacts.secondary;
    assert!(returns > 0);
    println!("Studio 14: splash sheets {crown} pixels, {returns} secondary ripples");
    let wind = pixels(&mut app)?;
    save(path, "sand", &wind)?;
    app.session.as_mut().unwrap().airborne.show_wind = false;
    let still = pixels(&mut app)?;
    save(path, "wear", &still)?;
    app.session.as_mut().unwrap().airborne.show_wear = false;
    let bare = pixels(&mut app)?;
    save(path, "clean", &bare)?;
    let dust = changed(&wind, &still);
    let scars = changed(&still, &bare);
    println!("Studio 14: windborne particles {dust} pixels, surface history {scars} pixels");
    assert!(dust > 300 && scars > 150);
    let run = app.session.as_mut().unwrap();
    run.airborne.show_wind = true;
    run.airborne.show_wear = true;
    assert!(pixels(&mut app)? == wind);
    photo(&mut app)?;
    save(path, "atelier", &pixels(&mut app)?)?;
    let mut click = Input::default();
    click.mouse.move_to(78., 870.);
    click.mouse_buttons.press(MouseButton::Left);
    app.advance(WIDTH, HEIGHT, &click, 0.)?;
    simulate(&mut app, 110);
    let run = app.session.as_mut().unwrap();
    assert!(run.impacts.water >= 4 && run.impacts.landed >= 6);
    run.climate.rain = 3;
    simulate(&mut app, 410);
    assert_eq!(app.session.as_ref().unwrap().airborne.count(), 0);
    save(path, "wet", &pixels(&mut app)?)?;
    drop(app);
    let mut app = yard()?;
    photo(&mut app)?;
    walk_to_sand(&mut app);
    let mut forward = Input::default();
    forward.keys.press(KeyCode::W);
    advance_steps(&mut app, 169, &forward);
    let steps = app.session.as_ref().unwrap().print_count();
    assert!(steps >= 3, "expected at least three tracks, got {steps}");
    let track = pixels(&mut app)?;
    save(path, "tracks", &track)?;
    app.session.as_mut().unwrap().hide_prints = true;
    let bare = pixels(&mut app)?;
    save(path, "smooth", &bare)?;
    let changed_pixels = changed(&track, &bare);
    println!("Studio 14: {steps} footprints, {changed_pixels} pixels");
    assert!(changed_pixels > 500);
    app.session.as_mut().unwrap().hide_prints = false;
    assert!(pixels(&mut app)? == track);
    Ok(())
}

pub(super) fn yard_reel() -> Result<()> {
    use std::io::Write;
    let mut pipe = std::io::stdout().lock();
    let mut app = yard()?;
    photo(&mut app)?;
    for i in 0..192 {
        if i == 56 {
            app.session
                .as_mut()
                .unwrap()
                .closeup(app.engine.world_mut());
        }
        if i == 105 {
            app = yard()?;
            photo(&mut app)?;
            walk_to_sand(&mut app);
        }
        if i == 156 {
            app = bay()?;
            photo(&mut app)?;
        }
        let mut input = Input::default();
        if (105..151).contains(&i) {
            input.keys.press(KeyCode::W);
        }
        if i >= 156 {
            input.mouse_buttons.press(MouseButton::Right);
            input.mouse.delta = (-0.7, 0.17);
            input.mouse.wheel = 0.034;
        }
        let dt = if (12..36).contains(&i) || (70..105).contains(&i) {
            1. / 60.
        } else {
            1. / 24.
        };
        app.advance(WIDTH, HEIGHT, &input, dt)?;
        pipe.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
    }
    Ok(())
}

pub(super) fn export_depth(path: String) -> Result<()> {
    use std::io::Write;
    let mut app = yard()?;
    photo(&mut app)?;
    simulate(&mut app, 104);
    app.advance(WIDTH, HEIGHT, &Input::default(), 0.)?;
    let image = depth::encode(&app)?;
    std::fs::File::create_new(path)?.write_all(&image)?;
    Ok(())
}

pub(super) fn inspect(path: &str) -> Result<()> {
    let mut app = yard()?;
    photo(&mut app)?;
    simulate(&mut app, 104);
    save(path, "impact", &pixels(&mut app)?)
}

/// Integrate finite-aperture views without moving simulation time. Average
/// in display-linear space after the renderer's shoulder, not HDR radiance.
pub(super) fn exposure(path: Option<String>, samples: Option<String>) -> Result<()> {
    use std::io::Write;
    let path = path.ok_or("missing output .ppm")?;
    let count = samples.as_deref().unwrap_or("32").parse::<u32>()?;
    if !(1..=128).contains(&count) {
        return Err("expected 1..128 samples".into());
    }
    if std::path::Path::new(&path).exists() {
        return Err("output exists".into());
    }
    let mut app = yard()?;
    app.session
        .as_mut()
        .unwrap()
        .closeup(app.engine.world_mut());
    simulate(&mut app, 125);
    app.update_view(WIDTH, HEIGHT, &Input::default(), 0.)?;
    let id = app
        .engine
        .world()
        .iter::<Camera>()
        .find(|(_, camera)| camera.active)
        .ok_or("no camera")?
        .0;
    let mut sum = vec![0f32; (WIDTH * HEIGHT * 3) as usize];
    let linear: [f32; 256] = std::array::from_fn(|i| (i as f32 / 255.).powf(2.2));
    for i in 0..count {
        let (point, offset) = lens::sample(i, count);
        *app.engine
            .world_mut()
            .get_mut::<Transform>(id)
            .ok_or("no camera pose")? = lens::camera(point);
        app.engine
            .renderer_mut()
            .gpu_mut()
            .set_sensor_offset(offset)?;
        app.engine.tick(0.)?;
        app.engine
            .renderer()
            .last_mesh_result()
            .ok_or("missing exposure")?
            .clone()?;
        let rgba = app.engine.renderer().gpu().read_rgba()?;
        for (pixel, src) in sum.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
            for c in 0..3 {
                pixel[c] += linear[src[c] as usize];
            }
        }
        eprintln!("Studio 14  {}/{}", i + 1, count);
    }
    if app.session.as_ref().unwrap().tick != 125 {
        return Err("shutter drift".into());
    }
    let bytes: Vec<u8> = sum
        .into_iter()
        .map(|value| ((value / count as f32).powf(1. / 2.2) * 255.).round() as u8)
        .collect();
    let mut file = std::fs::File::create_new(path)?;
    write!(file, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
    file.write_all(&bytes)?;
    Ok(())
}
