//! Required pixel qualification of the cascaded sun shadows.
//!
//! 1. Enabling then disabling cascades gives images bit-identical to a
//!    renderer that never enabled them.
//! 2. On a 400 m ground, the scene-fitted sun map spreads its texels over the
//!    whole ground and loses the shadow of a thin pole near the camera; the
//!    cascades resolve it.
//! 3. Seen from above, the penumbra widens with the distance to the caster,
//!    as the angular radius of the light predicts.
//! 4. Contact shadows darken pixels next to a small object resting on the
//!    ground and change nothing far from it.
//!
//! An optional directory argument receives the images as PPM. A missing
//! adapter is an error.
use extrem_gpu::{
    ContactShadows, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, PbrMaterial,
    ShadowCascades, SurfacePattern,
};
use std::sync::Arc;

const W: u32 = 256;
const H: u32 = 192;

type Mat = [f32; 16];
type Fail = Box<dyn std::error::Error>;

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

/// Perspective with 0..1 depth looking down -Z from `eye`, pitched down.
fn perspective(eye: [f32; 3], pitch: f32) -> Mat {
    let aspect = W as f32 / H as f32;
    let (near, far, focal) = (0.1, 1000.0, 1.6f32);
    let projection = [
        focal / aspect,
        0.,
        0.,
        0.,
        0.,
        focal,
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
    let (s, c) = pitch.sin_cos();
    let rx = [1., 0., 0., 0., 0., c, s, 0., 0., -s, c, 0., 0., 0., 0., 1.];
    mul(
        &projection,
        &mul(&rx, &translation(-eye[0], -eye[1], -eye[2])),
    )
}

/// Orthographic view straight down onto the ground, `half` metres wide on
/// each side of `centre`. Screen right is +X and screen up is -Z.
fn top_down(centre: [f32; 2], half: f32, height: f32) -> Mat {
    let aspect = W as f32 / H as f32;
    let (sx, sy) = (1.0 / half, aspect / half);
    let depth = 1.0 / 100.0;
    // Columns: world X, Y, Z, translation.
    [
        sx,
        0.,
        0.,
        0.,
        0.,
        0.,
        -depth,
        0.,
        0.,
        -sy,
        0.,
        0.,
        -centre[0] * sx,
        centre[1] * sy,
        height * depth,
        1.,
    ]
}

fn vertex(position: [f32; 3], color: [f32; 3]) -> MeshVertex {
    MeshVertex { position, color }
}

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

/// Unit cube resting on Y = 0 with flat face normals.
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
            vertices.push(vertex([p[0], p[1] + 0.5, p[2]], [0.8, 0.8, 0.8]));
            normals.push(n);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData::new_with_normals(vertices, normals, indices).expect("cube")
}

fn draw(mesh: &Arc<MeshData>, model: Mat) -> MeshDraw {
    MeshDraw {
        mesh: Arc::clone(mesh),
        model,
        color: [0.85, 0.85, 0.85, 1.],
        shininess: 0.,
    }
}

fn plain() -> Option<PbrMaterial> {
    Some(PbrMaterial {
        roughness: 1.0,
        metallic: 0.0,
        repeat: 1.0,
        pattern: SurfacePattern::Plain,
    })
}

/// Sun 45 degrees high, shining towards -X so shadows extend along -X.
fn sun() -> MeshLight {
    MeshLight {
        direction_to_light: [0.707, 0.707, 0.0],
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        ambient: 0.15,
        specular_intensity: 0.0,
    }
}

/// Ground 400 m wide, a pole 4 m tall and 0.2 m thick, and a 0.1 m cube.
fn scene() -> (Vec<MeshDraw>, Vec<Option<PbrMaterial>>) {
    let (floor, cube) = (floor(), cube());
    let draws = vec![
        draw(&floor, scale(400., 1., 400.)),
        draw(&cube, mul(&translation(0., 0., -4.), &scale(0.2, 4., 0.2))),
        draw(
            &cube,
            mul(&translation(-0.6, 0., -2.2), &scale(0.1, 0.1, 0.1)),
        ),
    ];
    let materials = vec![plain(); draws.len()];
    (draws, materials)
}

fn renderer() -> Result<MeshRenderer, Fail> {
    let mut r = MeshRenderer::headless(W, H)?;
    r.set_surface_maps(None, true)?;
    r.set_landscape(false, false);
    Ok(r)
}

