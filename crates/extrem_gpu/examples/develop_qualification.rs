//! Pixel qualification of the photographic development chain on the selected adapter.
//!
//! Every check renders real frames through `MeshRenderer::headless_developed`
//! and compares the read-back display bytes with the CPU reference.
use extrem_gpu::{MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, Metering, PostProcess};
use std::process::ExitCode;
use std::sync::Arc;

const SIZE: u32 = 96;
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn fixed(stops: f32) -> PostProcess {
    PostProcess {
        metering: Metering::Manual { stops },
        glow: 0.0,
        dither: false,
        ..PostProcess::default()
    }
}

fn automatic(adaptation: f32) -> PostProcess {
    PostProcess {
        metering: Metering::Automatic {
            min_log2: -10.0,
            max_log2: 10.0,
            adaptation,
        },
        glow: 0.0,
        dither: false,
        ..PostProcess::default()
    }
}

fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SIZE + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2]]
}

fn quantize(rgb: [f32; 3]) -> [u8; 3] {
    rgb.map(|v| (v * 255.0).round() as u8)
}

fn close(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
}

fn background_frame(renderer: &mut MeshRenderer, rgb: [f32; 3]) -> Result<Vec<u8>, String> {
    renderer.set_background(rgb).map_err(|e| e.to_string())?;
    renderer.render(None, &[]).map_err(|e| e.to_string())?;
    renderer.read_rgba().map_err(|e| e.to_string())
}

/// A small square at the centre of clip space facing +Z.
fn lamp() -> Arc<MeshData> {
    let white = [1.0; 3];
    let h = 0.12;
    let vertices = [[-h, -h], [h, -h], [h, h], [-h, h]].map(|[x, y]| MeshVertex {
        position: [x, y, 0.5],
        color: white,
    });
    MeshData::new(vertices.to_vec(), vec![0, 1, 2, 0, 2, 3]).expect("valid lamp")
}

