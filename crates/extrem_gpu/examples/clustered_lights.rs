//! Qualification of photometric local lights and their view-cluster binning
//! on the selected adapter.
//!
//! 1. Each light kind lights a grey Lambertian plane; every pixel matches the
//!    CPU photometric reference (lux, exposure from EV100) after development.
//! 2. The GPU binning pass reproduces the CPU reference cluster lists.
//! 3. Clustered shading equals unclustered shading bit for bit.
//! 4. Removing the lights restores the frame without lights byte for byte.
//!
//! An optional directory argument receives the showcase frames as PPM.
use extrem_gpu::local_light::{bin_reference, illuminance};
use extrem_gpu::{
    LightColor, LightPower, LocalLight, LocalLightKind, LocalLights, MeshData, MeshDraw, MeshLight,
    MeshRenderer, MeshVertex, Metering, PbrMaterial, PostProcess, SurfacePattern,
};
use std::f32::consts::PI;
use std::process::ExitCode;
use std::sync::Arc;

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
const SIZE: u32 = 96;
const ALBEDO: f32 = 0.5;

fn fixed() -> PostProcess {
    PostProcess {
        metering: Metering::Manual { stops: 0.0 },
        glow: 0.0,
        dither: false,
        ..PostProcess::default()
    }
}

fn dark() -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 0.0, -1.0],
        color: [1.0; 3],
        intensity: 0.0,
        ambient: 0.0,
        specular_intensity: 0.0,
    }
}

fn quad(corners: [[f32; 3]; 4], normal: [f32; 3], color: [f32; 3]) -> Arc<MeshData> {
    let vertices = corners
        .iter()
        .map(|&position| MeshVertex { position, color })
        .collect();
    MeshData::new_with_normals(vertices, vec![normal; 4], vec![0, 1, 2, 0, 2, 3])
        .expect("valid quad")
}

fn draw(mesh: Arc<MeshData>, model: [f32; 16]) -> MeshDraw {
    MeshDraw {
        mesh,
        model,
        color: [1.0; 4],
        shininess: 0.0,
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Section 1: clip space is world space; the plane z = 0.5 faces −Z, toward
/// lights placed in front of it.
fn photometry(renderer: &mut MeshRenderer) -> Result<(), String> {
    let plane = quad(
        [
            [-1.0, -1.0, 0.5],
            [1.0, -1.0, 0.5],
            [1.0, 1.0, 0.5],
            [-1.0, 1.0, 0.5],
        ],
        [0.0, 0.0, -1.0],
        [ALBEDO; 3],
    );
    let ev100 = 8.0;
    let exposure = 1.0 / (1.2 * 2f32.powf(ev100));
    let base = LocalLight::point([0.1, -0.15, 0.1], 780.0, 3.0);
    let cases = [
        ("point 780 lm", base),
        (
            "spot 1200 lm, 2700 K",
            LocalLight {
                kind: LocalLightKind::Spot {
                    axis: [0.2, 0.1, 1.0],
                    inner: 0.35,
                    outer: 0.7,
                },
                color: LightColor::Kelvin(2700.0),
                power: LightPower::Lumens(1200.0),
                ..base
            },
        ),
        (
            "sphere 900 lm r=0.08 m",
            LocalLight {
                kind: LocalLightKind::Sphere { radius: 0.08 },
                position: [-0.3, 0.2, 0.15],
                power: LightPower::Lumens(900.0),
                color: LightColor::Linear([1.0, 0.8, 0.6]),
                ..base
            },
        ),
        (
            "rectangle 250 lm, 0.5 x 0.3 m",
            LocalLight {
                kind: LocalLightKind::Rect {
                    right: [1.0, 0.0, 0.0],
                    up: [0.0, 1.0, 0.0],
                    width: 0.5,
                    height: 0.3,
                },
                position: [0.0, 0.0, 0.25],
                power: LightPower::Lumens(250.0),
                ..base
            },
        ),
    ];
    let settings = fixed();
    for (name, light) in cases {
        renderer
            .set_local_lights(Some(LocalLights {
                lights: vec![light],
                ev100,
                ..LocalLights::default()
            }))
            .map_err(err)?;
        renderer.set_background([0.0; 3]).map_err(err)?;
        renderer
            .render_lit(
                Some(IDENTITY),
                [0.0, 0.0, -10.0],
                dark(),
                &[draw(plane.clone(), IDENTITY)],
            )
            .map_err(err)?;
        let image = renderer.read_rgba().map_err(err)?;
        let mut worst = 0u8;
        let mut peak = [0u8; 3];
        let mut peak_lux = 0.0f32;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let p = [
                    (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0,
                    1.0 - (y as f32 + 0.5) / SIZE as f32 * 2.0,
                    0.5,
                ];
                let e = illuminance(&light, p, [0.0, 0.0, -1.0]);
                let radiance = e.map(|v| ALBEDO / PI * v * exposure);
                let expected = settings
                    .develop_reference(radiance, 1.0)
                    .map(|v| (v * 255.0).round() as u8);
                let i = ((y * SIZE + x) * 4) as usize;
                let got = [image[i], image[i + 1], image[i + 2]];
                for c in 0..3 {
                    worst = worst.max(got[c].abs_diff(expected[c]));
                }
                if e[1] > peak_lux {
                    peak_lux = e[1];
                    peak = got;
                }
            }
        }
        if worst > 2 || peak == [0; 3] {
            return Err(format!(
                "{name}: worst channel error {worst}, peak {peak:?}"
            ));
        }
        println!("photometry {name}: peak {peak_lux:.0} lx -> {peak:?}, max error {worst}/255");
    }
    renderer.set_local_lights(None).map_err(err)?;
    Ok(())
}

fn look_at(eye: [f32; 3], target: [f32; 3], fov_y: f32, aspect: f32) -> [f32; 16] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let norm = |a: [f32; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        a.map(|v| v / l)
    };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let f = norm(sub(target, eye));
    let s = norm(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(s, f);
    let view = [
        s[0],
        u[0],
        -f[0],
        0.0,
        s[1],
        u[1],
        -f[1],
        0.0,
        s[2],
        u[2],
        -f[2],
        0.0,
        -dot(s, eye),
        -dot(u, eye),
        dot(f, eye),
        1.0,
    ];
    let (near, far) = (0.1, 200.0);
    let t = 1.0 / (fov_y / 2.0).tan();
    let proj = [
        t / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        t,
        0.0,
        0.0,
        0.0,
        0.0,
        far / (near - far),
        -1.0,
        0.0,
        0.0,
        far * near / (near - far),
        0.0,
    ];
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| proj[k * 4 + r] * view[c * 4 + k]).sum();
        }
    }
    out
}

