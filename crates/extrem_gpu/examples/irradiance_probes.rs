//! Executed checks for the global illumination probe grid on a real adapter.
//!
//! 1. Open sky: every probe reports the uniform sky.
//! 2. Integrating sphere: a light at the centre of a closed diffuse sphere
//!    has an exact solution for the light of all bounces together.
//! 3. Disabling the mode restores the previous radiance bit for bit.
//! 4. Two closed rooms share a thin wall, one is lit: the other stays dark.
//! 5. The wall is removed: the grid follows over a bounded number of frames,
//!    then stops costing a pass.
//! 6. Heightmap terrain lights the probes like the same ground given as a
//!    regular mesh, and a change of its level of detail costs nothing.
//!
//! Usage: `cargo run -p extrem_gpu --example irradiance_probes -- [out-dir]`
use extrem_gpu::{
    FramePass, HeightmapLayer, HeightmapPatch, HeightmapTile, IrradianceProbes, LightPower,
    LocalLight, LocalLights, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, Metering,
    PbrMaterial, PostProcess, ProbeState, SurfacePattern,
};
use extrem_reference::{Camera, Shape};
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const EV100: f32 = 6.0;

fn light(ambient: f32) -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 0.0,
        ambient,
        specular_intensity: 0.0,
    }
}

fn mesh(shape: &Shape, inside_out: bool) -> Result<Arc<MeshData>> {
    let vertices = shape
        .positions
        .iter()
        .map(|&position| MeshVertex {
            position,
            color: [1.0; 3],
        })
        .collect();
    let mut normals = shape.normals.clone();
    let mut indices = shape.indices.clone();
    if inside_out {
        for n in &mut normals {
            *n = n.map(|c| -c);
        }
        for triangle in indices.chunks_exact_mut(3) {
            triangle.swap(1, 2);
        }
    }
    Ok(MeshData::new_with_normals(vertices, normals, indices)?)
}

struct World {
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
}

impl World {
    fn new() -> Self {
        Self {
            draws: Vec::new(),
            materials: Vec::new(),
        }
    }

    fn add(&mut self, mesh: Arc<MeshData>, at: [f32; 3], color: [f32; 3]) {
        let [x, y, z] = at;
        self.draws.push(MeshDraw {
            mesh,
            model: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0,
            ],
            color: [color[0], color[1], color[2], 1.0],
            shininess: 0.0,
        });
        self.materials.push(Some(PbrMaterial {
            roughness: 1.0,
            metallic: 0.0,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }));
    }

    fn block(&mut self, size: [f32; 3], at: [f32; 3], color: [f32; 3]) -> Result<()> {
        self.add(mesh(&Shape::cuboid(size), false)?, at, color);
        Ok(())
    }
}

fn frame(gpu: &mut MeshRenderer, camera: &Camera, ambient: f32, world: &World) -> Result<()> {
    let view = camera.view_projection(WIDTH as f32 / HEIGHT as f32, 0.02, 100.0);
    gpu.render_materials(
        Some(view.data),
        camera.position,
        light(ambient),
        &world.draws,
        &world.materials,
    )?;
    Ok(())
}

/// Renders until the grid settles and returns the frames that took.
fn settle(gpu: &mut MeshRenderer, camera: &Camera, ambient: f32, world: &World) -> Result<u32> {
    let mut frames = 0;
    loop {
        frame(gpu, camera, ambient, world)?;
        frames += 1;
        if gpu.irradiance_probes_settled() {
            return Ok(frames);
        }
        if frames > 20_000 {
            return Err("the grid never settles".into());
        }
    }
}

fn mean(image: &[[f32; 4]]) -> f32 {
    image.iter().map(|c| c[0] + c[1] + c[2]).sum::<f32>() / (3 * image.len()) as f32
}

fn open_sky(gpu: &mut MeshRenderer, camera: &Camera) -> Result<()> {
    let sky = 0.4;
    let mut world = World::new();
    // Something to draw, far below the grid.
    world.block([0.1; 3], [0.0, -90.0, 0.0], [0.5; 3])?;
    gpu.set_irradiance_probes(Some(IrradianceProbes::covering([-1.0; 3], [1.0; 3], 1.0)?))?;
    settle(gpu, camera, sky, &world)?;
    let mut worst = 0.0f32;
    for probe in gpu.read_irradiance_probes()? {
        if probe.state != ProbeState::Lit {
            return Err(format!("open sky: probe {probe:?}").into());
        }
        // Constant band only: 0.282095 times the coefficient is the value.
        worst = worst.max((probe.harmonics[0][1] * 0.282_095 / sky - 1.0).abs());
        for coefficient in &probe.harmonics[1..] {
            worst = worst.max(coefficient[1].abs() / sky);
        }
    }
    println!("open sky: worst relative error {worst:.5}");
    if worst > 0.01 {
        return Err("open sky: probes do not report the sky".into());
    }
    Ok(())
}

