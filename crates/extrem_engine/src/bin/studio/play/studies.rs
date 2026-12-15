//! Fixed-camera studies using the workshop scene, water solver and WGPU passes.
use super::*;
use extrem_gpu::{Particle, ParticleKind, SurfaceMark};
use extrem_physics::bark::{Case, Trial};
use extrem_physics::impact::Material as Insert;
use std::io::Write;
const W: u32 = 960;
const H: u32 = 540;

fn rand(i: usize) -> f32 {
    let mut x = (i as u32).wrapping_mul(2654435761);
    x = (x ^ (x >> 16)).wrapping_mul(2246822519);
    (x >> 8) as f32 / 16777216.
}
fn look(eye: Vec3, aim: Vec3) -> Transform {
    let n = (eye - aim).normalized();
    Transform {
        translation: eye,
        rotation: Quat::from_euler(-n.y.asin(), n.x.atan2(n.z), 0.),
        scale: Vec3::ONE,
    }
}
// First intersection of a horizontal ray with the actual bark triangles.
fn bark(mesh: &MeshData, t: Transform, y: f32, z: f32) -> Result<Vec3> {
    let mut x = f32::INFINITY;
    for ids in mesh.indices().chunks_exact(3) {
        let vertex = |k: usize| t.transform_point(vec(mesh.vertices()[ids[k] as usize].position));
        let a = vertex(0);
        let b = vertex(1) - a;
        let c = vertex(2) - a;
        let det = b.y * c.z - b.z * c.y;
        if det.abs() < 1e-10 {
            continue;
        }
        let u = ((y - a.y) * c.z - (z - a.z) * c.y) / det;
        let v = ((z - a.z) * b.y - (y - a.y) * b.z) / det;
        if u >= 0. && v >= 0. && u + v <= 1. {
            x = x.min(a.x + b.x * u + c.x * v);
        }
    }
    if !x.is_finite() {
        return Err("ray missed trunk".into());
    }
    Ok(Vec3::new(x, y, z))
}

struct Strike {
    hit: Vec3,
    stone: Entity,
    chips: Vec<Entity>,
    tree: Entity,
    rest: Transform,
}
fn trajectory(t: f32) -> Vec3 {
    let speed = if t < 0. { 3.6 } else { -1.32 };
    Vec3::new(t * speed, t * (-0.45 - 4.905 * t), t.max(0.) * 0.83)
}
impl Strike {
    fn new(w: &mut World, olive: &Arc<MeshData>) -> Result<Self> {
        let tree = w
            .iter::<MeshInstance>()
            .find(|(id, m)| {
                Arc::ptr_eq(&m.geometry, olive)
                    && w.get::<Transform>(*id)
                        .is_some_and(|t| (t.translation.x + 5.3).abs() < 0.01)
            })
            .ok_or("missing tree")?
            .0;
        let rest = *w.get::<Transform>(tree).unwrap();
        let hit = bark(olive, rest, 1.66, rest.translation.z)?;
        let base = avatar::bevel(0.47)?;
        let mut vertices = base.vertices().to_vec();
        for v in &mut vertices {
            let [x, y, z] = v.position;
            let a = (x * 15. + z * 8. + y * 4.).sin();
            v.position = v.position.map(|p| p * (0.937 + 0.063 * a));
            v.color = [0.78 + a * 0.21; 3];
        }
        let mesh =
            MeshData::new_with_normals(vertices, base.normals().to_vec(), base.indices().to_vec())?;
        let stone = prop(w, &mesh, hit, Vec3::new(0.205, 0.154, 0.192), 0x928779)?;
        w.get_mut::<PbrMaterial>(stone).unwrap().pattern = SurfacePattern::Stone;
        let cube = avatar::bevel(0.17)?;
        let mut chips = Vec::new();
        for i in 0..49 {
            let s = 0.005 + rand(i) * 0.018;
            chips.push(prop(
                w,
                &cube,
                hit,
                Vec3::new(s, s * 2.7, s * 0.46),
                if i % 3 == 0 { 0x814729 } else { 0xd0985c },
            )?);
        }
        Ok(Self {
            hit,
            stone,
            chips,
            tree,
            rest,
        })
    }
    fn pose(&self, w: &mut World, time: f32) -> Option<SurfaceMark> {
        // Slow the clock around first contact, preserving ballistic acceleration.
        let t = if time < 1.6 {
            (time - 1.6) * 0.30
        } else {
            (time - 1.6) * 0.152
        };
        let rock = w.get_mut::<Transform>(self.stone).unwrap();
        rock.translation = self.hit - Vec3::X * 0.097 + trajectory(t);
        rock.rotation = Quat::from_euler(t * 5., t * 7., t * 4.);
        let swing = 0.019 * (t.max(0.) * 43.).sin() * (-t.abs() * 10.).exp();
        let tree = w.get_mut::<Transform>(self.tree).unwrap();
        tree.translation = self.rest.translation + Vec3::X * swing;
        for (i, id) in self.chips.iter().enumerate() {
            let pose = w.get_mut::<Transform>(*id).unwrap();
            let speed = Vec3::new(
                -0.2 - 2.7 * rand(i + 67),
                -1. + 3.45 * rand(i + 120),
                3.7 * (rand(i + 220) - 0.44),
            );
            let p = self.hit + speed * t - Vec3::Y * (4.905 * t * t);
            pose.translation = if t < 0. || p.y < 0.99 {
                Vec3::Y * (-8.)
            } else {
                p
            };
            pose.rotation = Quat::from_euler(i as f32 + t * 27., t * 39., t * 19.);
        }
        (t >= 0.).then_some(SurfaceMark {
            center: xyz(self.hit + Vec3::X * swing),
            kind: 6,
            radius: 0.121,
            strength: 1.,
        })
    }
}