struct Hall {
    camera: [f32; 16],
    eye: [f32; 3],
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
    lights: LocalLights,
}

/// A long floor with pillars, lit by several hundred lights of every kind.
fn hall(width: u32, height: u32) -> Hall {
    let floor = quad(
        [
            [-12.0, 0.0, 4.0],
            [12.0, 0.0, 4.0],
            [12.0, 0.0, -60.0],
            [-12.0, 0.0, -60.0],
        ],
        [0.0, 1.0, 0.0],
        [0.55, 0.53, 0.5],
    );
    let wall = quad(
        [
            [-12.0, 0.0, -60.0],
            [12.0, 0.0, -60.0],
            [12.0, 8.0, -60.0],
            [-12.0, 8.0, -60.0],
        ],
        [0.0, 0.0, 1.0],
        [0.7, 0.7, 0.7],
    );
    let cube = MeshData::unit_cube().expect("cube");
    let mut draws = vec![draw(floor, IDENTITY), draw(wall, IDENTITY)];
    let mut materials = vec![
        Some(PbrMaterial {
            roughness: 0.35,
            metallic: 0.0,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }),
        None,
    ];
    for row in 0..8 {
        for side in [-1.0f32, 1.0] {
            let mut model = IDENTITY;
            model[0] = 0.6;
            model[5] = 4.0;
            model[10] = 0.6;
            model[12] = side * 5.0;
            model[13] = 2.0;
            model[14] = -4.0 - 7.0 * row as f32;
            draws.push(draw(cube.clone(), model));
            materials.push(None);
        }
    }
    let mut lights = LocalLights {
        ev100: 3.0,
        ..LocalLights::default()
    };
    let mut seed = 7u32;
    let mut rand = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for n in 0..320 {
        let position = [
            rand() * 22.0 - 11.0,
            0.25 + rand() * 1.5,
            3.0 - rand() * 62.0,
        ];
        let color = LightColor::Kelvin(1800.0 + rand() * 7000.0);
        let mut light = LocalLight {
            color,
            ..LocalLight::point(position, 60.0 + rand() * 180.0, 1.5 + rand() * 2.0)
        };
        match n % 8 {
            1 | 5 => {
                light.kind = LocalLightKind::Spot {
                    axis: [rand() - 0.5, -1.0, rand() - 0.5],
                    inner: 0.25,
                    outer: 0.55,
                };
                light.position[1] += 1.5;
                light.range += 2.0;
            }
            3 => light.kind = LocalLightKind::Sphere { radius: 0.05 },
            7 => {
                light.kind = LocalLightKind::Rect {
                    right: [1.0, 0.0, 0.0],
                    up: [0.0, 0.0, 1.0],
                    width: 0.6,
                    height: 0.3,
                };
                light.position[1] = 3.2;
                light.range = 5.0;
                light.power = LightPower::Lumens(400.0);
            }
            _ => {}
        }
        lights.lights.push(light);
    }
    let eye = [0.0, 2.2, 6.0];
    Hall {
        camera: look_at(eye, [0.0, 0.8, -20.0], 1.0, width as f32 / height as f32),
        eye,
        draws,
        materials,
        lights,
    }
}