fn integrating_sphere(gpu: &mut MeshRenderer, camera: &Camera) -> Result<()> {
    let (radius, albedo, lumens) = (2.0f32, 0.9f32, 400.0f32);
    let mut world = World::new();
    world.add(
        mesh(&Shape::sphere(radius, 64, 32), true)?,
        [0.0; 3],
        [albedo; 3],
    );
    // A range far beyond the sphere keeps the distance window at one.
    gpu.set_local_lights(Some(LocalLights {
        lights: vec![LocalLight::point([0.0; 3], lumens, 100.0)],
        ev100: EV100,
        ..LocalLights::default()
    }))?;
    gpu.set_irradiance_probes(Some(IrradianceProbes {
        hysteresis: 0.0,
        ..IrradianceProbes::covering([-1.9; 3], [1.9; 3], 0.8)?
    }))?;
    settle(gpu, camera, 0.0, &world)?;
    // Direct illuminance E0 is uniform; every bounce multiplies it by the
    // albedo, so the bounced illuminance is E0 · a / (1 − a).
    let exposure = 1.0 / (1.2 * EV100.exp2());
    let direct = lumens / (4.0 * std::f32::consts::PI * radius * radius);
    let expected = direct * albedo / (1.0 - albedo) / std::f32::consts::PI * exposure;
    let (mut lit, mut worst) = (0, 0.0f32);
    for probe in gpu.read_irradiance_probes()? {
        let distance = probe.position.iter().map(|c| c * c).sum::<f32>().sqrt();
        match probe.state {
            ProbeState::Lit if distance < radius => {
                lit += 1;
                worst = worst.max((probe.harmonics[0][1] * 0.282_095 / expected - 1.0).abs());
            }
            // Outside, probes are buried, moved in, or see little of the
            // shell's back; shading rejects the last by visibility.
            _ if distance > 0.95 * radius => {}
            _ => return Err(format!("integrating sphere: probe {probe:?}").into()),
        }
    }
    println!(
        "integrating sphere: bounced radiance {expected:.4}, {lit} probes within {:.2} %",
        100.0 * worst
    );
    if lit < 50 || worst > 0.025 {
        return Err("integrating sphere: wrong multi-bounce energy".into());
    }
    gpu.set_local_lights(None)?;
    gpu.set_irradiance_probes(None)?;
    Ok(())
}

/// Two 3 × 2.6 × 4 m rooms side by side, seen from inside through a camera
/// placed in one of them.
fn rooms(partition: bool) -> Result<World> {
    let mut world = World::new();
    let white = [0.75; 3];
    world.block([6.4, 0.2, 4.4], [0.0, -0.1, 0.0], [0.6, 0.5, 0.4])?;
    world.block([6.4, 0.2, 4.4], [0.0, 2.7, 0.0], white)?;
    world.block([6.4, 2.6, 0.2], [0.0, 1.3, -2.1], white)?;
    world.block([6.4, 2.6, 0.2], [0.0, 1.3, 2.1], white)?;
    world.block([0.2, 2.6, 4.0], [-3.1, 1.3, 0.0], [0.7, 0.15, 0.1])?;
    world.block([0.2, 2.6, 4.0], [3.1, 1.3, 0.0], white)?;
    if partition {
        world.block([0.15, 2.6, 4.0], [0.0, 1.3, 0.0], white)?;
    }
    Ok(world)
}

fn save(gpu: &MeshRenderer, out: Option<&PathBuf>, name: &str) -> Result<()> {
    if let Some(dir) = out {
        let rgba = gpu.read_rgba()?;
        let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
        for pixel in rgba.chunks_exact(4) {
            ppm.extend_from_slice(&pixel[..3]);
        }
        std::fs::write(dir.join(name), ppm)?;
    }
    Ok(())
}

