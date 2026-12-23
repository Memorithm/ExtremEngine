//! Executed checks for screen-space occlusion and reflections on a real adapter.
//!
//! 1. Visibility of a floor in front of a long wall against the analytic
//!    form factor; an open floor and a lone sphere stay unoccluded.
//! 2. Occlusion leaves sunlight untouched, bit for bit, and only darkens
//!    ambient light.
//! 3. A mirror floor shows the pillar standing on it: each reflected point is
//!    compared with the radiance of the pillar where the analytic ray lands.
//!    Rays that meet nothing keep the environment, bit for bit. Checked for a
//!    regular mesh and for an imported surface.
//! 4. Turning both effects off restores the previous radiance bit for bit.
//! 5. The temporal resolve averages the ray pattern of successive frames, and
//!    both effects follow its internal resolution.
//! 6. A lit scene without and with the effects, written as PPM.
//!
//! Usage: `cargo run -p extrem_gpu --example screen_space -- [out-dir]`
use extrem_gpu::{
    AmbientOcclusion, EnvironmentCube, EnvironmentLighting, EnvironmentSource, FramePass,
    GltfMaterial, ImportedDraw, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex,
    PbrMaterial, PhysicalSky, PostProcess, ScreenReflections, SurfacePattern, TemporalSettings,
    TexturedGeometry,
};
use extrem_reference::{Camera, Shape};
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Rgb = [f32; 3];
type Radiance = Vec<[f32; 4]>;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const NEAR: f32 = 0.05;

struct Scene {
    camera: Camera,
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
}

impl Scene {
    fn new(position: Rgb, target: Rgb) -> Self {
        Self {
            camera: Camera {
                position,
                target,
                up: [0.0, 1.0, 0.0],
                fov_y: 55f32.to_radians(),
            },
            draws: Vec::new(),
            materials: Vec::new(),
        }
    }

    fn add(
        &mut self,
        shape: &Shape,
        at: Rgb,
        base: Rgb,
        metallic: f32,
        roughness: f32,
    ) -> Result<()> {
        let vertices = shape
            .positions
            .iter()
            .map(|&position| MeshVertex {
                position,
                color: [1.0; 3],
            })
            .collect();
        let mut model = [0.0; 16];
        for i in [0, 5, 10, 15] {
            model[i] = 1.0;
        }
        model[12..15].copy_from_slice(&at);
        self.draws.push(MeshDraw {
            mesh: MeshData::new_with_normals(
                vertices,
                shape.normals.clone(),
                shape.indices.clone(),
            )?,
            model,
            color: [base[0], base[1], base[2], 1.0],
            shininess: 0.0,
        });
        self.materials.push(Some(PbrMaterial {
            roughness,
            metallic,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }));
        Ok(())
    }

    fn matrix(&self) -> [f32; 16] {
        self.camera
            .view_projection(WIDTH as f32 / HEIGHT as f32, NEAR, 200.0)
            .data
    }

    fn render(&self, gpu: &mut MeshRenderer, light: MeshLight) -> Result<Radiance> {
        gpu.render_materials(
            Some(self.matrix()),
            self.camera.position,
            light,
            &self.draws,
            &self.materials,
        )?;
        Ok(gpu.read_radiance()?)
    }

    /// Pixel index of a world point, when it is on screen.
    fn pixel(&self, p: Rgb) -> Option<usize> {
        let m = self.matrix();
        let c: [f32; 4] =
            std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
        let x = (c[0] / c[3] * 0.5 + 0.5) * WIDTH as f32;
        let y = (0.5 - c[1] / c[3] * 0.5) * HEIGHT as f32;
        ((0.0..WIDTH as f32).contains(&x) && (0.0..HEIGHT as f32).contains(&y))
            .then_some(y as usize * WIDTH as usize + x as usize)
    }
}

fn light(intensity: f32, ambient: f32) -> MeshLight {
    MeshLight {
        direction_to_light: [0.4, 0.8, 0.45],
        color: [1.0, 0.96, 0.9],
        intensity,
        ambient,
        specular_intensity: 1.0,
    }
}

fn renderer() -> Result<MeshRenderer> {
    let mut gpu = MeshRenderer::headless_developed(WIDTH, HEIGHT, PostProcess::default())?;
    gpu.set_surface_maps(None, true)?;
    Ok(gpu)
}

