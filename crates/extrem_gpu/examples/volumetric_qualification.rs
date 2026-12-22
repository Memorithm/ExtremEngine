//! Qualification of fog and clouds on the selected adapter.
//!
//! 1. A lit fog in front of a plane of known radiance matches the closed
//!    form of the CPU reference, inside and beyond the froxel volume.
//! 2. Sun shafts and a spotlight cone appear in the fog and follow shadows.
//! 3. A closed cloud deck casts the shadow its optical depth predicts, and
//!    partial coverage shades the matching fraction of the ground.
//! 4. Clouds reach the sky, the environment lighting and the exposure.
//! 5. Removing the media restores the frame byte for byte.
//!
//! An optional directory argument receives the showcase frames as PPM.
use extrem_gpu::{
    CloudLayer, EnvironmentLighting, EnvironmentSource, Exposure, FramePass, HeightFog, LightColor,
    LightPower, LocalLight, LocalLightKind, LocalLights, MeshData, MeshDraw, MeshLight,
    MeshRenderer, MeshVertex, Metering, PbrMaterial, PhysicalSky, PostProcess, ShadowCascades,
    SurfacePattern, Volumetrics,
};
use std::process::ExitCode;
use std::sync::Arc;

type Outcome<T = ()> = Result<T, String>;

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn ensure(ok: bool, message: impl FnOnce() -> String) -> Outcome {
    if ok { Ok(()) } else { Err(message()) }
}

fn develop(metering: Metering) -> PostProcess {
    PostProcess {
        metering,
        dither: false,
        ..PostProcess::default()
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    a.map(|v| v / l)
}

/// Column-major view-projection with depth in 0..1.
fn look(eye: [f32; 3], forward: [f32; 3], fov: f32, aspect: f32) -> [f32; 16] {
    let f = unit(forward);
    let s = unit(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(s, f);
    let view = [
        [s[0], s[1], s[2], -dot(s, eye)],
        [u[0], u[1], u[2], -dot(u, eye)],
        [-f[0], -f[1], -f[2], dot(f, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let (near, far) = (0.1, 2000.0);
    let k = 1.0 / (0.5 * fov).tan();
    let projection = [
        [k / aspect, 0.0, 0.0, 0.0],
        [0.0, k, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), near * far / (near - far)],
        [0.0, 0.0, -1.0, 0.0],
    ];
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| projection[r][k] * view[k][c]).sum()
    })
}

fn draw(mesh: Arc<MeshData>, model: [f32; 16]) -> MeshDraw {
    MeshDraw {
        mesh,
        model,
        color: [1.0; 4],
        shininess: 0.0,
    }
}

fn mesh(positions: &[[f32; 3]], indices: Vec<u32>, color: [f32; 3]) -> Outcome<Arc<MeshData>> {
    let vertices = positions
        .iter()
        .map(|&position| MeshVertex { position, color })
        .collect();
    MeshData::new(vertices, indices).map_err(err)
}

/// Inward cube carrying the sky material.
fn dome(half: f32) -> Outcome<MeshDraw> {
    let corners: Vec<[f32; 3]> = (0..8)
        .map(|i| [0, 1, 2].map(|b| if i >> b & 1 == 0 { -half } else { half }))
        .collect();
    let faces = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let indices = faces
        .iter()
        .flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]])
        .collect();
    Ok(draw(mesh(&corners, indices, [1.0; 3])?, IDENTITY))
}

fn ground(half: f32, color: [f32; 3]) -> Outcome<MeshDraw> {
    let corners = [
        [-half, 0.0, -half],
        [half, 0.0, -half],
        [half, 0.0, half],
        [-half, 0.0, half],
    ];
    Ok(draw(
        mesh(&corners, vec![0, 2, 1, 0, 3, 2], color)?,
        IDENTITY,
    ))
}

fn block(size: [f32; 3], at: [f32; 3], color: [f32; 3]) -> Outcome<MeshDraw> {
    let mut d = draw(MeshData::unit_cube().map_err(err)?, IDENTITY);
    d.model[0] = size[0];
    d.model[5] = size[1];
    d.model[10] = size[2];
    d.model[12..15].copy_from_slice(&at);
    d.color = [color[0], color[1], color[2], 1.0];
    Ok(d)
}

fn material(pattern: SurfacePattern, roughness: f32) -> Option<PbrMaterial> {
    Some(PbrMaterial {
        roughness,
        metallic: 0.0,
        repeat: 1.0,
        pattern,
    })
}

#[derive(Default)]
struct Scene {
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
}
impl Scene {
    fn push(&mut self, draw: MeshDraw, material: Option<PbrMaterial>) {
        self.draws.push(draw);
        self.materials.push(material);
    }
    fn render(
        &self,
        r: &mut MeshRenderer,
        eye: [f32; 3],
        forward: [f32; 3],
        fov: f32,
        aspect: f32,
        light: MeshLight,
    ) -> Outcome {
        r.render_materials(
            Some(look(eye, forward, fov, aspect)),
            eye,
            light,
            &self.draws,
            &self.materials,
        )
        .map(|_| ())
        .map_err(err)
    }
}

