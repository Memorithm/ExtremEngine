//! Rendered checks of the opt-in physical sky. They need a GPU adapter
//! (a software rasteriser is enough) and skip without one.
use extrem_gpu::{
    Exposure, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, PbrMaterial, PhysicalSky,
    SurfacePattern,
};

const W: u32 = 96;
const H: u32 = 64;
const EYE: [f32; 3] = [0.0, 1.7, 0.0];

fn camera(pitch: f32) -> [f32; 16] {
    let f = [0.0, pitch.sin(), pitch.cos()];
    let s = [-f[2], 0.0, f[0]];
    let sl = (s[0] * s[0] + s[2] * s[2]).sqrt();
    let s = [s[0] / sl, 0.0, s[2] / sl];
    let u = [
        s[1] * f[2] - s[2] * f[1],
        s[2] * f[0] - s[0] * f[2],
        s[0] * f[1] - s[1] * f[0],
    ];
    let d = |a: [f32; 3]| a[0] * EYE[0] + a[1] * EYE[1] + a[2] * EYE[2];
    // Row-major view, then projection with depth in 0..1.
    let view = [
        [s[0], s[1], s[2], -d(s)],
        [u[0], u[1], u[2], -d(u)],
        [-f[0], -f[1], -f[2], d(f)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let (near, far) = (0.1, 900.0);
    let k = 1.0 / (0.5f32).tan();
    let proj = [
        [k * H as f32 / W as f32, 0.0, 0.0, 0.0],
        [0.0, k, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), near * far / (near - far)],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|i| proj[r][i] * view[i][c]).sum();
        }
    }
    out
}

fn draw(positions: &[[f32; 3]], indices: Vec<u32>, color: f32) -> MeshDraw {
    let vertices = positions
        .iter()
        .map(|&position| MeshVertex {
            position,
            color: [color; 3],
        })
        .collect();
    let mut model = [0.0; 16];
    for i in [0, 5, 10, 15] {
        model[i] = 1.0;
    }
    MeshDraw {
        mesh: MeshData::new(vertices, indices).unwrap(),
        model,
        color: [1.0; 4],
        shininess: 0.0,
    }
}

fn scene() -> (Vec<MeshDraw>, Vec<Option<PbrMaterial>>) {
    let s = 420.0;
    let corners: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            [
                if i & 1 == 0 { -s } else { s },
                if i & 2 == 0 { -s } else { s },
                if i & 4 == 0 { -s } else { s },
            ]
        })
        .collect();
    let faces = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let indices = faces
        .iter()
        .flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]])
        .collect();
    let ground = [
        [-400.0, 0.0, 0.5],
        [400.0, 0.0, 0.5],
        [400.0, 0.0, 400.0],
        [-400.0, 0.0, 400.0],
    ];
    let material = |pattern| {
        Some(PbrMaterial {
            roughness: 0.9,
            metallic: 0.0,
            repeat: 1.0,
            pattern,
        })
    };
    (
        vec![
            draw(&corners, indices, 1.0),
            draw(&ground, vec![0, 2, 1, 0, 3, 2], 0.25),
        ],
        vec![
            material(SurfacePattern::Sky),
            material(SurfacePattern::Plain),
        ],
    )
}

fn light() -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 0.6, 0.8],
        color: [1.0; 3],
        intensity: 1.0,
        ambient: 0.2,
        specular_intensity: 0.0,
    }
}

