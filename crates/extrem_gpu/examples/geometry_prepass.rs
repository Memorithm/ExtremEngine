//! Required pixel qualification of the pass plan and the geometry prepass.
//!
//! For four scenes of increasing coverage (legacy lighting; materials with
//! shadows, bounce and foliage; physical sky and aerial perspective; weather with pool reflection, submerged view,
//! particles, lens and annotations) the shaded image and the depth readback
//! must be bit-identical with and without the geometry prepass. The prepass
//! planes are then checked against analytic normals, base colours,
//! roughness and object/camera motion. Deformed surfaces (foliage wind,
//! pool water heights) report the motion of their deformation, checked
//! against a CPU evaluation of the same displacement. A mesh deformed on the
//! CPU (a skinned character rebuilt every frame) reports the motion of its
//! vertices when the previous mesh is supplied. A mesh skinned on the GPU
//! draws exactly like the same pose built on the CPU and reports the motion
//! of its joints. A missing adapter is an error.
use extrem_gpu::skinning::{GpuSkin, SkinPalette, SkinVertexData};
use extrem_gpu::{
    FramePass, GeometryPlane, MeshData, MeshDraw, MeshError, MeshLight, MeshRenderer, MeshVertex,
    MotionHistory, OverlayRect, Particle, ParticleKind, PbrMaterial, PhysicalSky, SurfacePattern,
    Weather,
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

/// CPU copy of `wind_sample` (no physical sky, no vortex) for a vertex at
/// rest world position `p`, local height `y`, model height `h`.
fn wind(p: [f32; 3], y: f32, h: f32, t: f32, strength: f32) -> [f32; 3] {
    let w = (strength / 4.0).clamp(-1.0, 1.0);
    let s = ((y + 0.5 - 0.06) / (1.0 - 0.06)).clamp(0.0, 1.0);
    let tip = s * s * (3.0 - 2.0 * s);
    let wave = (t * 1.9 + p[2] * 1.2 + p[0] * 0.68).sin();
    let flutter = (p[0] * 9.2 + p[1] * 3.8 + p[2] * 11.3 + t * 6.8).sin();
    let bend = 0.15 * (h * 0.3).min(1.0) * w * tip;
    [
        (0.56 + 0.31 * wave + 0.12 * flutter) * bend,
        0.0,
        (0.16 * wave + 0.1 * flutter) * bend,
    ]
}

fn project(m: &Mat, p: [f32; 3]) -> [f32; 2] {
    let c: Vec<f32> = (0..4)
        .map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
        .collect();
    // Screen UV, X right and Y down.
    [0.5 * (c[0] / c[3] + 1.0), 0.5 * (1.0 - c[1] / c[3])]
}

fn deformation_check() {
    let mut renderer = MeshRenderer::headless(W, H).expect("adapter");
    renderer.set_geometry_buffers(true).expect("prepass");
    renderer.set_landscape(false, true);
    let eye = [0.0; 3];
    let still = camera(eye, 0.0);
    let (cx, cy) = (W / 2, H / 2);
    let weather = |seconds: f32| Weather {
        seconds,
        rain: 0.0,
        wind: 4.0,
        flame: [0.; 3],
        intensity: 0.0,
    };

    // Foliage: a 2 m wall 4 m away whose top sways with the wind.
    let depth = 4.0;
    let model = mul(&translation(0., 0., -depth), &scale(2., 2., 1.));
    let leaves = [draw(&wall(), model, [0.4, 0.7, 0.3, 1.0], 0.)];
    let foliage = [material(SurfacePattern::Foliage, 0.8, 0.0)];
    let (t0, t1) = (2.0f32, 2.15f32);
    let mut frame = |seconds: f32| {
        renderer
            .set_weather(Some(weather(seconds)), &[], &[])
            .expect("weather");
        renderer
            .render_materials(Some(still), eye, sun(), &leaves, &foliage)
            .expect("foliage frame");
    };
    frame(t0);
    frame(t1);
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    // The centre lies on the diagonal from the lower-left (rooted) corner to
    // the upper-right (swaying) corner, so it moves by half the tip offset.
    let tip = [1.0, 1.0, -depth];
    let offset = |t: f32| wind(tip, 0.5, 2.0, t, 4.0).map(|v| 0.5 * v);
    let (now, before) = (offset(t1), offset(t0));
    let centre = [0.0, 0.0, -depth];
    let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let a = project(&still, add(centre, now));
    let b = project(&still, add(centre, before));
    let expected = [a[0] - b[0], a[1] - b[1]];
    let m = at(&motion, 2, cx, cy);
    let size = (expected[0].powi(2) + expected[1].powi(2)).sqrt();
    assert!(size > 1e-3, "wind sample too small: {expected:?}");
    near(m[0], expected[0], 0.15 * size + 2e-4, "wind motion x");
    near(m[1], expected[1], 0.15 * size + 2e-4, "wind motion y");
    let wind_motion = m[0];

    // Pool: the water rises 5 cm between frames, seen 30 degrees down.
    renderer.reset_motion_history();
    let pitch = 30f32.to_radians();
    let look = camera([0.0, 2.0, 0.0], pitch);
    let level = 0.0;
    let pool_model = mul(
        &translation(0., level, -2.0 / pitch.tan()),
        &scale(8., 1., 8.),
    );
    let water = [draw(&floor(), pool_model, [0.2, 0.4, 0.6, 1.0], 0.)];
    let pool = [material(SurfacePattern::Pool, 0.1, 0.0)];
    let heights =
        |code: u8| -> Vec<u8> { (0..128 * 64).flat_map(|_| [code, 128, 128, 255]).collect() };
    let rise = 60.0 / 1200.0;
    for code in [128u8, 188] {
        renderer
            .set_weather(Some(weather(t0)), &heights(code), &[])
            .expect("water");
        renderer
            .render_materials(Some(look), [0.0, 2.0, 0.0], sun(), &water, &pool)
            .expect("pool frame");
    }
    let motion = renderer.read_geometry(GeometryPlane::Motion).expect("m");
    // The centre ray meets the raised surface; before, that point was lower.
    let y = level + rise;
    let distance = (2.0 - y) / pitch.sin();
    let hit = [0.0, y, -distance * pitch.cos()];
    let a = project(&look, hit);
    let b = project(&look, [hit[0], hit[1] - rise, hit[2]]);
    let expected = [a[0] - b[0], a[1] - b[1]];
    let m = at(&motion, 2, cx, cy);
    let size = expected[1].abs();
    near(m[0], 0.0, 0.15 * size + 2e-4, "water motion x");
    near(m[1], expected[1], 0.15 * size + 2e-4, "water motion y");
    println!(
        "PASS deformation motion: foliage wind {wind_motion:.5} (CPU {:.5}), pool rise {:.5} (CPU {:.5})",
        expected_wind_x(t0, t1, &still, depth),
        m[1],
        expected[1]
    );
}

fn expected_wind_x(t0: f32, t1: f32, still: &Mat, depth: f32) -> f32 {
    let off = |t: f32| wind([1.0, 1.0, -depth], 0.5, 2.0, t, 4.0)[0] * 0.5;
    project(still, [off(t1), 0.0, -depth])[0] - project(still, [off(t0), 0.0, -depth])[0]
}

/// The wall with every vertex moved by `dx` metres in local X.
fn shifted_wall(dx: f32) -> Arc<MeshData> {
    let c = [0.9, 0.8, 0.7];
    let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    let vertices = corners
        .iter()
        .map(|&[x, y]| vertex([x + dx, y, 0.], c))
        .collect();
    MeshData::new(vertices, vec![0, 1, 2, 0, 2, 3]).expect("shifted wall")
}

fn skinned_check() {
    let mut renderer = MeshRenderer::headless(W, H).expect("adapter");
    renderer.set_geometry_buffers(true).expect("prepass");
    let eye = [0.0; 3];
    let still = camera(eye, 0.0);
    let (cx, cy) = (W / 2, H / 2);
    let depth = 4.0;
    let model = mul(&translation(0., 0., -depth), &scale(2., 2., 1.));
    let colour = [0.8, 0.6, 0.5, 1.0];
    let step = 0.04;
    let before = shifted_wall(0.0);
    let now = shifted_wall(step);
    let frame =
        |renderer: &mut MeshRenderer, mesh: &Arc<MeshData>, meshes: &[Option<Arc<MeshData>>]| {
            let history = MotionHistory {
                models: &[],
                meshes,
            };
            renderer
                .render_with_history(
                    Some(still),
                    eye,
                    sun(),
                    &[draw(mesh, model, colour, 0.)],
                    &[],
                    history,
                )
                .expect("skinned frame");
            renderer
                .read_geometry(GeometryPlane::Motion)
                .expect("motion")
        };
    // Without the previous vertices the rebuilt mesh looks static.
    frame(&mut renderer, &before, &[]);
    let blind = frame(&mut renderer, &now, &[]);
    let blind = at(&blind, 2, cx, cy)[0];
    renderer.reset_motion_history();
    frame(&mut renderer, &before, &[]);
    let motion = frame(&mut renderer, &now, &[Some(Arc::clone(&before))]);
    let a = project(&still, [2.0 * step, 0.0, -depth]);
    let b = project(&still, [0.0, 0.0, -depth]);
    let expected = a[0] - b[0];
    let m = at(&motion, 2, cx, cy);
    assert!(
        blind.abs() < 1e-4,
        "rebuilt mesh without history moved: {blind}"
    );
    near(
        m[0],
        expected,
        0.05 * expected.abs() + 2e-4,
        "skinned motion x",
    );
    near(m[1], 0.0, 2e-4, "skinned motion y");
    // A previous mesh must match the vertex count of the draw's mesh.
    let history = MotionHistory {
        models: &[],
        meshes: &[Some(floor_strip())],
    };
    let refused = renderer.render_with_history(
        Some(still),
        eye,
        sun(),
        &[draw(&now, model, colour, 0.)],
        &[],
        history,
    );
    assert_eq!(
        refused.err(),
        Some(MeshError::InvalidVertex),
        "vertex count mismatch"
    );
    println!(
        "PASS deformed vertices: motion {:.5} (CPU {expected:.5}), {blind:.5} without the previous mesh",
        m[0]
    );
}

fn gpu_skinned_check() {
    let eye = [0.0; 3];
    let still = camera(eye, 0.0);
    let (cx, cy) = (W / 2, H / 2);
    let depth = 4.0;
    let model = mul(&translation(0., 0., -depth), &scale(2., 2., 1.));
    let colour = [0.8, 0.6, 0.5, 1.0];
    let step = 0.04;
    let envelope = extrem_gpu::Aabb::from_min_max([-0.5, -0.5, 0.0], [0.5 + step, 0.5, 0.0])
        .expect("envelope");
    let rest = shifted_wall(0.0).with_envelope(envelope).expect("rest");
    let posed = shifted_wall(step).with_envelope(envelope).expect("posed");

    // Reference: the posed wall built on the CPU.
    let mut reference = MeshRenderer::headless(W, H).expect("adapter");
    let draw_of = |mesh: &Arc<MeshData>| [draw(mesh, model, colour, 0.)];
    reference
        .render_materials(Some(still), eye, sun(), &draw_of(&posed), &[])
        .expect("reference frame");
    let expected_rgba = reference.read_rgba().expect("colour");
    let expected_depth = reference.read_depth().expect("depth");

    // The rest wall skinned by one joint that moves `step` along local X.
    let mut renderer = MeshRenderer::headless(W, H).expect("adapter");
    renderer.set_geometry_buffers(true).expect("prepass");
    let vertices: Vec<SkinVertexData> = rest
        .vertices()
        .iter()
        .map(|v| SkinVertexData {
            position: v.position,
            normal: [0.0, 0.0, 1.0],
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        })
        .collect();
    let device = renderer.context().device().clone();
    let queue = renderer.context().queue().clone();
    let mut skin = GpuSkin::new(&device, &vertices, 1).expect("skin");
    let refused = renderer.set_skinned_mesh(&rest, Some(&skin));
    assert_eq!(
        refused.err(),
        Some(MeshError::InvalidVertex),
        "skin without palette"
    );
    let pose = |renderer: &mut MeshRenderer, skin: &mut GpuSkin, dx: f32| {
        let joint = translation(dx, 0., 0.);
        skin.upload(&queue, SkinPalette::Matrices(&[joint]))
            .expect("palette");
        let mut encoder = device.create_command_encoder(&Default::default());
        skin.encode(&mut encoder);
        queue.submit([encoder.finish()]);
        renderer
            .render_with_history(
                Some(still),
                eye,
                sun(),
                &draw_of(&rest),
                &[],
                MotionHistory::default(),
            )
            .expect("skinned frame");
    };
    skin.upload(&queue, SkinPalette::Matrices(&[translation(0., 0., 0.)]))
        .expect("palette");
    renderer
        .set_skinned_mesh(&rest, Some(&skin))
        .expect("attach");
    pose(&mut renderer, &mut skin, 0.0);
    let still_motion = at(
        &renderer.read_geometry(GeometryPlane::Motion).expect("m"),
        2,
        cx,
        cy,
    )[0];
    pose(&mut renderer, &mut skin, step);
    let rgba = renderer.read_rgba().expect("colour");
    let depth_now = renderer.read_depth().expect("depth");
    let motion = renderer
        .read_geometry(GeometryPlane::Motion)
        .expect("motion");
    let differing = rgba
        .chunks_exact(4)
        .zip(expected_rgba.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "GPU-skinned colour differs from the CPU pose");
    let depth_delta = depth_now
        .iter()
        .zip(&expected_depth)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        depth_delta <= 1e-6,
        "GPU-skinned depth differs by {depth_delta}"
    );
    let a = project(&still, [2.0 * step, 0.0, -depth]);
    let b = project(&still, [0.0, 0.0, -depth]);
    let expected = a[0] - b[0];
    let m = at(&motion, 2, cx, cy);
    assert!(
        still_motion.abs() < 1e-4,
        "first skinned frame moved: {still_motion}"
    );
    near(
        m[0],
        expected,
        0.05 * expected.abs() + 2e-4,
        "GPU skinned motion x",
    );
    near(m[1], 0.0, 2e-4, "GPU skinned motion y");
    // Detached, the mesh draws its own rest vertices again.
    renderer.set_skinned_mesh(&rest, None).expect("detach");
    renderer
        .render_materials(Some(still), eye, sun(), &draw_of(&rest), &[])
        .expect("rest frame");
    let mut cpu = MeshRenderer::headless(W, H).expect("adapter");
    cpu.render_materials(Some(still), eye, sun(), &draw_of(&rest), &[])
        .expect("cpu rest");
    assert_eq!(
        renderer.read_rgba().expect("c"),
        cpu.read_rgba().expect("c"),
        "detached"
    );
    println!(
        "PASS GPU skinning: colour and depth identical to the CPU pose, motion {:.5} (CPU {expected:.5}), first frame {still_motion:.5}, detach restores the rest mesh",
        m[0]
    );
}

/// Three vertices: never a valid history for the four-vertex wall.
fn floor_strip() -> Arc<MeshData> {
    let c = [1.0; 3];
    MeshData::new(
        vec![
            vertex([0., 0., 0.], c),
            vertex([1., 0., 0.], c),
            vertex([0., 1., 0.], c),
        ],
        vec![0, 1, 2],
    )
    .expect("strip")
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
    deformation_check();
    skinned_check();
    gpu_skinned_check();
}
