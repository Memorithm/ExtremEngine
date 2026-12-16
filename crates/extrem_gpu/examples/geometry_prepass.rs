//! Required pixel qualification of the pass plan and the geometry prepass.
//!
//! For four scenes of increasing coverage (legacy lighting; materials with
//! shadows, bounce and foliage; physical sky and aerial perspective; weather with pool reflection, submerged view,
//! particles, lens and annotations) the shaded image and the depth readback
//! must be bit-identical with and without the geometry prepass. The prepass
//! planes are then checked against analytic normals, base colours,
//! roughness and object/camera motion. A missing adapter is an error.
use extrem_gpu::{
    FramePass, GeometryPlane, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, OverlayRect,
    Particle, ParticleKind, PbrMaterial, PhysicalSky, SurfacePattern, Weather,
};
use std::sync::Arc;

const W: u32 = 192;
const H: u32 = 128;
const FOCAL: f32 = 1.732_050_8; // 1 / tan(30 degrees)

type Mat = [f32; 16];

fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

fn translation(x: f32, y: f32, z: f32) -> Mat {
    [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.]
}

fn scale(x: f32, y: f32, z: f32) -> Mat {
    [x, 0., 0., 0., 0., y, 0., 0., 0., 0., z, 0., 0., 0., 0., 1.]
}

fn rotation_x(angle: f32) -> Mat {
    let (s, c) = angle.sin_cos();
    [1., 0., 0., 0., 0., c, s, 0., 0., -s, c, 0., 0., 0., 0., 1.]
}

/// Perspective with 0..1 depth looking down -Z from `eye`, tilted down by
/// a positive `pitch` in radians.
fn camera(eye: [f32; 3], pitch: f32) -> Mat {
    let aspect = W as f32 / H as f32;
    let (near, far) = (0.1, 100.0);
    let projection = [
        FOCAL / aspect,
        0.,
        0.,
        0.,
        0.,
        FOCAL,
        0.,
        0.,
        0.,
        0.,
        far / (near - far),
        -1.,
        0.,
        0.,
        near * far / (near - far),
        0.,
    ];
    let view = mul(&rotation_x(pitch), &translation(-eye[0], -eye[1], -eye[2]));
    mul(&projection, &view)
}

fn vertex(position: [f32; 3], color: [f32; 3]) -> MeshVertex {
    MeshVertex { position, color }
}

/// Unit square in the local XY plane facing +Z.
fn wall() -> Arc<MeshData> {
    let c = [0.9, 0.8, 0.7];
    MeshData::new(
        vec![
            vertex([-0.5, -0.5, 0.], c),
            vertex([0.5, -0.5, 0.], c),
            vertex([0.5, 0.5, 0.], c),
            vertex([-0.5, 0.5, 0.], c),
        ],
        vec![0, 1, 2, 0, 2, 3],
    )
    .expect("wall")
}

/// Unit square in the local XZ plane facing +Y, as pools and floors expect.
fn floor() -> Arc<MeshData> {
    let c = [1.0; 3];
    MeshData::new(
        vec![
            vertex([-0.5, 0., 0.5], c),
            vertex([0.5, 0., 0.5], c),
            vertex([0.5, 0., -0.5], c),
            vertex([-0.5, 0., -0.5], c),
        ],
        vec![0, 1, 2, 0, 2, 3],
    )
    .expect("floor")
}