fn two_rooms(gpu: &mut MeshRenderer, out: Option<&PathBuf>) -> Result<()> {
    let eye = |x: f32, target: f32| Camera {
        position: [x, 1.5, 1.7],
        target: [target, 1.1, -1.0],
        up: [0.0, 1.0, 0.0],
        fov_y: 70f32.to_radians(),
    };
    let (lit_side, dark_side) = (eye(-0.8, -1.8), eye(1.0, 1.4));
    let closed = rooms(true)?;
    gpu.set_local_lights(Some(LocalLights {
        lights: vec![LocalLight {
            shadow: Some(1),
            power: LightPower::Lumens(1600.0),
            ..LocalLight::point([-1.6, 2.2, 0.0], 1600.0, 12.0)
        }],
        ev100: EV100,
        ..LocalLights::default()
    }))?;
    frame(gpu, &lit_side, 0.0, &closed)?;
    let before = gpu.read_radiance()?;
    save(gpu, out, "rooms-direct.ppm")?;

    let settings = IrradianceProbes::covering([-3.0, 0.0, -2.0], [3.0, 2.6, 2.0], 0.65)?;
    gpu.set_irradiance_probes(Some(settings))?;
    let frames = settle(gpu, &lit_side, 0.0, &closed)?;
    println!(
        "two rooms: {} probes settle in {frames} frames of {}",
        settings.probe_count(),
        settings.probes_per_frame
    );
    let lit = mean(&gpu.read_radiance()?);
    save(gpu, out, "rooms-lit.ppm")?;
    gpu.set_irradiance_probes(None)?;
    frame(gpu, &lit_side, 0.0, &closed)?;
    let after = gpu.read_radiance()?;
    if after != before {
        return Err("disabled mode changes the radiance".into());
    }
    println!("disabled: radiance identical to the bit");
    gpu.set_irradiance_probes(Some(settings))?;
    settle(gpu, &lit_side, 0.0, &closed)?;

    frame(gpu, &dark_side, 0.0, &closed)?;
    if gpu
        .last_frame_passes()
        .contains(&FramePass::IrradianceProbes)
    {
        return Err("rooms: a settled grid still costs a pass".into());
    }
    let dark = gpu.read_radiance()?;
    let peak = dark
        .iter()
        .map(|c| c[0].max(c[1]).max(c[2]))
        .fold(0.0, f32::max);
    println!(
        "two rooms: lit side {lit:.4}, dark side mean {:.6}, peak {peak:.6} ({:.2} % of the lit side)",
        mean(&dark),
        100.0 * peak / lit
    );
    if lit < 1.1 * mean(&before) || peak > 0.01 * lit {
        return Err("two rooms: light leaks through the wall".into());
    }

    let open = rooms(false)?;
    let mut history = Vec::new();
    frame(gpu, &dark_side, 0.0, &open)?;
    history.push(mean(&gpu.read_radiance()?));
    let follow = settle(gpu, &dark_side, 0.0, &open)? + 1;
    history.push(mean(&gpu.read_radiance()?));
    save(gpu, out, "rooms-opened.ppm")?;
    println!(
        "wall removed: {:.4} after one frame, {:.4} settled after {follow} frames of {} probes",
        history[0], history[1], settings.probes_per_frame
    );
    if history[1] < 1.1 * history[0] {
        return Err("wall removed: the grid did not follow".into());
    }

    Ok(())
}

const QUADS: u32 = 16;
/// Linear value of the sRGB-encoded terrain colour, exact at both ends.
const GROUND: [f32; 3] = [1.0, 0.0, 1.0];

/// Gentle bumps, half a metre between samples, centred on the origin.
fn hill(x: i32, z: i32) -> f32 {
    0.3 * ((x as f32) * 0.7).sin() * ((z as f32) * 0.5).cos()
}

fn heightmap(stride: u32) -> Result<HeightmapLayer> {
    let apron = 4;
    let side = QUADS + 1 + 2 * apron;
    let at = |i: u32| (i % side) as i32 - apron as i32;
    let heights = (0..side * side)
        .map(|i| hill(at(i), at(i / side)))
        .collect();
    let samples = ((QUADS + 1) * (QUADS + 1)) as usize;
    let tile = HeightmapTile::new(
        [-4.0; 2],
        0.5,
        QUADS,
        apron,
        heights,
        vec![[255, 0, 255, 255]; samples],
        vec![0; (QUADS * QUADS) as usize],
    )?;
    let cells = 4;
    let per_side = QUADS / (cells * stride);
    Ok(HeightmapLayer {
        tiles: vec![Arc::new(tile)],
        patches: (0..per_side * per_side)
            .map(|i| HeightmapPatch {
                tile: 0,
                origin: [i % per_side, i / per_side].map(|p| p * cells * stride),
                stride,
            })
            .collect(),
        cells,
        skirt_depth: 0.0,
        material: Some(PbrMaterial {
            roughness: 1.0,
            metallic: 0.0,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }),
        shininess: 0.0,
    })
}