fn frame(r: &mut MeshRenderer, camera: Mat, eye: [f32; 3]) -> Result<Vec<u8>, Fail> {
    let (draws, materials) = scene();
    r.render_materials(Some(camera), eye, sun(), &draws, &materials)?;
    Ok(r.read_rgba()?)
}

fn luminance(rgba: &[u8], x: u32, y: u32) -> f32 {
    let i = ((y * W + x) * 4) as usize;
    0.2126 * f32::from(rgba[i]) + 0.7152 * f32::from(rgba[i + 1]) + 0.0722 * f32::from(rgba[i + 2])
}

fn save(dir: &Option<String>, name: &str, rgba: &[u8]) -> Result<(), Fail> {
    let Some(dir) = dir else { return Ok(()) };
    let mut bytes = format!("P6\n{W} {H}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        bytes.extend_from_slice(&px[..3]);
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(format!("{dir}/{name}.ppm"), bytes)?;
    Ok(())
}

/// Width, in pixels, of the 10 % to 90 % transition along a row profile
/// crossing one shadow edge, interpolated between pixels.
fn edge_width(profile: &[f32]) -> f32 {
    let lit = profile.iter().cloned().fold(f32::MIN, f32::max);
    let dark = profile.iter().cloned().fold(f32::MAX, f32::min);
    let crossing = |level: f32| {
        let target = dark + (lit - dark) * level;
        for i in 1..profile.len() {
            let (a, b) = (profile[i - 1], profile[i]);
            if (a - target) * (b - target) <= 0.0 && a != b {
                return (i - 1) as f32 + (target - a) / (b - a);
            }
        }
        f32::NAN
    };
    (crossing(0.9) - crossing(0.1)).abs()
}

fn main() -> Result<(), Fail> {
    let dir = std::env::args().nth(1);
    let eye = [0.6, 1.7, 0.0];
    let view = perspective(eye, 0.45);

    // 1. Toggling the cascades off restores the previous images exactly.
    let mut never = renderer()?;
    let legacy = frame(&mut never, view, eye)?;
    let mut toggled = renderer()?;
    toggled.set_shadow_cascades(Some(ShadowCascades::default()))?;
    let cascaded = frame(&mut toggled, view, eye)?;
    toggled.set_shadow_cascades(None)?;
    let restored = frame(&mut toggled, view, eye)?;
    if restored != legacy {
        return Err("disabling cascades changed the image".into());
    }
    if toggled.last_shadow_cascades().is_some() {
        return Err("disabled cascades still reported".into());
    }
    println!("PASS toggle: disabled cascades reproduce the scene-fitted image bit for bit");
    save(&dir, "perspective-fitted", &legacy)?;
    save(&dir, "perspective-cascades", &cascaded)?;

    let project = |p: [f32; 3]| {
        let v = [p[0], p[1], p[2], 1.0];
        let clip: [f32; 4] = std::array::from_fn(|r| (0..4).map(|c| view[c * 4 + r] * v[c]).sum());
        (
            ((clip[0] / clip[3] * 0.5 + 0.5) * W as f32) as u32,
            ((0.5 - clip[1] / clip[3] * 0.5) * H as f32) as u32,
        )
    };

    // 2. The pole shadow seen from above: the sun is towards +X, so the
    // shadow runs along -X from the pole base at (0, -4) and is 0.2 m wide.
    let top = top_down([-2.0, -4.0], 3.0, 10.0);
    let top_eye = [-2.0, 10.0, -4.0];
    let metres_per_pixel = 6.0 / W as f32;
    let pixel = |x: f32, z: f32| {
        (
            ((x + 2.0) / metres_per_pixel + W as f32 * 0.5) as u32,
            ((z + 4.0) / metres_per_pixel + H as f32 * 0.5) as u32,
        )
    };
    let (draws, materials) = scene();
    let mut fitted = renderer()?;
    fitted.render_materials(Some(top), top_eye, sun(), &draws, &materials)?;
    let fitted_top = fitted.read_rgba()?;
    let mut sharp = renderer()?;
    sharp.set_shadow_cascades(Some(ShadowCascades {
        contact: None,
        ..Default::default()
    }))?;
    sharp.render_materials(Some(top), top_eye, sun(), &draws, &materials)?;
    let cascade_top = sharp.read_rgba()?;
    let report = sharp.last_shadow_cascades().ok_or("no cascades fitted")?;
    println!(
        "cascades: splits {:?} m, texels {:?} m",
        report.splits, report.texel
    );
    save(&dir, "top-down-fitted", &fitted_top)?;
    save(&dir, "top-down-cascades", &cascade_top)?;
    // Darkest shadow and edge sharpness across the band 1.5 m from the base.
    let band = |image: &[u8]| {
        let (x, y) = pixel(-1.5, -4.0);
        let profile: Vec<f32> = (y - 20..y + 20).map(|y| luminance(image, x, y)).collect();
        let lit = profile[0];
        let dark = profile.iter().cloned().fold(f32::MAX, f32::min);
        (dark / lit, edge_width(&profile[..20]) * metres_per_pixel)
    };
    let ((fitted_ratio, fitted_edge), (cascade_ratio, cascade_edge)) =
        (band(&fitted_top), band(&cascade_top));
    println!(
        "pole shadow / lit ground: fitted {fitted_ratio:.3} (edge {fitted_edge:.3} m), cascades {cascade_ratio:.3} (edge {cascade_edge:.3} m)"
    );
    if !(cascade_ratio < fitted_ratio - 0.1 && cascade_edge < 0.5 * fitted_edge) {
        return Err("cascades do not resolve the thin pole shadow".into());
    }
    println!("PASS resolution: thin caster on a 400 m ground resolved by the cascades");

    // 3. Penumbra seen from above, with a light four times wider than the sun.
    let radius = 0.02f32;
    let mut r = renderer()?;
    r.set_shadow_cascades(Some(ShadowCascades {
        light_radius: radius,
        contact: None,
        ..Default::default()
    }))?;
    r.render_materials(Some(top), top_eye, sun(), &draws, &materials)?;
    let above = r.read_rgba()?;
    save(&dir, "top-down-penumbra", &above)?;
    // The pole top (4 m) projects 4 m along -X; the shadow runs along -X
    // with its edges parallel to X. Measure a column across the shadow.
    let column = |x_world: f32| {
        // Average nine columns to remove the rotated filter grain.
        let (x, y0) = pixel(x_world, -4.0);
        let profile: Vec<f32> = (y0..y0 + 20)
            .map(|y| {
                (x - 4..=x + 4)
                    .map(|x| luminance(&above, x, y))
                    .sum::<f32>()
                    / 9.0
            })
            .collect();
        edge_width(&profile) * metres_per_pixel
    };
    let (near, far) = (column(-0.6), column(-3.4));
    let predicted = 2.0 * radius.tan() * 3.4 * std::f32::consts::SQRT_2;
    println!(
        "penumbra 10-90%: {near:.3} m at 0.6 m, {far:.3} m at 3.4 m (light-disc width {predicted:.3} m)"
    );
    if !(far > 2.0 * near && far > 0.5 * predicted && far < 2.0 * predicted) {
        return Err("penumbra does not widen with blocker distance".into());
    }
    println!("PASS penumbra: widens with distance to the caster as the light size predicts");

    // 4. Contact shadows need the geometry prepass. Coarse 256-texel
    // cascades lose most of the small cube's shadow; contact shadows restore it.
    let mut off = renderer()?;
    off.set_geometry_buffers(true)?;
    let coarse = ShadowCascades {
        resolution: 256,
        ..Default::default()
    };
    off.set_shadow_cascades(Some(ShadowCascades {
        contact: None,
        ..coarse
    }))?;
    let without = frame(&mut off, view, eye)?;
    let mut on = renderer()?;
    on.set_geometry_buffers(true)?;
    on.set_shadow_cascades(Some(ShadowCascades {
        contact: Some(ContactShadows::default()),
        ..coarse
    }))?;
    let with = frame(&mut on, view, eye)?;
    save(&dir, "perspective-coarse", &without)?;
    save(&dir, "perspective-contact", &with)?;
    let (cx, cy) = project([-0.6, 0.05, -2.2]);
    let mut darker = 0;
    let mut far_changes = 0;
    for y in 0..H {
        for x in 0..W {
            let delta = luminance(&without, x, y) - luminance(&with, x, y);
            let near_cube = x.abs_diff(cx) < 40 && y.abs_diff(cy) < 30;
            if delta > 8.0 && near_cube {
                darker += 1;
            }
            if delta.abs() > 1.0 && !near_cube && y > H / 2 {
                far_changes += 1;
            }
        }
    }
    println!(
        "contact: {darker} darker pixels around the cube, {far_changes} changed on open ground"
    );
    if darker < 10 || far_changes > 0 {
        return Err("contact shadows are missing or leak onto open ground".into());
    }
    println!("PASS contact: small resting object grounded, open ground untouched");
    Ok(())
}