/// Unit cube with flat face normals.
fn cube() -> Arc<MeshData> {
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [0., 0., 1.], [1., 0., 0.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
    ];
    for (n, u, v) in faces {
        let base = vertices.len() as u32;
        for (a, b) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            let p = [0, 1, 2].map(|i| 0.5 * n[i] + 0.5 * a * u[i] + 0.5 * b * v[i]);
            vertices.push(vertex(p, [0.6, 0.7, 0.9]));
            normals.push(n);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData::new_with_normals(vertices, normals, indices).expect("cube")
}

fn draw(mesh: &Arc<MeshData>, model: Mat, color: [f32; 4], shininess: f32) -> MeshDraw {
    MeshDraw {
        mesh: Arc::clone(mesh),
        model,
        color,
        shininess,
    }
}

fn material(pattern: SurfacePattern, roughness: f32, metallic: f32) -> Option<PbrMaterial> {
    Some(PbrMaterial {
        roughness,
        metallic,
        repeat: 1.0,
        pattern,
    })
}

fn sun() -> MeshLight {
    MeshLight {
        direction_to_light: [0.4, 0.8, 0.45],
        color: [1.0, 0.96, 0.9],
        intensity: 0.85,
        ambient: 0.2,
        specular_intensity: 0.6,
    }
}

struct Scene {
    name: &'static str,
    setup: fn(&mut MeshRenderer) -> Result<(), extrem_gpu::MeshError>,
    camera: Mat,
    eye: [f32; 3],
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
    expected: &'static [FramePass],
}

fn scenes() -> Vec<Scene> {
    let (wall, floor, cube) = (wall(), floor(), cube());
    let ground = mul(&translation(0., -1., -5.), &scale(12., 1., 12.));
    vec![
        Scene {
            name: "legacy",
            setup: |_| Ok(()),
            camera: camera([0., 0.5, 0.], 0.1),
            eye: [0., 0.5, 0.],
            draws: vec![
                draw(&floor, ground, [0.7, 0.75, 0.7, 1.], 8.),
                draw(&cube, translation(-0.8, -0.5, -4.), [1., 0.6, 0.4, 1.], 32.),
                draw(&cube, translation(0.8, -0.5, -5.), [0.5, 0.9, 0.6, 1.], 64.),
                draw(&wall, translation(0., 0.5, -7.), [0.8, 0.8, 1., 1.], 0.),
            ],
            materials: Vec::new(),
            expected: &[FramePass::GeometryPrepass, FramePass::Opaque],
        },
        Scene {
            name: "materials",
            setup: |r| {
                r.set_surface_maps(None, true)?;
                r.set_landscape(true, true);
                Ok(())
            },
            camera: camera([0., 1.2, 1.], 0.25),
            eye: [0., 1.2, 1.],
            draws: vec![
                draw(&floor, ground, [0.8, 0.8, 0.8, 1.], 0.),
                draw(&cube, translation(-0.9, -0.5, -4.), [0.8, 0.6, 0.4, 1.], 0.),
                draw(
                    &cube,
                    translation(0.9, -0.5, -4.5),
                    [0.9, 0.9, 0.95, 1.],
                    0.,
                ),
                draw(
                    &cube,
                    mul(&translation(0., 0., -6.), &scale(0.6, 2., 0.6)),
                    [0.3, 0.7, 0.3, 1.],
                    0.,
                ),
            ],
            materials: vec![
                material(SurfacePattern::Stone, 0.8, 0.),
                material(SurfacePattern::Wood, 0.55, 0.),
                material(SurfacePattern::Plain, 0.25, 1.),
                material(SurfacePattern::Foliage, 0.7, 0.),
            ],
            expected: &[
                FramePass::SunShadow,
                FramePass::LightTransport,
                FramePass::GeometryPrepass,
                FramePass::Opaque,
            ],
        },
        Scene {
            name: "physical-sky",
            setup: |r| {
                r.set_surface_maps(None, true)?;
                r.set_physical_sky(Some(PhysicalSky::earth([0.48, 0.6, 0.64])))
            },
            camera: camera([0., 1.2, 1.], 0.05),
            eye: [0., 1.2, 1.],
            draws: vec![
                draw(&floor, ground, [0.8, 0.8, 0.8, 1.], 0.),
                draw(&cube, translation(-0.9, -0.5, -4.), [0.8, 0.6, 0.4, 1.], 0.),
                draw(&cube, translation(0.9, -0.5, -8.), [0.6, 0.6, 0.7, 1.], 0.),
            ],
            materials: vec![
                material(SurfacePattern::Stone, 0.8, 0.),
                material(SurfacePattern::Wood, 0.55, 0.),
                material(SurfacePattern::Plain, 0.3, 0.5),
            ],
            expected: &[
                FramePass::SunShadow,
                FramePass::GeometryPrepass,
                FramePass::Opaque,
            ],
        },
        Scene {
            name: "weather",
            setup: |r| {
                r.set_surface_maps(None, true)?;
                let particles = [0.0f32, 0.3, 0.6].map(|t| Particle {
                    position: [t - 0.3, 0.6 + t, -3.5],
                    radius: 0.05,
                    kind: ParticleKind::Drop,
                    age: t,
                    phase: 0.5,
                    opacity: 0.8,
                });
                r.set_weather(
                    Some(Weather {
                        seconds: 3.25,
                        rain: 0.4,
                        wind: 2.0,
                        flame: [0.; 3],
                        intensity: 0.0,
                    }),
                    &[],
                    &particles,
                )?;
                r.set_environment(true, 0.3, &[])?;
                r.set_pool_optics(true, true, 0.3)?;
                r.set_capture_lens(5.0, 2.0, 1.0, 0.0)?;
                r.set_overlay(&[OverlayRect {
                    xywh: [8., 8., 40., 12.],
                    rgba: [255, 200, 40, 255],
                }])
            },
            camera: camera([0., 1.5, 0.], 0.35),
            eye: [0., 1.5, 0.],
            draws: vec![
                draw(&floor, ground, [0.6, 0.6, 0.55, 1.], 0.),
                draw(
                    &floor,
                    mul(&translation(0., -0.6, -4.), &scale(3., 1., 2.)),
                    [0.4, 0.55, 0.6, 1.],
                    0.,
                ),
                draw(&cube, translation(-1.6, -0.5, -4.), [0.8, 0.5, 0.4, 1.], 0.),
                draw(&cube, translation(1.4, -0.5, -5.), [0.6, 0.6, 0.7, 1.], 0.),
            ],
            materials: vec![
                material(SurfacePattern::Tile, 0.6, 0.),
                material(SurfacePattern::Pool, 0.1, 0.),
                material(SurfacePattern::Stone, 0.7, 0.),
                material(SurfacePattern::Plain, 0.3, 0.5),
            ],
            expected: &[
                FramePass::SunShadow,
                FramePass::PoolReflection,
                FramePass::SubmergedSurfaces,
                FramePass::GeometryPrepass,
                FramePass::Opaque,
                FramePass::Lens,
                FramePass::Annotations,
            ],
        },
    ]
}

fn render(renderer: &mut MeshRenderer, scene: &Scene) -> (Vec<u8>, Vec<f32>) {
    renderer
        .render_materials(
            Some(scene.camera),
            scene.eye,
            sun(),
            &scene.draws,
            &scene.materials,
        )
        .expect("frame");
    (
        renderer.read_rgba().expect("colour"),
        renderer.read_depth().expect("depth"),
    )
}

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn ppm(path: &std::path::Path, rgb: &[u8]) {
    let mut data = format!("P6\n{W} {H}\n255\n").into_bytes();
    data.extend_from_slice(rgb);
    std::fs::write(path, data).expect("evidence image");
}

fn identity_check(scene: &Scene, evidence: Option<&std::path::Path>) {
    let mut forward = MeshRenderer::headless(W, H).expect("adapter");
    (scene.setup)(&mut forward).expect("setup");
    let (color, depth) = render(&mut forward, scene);
    let mut planned = MeshRenderer::headless(W, H).expect("adapter");
    (scene.setup)(&mut planned).expect("setup");
    planned.set_geometry_buffers(true).expect("prepass");
    let (with_color, with_depth) = render(&mut planned, scene);
    let passes = planned.last_frame_passes();
    assert_eq!(passes, scene.expected, "{} passes", scene.name);
    let without: Vec<FramePass> = forward.last_frame_passes().to_vec();
    let mut expected_without = scene.expected.to_vec();
    expected_without.retain(|p| *p != FramePass::GeometryPrepass);
    assert_eq!(without, expected_without, "{} forward passes", scene.name);
    assert_eq!(color, with_color, "{}: shaded image changed", scene.name);
    let depth_bits: Vec<u32> = depth.iter().map(|d| d.to_bits()).collect();
    let with_bits: Vec<u32> = with_depth.iter().map(|d| d.to_bits()).collect();
    assert_eq!(depth_bits, with_bits, "{}: depth changed", scene.name);
    let distinct = {
        let mut seen: Vec<&[u8]> = color.chunks_exact(4).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    };
    assert!(distinct > 4, "{}: degenerate image", scene.name);
    // Without a lens, prepass depth reproduces the shaded view's depth.
    let prepass = planned
        .read_geometry(GeometryPlane::Depth)
        .expect("prepass depth");
    let covered = prepass.iter().filter(|d| **d < 1.0).count();
    assert!(
        covered > (W * H / 8) as usize,
        "{}: empty prepass",
        scene.name
    );
    let worst = prepass
        .iter()
        .zip(&depth)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        worst <= 1e-6,
        "{}: prepass depth differs by {worst}",
        scene.name
    );
    if let Some(dir) = evidence {
        let normals = planned
            .read_geometry(GeometryPlane::Normal)
            .expect("normals");
        let encoded: Vec<u8> = normals
            .chunks_exact(4)
            .flat_map(|n| [n[0], n[1], n[2]].map(|v| ((v * 0.5 + 0.5) * 255.0).round() as u8))
            .collect();
        let rgb: Vec<u8> = color
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        ppm(&dir.join(format!("{}.ppm", scene.name)), &rgb);
        ppm(&dir.join(format!("{}-normals.ppm", scene.name)), &encoded);
    }
    println!(
        "PASS {}: passes={:?} colour_fnv={:016x} depth_fnv={:016x} distinct_colours={distinct} prepass_coverage={covered} max_depth_delta={worst:e}",
        scene.name,
        passes.iter().map(|p| p.name()).collect::<Vec<_>>(),
        fnv(color.iter().copied()),
        fnv(depth.iter().flat_map(|d| d.to_le_bytes())),
    );
}