fn ensure(condition: bool, message: impl Into<String>) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into().into())
    }
}

fn bits(image: &Radiance) -> Vec<[u32; 4]> {
    image.iter().map(|p| p.map(f32::to_bits)).collect()
}

fn floor() -> Shape {
    Shape::cuboid([60.0, 1.0, 60.0])
}

fn visibility(gpu: &mut MeshRenderer) -> Result<()> {
    const WALL: f32 = 2.0;
    // A reach far beyond the wall leaves the plain form factor to compare with.
    gpu.set_ambient_occlusion(Some(AmbientOcclusion {
        radius: 400.0,
        slices: 4,
        steps: 32,
    }))?;
    let mut scene = Scene::new([0.0, 3.0, 6.5], [0.0, 0.6, 0.0]);
    scene.add(&floor(), [0.0, -0.5, 0.0], [0.5; 3], 0.0, 0.9)?;
    scene.render(gpu, light(1.0, 0.3))?;
    let open = gpu.read_ambient_visibility()?;
    let lowest = open.iter().copied().fold(1.0f32, f32::min);
    ensure(
        lowest > 0.999,
        format!("open floor is occluded: {lowest:.4}"),
    )?;
    ensure(
        gpu.last_frame_passes().windows(3).any(|p| {
            p == [
                FramePass::GeometryPrepass,
                FramePass::AmbientOcclusion,
                FramePass::Opaque,
            ]
        }),
        "occlusion pass order",
    )?;

    scene.add(
        &Shape::cuboid([60.0, WALL, 1.0]),
        [0.0, 0.5 * WALL, -0.5],
        [0.5; 3],
        0.0,
        0.9,
    )?;
    scene.render(gpu, light(1.0, 0.3))?;
    let map = gpu.read_ambient_visibility()?;
    let mut worst = 0.0f32;
    for z in [0.1f32, 0.25, 0.5, 1.0, 2.0, 3.0] {
        let index = scene.pixel([0.0, 0.0, z]).ok_or("floor point off screen")?;
        let expected = 1.0 - 0.5 * (1.0 - z / (z * z + WALL * WALL).sqrt());
        let error = (map[index] - expected).abs();
        println!(
            "  floor {z:.2} m from the wall: visibility {:.3}, analytic {expected:.3}",
            map[index]
        );
        worst = worst.max(error);
    }
    ensure(worst < 0.05, format!("visibility error {worst:.3}"))?;

    let mut ball = Scene::new([0.0, 0.0, 4.0], [0.0; 3]);
    ball.add(&Shape::sphere(1.0, 96, 48), [0.0; 3], [0.5; 3], 0.0, 0.9)?;
    ball.render(gpu, light(1.0, 0.3))?;
    let convex = gpu.read_ambient_visibility()?;
    let lowest = convex.iter().copied().fold(1.0f32, f32::min);
    ensure(
        lowest > 0.97,
        format!("convex sphere is occluded: {lowest:.4}"),
    )?;
    gpu.set_ambient_occlusion(None)?;
    println!(
        "PASS visibility: wall form factor within {worst:.3}, open floor 1.000, sphere {lowest:.3}"
    );
    Ok(())
}

