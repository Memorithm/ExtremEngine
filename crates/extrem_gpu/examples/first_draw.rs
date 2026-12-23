//! DIAGNOSTIC: first mesh draw, one triangle.
use extrem_gpu::*;
fn main() {
    let start = std::time::Instant::now();
    let step = |s: &str| println!("[{:7.2}s] {s}", start.elapsed().as_secs_f32());
    let arg = std::env::args().nth(1).unwrap_or_default();
    let ssr = arg == "ssr";
    let mut r = if ssr {
        MeshRenderer::headless_developed(64, 64, PostProcess::default()).expect("renderer")
    } else {
        MeshRenderer::headless(64, 64).expect("renderer")
    };
    step("renderer");
    if ssr {
        let cube = EnvironmentCube::new(4, vec![[0.5; 3]; 96]).expect("cube");
        let source = EnvironmentSource::Cube(std::sync::Arc::new(cube));
        r.set_environment_lighting(Some(EnvironmentLighting::new(source))).expect("ibl");
        r.set_screen_reflections(Some(ScreenReflections::default())).expect("ssr");
    }
    step(&r.adapter_description());
    let light = MeshLight::default();
    let id = [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.5, 1.,
    ];
    r.render_lit(Some(id), [0.; 3], light, &[]).expect("empty");
    step("empty encoded");
    r.read_rgba().expect("empty read");
    step("empty read");
    let v = |p| MeshVertex { position: p, color: [1., 0.5, 0.25] };
    let mesh =
        MeshData::new(
            vec![v([-0.5, -0.5, 0.]), v([0.5, -0.5, 0.]), v([0., 0.5, 0.])],
            vec![0, 1, 2],
        )
        .expect("mesh");
    let draws = [MeshDraw { mesh, model: id, color: [1.; 4], shininess: 0. }];
    let material = Some(PbrMaterial { roughness: 1.0, metallic: 0.0, repeat: 1.0, pattern: SurfacePattern::Plain });
    let materials = if arg != "" { vec![material] } else { vec![] };
    let mut cam = id;
    cam[14] = 0.;
    r.render_materials(Some(cam), [0.; 3], light, &draws, &materials).expect("draw");
    step("draw encoded");
    let px = r.read_rgba().expect("draw read");
    if ssr {
        println!("passes {:?}", r.last_frame_passes());
    }
    let mut hist = std::collections::HashMap::new();
    for c in px.chunks(4) {
        *hist.entry([c[0], c[1], c[2], c[3]]).or_insert(0) += 1;
    }
    let mut hist: Vec<_> = hist.into_iter().collect();
    hist.sort_by_key(|h| -h.1);
    println!("COLOURS {} {:?}", hist.len(), &hist[..hist.len().min(6)]);
    step(&format!("draw read, centre {:?}", &px[(32 * 64 + 32) * 4..][..4]));
}