fn at(values: &[f32], channels: usize, x: u32, y: u32) -> &[f32] {
    let i = (y * W + x) as usize * channels;
    &values[i..i + channels]
}

fn near(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} != {expected}"
    );
}

fn plane_check() {
    let mut renderer = MeshRenderer::headless(W, H).expect("adapter");
    renderer.set_geometry_buffers(true).expect("prepass");
    let mesh = wall();
    let depth = 4.0;
    let model = mul(&translation(0., 0., -depth), &scale(2., 2., 1.));
    let tint = [0.5, 1.0, 0.8, 1.0];
    let draws = [draw(&mesh, model, tint, 32.)];
    let eye = [0.0; 3];
    let still = camera(eye, 0.0);
    let (cx, cy) = (W / 2, H / 2);

    renderer
        .render_lit(Some(still), eye, sun(), &draws)
        .expect("first frame");
    let normal = renderer.read_geometry(GeometryPlane::Normal).expect("n");
    let albedo = renderer.read_geometry(GeometryPlane::Albedo).expect("a");
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    let n = at(&normal, 4, cx, cy);
    near(n[0], 0.0, 1e-3, "normal x");
    near(n[1], 0.0, 1e-3, "normal y");
    near(n[2], 1.0, 1e-3, "normal z");
    near(n[3], (2.0f32 / 34.0).sqrt(), 1e-3, "legacy roughness");
    let a = at(&albedo, 4, cx, cy);
    for (channel, (got, want)) in a.iter().zip([0.45, 0.8, 0.56, 0.0]).enumerate() {
        near(*got, want, 1.0 / 255.0, &format!("albedo {channel}"));
    }
    let empty = at(&normal, 4, 2, 2);
    assert!(
        empty.iter().all(|v| *v == 0.0),
        "background normal {empty:?}"
    );
    assert!(motion.iter().all(|v| *v == 0.0), "first frame has motion");

    // Object moved 0.2 m right since the previous frame; camera still.
    let previous = [mul(&translation(-0.2, 0., 0.), &model)];
    renderer
        .render_with_motion(Some(still), eye, sun(), &draws, &[], &previous)
        .expect("object motion");
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    let aspect = W as f32 / H as f32;
    let object_shift = 0.5 * FOCAL / aspect * 0.2 / depth;
    let m = at(&motion, 2, cx, cy);
    near(m[0], object_shift, 2e-4, "object motion x");
    near(m[1], 0.0, 2e-4, "object motion y");

    // Camera moved 0.1 m right; the static wall moves left on screen.
    let moved = camera([0.1, 0., 0.], 0.0);
    renderer
        .render_lit(Some(moved), [0.1, 0., 0.], sun(), &draws)
        .expect("camera motion");
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    let camera_shift = -0.5 * FOCAL / aspect * 0.1 / depth;
    let m = at(&motion, 2, cx, cy);
    near(m[0], camera_shift, 2e-4, "camera motion x");
    near(m[1], 0.0, 2e-4, "camera motion y");

    renderer.reset_motion_history();
    renderer
        .render_lit(Some(still), eye, sun(), &draws)
        .expect("after cut");
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    assert!(motion.iter().all(|v| *v == 0.0), "history survived a cut");

    renderer.set_geometry_buffers(false).expect("disable");
    assert!(renderer.read_geometry(GeometryPlane::Normal).is_err());
    println!(
        "PASS geometry planes: normal, legacy roughness, base colour, empty background, object motion {object_shift:.5}, camera motion {camera_shift:.5}, history reset, release"
    );
}

fn main() {
    let renderer = MeshRenderer::headless(W, H).expect("a WGPU adapter is required");
    println!("adapter={}", renderer.adapter_description());
    drop(renderer);
    // Optional directory receiving each shaded scene and its prepass normals.
    let evidence = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Some(dir) = &evidence {
        std::fs::create_dir_all(dir).expect("evidence directory");
    }
    for scene in scenes() {
        identity_check(&scene, evidence.as_deref());
    }
    plane_check();
}
