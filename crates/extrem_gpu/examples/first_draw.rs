//! DIAGNOSTIC: first mesh draw, one triangle.
use extrem_gpu::*;
fn main() {
    let start = std::time::Instant::now();
    let step = |s: &str| println!("[{:7.2}s] {s}", start.elapsed().as_secs_f32());
    let arg = std::env::args().nth(1).unwrap_or_default();
    let mut r = MeshRenderer::headless(64, 64).expect("renderer");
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
    let materials = if arg == "pbr" { vec![material] } else { vec![] };
    let mut cam = id;
    cam[14] = 0.;
    r.render_materials(Some(cam), [0.; 3], light, &draws, &materials).expect("draw");
    step("draw encoded");
    let px = r.read_rgba().expect("draw read");
    step(&format!("draw read, centre {:?}", &px[(32 * 64 + 32) * 4..][..4]));
}