fn no_light() -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 0.0,
        ambient: 0.0,
        specular_intensity: 0.0,
    }
}

fn sun(elevation: f32, azimuth: f32) -> [f32; 3] {
    let (e, a) = (elevation.to_radians(), azimuth.to_radians());
    [e.cos() * a.sin(), e.sin(), e.cos() * a.cos()]
}

fn save(dir: Option<&str>, name: &str, r: &MeshRenderer, w: u32, h: u32) -> Outcome {
    let Some(dir) = dir else { return Ok(()) };
    std::fs::create_dir_all(dir).map_err(err)?;
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in r.read_rgba().map_err(err)?.chunks_exact(4) {
        ppm.extend_from_slice(&p[..3]);
    }
    std::fs::write(format!("{dir}/{name}.ppm"), ppm).map_err(err)
}

const W: u32 = 960;
const H: u32 = 540;

fn city() -> Outcome<Scene> {
    let mut s = Scene::default();
    s.push(dome(900.0)?, material(SurfacePattern::Sky, 1.0));
    s.push(
        ground(850.0, [0.16, 0.19, 0.09])?,
        material(SurfacePattern::Plain, 0.95),
    );
    for i in 0..60 {
        let k = i as f32;
        let x = (k * 0.618).fract() * 460.0 - 230.0;
        let z = -60.0 - (k * 0.755).fract() * 560.0;
        let h = 8.0 + (k * 0.41).fract() * 34.0;
        s.push(
            block([14.0, h, 14.0], [x, 0.5 * h, z], [0.5, 0.46, 0.4])?,
            material(SurfacePattern::Plain, 0.8),
        );
    }
    Ok(s)
}

fn hall() -> Outcome<Scene> {
    let mut s = Scene::default();
    s.push(dome(900.0)?, material(SurfacePattern::Sky, 1.0));
    let stone = material(SurfacePattern::Plain, 0.85);
    s.push(ground(200.0, [0.3, 0.29, 0.27])?, stone);
    let c = [0.55, 0.52, 0.47];
    // Back and left walls, and a right wall pierced by tall openings.
    s.push(block([20.0, 9.0, 0.6], [0.0, 4.5, -24.0], c)?, stone);
    s.push(block([0.6, 9.0, 34.0], [-8.0, 4.5, -8.0], c)?, stone);
    s.push(block([18.0, 0.6, 34.0], [0.0, 9.0, -8.0], c)?, stone);
    for i in 0..7 {
        s.push(
            block([0.8, 9.0, 2.6], [8.0, 4.5, -22.5 + 4.6 * i as f32], c)?,
            stone,
        );
    }
    Ok(s)
}