fn write_ppm(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        bytes.extend_from_slice(&px[..3]);
    }
    std::fs::write(path, bytes).map_err(err)
}

/// A sideways light leaves a visible shadow beside the blocker in camera view.
fn spot_shadow(renderer: &mut MeshRenderer) -> Result<(), String> {
    let grey = [ALBEDO; 3];
    let receiver = quad(
        [
            [-1., -1., 0.5],
            [1., -1., 0.5],
            [1., 1., 0.5],
            [-1., 1., 0.5],
        ],
        [0., 0., -1.],
        grey,
    );
    let occluder = quad(
        [
            [-0.09, -0.13, 0.05],
            [0.09, -0.13, 0.05],
            [0.09, 0.13, 0.05],
            [-0.09, 0.13, 0.05],
        ],
        [0., 0., -1.],
        grey,
    );
    let draws = [draw(receiver, IDENTITY), draw(occluder, IDENTITY)];
    let material = PbrMaterial {
        roughness: 1.,
        metallic: 0.,
        repeat: 1.,
        pattern: SurfacePattern::Plain,
    };
    renderer.set_material_maps(None, None, false).map_err(err)?;
    let mut lamp = LocalLight::point([-0.50, 0., -0.5], 5.0, 3.);
    lamp.kind = LocalLightKind::Spot {
        axis: [1., 0., 1.],
        inner: 0.65,
        outer: 0.92,
    };
    let frame = |renderer: &mut MeshRenderer, lamp| -> Result<Vec<u8>, String> {
        renderer
            .set_local_lights(Some(LocalLights {
                lights: vec![lamp],
                ev100: 0.,
                ..Default::default()
            }))
            .map_err(err)?;
        renderer
            .render_materials(
                Some(IDENTITY),
                [0., 0., -10.],
                dark(),
                &draws,
                &[Some(material); 2],
            )
            .map_err(err)?;
        renderer.read_rgba().map_err(err)
    };
    let before = frame(renderer, lamp)?;
    lamp.shadow = Some(0);
    let shadowed = frame(renderer, lamp)?;
    let plan = renderer.last_frame_passes();
    if !plan.contains(&extrem_gpu::FramePass::SpotShadow)
        || plan.contains(&extrem_gpu::FramePass::SunShadow)
    {
        return Err(format!("invalid spot-shadow plan: {plan:?}"));
    }
    let pixel = |x: usize, y: usize| (SIZE as usize * y + x) * 4;
    let footprint = pixel(66, 47);
    let control = pixel(66, 19);
    if before[footprint] < 30
        || shadowed[footprint] + 25 >= before[footprint]
        || shadowed[control..control + 4] != before[control..control + 4]
    {
        return Err(format!(
            "spot shadow: footprint {} -> {}, control {} -> {}",
            before[footprint], shadowed[footprint], before[control], shadowed[control]
        ));
    }
    renderer
        .set_shadow_cascades(Some(extrem_gpu::ShadowCascades {
            count: 2,
            resolution: 1024,
            contact: None,
            ..Default::default()
        }))
        .map_err(err)?;
    if frame(renderer, lamp)? != shadowed {
        return Err("reserving cascade layers changed the spot-only image".into());
    }
    renderer.set_shadow_cascades(None).map_err(err)?;
    lamp.shadow = None;
    if frame(renderer, lamp)? != before {
        return Err("disabling a spot shadow did not restore the reference image".into());
    }
    println!("PASS native spotlight shadow (sun disabled), exact restoration and control pixel");
    Ok(())
}

