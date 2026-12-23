//! Renders every reference test scene twice, with the CPU path tracer and with
//! the real-time mesh renderer, and measures the perceptual distance.
//!
//! ```text
//! cargo run --release -p extrem_gpu --example reference_compare -- \
//!     [--size WxH] [--spp N] [--out DIR] [--summary FILE] \
//!     [--max-noise X] [--min-ssim X] [--max-mean-delta-e X] [--environment] \
//!     [--probes] [--occlusion] [--reflections]
//! ```
//!
//! `--environment` lights the real-time image with image-based lighting from
//! the scene's uniform sky instead of the flat ambient term. `--probes` adds
//! global illumination by a grid of irradiance probes, refreshed until settled.
//! `--occlusion` adds screen-space ambient occlusion and `--reflections`, which
//! needs `--environment`, screen-space reflections; the latter are compared
//! from linear radiance with the reference's own display transform.
//!
//! Prints one CSV row per scene. Writes `<scene>-reference.ppm`,
//! `<scene>-realtime.ppm`, `<scene>-delta-e.ppm` and `<scene>-reference.pfm`.
//! Exits with an error when a gate fails: the reference is not converged
//! enough, or the real-time image falls below the regression floor.
use extrem_gpu::{
    AmbientOcclusion, EnvironmentCube, EnvironmentLighting, EnvironmentSource, IrradianceProbes,
    MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, PbrMaterial, PostProcess,
    ScreenReflections, SurfacePattern,
};
use extrem_reference::{
    Comparison, DisplayImage, LinearImage, RenderSettings, Scene, compare, delta_e_map,
    render_converged, scenes,
};
use std::error::Error;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Gates {
    max_noise: f32,
    min_ssim: f32,
    max_mean_delta_e: f32,
}

/// Opt-in lighting of the real-time image.
#[derive(Clone, Copy, Default)]
struct Lighting {
    environment: bool,
    probes: bool,
    occlusion: bool,
    reflections: bool,
}

/// Same scene, real-time path: one draw and one physically based material per object.
fn realtime(
    scene: &Scene,
    width: u32,
    height: u32,
    lighting: Lighting,
) -> Result<(DisplayImage, String), Box<dyn Error>> {
    let mut gpu = if lighting.reflections {
        MeshRenderer::headless_developed(width, height, PostProcess::default())?
    } else {
        MeshRenderer::headless(width, height)?
    };
    if lighting.occlusion {
        gpu.set_ambient_occlusion(Some(AmbientOcclusion::default()))?;
    }
    if lighting.reflections {
        gpu.set_screen_reflections(Some(ScreenReflections::default()))?;
    }
    if lighting.environment {
        let cube = EnvironmentCube::uniform(16, scene.sky.radiance)?;
        gpu.set_environment_lighting(Some(EnvironmentLighting::new(EnvironmentSource::Cube(
            std::sync::Arc::new(cube),
        ))))?;
    }
    let adapter = gpu.adapter_description();
    gpu.set_surface_maps(None, true)?;
    // The clear colour bypasses shading: give it the stored value of the sky.
    let sky = scene.sky.radiance.map(|c| {
        let c = c.clamp(0.0, 1.0);
        if lighting.reflections {
            c
        } else if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    });
    gpu.set_background(sky)?;
    let mut draws = Vec::with_capacity(scene.objects.len());
    let mut materials = Vec::with_capacity(scene.objects.len());
    for object in &scene.objects {
        let shape = &object.shape;
        let vertices = shape
            .positions
            .iter()
            .map(|&position| MeshVertex {
                position,
                color: [1.0; 3],
            })
            .collect();
        let mesh =
            MeshData::new_with_normals(vertices, shape.normals.clone(), shape.indices.clone())?;
        let m = &object.material;
        draws.push(MeshDraw {
            mesh,
            model: object.model.data,
            color: [m.base_color[0], m.base_color[1], m.base_color[2], 1.0],
            shininess: 0.0,
        });
        materials.push(Some(PbrMaterial {
            roughness: m.roughness.clamp(0.08, 1.0),
            metallic: m.metallic,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }));
    }
    let sun = &scene.sun;
    let sky_mean = scene.sky.radiance.iter().sum::<f32>() / 3.0;
    let light = MeshLight {
        direction_to_light: sun.direction_to_light,
        color: sun.color,
        intensity: sun.intensity,
        ambient: sky_mean.clamp(0.0, 1.0),
        specular_intensity: 1.0,
    };
    let camera = scene
        .camera
        .view_projection(width as f32 / height as f32, 0.05, 100.0);
    if lighting.probes {
        // Half-metre probes around everything but the ground slab's far edges.
        gpu.set_irradiance_probes(Some(IrradianceProbes::covering(
            [-2.75, -0.1, -2.75],
            [2.75, 3.0, 2.75],
            0.5,
        )?))?;
    }
    loop {
        gpu.render_materials(
            Some(camera.data),
            scene.camera.position,
            light,
            &draws,
            &materials,
        )?;
        if gpu.irradiance_probes_settled() {
            break;
        }
    }
    if lighting.reflections {
        let pixels = gpu.read_radiance()?;
        let image = LinearImage {
            width,
            height,
            pixels: pixels.iter().map(|p| [p[0], p[1], p[2]]).collect(),
        };
        return Ok((image.to_display(1.0), adapter));
    }
    let rgba = gpu.read_rgba()?;
    Ok((DisplayImage::from_rgba(width, height, &rgba)?, adapter))
}