fn settings(scene: u32, time: f32) -> (i32, f32) {
    let u = ((time - 0.45) / 3.96).clamp(0., 1.);
    match scene {
        0 => (((time - 0.76) * 5.).clamp(0., 12.) as i32, 0.),
        1 => (1, -u),
        2 => (0, (u * 1.42).min(1.)),
        _ => (1, 0.),
    }
}

fn steam(c: &mut Climate, t: f32, heat: f32) {
    for i in 0..200 {
        let age = (t * (0.46 + rand(i) * 0.55) + rand(i + 315)).fract();
        let x = 2.45 + (rand(i + 578) - 0.5) * 1.8;
        let z = 1. + (rand(i + 932) - 0.5) * 1.45;
        let base = Vec3::new(x, 0.93, z);
        c.sprites.push(Particle {
            kind: ParticleKind::Smoke,
            position: xyz(base
                + Vec3::new(
                    age * (0.22 + 0.12 * (x * 13. + t * 3.).sin()),
                    age * 0.93,
                    0.,
                )),
            age,
            radius: 0.063 + 0.28 * age,
            phase: rand(i + 777),
            opacity: heat * 0.30 * (age * std::f32::consts::PI).sin().max(0.),
        });
    }
}
// Inspect a strip of the same pool front, without changing its spatial scale.
fn macro_phase(frame: usize) -> f32 {
    let t = (frame as f32 / 199.).clamp(0., 1.);
    -(0.19 + 0.36 * t)
}
fn material_mode(mode: &str) -> Option<(Insert, bool, &'static str)> {
    match mode {
        "material-cut" => Some((Insert::Steel, false, "Acier isolé")),
        "material-steel" => Some((Insert::Steel, true, "Acier relié")),
        "material-soil-cut" => Some((Insert::Soil, false, "Sol isolé")),
        "material-soil" => Some((Insert::Soil, true, "Sol relié")),
        "material-glass-cut" => Some((Insert::Glass, false, "Verre isolé")),
        "material-glass" => Some((Insert::Glass, true, "Verre relié")),
        "material-masonry-cut" => Some((Insert::Masonry, false, "Maçonnerie isolée")),
        "material-masonry" => Some((Insert::Masonry, true, "Maçonnerie reliée")),
        _ => None,
    }
}

