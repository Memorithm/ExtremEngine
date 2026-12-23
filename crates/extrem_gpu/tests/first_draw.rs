//! First mesh draw of a renderer, on whatever adapter the machine offers.
//!
//! Drivers finish compiling a pipeline at its first draw, so this is where an
//! adapter that cannot take the main shader fails. The colours are checked as
//! well: a shader too large for the software Direct3D 12 adapter first comes
//! out wrong before it stops drawing altogether.
use extrem_gpu::*;

const SIDE: u32 = 64;
const IDENTITY: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// Colour of the triangle's centre, and how many colours its pixels have.
fn draw(renderer: &mut MeshRenderer, material: Option<PbrMaterial>) -> ([u8; 3], usize) {
    let vertex = |position| MeshVertex {
        position,
        color: [1., 0.5, 0.25],
    };
    let mesh = MeshData::new(
        vec![
            vertex([-0.5, -0.5, 0.]),
            vertex([0.5, -0.5, 0.]),
            vertex([0., 0.5, 0.]),
        ],
        vec![0, 1, 2],
    )
    .expect("mesh");
    let mut model = IDENTITY;
    model[14] = 0.5;
    let draws = [MeshDraw {
        mesh,
        model,
        color: [1.; 4],
        shininess: 0.,
    }];
    renderer
        .render_materials(
            Some(IDENTITY),
            [0.; 3],
            MeshLight::default(),
            &draws,
            &[material],
        )
        .expect("draw");
    let pixels = renderer.read_rgba().expect("readback");
    let at = |x: u32, y: u32| {
        let i = ((y * SIDE + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    // Rows well inside the triangle.
    let mut inside: Vec<_> = (28..36)
        .flat_map(|y| (28..36).map(move |x| at(x, y)))
        .collect();
    inside.sort_unstable();
    inside.dedup();
    (at(SIDE / 2, SIDE / 2), inside.len())
}

fn close(found: [u8; 3], expected: [u8; 3]) -> bool {
    found.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2)
}

const MATTE: PbrMaterial = PbrMaterial {
    roughness: 1.0,
    metallic: 0.0,
    repeat: 1.0,
    pattern: SurfacePattern::Plain,
};

#[test]
fn main_pass_draws_the_expected_colours() {
    let Ok(mut renderer) = MeshRenderer::headless(SIDE, SIDE) else {
        eprintln!("no GPU adapter: skipping the first draw check");
        return;
    };
    let name = renderer.adapter_description();
    let (centre, colours) = draw(&mut renderer, None);
    assert!(
        close(centre, [255, 128, 64]),
        "vertex colours: {centre:?} on {name}"
    );
    assert_eq!(colours, 1, "vertex colours on {name}");
    let (centre, colours) = draw(&mut renderer, Some(MATTE));
    assert!(
        close(centre, [219, 163, 122]),
        "material: {centre:?} on {name}"
    );
    assert_eq!(colours, 1, "material on {name}");
}

#[test]
fn reflective_pass_draws_the_expected_colours() {
    let Ok(mut renderer) = MeshRenderer::headless_developed(SIDE, SIDE, PostProcess::default())
    else {
        eprintln!("no GPU adapter: skipping the first reflective draw check");
        return;
    };
    let name = renderer.adapter_description();
    let cube = EnvironmentCube::new(4, vec![[0.5; 3]; 96]).expect("cube");
    let source = EnvironmentSource::Cube(std::sync::Arc::new(cube));
    renderer
        .set_environment_lighting(Some(EnvironmentLighting::new(source)))
        .expect("environment");
    renderer
        .set_screen_reflections(Some(ScreenReflections::default()))
        .expect("reflections");
    let (centre, _) = draw(&mut renderer, Some(MATTE));
    assert!(
        close(centre, [80, 50, 32]),
        "reflective material: {centre:?} on {name}"
    );
}