fn frame(renderer: &mut MeshRenderer, pitch: f32) -> Vec<u8> {
    let (draws, materials) = scene();
    renderer
        .render_materials(Some(camera(pitch)), EYE, light(), &draws, &materials)
        .unwrap();
    let pixels = renderer.read_rgba().unwrap();
    if let Ok(dir) = std::env::var("EXTREM_SKY_FRAMES") {
        let name = format!("{dir}/sky_{}.ppm", (pitch * 1000.0) as i32);
        let mut ppm = format!("P6\n{W} {H}\n255\n").into_bytes();
        for p in pixels.chunks_exact(4) {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(name, ppm).unwrap();
    }
    pixels
}

fn at(p: &[u8], x: u32, y: u32) -> [f32; 3] {
    let i = ((y * W + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2]].map(f32::from)
}

fn sky(elevation_deg: f32) -> PhysicalSky {
    let e = elevation_deg.to_radians();
    PhysicalSky {
        metres_per_unit: 40.0,
        ..PhysicalSky::earth([0.0, e.sin(), e.cos()])
    }
}

#[test]
fn physical_sky_is_opt_in_and_reversible() {
    let Ok(mut renderer) = MeshRenderer::headless(W, H) else {
        eprintln!("no GPU adapter: skipping rendered sky checks");
        return;
    };
    let authored = frame(&mut renderer, 0.05);
    renderer.set_physical_sky(Some(sky(35.0))).unwrap();
    let physical = frame(&mut renderer, 0.05);
    assert_ne!(authored, physical);
    renderer.set_physical_sky(None).unwrap();
    assert_eq!(
        authored,
        frame(&mut renderer, 0.05),
        "disabled path changed"
    );
    // Invalid input is refused and leaves the authored sky in place.
    let mut bad = sky(35.0);
    bad.sun_direction = [0.0, 2.0, 0.0];
    assert!(renderer.set_physical_sky(Some(bad)).is_err());
    assert_eq!(authored, frame(&mut renderer, 0.05));
}

#[test]
fn daylight_sky_and_aerial_perspective() {
    let Ok(mut renderer) = MeshRenderer::headless(W, H) else {
        eprintln!("no GPU adapter: skipping rendered sky checks");
        return;
    };
    renderer.set_physical_sky(Some(sky(35.0))).unwrap();
    let state = renderer.physical_sky_state(EYE[1]).unwrap();
    assert!((13.5..16.5).contains(&state.ev100), "{}", state.ev100);
    // Looking up: the sky is blue and lighter towards the horizon.
    let up = frame(&mut renderer, 0.9);
    let top = at(&up, W / 2, 2);
    let low = at(&up, W / 2, H - 2);
    assert!(top[2] > top[0] + 20.0, "zenith side {top:?}");
    assert!(low[2] / low[0] < top[2] / top[0], "{low:?} {top:?}");
    // Level view: distant ground fades into the horizon haze.
    let level = frame(&mut renderer, 0.0);
    let horizon_sky = at(&level, W / 2, H / 2 - 3);
    let far = at(&level, W / 2, H / 2 + 1);
    let near = at(&level, W / 2, H - 1);
    let gap = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
    assert!(
        gap(far, horizon_sky) < gap(near, horizon_sky),
        "far {far:?} near {near:?} sky {horizon_sky:?}"
    );

    // A manual exposure two stops brighter lifts the same sky.
    renderer
        .set_physical_sky(Some(PhysicalSky {
            exposure: Exposure::Manual {
                ev100: state.ev100 - 2.0,
            },
            ..sky(35.0)
        }))
        .unwrap();
    let brighter = frame(&mut renderer, 0.9);
    let lifted = at(&brighter, W / 2, 2);
    assert!(lifted.iter().sum::<f32>() > top.iter().sum::<f32>() + 30.0);
}

#[test]
fn low_sun_reddens_the_horizon() {
    let Ok(mut renderer) = MeshRenderer::headless(W, H) else {
        eprintln!("no GPU adapter: skipping rendered sky checks");
        return;
    };
    renderer.set_physical_sky(Some(sky(1.5))).unwrap();
    let dusk = frame(&mut renderer, 0.08);
    // The sun sits straight ahead, near the bottom third of the frame.
    let glow = at(&dusk, W / 2 + 8, H / 2 + 2);
    assert!(glow[0] > glow[2], "warm glow {glow:?}");
}