/// The ground of [`heightmap`] as an indexed mesh.
fn ground() -> Result<Arc<MeshData>> {
    let side = QUADS + 1;
    let (mut vertices, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..side * side {
        let (x, z) = ((i % side) as i32, (i / side) as i32);
        vertices.push(MeshVertex {
            position: [x as f32 * 0.5 - 4.0, hill(x, z), z as f32 * 0.5 - 4.0],
            color: [1.0; 3],
        });
        let n = [
            hill(x - 1, z) - hill(x + 1, z),
            1.0,
            hill(x, z - 1) - hill(x, z + 1),
        ];
        let length = n.iter().map(|c| c * c).sum::<f32>().sqrt();
        normals.push(n.map(|c| c / length));
        if x < QUADS as i32 && z < QUADS as i32 {
            let far = i + side + 1;
            indices.extend([i, i + side, far, i, far, i + 1]);
        }
    }
    Ok(MeshData::new_with_normals(vertices, normals, indices)?)
}

fn terrain(gpu: &mut MeshRenderer) -> Result<()> {
    let camera = Camera {
        position: [0.0, 2.0, 3.5],
        target: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        fov_y: 60f32.to_radians(),
    };
    gpu.set_local_lights(Some(LocalLights {
        lights: vec![LocalLight::point([1.0, 2.5, 0.0], 1600.0, 12.0)],
        ev100: EV100,
        ..LocalLights::default()
    }))?;
    let settings = IrradianceProbes::covering([-3.0, 0.6, -3.0], [3.0, 2.6, 3.0], 1.0)?;
    let mut world = World::new();
    world.add(ground()?, [0.0; 3], GROUND);
    gpu.set_irradiance_probes(Some(settings))?;
    settle(gpu, &camera, 0.05, &world)?;
    let expected = gpu.read_irradiance_probes()?;

    // A new grid, so nothing of the previous scene can remain.
    gpu.set_irradiance_probes(None)?;
    gpu.set_irradiance_probes(Some(settings))?;
    let mut layer = heightmap(1)?;
    gpu.set_heightmap(Some(&layer))?;
    let empty = World::new();
    settle(gpu, &camera, 0.05, &empty)?;
    let found = gpu.read_irradiance_probes()?;
    let scale = expected
        .iter()
        .flat_map(|p| p.harmonics[0])
        .fold(0.0f32, f32::max);
    let mut worst = 0.0f32;
    for (a, b) in expected.iter().zip(&found) {
        for (a, b) in a.harmonics.iter().zip(&b.harmonics) {
            for (a, b) in a.iter().zip(b) {
                worst = worst.max((a - b).abs() / scale);
            }
        }
    }
    // Red bounces off the ground; green only comes from the sky.
    let bounce = found
        .iter()
        .map(|p| p.harmonics[0][0] / p.harmonics[0][1].max(1e-6))
        .fold(0.0f32, f32::max);
    println!(
        "terrain: probes within {worst:.6} of the same mesh, red over green up to {bounce:.2}"
    );
    if worst > 0.01 || bounce < 1.2 {
        return Err("terrain: missing from the captures".into());
    }
    let tile = Arc::clone(&layer.tiles[0]);
    layer = heightmap(2)?;
    layer.tiles = vec![tile];
    gpu.set_heightmap(Some(&layer))?;
    frame(gpu, &camera, 0.05, &empty)?;
    if !gpu.irradiance_probes_settled() {
        return Err("terrain: a level of detail change restarts the grid".into());
    }
    gpu.set_heightmap(Some(&heightmap(2)?))?;
    frame(gpu, &camera, 0.05, &empty)?;
    if gpu.irradiance_probes_settled() {
        return Err("terrain: replaced samples leave the grid settled".into());
    }
    gpu.set_heightmap(None)?;
    gpu.set_local_lights(None)?;
    gpu.set_irradiance_probes(None)?;
    Ok(())
}

fn main() -> Result<()> {
    let out = std::env::args().nth(1).map(PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir)?;
    }
    let mut gpu = MeshRenderer::headless_developed(
        WIDTH,
        HEIGHT,
        PostProcess {
            metering: Metering::Manual { stops: 0.0 },
            glow: 0.0,
            dither: false,
            ..PostProcess::default()
        },
    )?;
    println!("adapter={}", gpu.adapter_description());
    gpu.set_background([0.0; 3])?;
    gpu.set_surface_maps(None, true)?;
    let centre = Camera {
        position: [0.0, 0.0, 0.5],
        target: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        fov_y: 60f32.to_radians(),
    };
    open_sky(&mut gpu, &centre)?;
    integrating_sphere(&mut gpu, &centre)?;
    terrain(&mut gpu)?;
    two_rooms(&mut gpu, out.as_ref())?;
    println!("irradiance probe qualification passed");
    Ok(())
}