fn run() -> Result<(), String> {
    let out = std::env::args().nth(1).map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).map_err(err)?;
    }
    let mut renderer = MeshRenderer::headless_developed(SIZE, SIZE, fixed()).map_err(err)?;
    println!("adapter: {}", renderer.adapter_description());
    photometry(&mut renderer)?;
    spot_shadow(&mut renderer)?;

    let (w, h) = (480, 270);
    let mut renderer = MeshRenderer::headless_developed(w, h, fixed()).map_err(err)?;
    let scene = hall(w, h);
    let frame = |renderer: &mut MeshRenderer| -> Result<Vec<u8>, String> {
        renderer.set_background([0.0; 3]).map_err(err)?;
        renderer
            .render_materials(
                Some(scene.camera),
                scene.eye,
                dark(),
                &scene.draws,
                &scene.materials,
            )
            .map_err(err)?;
        renderer.read_rgba().map_err(err)
    };
    let unlit = frame(&mut renderer)?;

    // 2. Binning parity with the CPU reference.
    renderer
        .set_local_lights(Some(scene.lights.clone()))
        .map_err(err)?;
    let clustered = frame(&mut renderer)?;
    if renderer.last_frame_passes().first() != Some(&extrem_gpu::FramePass::LightClusters) {
        return Err(format!("passes: {:?}", renderer.last_frame_passes()));
    }
    let (gpu_counts, gpu_lists) = renderer.read_light_clusters().map_err(err)?;
    let (cpu_counts, cpu_lists) =
        bin_reference(scene.camera, &scene.lights).ok_or("reference binning unavailable")?;
    let mut differing = 0usize;
    let mut pairs = 0usize;
    for c in 0..cpu_counts.len() {
        pairs += cpu_counts[c] as usize;
        if gpu_counts[c] != cpu_counts[c] || gpu_lists[c] != cpu_lists[c] {
            differing += 1;
        }
    }
    let busiest = cpu_counts.iter().max().copied().unwrap_or(0);
    let occupied = cpu_counts.iter().filter(|c| **c > 0).count();
    println!(
        "binning: {} lights, {occupied} occupied clusters, {pairs} light-cluster pairs, \
         busiest cluster {busiest}, {differing} clusters differ from the CPU reference",
        scene.lights.lights.len()
    );
    if differing * 1000 > cpu_counts.len() {
        return Err(format!("{differing} clusters differ from the reference"));
    }

    // 3. Clusters change nothing: shading every light everywhere is identical.
    renderer
        .set_local_lights(Some(LocalLights {
            depth: [1000.0, 2000.0],
            ..scene.lights.clone()
        }))
        .map_err(err)?;
    let unclustered = frame(&mut renderer)?;
    let mismatched = clustered
        .iter()
        .zip(&unclustered)
        .filter(|(a, b)| a != b)
        .count();
    if mismatched != 0 {
        return Err(format!("{mismatched} bytes differ without clusters"));
    }
    println!("clustered and unclustered shading are byte-identical");
    let lit = clustered.iter().zip(&unlit).filter(|(a, b)| a != b).count();
    if lit * 4 < clustered.len() {
        return Err(format!("only {lit} bytes changed by the lights"));
    }

    // 4. Disabling restores the frame without lights.
    renderer.set_local_lights(None).map_err(err)?;
    if frame(&mut renderer)? != unlit {
        return Err("frame without lights changed after disabling them".into());
    }
    println!("lights off: frame identical to the frame before any light");

    if let Some(dir) = &out {
        write_ppm(&dir.join("hall-unlit.ppm"), w, h, &unlit)?;
        write_ppm(&dir.join("hall-lights.ppm"), w, h, &clustered)?;
    }
    println!("PASS clustered local lights");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("FAIL {message}");
            ExitCode::FAILURE
        }
    }
}