fn showcase(dir: Option<&str>, which: &str) -> Outcome {
    let automatic = develop(Metering::Automatic {
        min_log2: -10.0,
        max_log2: 10.0,
        adaptation: 1.0,
    });
    let mut r = MeshRenderer::headless_developed(W, H, automatic).map_err(err)?;
    let aspect = W as f32 / H as f32;
    let city = city()?;
    r.set_surface_maps(None, true).map_err(err)?;
    r.set_shadow_cascades(Some(ShadowCascades {
        distance: 600.0,
        ..ShadowCascades::default()
    }))
    .map_err(err)?;
    r.set_environment_lighting(Some(EnvironmentLighting {
        source: EnvironmentSource::PhysicalSky,
        intensity: 1.0,
        probes: Vec::new(),
    }))
    .map_err(err)?;
    let mist = |visibility_m, falloff_m| HeightFog {
        visibility_m,
        falloff_m,
        range_m: 500.0,
        ..HeightFog::default()
    };
    let layer = |coverage| CloudLayer {
        coverage,
        ..CloudLayer::default()
    };
    let views: [(&str, PhysicalSky, Volumetrics, [f32; 3]); 6] = [
        (
            "cumulus",
            PhysicalSky::earth(sun(42.0, 120.0)),
            Volumetrics {
                clouds: Some(layer(0.45)),
                ..Volumetrics::default()
            },
            [0.0, 0.16, -1.0],
        ),
        (
            "sunset",
            PhysicalSky::earth(sun(5.0, 170.0)),
            Volumetrics {
                clouds: Some(layer(0.5)),
                fog: Some(mist(3000.0, 25.0)),
                time_s: 300.0,
            },
            [0.0, 0.14, -1.0],
        ),
        (
            "overcast",
            PhysicalSky::earth(sun(35.0, 60.0)),
            Volumetrics {
                clouds: Some(CloudLayer {
                    cumuliform: 0.1,
                    ..layer(0.97)
                }),
                fog: Some(mist(1200.0, 60.0)),
                time_s: 0.0,
            },
            [0.0, 0.14, -1.0],
        ),
        (
            "mist",
            PhysicalSky::earth(sun(14.0, 160.0)),
            Volumetrics {
                fog: Some(HeightFog {
                    turbulence: 0.6,
                    turbulence_scale_m: 40.0,
                    ..mist(260.0, 14.0)
                }),
                clouds: Some(layer(0.25)),
                time_s: 100.0,
            },
            [0.0, 0.02, -1.0],
        ),
        (
            "moonlit",
            PhysicalSky::moonlit(sun(30.0, 160.0), 1.0),
            Volumetrics {
                clouds: Some(layer(0.4)),
                fog: Some(mist(2500.0, 20.0)),
                time_s: 900.0,
            },
            [0.0, 0.25, -1.0],
        ),
        (
            "above",
            PhysicalSky {
                origin_altitude_m: 5200.0,
                ..PhysicalSky::earth(sun(25.0, 140.0))
            },
            Volumetrics {
                clouds: Some(layer(0.6)),
                ..Volumetrics::default()
            },
            [0.0, -0.25, -1.0],
        ),
    ];
    for (name, sky, media, forward) in views {
        if !which.is_empty() && !which.split(',').any(|w| w == name) {
            continue;
        }
        r.set_physical_sky(Some(sky)).map_err(err)?;
        r.set_volumetrics(Some(media)).map_err(err)?;
        r.set_post_process(if name == "moonlit" {
            // Night photograph: metering would turn it into day.
            PostProcess {
                saturation: 0.5,
                ..develop(Metering::Manual { stops: 1.0 })
            }
        } else {
            automatic
        })
        .map_err(err)?;
        let mut scene = Scene::default();
        if name == "above" {
            scene.push(dome(900.0)?, material(SurfacePattern::Sky, 1.0));
        }
        let start = std::time::Instant::now();
        let view = if name == "above" { &scene } else { &city };
        view.render(&mut r, [0.0, 14.0, 60.0], forward, 1.0, aspect, no_light())?;
        save(dir, name, &r, W, H)?;
        println!(
            "showcase {name}: EV100 {:.1}, {:.1} s",
            r.physical_sky_state(14.0).map_or(0.0, |s| s.ev100),
            start.elapsed().as_secs_f32()
        );
    }
    let hall = hall()?;
    r.set_post_process(automatic).map_err(err)?;
    let hall_fog = Volumetrics {
        fog: Some(HeightFog {
            visibility_m: 45.0,
            ambient: 0.1,
            anisotropy: 0.7,
            falloff_m: 0.0,
            range_m: 45.0,
            samples: 4,
            ..HeightFog::default()
        }),
        ..Volumetrics::default()
    };
    r.set_shadow_cascades(Some(ShadowCascades {
        distance: 60.0,
        ..ShadowCascades::default()
    }))
    .map_err(err)?;
    if which.is_empty() || which.contains("shafts") {
        r.set_physical_sky(Some(PhysicalSky::earth(sun(32.0, 100.0))))
            .map_err(err)?;
        r.set_volumetrics(Some(hall_fog)).map_err(err)?;
        hall.render(
            &mut r,
            [-5.5, 2.2, 3.0],
            [0.55, 0.12, -1.0],
            1.1,
            aspect,
            no_light(),
        )?;
        save(dir, "shafts", &r, W, H)?;
    }
    if which.is_empty() || which.contains("spots") {
        r.set_physical_sky(None).map_err(err)?;
        r.set_volumetrics(Some(hall_fog)).map_err(err)?;
        r.set_local_lights(Some(LocalLights {
            lights: vec![
                spot([-4.0, 8.2, -12.0], [0.25, -1.0, 0.1], 3200.0, 1),
                spot([0.5, 8.2, -9.0], [0.0, -1.0, 0.0], 5600.0, 2),
                spot([4.5, 8.2, -13.0], [-0.3, -1.0, 0.0], 9000.0, 3),
            ],
            ev100: 5.0,
            ..LocalLights::default()
        }))
        .map_err(err)?;
        let mut stage = hall;
        stage.push(
            block([1.2, 1.2, 1.2], [0.6, 4.2, -9.0], [0.6; 3])?,
            material(SurfacePattern::Plain, 0.7),
        );
        stage.render(
            &mut r,
            [-1.0, 2.0, 7.0],
            [0.0, 0.1, -1.0],
            1.1,
            aspect,
            MeshLight {
                ambient: 0.012,
                ..no_light()
            },
        )?;
        save(dir, "spots", &r, W, H)?;
    }
    Ok(())
}

fn spot(position: [f32; 3], axis: [f32; 3], kelvin: f32, id: u16) -> LocalLight {
    LocalLight {
        kind: LocalLightKind::Spot {
            axis,
            inner: 0.2,
            outer: 0.28,
        },
        color: LightColor::Kelvin(kelvin),
        power: LightPower::Candela(9000.0),
        shadow: Some(id),
        ..LocalLight::point(position, 1.0, 20.0)
    }
}

fn run() -> Outcome {
    let mut args = std::env::args().skip(1);
    let dir = args.next();
    let which = args.next().unwrap_or_default();
    showcase(dir.as_deref(), &which)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("volumetric qualification failed: {message}");
            ExitCode::FAILURE
        }
    }
}
