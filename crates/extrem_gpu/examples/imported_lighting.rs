//! Executed checks that imported glTF surfaces share the main pass's light.
//!
//! The same scene, a crate on a floor, is drawn from regular meshes, then with
//! the crate imported, then entirely imported, under one light source at a
//! time: the sun with its shadow map, with cascades, a shadowed lamp, and the
//! irradiance probe grid alone. The floor must keep the shadow of the crate
//! and every probe must read the same light.
//!
//! Usage: `cargo run -p extrem_gpu --example imported_lighting -- [out-dir]`
use extrem_gpu::{
    GltfMaterial, ImportedDraw, IrradianceProbes, LocalLight, LocalLights, MeshData, MeshDraw,
    MeshLight, MeshRenderer, MeshVertex, Metering, PbrMaterial, PostProcess, ShadowCascades,
    SurfacePattern, TexturedGeometry,
};
use extrem_reference::{Camera, Shape};
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const WIDTH: u32 = 256;
const HEIGHT: u32 = 160;

struct Block {
    mesh: Arc<MeshData>,
    at: [f32; 3],
    color: [f32; 3],
}

impl Block {
    fn new(size: [f32; 3], at: [f32; 3], color: [f32; 3]) -> Result<Self> {
        let shape = Shape::cuboid(size);
        let vertices = shape
            .positions
            .iter()
            .map(|&position| MeshVertex {
                position,
                color: [1.0; 3],
            })
            .collect();
        Ok(Self {
            mesh: MeshData::new_with_normals(vertices, shape.normals, shape.indices)?,
            at,
            color,
        })
    }

    fn model(&self) -> [f32; 16] {
        let [x, y, z] = self.at;
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0,
        ]
    }

    fn regular(&self) -> (MeshDraw, Option<PbrMaterial>) {
        let [r, g, b] = self.color;
        let draw = MeshDraw {
            mesh: Arc::clone(&self.mesh),
            model: self.model(),
            color: [r, g, b, 1.0],
            shininess: 0.0,
        };
        let material = PbrMaterial {
            roughness: 1.0,
            metallic: 0.0,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        };
        (draw, Some(material))
    }

    fn imported(&self) -> Result<ImportedDraw> {
        let [r, g, b] = self.color;
        // Loaded files bake the base colour into the mesh; it must not count twice.
        let vertices = self.mesh.vertices().iter();
        let baked = MeshData::new_with_normals(
            vertices
                .map(|v| MeshVertex {
                    color: self.color,
                    ..*v
                })
                .collect(),
            self.mesh.normals().to_vec(),
            self.mesh.indices().to_vec(),
        )?;
        let uv = vec![[0.0; 2]; self.mesh.vertices().len()];
        Ok(ImportedDraw {
            geometry: TexturedGeometry::new(baked, uv)?,
            material: Arc::new(GltfMaterial {
                base_color_factor: [r, g, b, 1.0],
                metallic_factor: 0.0,
                roughness_factor: 1.0,
                ..GltfMaterial::default()
            }),
            model: self.model(),
        })
    }
}

struct Lighting {
    name: &'static str,
    sun: f32,
    cascades: bool,
    lamp: bool,
    probes: bool,
}

struct Frame {
    radiance: Vec<[f32; 4]>,
    probes: Vec<[f32; 3]>,
}

fn render(
    gpu: &mut MeshRenderer,
    light: &Lighting,
    blocks: &[Block],
    imported: usize,
) -> Result<Frame> {
    let regular = blocks.len() - imported;
    let (draws, materials): (Vec<_>, Vec<_>) = blocks[..regular].iter().map(Block::regular).unzip();
    let surfaces = blocks[regular..]
        .iter()
        .map(Block::imported)
        .collect::<Result<Vec<_>>>()?;
    gpu.set_imported_draws(&surfaces)?;
    gpu.set_shadow_cascades(light.cascades.then(ShadowCascades::default))?;
    gpu.set_local_lights(light.lamp.then(|| LocalLights {
        lights: vec![LocalLight {
            shadow: Some(1),
            ..LocalLight::point([1.5, 3.0, 1.0], 2000.0, 20.0)
        }],
        ev100: 4.0,
        ..LocalLights::default()
    }))?;
    gpu.set_irradiance_probes(None)?;
    if light.probes {
        gpu.set_irradiance_probes(Some(IrradianceProbes::covering(
            [-3.0, 0.3, -3.0],
            [3.0, 2.3, 3.0],
            1.0,
        )?))?;
    }
    let camera = Camera {
        position: [2.5, 3.0, 4.5],
        target: [0.0, 0.4, 0.0],
        up: [0.0, 1.0, 0.0],
        fov_y: 50f32.to_radians(),
    };
    let view = camera.view_projection(WIDTH as f32 / HEIGHT as f32, 0.1, 60.0);
    let sun = MeshLight {
        direction_to_light: [0.48, 0.8, 0.36],
        color: [1.0; 3],
        intensity: light.sun,
        ambient: 0.0,
        specular_intensity: 0.0,
    };
    for _ in 0..5_000 {
        gpu.render_materials(Some(view.data), camera.position, sun, &draws, &materials)?;
        if !light.probes || gpu.irradiance_probes_settled() {
            break;
        }
    }
    let probes = if light.probes {
        gpu.read_irradiance_probes()?
            .iter()
            .map(|p| p.harmonics[0])
            .collect()
    } else {
        Vec::new()
    };
    Ok(Frame {
        radiance: gpu.read_radiance()?,
        probes,
    })
}