fn direct_light(gpu: &mut MeshRenderer) -> Result<()> {
    let mut scene = Scene::new([2.0, 2.0, 5.0], [0.0, 0.5, 0.0]);
    scene.add(&floor(), [0.0, -0.5, 0.0], [0.5; 3], 0.0, 0.9)?;
    scene.add(
        &Shape::cuboid([1.0, 1.4, 1.0]),
        [0.0, 0.7, 0.0],
        [0.7, 0.3, 0.2],
        0.0,
        0.6,
    )?;
    gpu.set_background([0.0; 3])?;
    let sun = scene.render(gpu, light(3.0, 0.0))?;
    let ambient = scene.render(gpu, light(0.0, 0.4))?;
    gpu.set_ambient_occlusion(Some(AmbientOcclusion::default()))?;
    ensure(
        bits(&sun) == bits(&scene.render(gpu, light(3.0, 0.0))?),
        "occlusion changed direct light",
    )?;
    let occluded = scene.render(gpu, light(0.0, 0.4))?;
    let foot = scene.pixel([0.0, 0.0, 0.6]).ok_or("foot off screen")?;
    let far = scene.pixel([2.6, 0.0, 1.5]).ok_or("floor off screen")?;
    ensure(
        ambient.iter().zip(&occluded).all(|(a, b)| b[1] <= a[1]),
        "occlusion brightened ambient light",
    )?;
    let (near, open) = (
        occluded[foot][1] / ambient[foot][1],
        occluded[far][1] / ambient[far][1],
    );
    ensure(near < 0.85 && open > 0.98, format!("{near:.3} {open:.3}"))?;
    gpu.set_ambient_occlusion(None)?;
    ensure(
        bits(&ambient) == bits(&scene.render(gpu, light(0.0, 0.4))?),
        "occlusion left traces after release",
    )?;
    println!(
        "PASS direct light identical with occlusion; ambient x{near:.3} at the foot of a box, x{open:.3} in the open; release restores the image"
    );
    Ok(())
}

fn sky(d: Rgb) -> Rgb {
    let up = d[1].max(0.0);
    [0.35 + 0.2 * up, 0.5 + 0.3 * up, 0.8 + 0.4 * up]
}

/// The mirror floor as an imported surface.
fn imported_floor() -> Result<ImportedDraw> {
    let shape = floor();
    let vertices = shape
        .positions
        .iter()
        .map(|&position| MeshVertex {
            position,
            color: [1.0; 3],
        })
        .collect();
    let uvs = shape.positions.iter().map(|p| [p[0], p[2]]).collect();
    let mesh = MeshData::new_with_normals(vertices, shape.normals.clone(), shape.indices.clone())?;
    let mut model = [0.0; 16];
    for i in [0, 5, 10, 15] {
        model[i] = 1.0;
    }
    model[13] = -0.5;
    Ok(ImportedDraw {
        geometry: TexturedGeometry::new(mesh, uvs)?,
        material: Arc::new(GltfMaterial {
            metallic_factor: 1.0,
            roughness_factor: 0.08,
            ..GltfMaterial::default()
        }),
        model,
    })
}