fn save(image: &DisplayImage, path: &Path) -> Result<(), Box<dyn Error>> {
    image.write_ppm(BufWriter::new(File::create(path)?))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut settings = RenderSettings::new(320, 180, 512);
    let mut out = PathBuf::from("reference-comparison");
    let mut summary_path: Option<PathBuf> = None;
    let mut gates = Gates {
        max_noise: 0.015,
        min_ssim: 0.0,
        max_mean_delta_e: f32::INFINITY,
    };
    let mut lighting = Lighting::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--size" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("--size needs WxH")?;
                settings.width = w.parse()?;
                settings.height = h.parse()?;
            }
            "--spp" => settings.samples_per_pixel = value()?.parse()?,
            "--out" => out = value()?.into(),
            "--summary" => summary_path = Some(value()?.into()),
            "--max-noise" => gates.max_noise = value()?.parse()?,
            "--min-ssim" => gates.min_ssim = value()?.parse()?,
            "--max-mean-delta-e" => gates.max_mean_delta_e = value()?.parse()?,
            "--environment" => lighting.environment = true,
            "--probes" => lighting.probes = true,
            "--occlusion" => lighting.occlusion = true,
            "--reflections" => lighting.reflections = true,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    if lighting.reflections && !lighting.environment {
        return Err("--reflections needs --environment".into());
    }
    std::fs::create_dir_all(&out)?;
    let mut summary = String::from(
        "| Scène | SSIM ↑ | ΔE moyen ↓ | ΔE p95 ↓ | PSNR (dB) ↑ | Bruit référence |\n|---|---|---|---|---|---|\n",
    );
    let mut failures = Vec::new();
    println!(
        "scene,width,height,spp,display_noise,ssim,mean_delta_e,p95_delta_e,psnr_db,reference_seconds"
    );
    for scene in scenes::catalogue() {
        let name = scene.name.clone();
        let start = Instant::now();
        let reference = render_converged(&scene, &settings)?;
        let seconds = start.elapsed().as_secs_f32();
        reference.image.write_pfm(BufWriter::new(File::create(
            out.join(format!("{name}-reference.pfm")),
        )?))?;
        let reference_display = reference.image.to_display(1.0);
        let (live, adapter) = realtime(&scene, settings.width, settings.height, lighting)?;
        eprintln!("adapter={adapter}");
        let Comparison {
            ssim,
            mean_delta_e,
            p95_delta_e,
            psnr_db,
        } = compare(&reference_display, &live)?;
        save(
            &reference_display,
            &out.join(format!("{name}-reference.ppm")),
        )?;
        save(&live, &out.join(format!("{name}-realtime.ppm")))?;
        save(
            &delta_e_map(&reference_display, &live)?,
            &out.join(format!("{name}-delta-e.ppm")),
        )?;
        println!(
            "{name},{},{},{},{:.5},{ssim:.4},{mean_delta_e:.3},{p95_delta_e:.3},{psnr_db:.2},{seconds:.2}",
            settings.width, settings.height, settings.samples_per_pixel, reference.display_noise
        );
        writeln!(
            summary,
            "| {name} | {ssim:.4} | {mean_delta_e:.2} | {p95_delta_e:.2} | {psnr_db:.2} | {:.4} |",
            reference.display_noise
        )?;
        if reference.display_noise > gates.max_noise {
            failures.push(format!(
                "{name}: reference noise {:.5} > {}",
                reference.display_noise, gates.max_noise
            ));
        }
        if !ssim.is_finite() || ssim < gates.min_ssim {
            failures.push(format!("{name}: SSIM {ssim:.4} < {}", gates.min_ssim));
        }
        if !mean_delta_e.is_finite() || mean_delta_e > gates.max_mean_delta_e {
            failures.push(format!(
                "{name}: mean ΔE {mean_delta_e:.3} > {}",
                gates.max_mean_delta_e
            ));
        }
    }
    if let Some(path) = summary_path {
        std::fs::write(path, &summary)?;
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}