/// Largest difference of two sets of colours, relative to the largest value.
fn difference(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
    let top = a.iter().flatten().fold(1e-6f32, |m, v| m.max(*v));
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.fold(0.0f32, |m, (x, y)| m.max((x - y).abs())) / top
}

/// Relative error at a quantile of the pixels lit in either image.
fn error(a: &[[f32; 4]], b: &[[f32; 4]], quantile: f32) -> f32 {
    let top = a.iter().fold(0.0f32, |m, c| m.max(c[0]));
    let mut errors: Vec<f32> = a
        .iter()
        .zip(b)
        .filter(|(x, y)| x[0].max(y[0]) > 0.01 * top)
        .map(|(x, y)| (x[0] - y[0]).abs() / top)
        .collect();
    errors.sort_by(f32::total_cmp);
    errors[((errors.len() - 1) as f32 * quantile) as usize]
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
    let blocks = [
        Block::new([8.0, 0.2, 8.0], [0.0, -0.1, 0.0], [0.6; 3])?,
        Block::new([1.0, 1.4, 1.0], [0.0, 0.7, 0.0], [0.7, 0.2, 0.1])?,
    ];
    let floor = &blocks[..1];
    let base = Lighting {
        name: "sun",
        sun: 2.0,
        cascades: false,
        lamp: false,
        probes: false,
    };
    let cases = [
        Lighting {
            name: "sun-cascades",
            cascades: true,
            ..base
        },
        Lighting {
            name: "lamp",
            sun: 0.0,
            lamp: true,
            ..base
        },
        Lighting {
            name: "probes",
            probes: true,
            ..base
        },
        base,
    ];
    for light in &cases {
        let regular = render(&mut gpu, light, &blocks, 0)?;
        let mixed = render(&mut gpu, light, &blocks, 1)?;
        let all = render(&mut gpu, light, &blocks, 2)?;
        if let Some(dir) = &out {
            let rgba = gpu.read_rgba()?;
            let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
            for pixel in rgba.chunks_exact(4) {
                ppm.extend_from_slice(&pixel[..3]);
            }
            std::fs::write(dir.join(format!("imported-{}.ppm", light.name)), ppm)?;
        }
        let bare = render(&mut gpu, light, floor, 1)?;
        // Neutral pixels show the floor; the crate is red.
        let is_floor = |c: &[f32; 4]| c[0] > 0.0 && c[2] > 0.6 * c[0];
        let changed = regular
            .radiance
            .iter()
            .zip(&mixed.radiance)
            .filter(|(a, b)| is_floor(a) && a != b)
            .count();
        let cast = error(&bare.radiance, &all.radiance, 0.97);
        let (median, p95) = (
            error(&regular.radiance, &all.radiance, 0.5),
            error(&regular.radiance, &all.radiance, 0.95),
        );
        println!(
            "{}: floor pixels changed by importing the crate {changed}, all imported against \
             regular: median {median:.4}, p95 {p95:.4}, effect of the crate {cast:.3}",
            light.name
        );
        if changed > 0 || median > 0.03 || p95 > 0.04 || cast < 0.1 {
            return Err(format!("{}: imported surfaces are lit differently", light.name).into());
        }
        if light.probes {
            let a = difference(&regular.probes, &mixed.probes);
            let b = difference(&regular.probes, &all.probes);
            println!("{}: probes within {a:.6} and {b:.6}", light.name);
            if a.max(b) > 0.002 {
                return Err("probes: imported surfaces are captured differently".into());
            }
        }
    }
    println!("imported lighting qualification passed");
    Ok(())
}