fn reflections(gpu: &mut MeshRenderer, imported: bool) -> Result<()> {
    ensure(
        MeshRenderer::headless(8, 8)?
            .set_screen_reflections(Some(ScreenReflections::default()))
            .is_err(),
        "reflections need a developed renderer",
    )?;
    let mut scene = Scene::new([0.0, 1.6, 5.0], [0.0, 0.5, 0.0]);
    scene.add(&floor(), [0.0, -0.5, 0.0], [1.0; 3], 1.0, 0.08)?;
    // An image finish without a map is even; the plain metal one is brushed.
    if let Some(Some(finish)) = scene.materials.last_mut() {
        finish.pattern = SurfacePattern::Image;
    }
    if imported {
        scene.draws.clear();
        scene.materials.clear();
        gpu.set_imported_draws(&[imported_floor()?])?;
    }
    let (half, top, front) = (0.8f32, 1.5f32, 0.4f32);
    scene.add(
        &Shape::cuboid([2.0 * half, top, 2.0 * front]),
        [0.0, 0.5 * top, 0.0],
        [0.8, 0.12, 0.06],
        0.0,
        0.9,
    )?;
    gpu.set_environment_lighting(Some(EnvironmentLighting::new(EnvironmentSource::Cube(
        Arc::new(EnvironmentCube::from_fn(64, sky)?),
    ))))?;
    let dim = light(0.0, 0.0);
    let before = scene.render(gpu, dim)?;
    gpu.set_screen_reflections(Some(ScreenReflections::default()))?;
    let after = scene.render(gpu, dim)?;
    ensure(
        gpu.last_frame_passes().windows(3).any(|p| {
            p == [
                FramePass::Opaque,
                FramePass::ScreenReflections,
                FramePass::Lens,
            ]
        }),
        "reflection pass order",
    )?;

    let eye = scene.camera.position;
    let (mut hits, mut misses) = (0, 0);
    let (mut worst, mut missing) = (0.0f32, f32::INFINITY);
    for step_z in 0..24 {
        for step_x in 0..41 {
            let p = [
                -3.0 + step_x as f32 * 0.15,
                0.0,
                front + 0.05 + step_z as f32 * 0.12,
            ];
            let Some(index) = scene.pixel(p) else {
                continue;
            };
            let d = [p[0] - eye[0], eye[1], p[2] - eye[2]];
            // Where the mirrored ray crosses the plane of the pillar's front.
            let t = (front - p[2]) / d[2];
            let q = [p[0] + d[0] * t, d[1] * t, front];
            let margin = 0.12;
            if q[0].abs() < half - margin && (margin..top - margin).contains(&q[1]) {
                let Some(source) = scene.pixel(q) else {
                    continue;
                };
                for c in 0..3 {
                    let error = (after[index][c] - before[source][c]).abs() / before[source][0];
                    worst = worst.max(error);
                }
                missing = missing.min(before[index][2] / before[source][2]);
                hits += 1;
            } else if q[0].abs() > half + 0.3 || q[1] > top + 0.4 {
                ensure(
                    after[index].map(f32::to_bits) == before[index].map(f32::to_bits),
                    format!("a ray without a hit changed the floor at {p:?}"),
                )?;
                misses += 1;
            }
        }
    }
    ensure(hits > 50 && misses > 50, format!("{hits} {misses}"))?;
    ensure(worst < 0.06, format!("reflected radiance error {worst:.3}"))?;
    ensure(missing > 2.0, "the environment alone already matched")?;

    // Every surface above the roughness limit keeps the environment.
    gpu.set_screen_reflections(Some(ScreenReflections {
        max_roughness: 0.05,
        ..ScreenReflections::default()
    }))?;
    ensure(
        bits(&before) == bits(&scene.render(gpu, dim)?),
        "roughness limit",
    )?;
    gpu.set_screen_reflections(Some(ScreenReflections::default()))?;
    scene.render(gpu, dim)?;
    gpu.set_screen_reflections(None)?;
    ensure(
        bits(&before) == bits(&scene.render(gpu, dim)?),
        "reflections left traces after release",
    )?;
    println!(
        "PASS {} mirror floor: {hits} reflected points within {:.1} % of the pillar's radiance, {misses} environment points unchanged, release restores the image",
        if imported { "imported" } else { "regular" },
        100.0 * worst
    );
    gpu.set_imported_draws(&[])?;
    Ok(())
}

fn accumulation(gpu: &mut MeshRenderer) -> Result<()> {
    let mut scene = Scene::new([0.0, 1.6, 5.0], [0.0, 0.5, 0.0]);
    scene.add(&floor(), [0.0, -0.5, 0.0], [1.0; 3], 1.0, 0.4)?;
    if let Some(Some(finish)) = scene.materials.last_mut() {
        finish.pattern = SurfacePattern::Image;
    }
    scene.add(
        &Shape::cuboid([1.6, 1.5, 0.8]),
        [0.0, 0.75, 0.0],
        [0.8, 0.12, 0.06],
        0.0,
        0.9,
    )?;
    let dim = light(0.0, 0.0);
    let still = TemporalSettings {
        phases: 1,
        sharpness: 0.0,
        clip_extent: 4.0,
        ..TemporalSettings::default()
    };
    let mut run = |rays: u32, feedback: f32, frames: u32| -> Result<Radiance> {
        gpu.set_ambient_occlusion(Some(AmbientOcclusion::default()))?;
        gpu.set_screen_reflections(Some(ScreenReflections {
            rays,
            ..ScreenReflections::default()
        }))?;
        gpu.set_temporal(Some(TemporalSettings { feedback, ..still }))?;
        let mut image = Vec::new();
        for _ in 0..frames {
            image = scene.render(gpu, dim)?;
        }
        gpu.set_temporal(None)?;
        Ok(image)
    };
    let reference = run(8, 0.05, 64)?;
    let single = run(2, 1.0, 1)?;
    let settled = run(2, 0.1, 32)?;
    // The floor in front of the pillar, where rough rays meet it.
    let mut pixels = Vec::new();
    for step in 0..20 {
        for x in [-0.6f32, -0.3, 0.0, 0.3, 0.6] {
            pixels.extend(scene.pixel([x, 0.0, 0.5 + step as f32 * 0.08]));
        }
    }
    let error = |image: &Radiance| {
        let sum: f32 = pixels
            .iter()
            .map(|&i| ((image[i][0] - reference[i][0]) / reference[i][0]).powi(2))
            .sum();
        (sum / pixels.len() as f32).sqrt()
    };
    let (one, many) = (error(&single), error(&settled));
    println!("  rough floor noise: {one:.4} in one frame, {many:.4} accumulated");
    ensure(many < 0.7 * one, "accumulation leaves the ray noise")?;

    gpu.set_temporal(Some(TemporalSettings {
        render_scale: 0.75,
        ..TemporalSettings::default()
    }))?;
    scene.render(gpu, dim)?;
    let (width, height) = gpu.render_extent();
    ensure(
        gpu.read_ambient_visibility()?.len() == (width * height) as usize,
        "visibility extent",
    )?;
    ensure(
        gpu.last_frame_passes().ends_with(&[
            FramePass::GeometryPrepass,
            FramePass::AmbientOcclusion,
            FramePass::Opaque,
            FramePass::ScreenReflections,
            FramePass::TemporalResolve,
            FramePass::Lens,
        ]),
        format!("temporal pass order {:?}", gpu.last_frame_passes()),
    )?;
    gpu.set_temporal(None)?;
    gpu.set_ambient_occlusion(None)?;
    gpu.set_screen_reflections(None)?;
    println!(
        "PASS accumulation: ray noise x{:.2}, effects at {width}x{height} inside {WIDTH}x{HEIGHT}",
        many / one
    );
    Ok(())
}

