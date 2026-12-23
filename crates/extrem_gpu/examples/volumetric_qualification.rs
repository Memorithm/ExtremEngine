//! Qualification of fog and clouds on the selected adapter.
//!
//! 1. A lit fog in front of a plane of known radiance matches the closed
//!    form of the CPU reference, inside and beyond the froxel volume.
//! 2. Sun shafts and a spotlight cone appear in the fog and follow shadows.
//! 3. A closed cloud deck darkens the ground, and partial coverage shades
//!    the matching fraction of it.
//! 4. Clouds reach the sky, the environment lighting, the irradiance
//!    probes and the exposure.
//! 5. Removing the media restores the frame byte for byte.
//!
//! An optional directory argument receives the showcase frames as PPM; a
//! second one restricts them to a comma-separated list of names.
use extrem_gpu::{
    CloudLayer, EnvironmentLighting, EnvironmentSource, Exposure, GltfMaterial, HeightFog,
    ImportedDraw, IrradianceProbes, LightColor, LightPower, LocalLight, LocalLightKind,
    LocalLights, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, Metering, PbrMaterial,
    PhysicalSky, PostProcess, ShadowCascades, SurfacePattern, TexturedGeometry, Transmission,
    Volumetrics,
};
use std::f32::consts::PI;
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

fn save(dir: &str, name: &str, r: &MeshRenderer, w: u32, h: u32) -> Outcome {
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

fn showcase(dir: &str, which: &str) -> Outcome {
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
                ..develop(Metering::Manual { stops: 0.0 })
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

const N: u32 = 128;

fn pixel(image: &[[f32; 4]], x: u32, y: u32) -> [f32; 3] {
    let p = image[(y * N + x) as usize];
    [p[0], p[1], p[2]]
}

/// Direction through a pixel centre of the square view along -Z.
fn view_ray(x: u32, y: u32, fov: f32) -> [f32; 3] {
    let k = (0.5 * fov).tan();
    let ndc = |v: u32| (v as f32 + 0.5) / N as f32 * 2.0 - 1.0;
    unit([ndc(x) * k, -ndc(y) * k, -1.0])
}

fn phase(g: f32, c: f32) -> f32 {
    (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * c).powf(1.5))
}

/// A wall facing the camera, `distance` metres away.
fn wall(distance: f32, color: [f32; 3]) -> Outcome<Scene> {
    let mut s = Scene::default();
    s.push(
        block([900.0, 900.0, 1.0], [0.0, 0.0, -distance - 0.5], color)?,
        material(SurfacePattern::Plain, 1.0),
    );
    Ok(s)
}

fn radiance(
    r: &mut MeshRenderer,
    scene: &Scene,
    eye: [f32; 3],
    light: MeshLight,
) -> Outcome<Vec<[f32; 4]>> {
    scene.render(r, eye, [0.0, 0.0, -1.0], 1.0, 1.0, light)?;
    r.read_radiance().map_err(err)
}

/// Check 1.
fn analytic_fog(r: &mut MeshRenderer) -> Outcome {
    let direction = unit([0.3, 0.5, -0.8]);
    let sunlit = MeshLight {
        direction_to_light: direction,
        intensity: 2.0,
        ..no_light()
    };
    let hazy = MeshLight {
        ambient: 0.4,
        ..no_light()
    };
    let uniform = HeightFog {
        visibility_m: 150.0,
        falloff_m: 0.0,
        range_m: 60.0,
        ..HeightFog::default()
    };
    let layered = HeightFog {
        visibility_m: 80.0,
        base_m: 1.0,
        falloff_m: 6.0,
        ..uniform
    };
    let mut worst = 0.0f32;
    for (name, fog, light, distance) in [
        ("uniform, sun", uniform, sunlit, 40.0),
        ("uniform, sun, beyond the froxels", uniform, sunlit, 140.0),
        ("layered, ambient", layered, hazy, 40.0),
        ("layered, ambient, beyond the froxels", layered, hazy, 140.0),
    ] {
        let eye = [0.0, 5.0, 0.0];
        let scene = wall(distance, [0.5; 3])?;
        r.set_volumetrics(None).map_err(err)?;
        let clear = radiance(r, &scene, eye, light)?;
        r.set_volumetrics(Some(Volumetrics {
            fog: Some(fog),
            ..Volumetrics::default()
        }))
        .map_err(err)?;
        let foggy = radiance(r, &scene, eye, light)?;
        for (x, y) in [(12, 20), (64, 64), (100, 40), (30, 90), (70, 118)] {
            let ray = view_ray(x, y, 1.0);
            let span = distance / -ray[2];
            let end = std::array::from_fn(|i| eye[i] + ray[i] * span);
            let t = (-fog.optical_depth(eye, end)).exp();
            let tint = [0.75, 0.88, 1.0].map(|t| t * light.ambient);
            for (c, &tint) in tint.iter().enumerate() {
                // Sky above, a ground reflecting a fifth of its light below.
                let lit = light.intensity * direction[1] / PI + tint;
                let mist = 0.5 * (tint + 0.2 * lit);
                let beam = light.intensity * phase(fog.anisotropy, dot(ray, direction));
                let source = fog.albedo[c] * (beam + mist);
                let expected = pixel(&clear, x, y)[c] * t + source * (1.0 - t);
                let measured = pixel(&foggy, x, y)[c];
                let error = (measured / expected - 1.0).abs();
                worst = worst.max(error);
                ensure(error < 0.03, || {
                    format!("{name}, pixel {x},{y},{c}: {measured} instead of {expected}")
                })?;
            }
        }
    }
    println!(
        "PASS fog radiance and transmittance match the closed form (worst error {:.2} %)",
        worst * 100.0
    );
    Ok(())
}

/// Check 1, seen through a clear pane halfway: the fog counts once.
fn glazed_fog(r: &mut MeshRenderer) -> Outcome {
    let vertices = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .map(|[x, y]| MeshVertex {
            position: [x, y, 0.0],
            color: [1.0; 3],
        })
        .to_vec();
    let pane =
        MeshData::new_with_normals(vertices, vec![[0.0, 0.0, 1.0]; 4], vec![0, 1, 2, 0, 2, 3])
            .map_err(err)?;
    let mut model = IDENTITY;
    (model[0], model[5], model[14]) = (30.0, 30.0, -20.0);
    let pane = ImportedDraw {
        geometry: TexturedGeometry::new(pane, vec![[0.0; 2]; 4]).map_err(err)?,
        material: Arc::new(GltfMaterial {
            metallic_factor: 0.0,
            roughness_factor: 0.0,
            ior: 1.0,
            transmission: Some(Transmission {
                factor: 1.0,
                texture: None,
            }),
            ..GltfMaterial::default()
        }),
        model,
    };
    // Much darker than the fog, so that counting it twice would show.
    let scene = wall(40.0, [0.05; 3])?;
    let light = MeshLight {
        ambient: 0.4,
        ..no_light()
    };
    let fog = HeightFog {
        visibility_m: 80.0,
        falloff_m: 0.0,
        ..HeightFog::default()
    };
    let mut kept = [0.0; 2];
    for (kept, fog) in kept.iter_mut().zip([None, Some(fog)]) {
        r.set_volumetrics(fog.map(|fog| Volumetrics {
            fog: Some(fog),
            ..Volumetrics::default()
        }))
        .map_err(err)?;
        r.set_imported_draws(&[]).map_err(err)?;
        let open = pixel(&radiance(r, &scene, [0.0; 3], light)?, 64, 64)[1];
        r.set_imported_draws(std::slice::from_ref(&pane))
            .map_err(err)?;
        *kept = pixel(&radiance(r, &scene, [0.0; 3], light)?, 64, 64)[1] / open;
    }
    r.set_imported_draws(&[]).map_err(err)?;
    ensure((kept[1] - kept[0]).abs() < 0.03, || {
        format!("a clear pane keeps {kept:?} of the light without and with fog")
    })?;
    println!(
        "PASS a clear pane leaves the fog behind it unchanged ({:.3} against {:.3} without fog)",
        kept[1], kept[0]
    );
    Ok(())
}

/// Check 2.
fn light_shapes(r: &mut MeshRenderer) -> Outcome {
    let black = [0.0; 3];
    let fog = HeightFog {
        visibility_m: 120.0,
        falloff_m: 0.0,
        ambient: 0.0,
        anisotropy: 0.0,
        range_m: 60.0,
        samples: 4,
        ..HeightFog::default()
    };
    let media = Some(Volumetrics {
        fog: Some(fog),
        ..Volumetrics::default()
    });
    r.set_volumetrics(media).map_err(err)?;
    // A roof over the left half keeps the sun out of the air below it.
    let mut scene = wall(40.0, black)?;
    let plain = material(SurfacePattern::Plain, 1.0);
    scene.push(ground(60.0, black)?, plain);
    scene.push(
        block([40.0, 0.5, 80.0], [-20.0, 25.0, -10.0], black)?,
        plain,
    );
    let sun = MeshLight {
        intensity: 3.0,
        ..no_light()
    };
    let eye = [0.0, 6.0, 0.0];
    r.set_surface_maps(None, true).map_err(err)?;
    let image = radiance(r, &scene, eye, sun)?;
    let (dark, lit) = (pixel(&image, 24, 64)[1], pixel(&image, 104, 64)[1]);
    let ray = view_ray(104, 64, 1.0);
    let t = (-fog.extinction() * 40.0 / -ray[2]).exp();
    let expected = fog.albedo[1] * sun.intensity / (4.0 * PI) * (1.0 - t);
    ensure((lit / expected - 1.0).abs() < 0.05, || {
        format!("sunlit air: {lit} instead of {expected}")
    })?;
    ensure(dark < 0.05 * lit, || {
        format!("shaded air: {dark} against {lit}")
    })?;
    println!("PASS sunlight in the fog stops at the shadow (lit {lit:.4}, shaded {dark:.4})");

    // A lamp above the view shining down, then a box in its beam.
    let lamp = |shadow| LocalLights {
        lights: vec![LocalLight {
            shadow,
            ..spot([0.0, 14.0, -15.0], [0.0, -1.0, 0.0], 6500.0, 1)
        }],
        ev100: 5.0,
        ..LocalLights::default()
    };
    let mut scene = wall(40.0, black)?;
    scene.push(block([3.0, 0.4, 3.0], [0.0, 9.5, -15.0], black)?, plain);
    let mut below = [0.0; 2];
    let mut beside = 0.0;
    for (i, shadow) in [None, Some(1)].into_iter().enumerate() {
        r.set_local_lights(Some(lamp(shadow))).map_err(err)?;
        let image = radiance(r, &scene, eye, no_light())?;
        below[i] = pixel(&image, 64, 58)[1];
        beside = pixel(&image, 110, 58)[1];
    }
    r.set_local_lights(None).map_err(err)?;
    r.set_surface_maps(None, false).map_err(err)?;
    let [open, blocked] = below;
    ensure(open > 1e-3 && beside < 0.02 * open, || {
        format!("spot cone: {open} inside, {beside} outside")
    })?;
    ensure(blocked < 0.1 * open, || {
        format!("spot cone under the box: {blocked} against {open}")
    })?;
    println!("PASS the spotlight cone shows in the fog and stops at the box");
    Ok(())
}

/// Checks 3 and 4.
fn clouds(r: &mut MeshRenderer) -> Outcome {
    // One world unit is ten metres: the view spans several clouds.
    let sky = PhysicalSky {
        metres_per_unit: 10.0,
        exposure: Exposure::Manual { ev100: 14.0 },
        ..PhysicalSky::earth(sun(80.0, 0.0))
    };
    let layer = |coverage| CloudLayer {
        coverage,
        base_m: 9000.0,
        shadow_extent_m: 12_000.0,
        ..CloudLayer::default()
    };
    let media = |coverage| {
        Some(Volumetrics {
            clouds: Some(layer(coverage)),
            ..Volumetrics::default()
        })
    };
    r.set_physical_sky(Some(sky)).map_err(err)?;
    let mut plain = Scene::default();
    plain.push(
        ground(850.0, [0.5; 3])?,
        material(SurfacePattern::Plain, 1.0),
    );
    let mean = |r: &mut MeshRenderer, coverage: Option<f32>| -> Outcome<f32> {
        r.set_volumetrics(coverage.and_then(media)).map_err(err)?;
        let light = no_light();
        plain.render(r, [0.0, 800.0, 0.0], [0.0, -1.0, -1e-3], 1.4, 1.0, light)?;
        let image = r.read_radiance().map_err(err)?;
        Ok(image.iter().map(|p| p[1]).sum::<f32>() / image.len() as f32)
    };
    let clear = mean(r, None)?;
    let closed = mean(r, Some(1.0))?;
    ensure(closed < 0.6 * clear, || {
        format!("closed deck: {closed} against {clear}")
    })?;
    let mut previous = clear;
    let mut shares = Vec::new();
    for coverage in [0.25, 0.5, 0.75] {
        let value = mean(r, Some(coverage))?;
        // The view holds a few clouds only, hence the wide tolerance.
        let share = (clear - value) / (clear - closed);
        ensure(value < previous && (share - coverage).abs() < 0.2, || {
            format!("coverage {coverage}: {share} of the ground is shaded")
        })?;
        previous = value;
        shares.push(format!("{share:.2}"));
    }
    println!(
        "PASS cloud shadows darken the ground with coverage (0.25, 0.50, 0.75 -> {})",
        shares.join(", ")
    );

    // The same ground under image-based lighting only: the closed deck
    // replaces a blue sky by a grey one, and the exposure opens up.
    r.set_environment_lighting(Some(EnvironmentLighting {
        source: EnvironmentSource::PhysicalSky,
        intensity: 1.0,
        probes: Vec::new(),
    }))
    .map_err(err)?;
    r.set_physical_sky(Some(PhysicalSky {
        exposure: Exposure::Auto { compensation: 0.0 },
        ..PhysicalSky::earth(sun(35.0, 180.0))
    }))
    .map_err(err)?;
    let mut scene = wall(30.0, [0.5; 3])?;
    scene.push(dome(900.0)?, material(SurfacePattern::Sky, 1.0));
    let mut tints = Vec::new();
    let mut skies = Vec::new();
    let mut stops = Vec::new();
    for coverage in [None, Some(1.0)] {
        r.set_volumetrics(coverage.map(|c| Volumetrics {
            clouds: Some(CloudLayer {
                coverage: c,
                ..CloudLayer::default()
            }),
            ..Volumetrics::default()
        }))
        .map_err(err)?;
        // The wall turns its back to the sun.
        scene.render(r, [0.0; 3], [0.0, 0.0, -1.0], 1.0, 1.0, no_light())?;
        let p = pixel(&r.read_radiance().map_err(err)?, 64, 64);
        tints.push(p[2] / p[0]);
        scene.render(r, [0.0; 3], [0.0, 1.0, 1.0], 1.0, 1.0, no_light())?;
        let p = pixel(&r.read_radiance().map_err(err)?, 64, 64);
        skies.push(p[2] / p[0]);
        stops.push(r.physical_sky_state(0.0).map_or(0.0, |s| s.ev100));
    }
    ensure(skies[1] < 0.7 * skies[0], || format!("sky tint {skies:?}"))?;
    ensure(tints[1] < 0.8 * tints[0], || {
        format!("image-based light tint {tints:?}")
    })?;
    ensure(stops[1] < stops[0] - 0.5, || format!("exposure {stops:?}"))?;
    println!(
        "PASS clouds reach the sky (blue/red {:.2} -> {:.2}), its image-based light ({:.2} -> {:.2}) and the exposure (EV {:.1} -> {:.1})",
        skies[0], skies[1], tints[0], tints[1], stops[0], stops[1]
    );
    r.set_volumetrics(None).map_err(err)?;
    r.set_environment_lighting(None).map_err(err)?;
    r.set_physical_sky(None).map_err(err)
}

/// Check 4, for the irradiance probes: light bounced by the ground and light
/// received from the sky, without clouds and below a closed deck.
fn probes(r: &mut MeshRenderer) -> Outcome {
    let mut scene = Scene::default();
    scene.push(
        ground(100.0, [0.5; 3])?,
        material(SurfacePattern::Plain, 1.0),
    );
    r.set_physical_sky(Some(PhysicalSky {
        exposure: Exposure::Manual { ev100: 14.0 },
        ..PhysicalSky::earth(sun(60.0, 0.0))
    }))
    .map_err(err)?;
    let grid = IrradianceProbes::covering([-1.0, 2.0, -1.0], [1.0, 4.0, 1.0], 2.0).map_err(err)?;
    r.set_irradiance_probes(Some(grid)).map_err(err)?;
    let mut seen = Vec::new();
    for clouds in [None, Some(1.0)] {
        r.set_volumetrics(clouds.map(|coverage| Volumetrics {
            clouds: Some(CloudLayer {
                coverage,
                ..CloudLayer::default()
            }),
            ..Volumetrics::default()
        }))
        .map_err(err)?;
        let mut frames = 0;
        while frames == 0 || !r.irradiance_probes_settled() {
            ensure(frames < 500, || "the probe grid never settles".into())?;
            scene.render(r, [0.0, 3.0, 8.0], [0.0, -0.2, -1.0], 1.0, 1.0, no_light())?;
            frames += 1;
        }
        let probe = r.read_irradiance_probes().map_err(err)?[0];
        let along = |y: f32, c: usize| {
            0.282_095 * probe.harmonics[0][c] + 0.488_603 * y * probe.harmonics[1][c]
        };
        seen.push((along(-1.0, 1), along(1.0, 2) / along(1.0, 0)));
    }
    r.set_irradiance_probes(None).map_err(err)?;
    r.set_volumetrics(None).map_err(err)?;
    r.set_physical_sky(None).map_err(err)?;
    let [(clear, blue), (closed, grey)] = seen[..] else {
        return Err("missing probe states".into());
    };
    ensure(closed < 0.4 * clear && closed > 0.0, || {
        format!("light bounced under the deck: {closed} against {clear}")
    })?;
    ensure(grey < 0.8 * blue, || {
        format!("sky seen by the probes: blue/red {grey} against {blue}")
    })?;
    println!(
        "PASS clouds reach the irradiance probes (bounce {clear:.3} -> {closed:.3}, blue/red {blue:.2} -> {grey:.2})"
    );
    Ok(())
}

/// Check 5.
fn restoration(r: &mut MeshRenderer) -> Outcome {
    let mut scene = wall(40.0, [0.4, 0.5, 0.6])?;
    scene.push(dome(900.0)?, material(SurfacePattern::Sky, 1.0));
    let light = MeshLight::default();
    let mut frames = Vec::new();
    for physical in [None, Some(PhysicalSky::earth(sun(30.0, 40.0)))] {
        r.set_physical_sky(physical).map_err(err)?;
        for media in [
            None,
            Some(Volumetrics {
                fog: Some(HeightFog::default()),
                clouds: Some(CloudLayer::default()),
                time_s: 5.0,
            }),
            None,
        ] {
            r.set_volumetrics(media).map_err(err)?;
            scene.render(r, [0.0; 3], [0.4, 0.5, -1.0], 1.2, 1.0, light)?;
            frames.push(r.read_rgba().map_err(err)?);
        }
    }
    for set in frames.chunks_exact(3) {
        ensure(set[0] != set[1], || "the media changed nothing".into())?;
        ensure(set[0] == set[2], || {
            "a frame differs after the media were removed".into()
        })?;
    }
    println!("PASS removing the media restores every byte");
    Ok(())
}

fn run() -> Outcome {
    let mut r = MeshRenderer::headless_developed(N, N, develop(Metering::Manual { stops: 0.0 }))
        .map_err(err)?;
    analytic_fog(&mut r)?;
    glazed_fog(&mut r)?;
    light_shapes(&mut r)?;
    restoration(&mut r)?;
    clouds(&mut r)?;
    probes(&mut r)?;
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        return Ok(());
    };
    let which = args.next().unwrap_or_default();
    showcase(&dir, &which)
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