fn lamp_frame(renderer: &mut MeshRenderer) -> Result<Vec<u8>, String> {
    let draw = MeshDraw {
        mesh: lamp(),
        model: IDENTITY,
        color: [1.0, 0.85, 0.6, 1.0],
        shininess: 0.0,
    };
    let light = MeshLight {
        direction_to_light: [0.0, 0.0, 1.0],
        color: [1.0; 3],
        intensity: 16.0,
        ambient: 0.0,
        specular_intensity: 0.0,
    };
    renderer
        .set_background([0.0; 3])
        .map_err(|e| e.to_string())?;
    renderer
        .render_lit(Some(IDENTITY), [0.0, 0.0, 2.0], light, &[draw])
        .map_err(|e| e.to_string())?;
    renderer.read_rgba().map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let mut renderer =
        MeshRenderer::headless_developed(SIZE, SIZE, fixed(0.0)).map_err(|e| e.to_string())?;
    println!("adapter: {}", renderer.adapter_description());
    // Development must still execute after the geometry-only prepass, without
    // changing the developed image or consuming its linear scene attachment.
    let developed = lamp_frame(&mut renderer)?;
    renderer
        .set_geometry_buffers(true)
        .map_err(|e| e.to_string())?;
    if lamp_frame(&mut renderer)? != developed
        || !renderer
            .read_geometry(extrem_gpu::GeometryPlane::Depth)
            .map_err(|e| e.to_string())?
            .iter()
            .any(|depth| *depth < 1.0)
    {
        return Err("geometry prepass changed the developed frame or produced no depth".into());
    }
    renderer
        .set_geometry_buffers(false)
        .map_err(|e| e.to_string())?;

    // 1. Manual exposure reproduces the CPU display reference on every pixel.
    for (stops, rgb) in [(0.0, [0.2, 0.5, 0.8]), (2.0, [0.05, 0.02, 0.4])] {
        let settings = fixed(stops);
        renderer
            .set_post_process(settings)
            .map_err(|e| e.to_string())?;
        let image = background_frame(&mut renderer, rgb)?;
        let expected = quantize(settings.develop_reference(rgb, stops.exp2()));
        for y in 0..SIZE {
            for x in 0..SIZE {
                let got = pixel(&image, x, y);
                if !close(got, expected, 1) {
                    return Err(format!(
                        "manual development at ({x},{y}): {got:?} != {expected:?}"
                    ));
                }
            }
        }
        println!("manual {stops:+} stops: {expected:?} on all pixels");
    }

    // 2. Automatic metering maps uniform scenes to the same display key.
    let settings = automatic(1.0);
    renderer
        .set_post_process(settings)
        .map_err(|e| e.to_string())?;
    let mut keys = Vec::new();
    for rgb in [[0.05, 0.05, 0.05], [0.2, 0.2, 0.2], [0.9, 0.6, 0.3]] {
        let image = background_frame(&mut renderer, rgb)?;
        let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let expected = quantize(settings.develop_reference(rgb, settings.metered_gain(y)));
        let got = pixel(&image, SIZE / 2, SIZE / 2);
        // Histogram bins are 0.094 stop wide.
        if !close(got, expected, 5) {
            return Err(format!("metered {rgb:?}: {got:?} != {expected:?}"));
        }
        keys.push(got);
        println!("metered {rgb:?}: {got:?} (reference {expected:?})");
    }
    if !close(keys[0], keys[1], 5) {
        return Err(format!("metering is not scale invariant: {keys:?}"));
    }

    // 3. Gradual adaptation converges monotonically after a change of scene.
    renderer
        .set_post_process(automatic(0.35))
        .map_err(|e| e.to_string())?;
    renderer.reset_exposure();
    background_frame(&mut renderer, [0.02; 3])?;
    let mut previous = 255u8;
    let mut trail = Vec::new();
    for _ in 0..8 {
        let value = pixel(&background_frame(&mut renderer, [0.6; 3])?, 4, 4)[1];
        if value > previous {
            return Err(format!(
                "adaptation is not monotonic: {trail:?} then {value}"
            ));
        }
        previous = value;
        trail.push(value);
    }
    if !(trail[0] > trail[7] + 20 && close([trail[7]; 3], keys[1], 6)) {
        return Err(format!("adaptation did not converge: {trail:?}"));
    }
    println!("adaptation trail: {trail:?}");

    // 4. Glow spreads radiance beyond a bright emitter without changing exposure.
    renderer
        .set_post_process(fixed(-2.0))
        .map_err(|e| e.to_string())?;
    let sharp = lamp_frame(&mut renderer)?;
    renderer
        .set_post_process(PostProcess {
            glow: 0.2,
            ..fixed(-2.0)
        })
        .map_err(|e| e.to_string())?;
    let soft = lamp_frame(&mut renderer)?;
    let probe = (SIZE / 2 + 12, SIZE / 2);
    let (before, after) = (
        pixel(&sharp, probe.0, probe.1),
        pixel(&soft, probe.0, probe.1),
    );
    if before != [0, 0, 0] || after[0] < 3 || after[0] < after[2] {
        return Err(format!("glow halo missing: {before:?} -> {after:?}"));
    }
    let corner = pixel(&soft, 0, 0);
    if corner[0] > after[0] {
        return Err(format!(
            "glow does not fall off: {after:?} vs corner {corner:?}"
        ));
    }
    let centre = (
        pixel(&sharp, SIZE / 2, SIZE / 2),
        pixel(&soft, SIZE / 2, SIZE / 2),
    );
    if centre.1[0] > centre.0[0] {
        return Err(format!("glow is not energy preserving: {centre:?}"));
    }
    println!("glow: halo {before:?} -> {after:?}, centre {centre:?}, corner {corner:?}");

    // 5. Odd extents recreate development targets and keep the reference.
    renderer.resize(61, 37).map_err(|e| e.to_string())?;
    renderer
        .set_post_process(fixed(0.0))
        .map_err(|e| e.to_string())?;
    renderer
        .set_background([0.3, 0.3, 0.3])
        .map_err(|e| e.to_string())?;
    renderer.render(None, &[]).map_err(|e| e.to_string())?;
    let image = renderer.read_rgba().map_err(|e| e.to_string())?;
    let expected = quantize(fixed(0.0).develop_reference([0.3; 3], 1.0));
    if image.len() != 61 * 37 * 4 || !close([image[0], image[1], image[2]], expected, 1) {
        return Err("odd extent development mismatch".into());
    }
    println!("odd extent 61x37: {expected:?}");

    // 6. Settings are validated before reaching the GPU.
    if renderer
        .set_post_process(PostProcess {
            glow: 2.0,
            ..PostProcess::default()
        })
        .is_ok()
    {
        return Err("invalid glow accepted".into());
    }
    let mut legacy = MeshRenderer::headless(8, 8).map_err(|e| e.to_string())?;
    if legacy.set_post_process(PostProcess::default()).is_ok() || legacy.post_process().is_some() {
        return Err("legacy renderer accepted development settings".into());
    }
    println!("development qualification passed");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("development qualification failed: {error}");
            ExitCode::FAILURE
        }
    }
}