fn showcase(gpu: &mut MeshRenderer, out: Option<PathBuf>) -> Result<()> {
    let Some(out) = out else {
        return Ok(());
    };
    std::fs::create_dir_all(&out)?;
    let mut scene = Scene::new([0.6, 1.9, 5.2], [0.0, 0.7, 0.0]);
    scene.add(&floor(), [0.0, -0.5, 0.0], [0.09, 0.09, 0.1], 0.0, 0.16)?;
    let wall = Shape::cuboid([5.2, 2.8, 0.2]);
    scene.add(&wall, [0.0, 1.4, -1.8], [0.72, 0.68, 0.6], 0.0, 0.9)?;
    let side = Shape::cuboid([0.2, 2.8, 3.0]);
    scene.add(&side, [-2.5, 1.4, -0.3], [0.65, 0.16, 0.08], 0.0, 0.8)?;
    let block = Shape::cuboid([0.9, 1.3, 0.9]);
    scene.add(&block, [-1.2, 0.65, -0.7], [0.75, 0.74, 0.7], 0.0, 0.7)?;
    let ball = Shape::sphere(0.55, 64, 32);
    scene.add(&ball, [0.2, 0.55, 0.3], [0.95, 0.93, 0.9], 1.0, 0.1)?;
    scene.add(&ball, [1.6, 0.55, -0.4], [0.1, 0.3, 0.6], 0.0, 0.35)?;
    gpu.set_physical_sky(Some(PhysicalSky::earth([0.48, 0.6, 0.64])))?;
    gpu.set_environment_lighting(Some(EnvironmentLighting::new(
        EnvironmentSource::PhysicalSky,
    )))?;
    let stages: [(&str, bool, bool); 3] = [
        ("environment", false, false),
        ("occlusion", true, false),
        ("occlusion-reflections", true, true),
    ];
    for (name, occlusion, reflections) in stages {
        gpu.set_ambient_occlusion(occlusion.then(AmbientOcclusion::default))?;
        gpu.set_screen_reflections(reflections.then(ScreenReflections::default))?;
        scene.render(gpu, light(3.0, 0.3))?;
        let rgb: Vec<u8> = gpu
            .read_rgba()?
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut file = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
        file.extend(rgb);
        std::fs::write(out.join(format!("{name}.ppm")), file)?;
    }
    println!("PASS showcase written to {}", out.display());
    Ok(())
}

fn main() -> Result<()> {
    let out = std::env::args().nth(1).map(PathBuf::from);
    let mut gpu = renderer()?;
    visibility(&mut gpu)?;
    direct_light(&mut gpu)?;
    reflections(&mut gpu, false)?;
    reflections(&mut gpu, true)?;
    accumulation(&mut gpu)?;
    showcase(&mut gpu, out)
}