pub(crate) fn record(arg: Option<String>) -> Result<()> {
    let scans = matches!(
        arg.as_deref(),
        Some("scans" | "scans-check" | "scans-direct" | "scans-direct-check")
    );
    let direct = matches!(arg.as_deref(), Some("scans-direct" | "scans-direct-check"));
    let study = arg.as_deref().unwrap_or("");
    let mode = study.strip_suffix("-check").unwrap_or(study);
    let bridge = material_mode(mode);
    let trial_case = match mode {
        "olive-a" => Some(Case::Split),
        "olive-b" => Some(Case::Local),
        "olive-c" => Some(Case::Spread),
        _ if bridge.is_some() => Some(Case::Isolated),
        _ => None,
    };
    let sequence = trial_case.is_some();
    let pair = matches!(mode, "olive-wet-clip" | "olive-split-clip");
    let macro_split = mode == "olive-split-detail";
    let detail = pair || macro_split;
    let split = macro_split || matches!(mode, "olive-split" | "olive-split-clip");
    let cavity = mode == "olive-dry";
    let olive = sequence || pair || split || cavity || mode == "olive-wet";
    let cinema = scans || olive || matches!(arg.as_deref(), Some("cinema" | "cinema-check"));
    let storm = cinema || matches!(arg.as_deref(), Some("storm" | "storm-check"));
    let fire = storm || matches!(arg.as_deref(), Some("fire" | "fire-check"));
    let close = matches!(arg.as_deref(), Some("ice" | "ice-check"));
    let sample = (olive && arg.as_deref().is_some_and(|s| s.ends_with("-check")))
        || matches!(
            arg.as_deref(),
            Some("cinema-check" | "scans-check" | "scans-direct-check")
        )
        || matches!(
            arg.as_deref(),
            Some("storm-check" | "check" | "ice-check" | "fire-check")
        );
    let (width, height) = if sequence {
        (384, 512)
    } else if pair {
        (480, 540)
    } else if cinema || close {
        (1280, 720)
    } else {
        (W, H)
    };
    if !olive
        && !matches!(
            arg.as_deref(),
            None | Some(
                "scans"
                    | "scans-check"
                    | "scans-direct"
                    | "scans-direct-check"
                    | "cinema"
                    | "cinema-check"
                    | "storm"
                    | "storm-check"
                    | "fire"
                    | "fire-check"
                    | "ice"
                    | "ice-check"
                    | "check"
                    | "0"
                    | "1"
                    | "2"
                    | "3"
            )
        )
    {
        return Err(
            "expected --studies [0|1|2|3|check|ice|ice-check|fire|fire-check|storm|storm-check|cinema|cinema-check|scans|scans-check|scans-direct|scans-direct-check|olive-wet|olive-dry|olive-wet-check|olive-dry-check|olive-split|olive-split-check|olive-split-detail|olive-split-detail-check|olive-wet-clip|olive-split-clip|olive-wet-clip-check|olive-split-clip-check|olive-a|olive-b|olive-c|material-cut|material-steel|material-soil|material-soil-cut|material-glass|material-glass-cut|material-masonry|material-masonry-cut]"
                .into(),
        );
    }
    let mut out = std::io::stdout().lock();
    for scene in 0..4 {
        if olive && scene != 1 {
            continue;
        }
        let ground = !scans && storm && scene == 2;
        if fire && scene > 1 && !ground {
            continue;
        }
        let tree = fire && scene == 1;
        if close && scene != 1 {
            continue;
        }
        if !fire && !close && !sample && arg.as_ref().is_some_and(|n| n != &scene.to_string()) {
            continue;
        }
        let mut app = App::new(MeshRenderer::headless(width, height)?, Demo::Workshop)?;
        let w = app.engine.world_mut();
        app.studio.scene.roots.retain(|&id| {
            !matches!(
                w.get::<BodyRole>(id),
                Some(BodyRole::Heavy | BodyRole::Floating)
            )
        });
        if tree {
            for id in &app.studio.scene.roots {
                if matches!(w.get::<BodyRole>(*id), Some(BodyRole::Hearth)) {
                    let t = w.get_mut::<Transform>(*id).ok_or("missing fire")?;
                    t.translation = Vec3::new(-5.3, 1.01, -1.2);
                    t.scale = Vec3::ONE * 0.1;
                }
            }
        }
        let mut keys = Input::default();
        keys.keys.press(KeyCode::F5);
        app.update_view(width, height, &keys, 0.)?;
        let w = app.engine.world_mut();
        let run = app.session.as_mut().unwrap();
        run.photo = true;
        run.climate.rain = 0;
        run.climate.diagnostic = !cinema;
        for body in run.props.drain(..) {
            w.despawn(body.id)?;
        }
        run.avatar.show(w, false);
        run.climate.fire = fire;
        run.climate.gas = fire;
        run.climate.volumetric = fire;
        run.climate.sky.fog = if cinema && tree { 2 } else { 0 };
        run.climate
            .sky
            .clock
            .set_minutes(if fire { 17 * 60 + 38 } else { 15 * 60 });
        if olive {
            run.climate.study = match bridge {
                Some((material, connected, _)) => Some(Box::new(
                    Trial::bridge(material, connected).map_err(|_| "invalid contact setup")?,
                )),
                None => trial_case.map(|case| Box::new(Trial::new(case))),
            };
            run.climate.strike_tissue = Some(extrem_physics::bark::Tissue {
                moisture: 156,
                cavity: cavity.then_some(8),
            });
            run.climate.continuing = if cavity { 250 } else { 0 };
            run.climate.impulse = if split { 255 } else { 80 };
            run.climate.hide_flash = detail;
        }
        if tree || ground {
            run.climate.heat = 0.;
        }
        let hit = if scene == 3 {
            Some(Strike::new(w, &app.studio.olive)?)
        } else {
            None
        };
        let site = Vec3::new(0., 0.96, 7.);
        if storm && (ground || tree) {
            run.climate.sky.clock.set_minutes(if olive {
                15 * 60 + 38
            } else {
                18 * 60 + if cinema { 29 } else { 17 }
            });
        }
        if scans {
            run.bounce = !direct;
            run.climate.sky.fog = 0;
            run.climate.fire = false;
            run.climate.heat = 0.;
            run.climate.gas = false;
            run.climate.volumetric = false;
            run.climate.sky.clock.set_minutes(15 * 60 + 38);
        }
        let view = if cinema && ground {
            look(site + Vec3::new(0.92, 1.28, 5.75), site + Vec3::Y * 1.76)
        } else if cinema && !tree {
            let pit = run.climate.hearth;
            look(
                pit + Vec3::new(-0.46, 0.53, 1.65),
                pit + Vec3::new(0.12, 0.37, 0.),
            )
        } else if ground {
            look(site + Vec3::new(0.82, 2.94, 5.18), site + Vec3::Y * 0.95)
        } else if storm && tree {
            let (base, h) = run.climate.tree.ok_or("olive absent")?;
            look(base + Vec3::new(3.2, 1.28, 8.3), base + Vec3::Y * h * 0.86)
        } else if tree {
            let (base, h) = run.climate.tree.ok_or("olive absent")?;
            look(base + Vec3::new(2.35, 1.48, 5.25), base + Vec3::Y * h * 0.5)
        } else if fire {
            let pit = run.climate.hearth;
            look(
                pit + Vec3::new(0.18, 0.74, 1.98),
                pit + Vec3::new(0.18, 0.54, 0.),
            )
        } else if close {
            let pool = run.climate.pool.as_ref().ok_or("missing pool")?;
            let focus = pool.center - Vec3::Z * (pool.size.z * 0.32);
            look(focus + Vec3::new(0.054, 0.274, 0.282), focus)
        } else if let Some(strike) = &hit {
            look(
                strike.hit + Vec3::new(-1.03, 0.075, 0.76),
                strike.hit - Vec3::X * 0.215,
            )
        } else {
            let center = Vec3::new(2.45, 0.93, 1.);
            let offset = [
                Vec3::new(0.56, 0.66, 2.38),
                Vec3::new(0., 3.42, 2.44),
                Vec3::new(0.12, 0.55, 0.87),
            ][scene as usize];
            look(center + offset, center)
        };
        for frame in 0..if olive {
            160
        } else if scans {
            60
        } else if ground {
            140
        } else if tree {
            240
        } else if fire || close {
            200
        } else {
            100
        } {
            let time = frame as f32 / 20.;
            let (wind, phase) = if fire {
                (
                    if tree {
                        2
                    } else {
                        ((time - 1.6) * 6.).clamp(0., 12.) as i32
                    },
                    0.,
                )
            } else if close {
                (0, macro_phase(frame))
            } else {
                settings(scene, time)
            };
            let run = app.session.as_mut().unwrap();
            run.climate.wind = wind;
            if scans {
                run.climate.wind = 1;
                run.climate.rain = 0;
            } else if storm && (tree || ground) {
                run.climate.wind = if tree { 2 } else { 4 };
                run.climate.rain = if let Some(case) = trial_case {
                    let step = run.climate.trial().map_or(1, |trial| trial.step() + 1);
                    i32::from(case.rain(step)) / 85
                } else if olive {
                    if cavity {
                        if frame >= 106 { 3 } else { 0 }
                    } else {
                        1
                    }
                } else if ground {
                    3
                } else if frame < 34 {
                    1
                } else {
                    0
                };
                if frame == 0 {
                    run.climate.fire = false;
                }
                if (tree && frame == 32) || (ground && frame == 40) {
                    run.climate.strike(site);
                }
            } else if fire {
                run.climate.thermal = !cinema && storm && (32..58).contains(&frame);
                run.climate.rain = if tree || frame < (if storm { 60 } else { 95 }) {
                    0
                } else if frame < (if storm { 88 } else { 107 }) {
                    1
                } else if frame < (if storm { 98 } else { 119 }) {
                    2
                } else {
                    3
                };
                run.climate.fire = !tree || frame >= 15;
            }
            for k in 0..6 {
                if phase > 0. {
                    for j in 0..6 {
                        let i = frame * 36 + k * 6 + j;
                        run.climate.pool.as_mut().unwrap().field.impact(
                            0.32 + 0.36 * rand(i),
                            0.38 + 0.24 * rand(i + 127),
                            -phase * 0.64,
                        );
                    }
                }
                run.update(app.engine.world_mut(), &Input::default(), STEP, false);
                if let Some(t) = run.climate.trial().filter(|_| run.tick.is_multiple_of(4)) {
                    if let Some((material, connected, _)) = bridge {
                        eprintln!(
                            "TRACE,{material:?},{},{}",
                            u8::from(connected),
                            t.material_record()
                        );
                    } else {
                        eprintln!("TRACE,{}", t.record());
                    }
                }
                if ground && k == 5 {
                    run.climate.drains();
                }
            }
            // The paired crop changes extraction only. Keep all 960 fixed steps.
            if pair && !(20..68).contains(&frame) {
                continue;
            }
            if sequence && !sample && !frame.is_multiple_of(2) {
                continue;
            }
            let keyframes = if pair {
                [30, 32, 33, 45, 65]
            } else if split {
                [30, 32, 33, 55, 149]
            } else if olive {
                [20, 32, 55, 89, 149]
            } else if scans {
                [0, 15, 30, 45, 59]
            } else if cinema {
                if ground {
                    [24, 40, 42, 45, 77]
                } else if tree {
                    [32, 34, 65, 123, 225]
                } else {
                    [23, 68, 98, 115, 146]
                }
            } else if ground {
                [40, 42, 45, 54, 80]
            } else if storm && tree {
                [32, 34, 37, 65, 123]
            } else if storm {
                [70, 98, 118, 141, 174]
            } else if fire {
                [12, 53, 95, 129, if tree { 239 } else { 195 }]
            } else if close {
                [0, 55, 96, 132, 199]
            } else {
                [0, 32, 41, 74, 99]
            };
            if sample && !keyframes.contains(&frame) {
                continue;
            }
            app.update_view(width, height, &Input::default(), 0.)?;
            let run = app.session.as_mut().unwrap();
            let w = app.engine.world_mut();
            let mut macro_focus = 1.;
            let close_olive = olive && (detail || frame >= 46);
            let shot = if sequence && close_olive {
                let (base, h) = run.climate.tree.ok_or("olive absent")?;
                let aim = base + Vec3::new(-0.03, h * 0.26, 0.13);
                let eye = aim + Vec3::new(0.23, 0.08, 2.05);
                macro_focus = (eye - aim).length();
                look(eye, aim)
            } else if (split || pair) && close_olive {
                let (base, h) = run.climate.tree.ok_or("olive absent")?;
                let u = frame as f32 / 159.;
                let aim = base + Vec3::new(-0.09, h * 0.17, 0.15);
                let eye = aim + Vec3::new(0.39 - 0.65 * u, 0.08, 1.34 - 0.30 * u);
                macro_focus = (eye - aim).length();
                look(eye, aim)
            } else if close_olive {
                let (base, h) = run.climate.tree.ok_or("olive absent")?;
                let aim = base + Vec3::new(0.07, h * 8. / 31. + 0.15, 0.12);
                let u = (frame - 46) as f32 / 114.;
                let eye = aim + Vec3::new(0.41 - 0.41 * u, 0.12, 1.52 - 0.31 * u);
                macro_focus = (eye - aim).length();
                look(eye, aim)
            } else if scans {
                let u = frame as f32 / 59.;
                let (eye, aim) = if tree {
                    let (base, _) = run.climate.tree.ok_or("olive absent")?;
                    let aim = base + Vec3::new(0.095, 0.52 + 0.29 * u, 0.07);
                    (aim + Vec3::new(0.34 - 0.47 * u, 0.06, 0.55), aim)
                } else {
                    let aim = Vec3::new(-1.73 + u * 0.49, 0.96, 5.63 - 0.22 * u);
                    (aim + Vec3::new(0.32, 0.28, 0.56), aim)
                };
                macro_focus = (eye - aim).length();
                look(eye, aim)
            } else if cinema && !ground && !tree {
                let t = time / 10.;
                let pit = run.climate.hearth;
                look(
                    view.translation + Vec3::new(0.33 * t, 0.12 * t, -0.23 * t),
                    pit + Vec3::new(0.12, 0.37 - 0.18 * t, 0.),
                )
            } else if tree && frame > 159 {
                let (base, h) = run.climate.tree.ok_or("olive absent")?;
                let x = ((time - 7.95) / 2.8).min(1.);
                let u = x * x * (3. - 2. * x);
                look(
                    view.translation.lerp(base + Vec3::new(0.69, 1.14, 1.18), u),
                    base + Vec3::Y * ((if storm { 0.86 } else { 0.5 }) * h * (1. - u) + 1.16 * u),
                )
            } else {
                view
            };
            *w.get_mut::<Transform>(run.camera).unwrap() = shot;
            let scar = hit.as_ref().and_then(|strike| strike.pose(w, time));
            let gpu = app.engine.renderer_mut().gpu_mut();
            if cinema {
                let focus = if scans || close_olive {
                    macro_focus
                } else if tree {
                    let (base, h) = run.climate.tree.ok_or("olive absent")?;
                    (shot.translation - (base + Vec3::Y * (h * 0.35))).length()
                } else if ground {
                    (shot.translation - site).length()
                } else {
                    (shot.translation - run.climate.hearth).length()
                };
                gpu.set_capture_lens(
                    focus,
                    if scans || close_olive {
                        3.4
                    } else if tree {
                        13.
                    } else if ground {
                        14.
                    } else {
                        11.
                    },
                    0.94,
                    time * 0.618,
                )?;
            }
            if let Some(case) = trial_case {
                let trial = run.climate.trial();
                let step = trial.map_or(0, |t| t.step());
                let label = if bridge.is_some() { mode } else { case.name() };
                eprintln!("FRAME,{label},{frame},{},{step}", run.tick);
                app.ui
                    .olive_panel(case, trial, frame, bridge.map(|(_, _, name)| name));
                gpu.set_overlay(&app.ui.rects)?;
            }
            gpu.set_water_phase(phase)?;
            if hit.is_some() {
                gpu.set_surface_marks(scar.as_slice())?;
            }
            if phase > 0. {
                let c = &mut run.climate;
                let weather = c.render(run.tick);
                steam(c, time, phase);
                gpu.set_weather(Some(weather), &c.field, &c.sprites)?;
            }
            app.engine.tick(0.)?;
            app.engine
                .renderer()
                .last_mesh_result()
                .ok_or("missing frame")?
                .clone()?;
            out.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn study_modes_cover_each_material_with_and_without_its_last_contact() {
        for (material, off, on) in [
            (Insert::Steel, "material-cut", "material-steel"),
            (Insert::Glass, "material-glass-cut", "material-glass"),
            (Insert::Masonry, "material-masonry-cut", "material-masonry"),
            (Insert::Soil, "material-soil-cut", "material-soil"),
        ] {
            let (a, cut, left) = material_mode(off).unwrap();
            let (b, linked, right) = material_mode(on).unwrap();
            assert_eq!((a, cut, b, linked), (material, false, material, true));
            assert_ne!(left, right);
        }
        assert!(material_mode("material-wood").is_none());
        assert!(material_mode("material-glass-cut-cut").is_none());
    }
    #[test]
    fn macro_progress_is_bounded_and_one_way() {
        for f in 1..200 {
            let s = macro_phase(f);
            assert!((-1.0..0.).contains(&s) && s < macro_phase(f - 1));
        }
    }
    #[test]
    fn cooling_and_heating_are_exclusive() {
        for n in 0..100 {
            let t = n as f32 / 20.;
            assert!(settings(1, t).1 <= settings(1, t - 0.05).1);
            assert!(settings(2, t).1 >= settings(2, t - 0.05).1);
        }
        assert_eq!(settings(1, 5.).1, -1.);
        assert_eq!(settings(2, 5.).1, 1.);
    }
    #[test]
    fn rock_rebounds_then_falls() {
        assert_eq!(trajectory(0.), Vec3::ZERO);
        assert!(trajectory(-0.1).x < trajectory(0.).x);
        assert!(trajectory(0.1).x < 0. && trajectory(0.4).y < -0.8);
    }
}
