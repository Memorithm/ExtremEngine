//! Required pixel qualification of the opt-in heightmap terrain path.
//!
//! 1. Opt-in: a renderer that received a heightmap layer and then `None` produces images,
//!    depth and geometry planes bit-identical to a renderer that never used the feature.
//! 2. Geometry: a terrain drawn from height textures matches, depth for depth, the same
//!    terrain meshed on the CPU (same triangulation, mixed strides, skirts and holes, a hole
//!    in a coarse patch removing its whole coarse quad) and drawn through the regular mesh
//!    path.
//! 3. Partial updates: a dirty-rectangle upload gives the same frame as a full upload, and
//!    a dirty rectangle against a tile the GPU no longer holds falls back to a full upload.
//! 4. Prepass: base colour, normals and static-camera motion of the heightmap draws.
//! 5. Full lighting: with a material, the heightmap terrain goes through the same pipelines
//!    as any draw, so cascaded sun shadows (cast and received), clustered local lights and
//!    the material model give the frame of the CPU mesh drawn with the same material.
//! 6. Imported glTF draws in the same frame leave the terrain unchanged where they do not
//!    cover it, in the opaque pass and in the prepass.
//!
//! A missing adapter is an error.
use extrem_gpu::{
    GeometryPlane, GltfMaterial, HeightmapLayer, HeightmapPatch, HeightmapTile, ImportedDraw,
    LocalLight, LocalLights, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, PbrMaterial,
    ShadowCascades, SurfacePattern, TexturedGeometry,
};
use std::sync::Arc;

const W: u32 = 192;
const H: u32 = 128;
const FOCAL: f32 = 1.732_050_8; // 1 / tan(30 degrees)

const SIZE: u32 = 32;
const APRON: u32 = 2;
const CELLS: u32 = 8;
const SPACING: f32 = 0.5;
const ORIGIN: [f32; 2] = [-8.0, -17.0];
const SKIRT: f32 = 0.5;
const COLOR: [u8; 4] = [200, 150, 100, 255];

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

fn rotation_x(angle: f32) -> Mat {
    let (s, c) = angle.sin_cos();
    [1., 0., 0., 0., 0., c, s, 0., 0., -s, c, 0., 0., 0., 0., 1.]
}

/// Perspective with 0..1 depth looking down -Z from `eye`, tilted down by `pitch` radians.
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

fn sun() -> MeshLight {
    MeshLight {
        direction_to_light: [0.4, 0.8, 0.45],
        color: [1.0, 0.96, 0.9],
        intensity: 0.85,
        ambient: 0.2,
        specular_intensity: 0.0,
    }
}

/// Analytic height of sample `(x, z)`, apron included.
fn height(x: i32, z: i32) -> f32 {
    let (wx, wz) = (
        ORIGIN[0] + x as f32 * SPACING,
        ORIGIN[1] + z as f32 * SPACING,
    );
    0.6 * (0.7 * wx).sin() + 0.4 * (0.9 * wz).cos() - 1.0
}

/// Holes in a stride-1 patch and one single quad inside the stride-2 patch, which must
/// remove the whole coarse quad around it.
fn is_hole(x: u32, z: u32) -> bool {
    ((20..23).contains(&x) && (19..22).contains(&z)) || (x, z) == (5, 21)
}

fn tile() -> HeightmapTile {
    let side = (SIZE + 1 + 2 * APRON) as i32;
    let apron = APRON as i32;
    let mut heights = Vec::with_capacity((side * side) as usize);
    for z in 0..side {
        for x in 0..side {
            heights.push(height(x - apron, z - apron));
        }
    }
    let holes = (0..SIZE * SIZE)
        .map(|i| u8::from(is_hole(i % SIZE, i / SIZE)))
        .collect();
    HeightmapTile::new(
        ORIGIN,
        SPACING,
        SIZE,
        APRON,
        heights,
        vec![COLOR; ((SIZE + 1) * (SIZE + 1)) as usize],
        holes,
    )
    .expect("tile")
}

/// One stride-2 patch over the near-left quarter, stride-1 patches elsewhere.
fn patches() -> Vec<HeightmapPatch> {
    let mut out = vec![HeightmapPatch {
        tile: 0,
        origin: [0, 16],
        stride: 2,
    }];
    for pz in 0..SIZE / CELLS {
        for px in 0..SIZE / CELLS {
            let origin = [px * CELLS, pz * CELLS];
            if origin[0] < 16 && origin[1] >= 16 {
                continue;
            }
            out.push(HeightmapPatch {
                tile: 0,
                origin,
                stride: 1,
            });
        }
    }
    out
}

fn layer() -> HeightmapLayer {
    HeightmapLayer {
        tiles: vec![Arc::new(tile())],
        patches: patches(),
        cells: CELLS,
        skirt_depth: SKIRT,
        material: None,
        shininess: 0.0,
    }
}

fn sample(x: i32, z: i32) -> f32 {
    let limit = (SIZE + APRON) as i32;
    let low = -(APRON as i32);
    height(x.clamp(low, limit), z.clamp(low, limit))
}

/// The same terrain meshed on the CPU, independently of the GPU path: quads split along the
/// minimum-to-maximum diagonal, holes removed, skirts on every patch border.
fn reference_mesh() -> Arc<MeshData> {
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let color = [linear(COLOR[0]), linear(COLOR[1]), linear(COLOR[2])];
    for patch in patches() {
        let stride = patch.stride as i32;
        let n = CELLS as i32 + 1;
        let mut push = |i: i32, j: i32, drop: f32| {
            let x = patch.origin[0] as i32 + i * stride;
            let z = patch.origin[1] as i32 + j * stride;
            let dx = sample(x + stride, z) - sample(x - stride, z);
            let dz = sample(x, z + stride) - sample(x, z - stride);
            let normal = [-dx, 2.0 * SPACING * stride as f32, -dz];
            let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
            vertices.push(MeshVertex {
                position: [
                    ORIGIN[0] + x as f32 * SPACING,
                    height(x, z) - drop,
                    ORIGIN[1] + z as f32 * SPACING,
                ],
                color,
            });
            normals.push(normal.map(|v| v / length));
            vertices.len() as u32 - 1
        };
        let mut grid = Vec::new();
        for j in 0..n {
            for i in 0..n {
                grid.push(push(i, j, 0.0));
            }
        }
        let at = |i: i32, j: i32| grid[(j * n + i) as usize];
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let qx = patch.origin[0] + (i * stride) as u32;
                let qz = patch.origin[1] + (j * stride) as u32;
                let stride = patch.stride;
                if (0..stride).any(|dz| (0..stride).any(|dx| is_hole(qx + dx, qz + dz))) {
                    continue;
                }
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
                indices.extend_from_slice(&[a, c, d, a, d, b]);
            }
        }
        let last = n - 1;
        let mut skirt = |i0: i32, j0: i32, i1: i32, j1: i32| {
            let (a, b) = (at(i0, j0), at(i1, j1));
            let base = push(i0, j0, SKIRT);
            push(i1, j1, SKIRT);
            indices.extend_from_slice(&[a, b, base + 1, a, base + 1, base]);
        };
        for k in 0..last {
            skirt(k, 0, k + 1, 0);
            skirt(k + 1, last, k, last);
            skirt(0, k + 1, 0, k);
            skirt(last, k, last, k + 1);
        }
    }
    MeshData::new_with_normals(vertices, normals, indices).expect("reference mesh")
}

fn renderer() -> MeshRenderer {
    let mut renderer = MeshRenderer::headless(W, H).expect("adapter");
    renderer.set_geometry_buffers(true).expect("prepass");
    renderer
}

struct Frame {
    rgba: Vec<u8>,
    depth: Vec<f32>,
    normal: Vec<f32>,
    albedo: Vec<f32>,
    motion: Vec<f32>,
}

fn render(renderer: &mut MeshRenderer, eye: [f32; 3], draws: &[MeshDraw]) -> Frame {
    let view = camera(eye, 0.45);
    renderer
        .render_lit(Some(view), eye, sun(), draws)
        .expect("render");
    Frame {
        rgba: renderer.read_rgba().expect("rgba"),
        depth: renderer.read_depth().expect("depth"),
        normal: renderer
            .read_geometry(GeometryPlane::Normal)
            .expect("normal"),
        albedo: renderer
            .read_geometry(GeometryPlane::Albedo)
            .expect("albedo"),
        motion: renderer
            .read_geometry(GeometryPlane::Motion)
            .expect("motion"),
    }
}

fn check(condition: bool, message: String) -> Result<(), String> {
    if condition {
        println!("ok    {message}");
        Ok(())
    } else {
        Err(format!("FAILED {message}"))
    }
}

fn main() -> Result<(), String> {
    let eye = [0.0, 3.0, 2.0];
    let marker = MeshData::new(
        vec![
            MeshVertex {
                position: [-0.5, -0.5, 0.0],
                color: [0.9, 0.8, 0.7],
            },
            MeshVertex {
                position: [0.5, -0.5, 0.0],
                color: [0.9, 0.8, 0.7],
            },
            MeshVertex {
                position: [0.0, 0.5, 0.0],
                color: [0.9, 0.8, 0.7],
            },
        ],
        vec![0, 1, 2],
    )
    .expect("marker");
    let marker = MeshDraw {
        mesh: marker,
        model: translation(0.0, 0.5, -6.0),
        color: [1.0; 4],
        shininess: 16.0,
    };

    // 1. Opt-in leaves regular frames untouched.
    let mut plain = renderer();
    let before = render(&mut plain, eye, std::slice::from_ref(&marker));
    let mut toggled = renderer();
    toggled
        .set_heightmap(Some(&layer()))
        .map_err(|e| e.to_string())?;
    toggled.set_heightmap(None).map_err(|e| e.to_string())?;
    let after = render(&mut toggled, eye, std::slice::from_ref(&marker));
    check(
        before.rgba == after.rgba
            && before.depth == after.depth
            && before.normal == after.normal
            && before.albedo == after.albedo
            && before.motion == after.motion,
        "frames are bit-identical after a heightmap layer is set then removed".into(),
    )?;

    // 2. GPU displacement matches the CPU mesh.
    let mut gpu = renderer();
    gpu.set_heightmap(Some(&layer()))
        .map_err(|e| e.to_string())?;
    let terrain = render(&mut gpu, eye, &[]);
    let mut cpu = renderer();
    let reference = render(
        &mut cpu,
        eye,
        &[MeshDraw {
            mesh: reference_mesh(),
            model: translation(0.0, 0.0, 0.0),
            color: [1.0; 4],
            shininess: 0.0,
        }],
    );
    let pixels = (W * H) as usize;
    let covered = terrain.depth.iter().filter(|d| **d < 1.0).count();
    let coverage_mismatch = terrain
        .depth
        .iter()
        .zip(&reference.depth)
        .filter(|(a, b)| (**a < 1.0) != (**b < 1.0))
        .count();
    let mut differences: Vec<f32> = terrain
        .depth
        .iter()
        .zip(&reference.depth)
        .filter(|(a, b)| **a < 1.0 && **b < 1.0)
        .map(|(a, b)| (a - b).abs())
        .collect();
    differences.sort_by(f32::total_cmp);
    let p99 = differences[differences.len() * 99 / 100];
    let max = *differences.last().unwrap_or(&0.0);
    println!(
        "      covered {covered}/{pixels}, coverage mismatch {coverage_mismatch}, depth diff p99 {p99:e} max {max:e}"
    );
    check(
        covered > pixels / 3,
        format!("terrain covers more than a third of the image ({covered} px)"),
    )?;
    check(
        coverage_mismatch * 1000 <= pixels,
        format!("coverage matches the CPU mesh within 0.1% ({coverage_mismatch} px)"),
    )?;
    check(
        p99 <= 1e-6,
        format!("99% of depths match the CPU mesh within 1e-6 ({p99:e})"),
    )?;
    let hole_pixels = reference.depth.iter().filter(|d| **d == 1.0).count();
    let mut solid = renderer();
    let mut no_holes = layer();
    let base = tile();
    no_holes.tiles = vec![Arc::new(
        HeightmapTile::new(
            base.origin(),
            base.spacing(),
            SIZE,
            APRON,
            (0..(SIZE + 1 + 2 * APRON).pow(2) as i32)
                .map(|i| {
                    let side = (SIZE + 1 + 2 * APRON) as i32;
                    height(i % side - APRON as i32, i / side - APRON as i32)
                })
                .collect(),
            vec![COLOR; ((SIZE + 1) * (SIZE + 1)) as usize],
            vec![0; (SIZE * SIZE) as usize],
        )
        .expect("solid tile"),
    )];
    solid
        .set_heightmap(Some(&no_holes))
        .map_err(|e| e.to_string())?;
    let filled = render(&mut solid, eye, &[]);
    let opened = filled
        .depth
        .iter()
        .zip(&terrain.depth)
        .filter(|(f, t)| **f < 1.0 && **t > **f)
        .count();
    check(
        opened > 0,
        format!("holes open the surface ({opened} px see past them, {hole_pixels} empty px)"),
    )?;

    // 3. Partial texture updates give the same frame as a full upload.
    let side = (SIZE + 1 + 2 * APRON) as usize;
    let edited = |base: &HeightmapTile, rect: [u32; 4], lift: f32, hole: bool| {
        let mut heights = base.heights().to_vec();
        for z in rect[1]..=rect[3] {
            for x in rect[0]..=rect[2] {
                heights[z as usize * side + x as usize] += lift;
            }
        }
        let mut holes = base.holes().to_vec();
        holes[(10 * SIZE + 10) as usize] = u8::from(hole);
        HeightmapTile::new(
            base.origin(),
            base.spacing(),
            SIZE,
            APRON,
            heights,
            base.colors().to_vec(),
            holes,
        )
        .expect("edited tile")
        .with_identity(7)
    };
    let with_tile = |tile: &Arc<HeightmapTile>| {
        let mut layer = layer();
        layer.tiles = vec![Arc::clone(tile)];
        layer
    };
    let first = Arc::new(tile().with_identity(7));
    let rect = [12, 8, 20, 14];
    let second = Arc::new(
        edited(&first, rect, 0.8, true)
            .with_dirty(&first, rect)
            .expect("dirty"),
    );
    let mut partial = renderer();
    partial
        .set_heightmap(Some(&with_tile(&first)))
        .map_err(|e| e.to_string())?;
    render(&mut partial, eye, &[]);
    partial
        .set_heightmap(Some(&with_tile(&second)))
        .map_err(|e| e.to_string())?;
    let patched = render(&mut partial, eye, &[]);
    let mut whole = renderer();
    whole
        .set_heightmap(Some(&with_tile(&second)))
        .map_err(|e| e.to_string())?;
    let uploaded = render(&mut whole, eye, &[]);
    let changed = patched
        .depth
        .iter()
        .zip(&terrain.depth)
        .filter(|(a, b)| a != b)
        .count();
    check(
        changed > 0 && patched.rgba == uploaded.rgba && patched.depth == uploaded.depth,
        format!("a dirty-rectangle update matches a full upload ({changed} px moved)"),
    )?;
    // A dirty rectangle relative to a tile the GPU no longer holds falls back to a full
    // upload instead of applying a partial diff to the wrong base.
    let third = Arc::new(
        edited(&first, [0, 0, 4, 4], -0.5, false)
            .with_dirty(&first, [0, 0, 4, 4])
            .expect("dirty"),
    );
    partial
        .set_heightmap(Some(&with_tile(&third)))
        .map_err(|e| e.to_string())?;
    let stale = render(&mut partial, eye, &[]);
    let mut fresh = renderer();
    fresh
        .set_heightmap(Some(&with_tile(&third)))
        .map_err(|e| e.to_string())?;
    let reference_third = render(&mut fresh, eye, &[]);
    check(
        stale.rgba == reference_third.rgba && stale.depth == reference_third.depth,
        "a stale dirty rectangle is uploaded whole".into(),
    )?;

    // 4. Prepass planes.
    let expected = [200.0f32, 150.0, 100.0].map(|c| {
        let c = c / 255.0;
        ((c + 0.055) / 1.055).powf(2.4)
    });
    let mut albedo_error = 0.0f32;
    let mut normal_error = 0.0f32;
    let mut motion = 0.0f32;
    for i in 0..pixels {
        if terrain.depth[i] >= 1.0 {
            continue;
        }
        for (c, expected) in expected.iter().enumerate() {
            albedo_error = albedo_error.max((terrain.albedo[i * 4 + c] - expected).abs());
            normal_error =
                normal_error.max((terrain.normal[i * 4 + c] - reference.normal[i * 4 + c]).abs());
        }
        motion = motion.max(
            terrain.motion[i * 2]
                .abs()
                .max(terrain.motion[i * 2 + 1].abs()),
        );
    }
    check(
        albedo_error <= 2.0 / 255.0,
        format!("base colour is the tile colour within 2/255 ({albedo_error})"),
    )?;
    let normal_mismatch = (0..pixels)
        .filter(|&i| terrain.depth[i] < 1.0 && reference.depth[i] < 1.0)
        .filter(|&i| {
            (0..3).any(|c| (terrain.normal[i * 4 + c] - reference.normal[i * 4 + c]).abs() > 1e-2)
        })
        .count();
    check(
        normal_mismatch * 200 <= covered,
        format!(
            "normals match the CPU mesh within 1e-2 on 99.5% of pixels ({normal_mismatch} px, max {normal_error})"
        ),
    )?;
    check(
        motion == 0.0,
        format!("a static camera gives zero motion ({motion})"),
    )?;
    lighting()?;
    imported(&terrain)?;
    println!("heightmap qualification passed");
    Ok(())
}

fn material() -> Option<PbrMaterial> {
    Some(PbrMaterial {
        roughness: 0.7,
        metallic: 0.0,
        repeat: 1.0,
        pattern: SurfacePattern::Plain,
    })
}

/// Unit cube centred on the origin.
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
            let position = [0, 1, 2].map(|i| 0.5 * n[i] + 0.5 * a * u[i] + 0.5 * b * v[i]);
            vertices.push(MeshVertex {
                position,
                color: [0.6, 0.6, 0.6],
            });
            normals.push(n);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData::new_with_normals(vertices, normals, indices).expect("cube")
}

fn lit_renderer() -> Result<MeshRenderer, String> {
    let mut renderer = MeshRenderer::headless(W, H).map_err(|e| e.to_string())?;
    renderer
        .set_surface_maps(None, true)
        .map_err(|e| e.to_string())?;
    renderer.set_landscape(false, false);
    renderer
        .set_shadow_cascades(Some(ShadowCascades::default()))
        .map_err(|e| e.to_string())?;
    renderer
        .set_local_lights(Some(LocalLights {
            lights: vec![LocalLight::point([2.0, -0.3, -6.0], 20_000.0, 5.0)],
            ..LocalLights::default()
        }))
        .map_err(|e| e.to_string())?;
    Ok(renderer)
}

fn lit_frame(
    renderer: &mut MeshRenderer,
    eye: [f32; 3],
    draws: &[MeshDraw],
) -> Result<(Vec<u8>, Vec<f32>), String> {
    let materials = vec![material(); draws.len()];
    let light = MeshLight {
        direction_to_light: [0.6, 0.45, 0.2],
        ..sun()
    };
    renderer
        .render_materials(Some(camera(eye, 0.45)), eye, light, draws, &materials)
        .map_err(|e| e.to_string())?;
    Ok((
        renderer.read_rgba().map_err(|e| e.to_string())?,
        renderer.read_depth().map_err(|e| e.to_string())?,
    ))
}

/// Average of the three colour channels over terrain pixels of `rgba` where `mask` is set.
fn mean(rgba: &[u8], mask: impl Fn(usize) -> bool) -> f32 {
    let (sum, n) = (0..rgba.len() / 4)
        .filter(|&i| mask(i))
        .fold((0.0, 0u32), |(s, n), i| {
            let v = (0..3).map(|c| f32::from(rgba[i * 4 + c])).sum::<f32>() / 3.0;
            (s + v, n + 1)
        });
    sum / n.max(1) as f32
}

/// Section 5: cascades, clustered local lights and the material model on heightmap terrain.
fn lighting() -> Result<(), String> {
    let eye = [0.0, 3.0, 2.0];
    let caster = MeshDraw {
        mesh: cube(),
        model: [
            1.2, 0., 0., 0., 0., 0.3, 0., 0., 0., 0., 1.2, 0., -1.0, 0.6, -5.0, 1.,
        ],
        color: [1.0; 4],
        shininess: 0.0,
    };
    let mut lit = layer();
    lit.material = material();
    let mut gpu = lit_renderer()?;
    gpu.set_heightmap(Some(&lit)).map_err(|e| e.to_string())?;
    let (terrain, terrain_depth) = lit_frame(&mut gpu, eye, std::slice::from_ref(&caster))?;
    let (open, _) = lit_frame(&mut gpu, eye, &[])?;
    let mut cpu = lit_renderer()?;
    let reference = MeshDraw {
        mesh: reference_mesh(),
        model: translation(0.0, 0.0, 0.0),
        color: [1.0; 4],
        shininess: 0.0,
    };
    let (mesh, mesh_depth) = lit_frame(&mut cpu, eye, &[reference.clone(), caster])?;
    let (mesh_open, _) = lit_frame(&mut cpu, eye, &[reference])?;

    let pixels = (W * H) as usize;
    let both: Vec<usize> = (0..pixels)
        .filter(|&i| terrain_depth[i] < 1.0 && mesh_depth[i] < 1.0)
        .collect();
    let mut errors: Vec<u8> = both
        .iter()
        .map(|&i| {
            (0..3)
                .map(|c| terrain[i * 4 + c].abs_diff(mesh[i * 4 + c]))
                .max()
                .unwrap_or(0)
        })
        .collect();
    errors.sort_unstable();
    let p99 = errors[errors.len() * 99 / 100];
    let max = *errors.last().unwrap_or(&0);
    let close = errors.iter().filter(|e| **e <= 2).count();
    println!(
        "      lit terrain: {} px, colour diff <= 2 on {close}, p99 {p99}, max {max}",
        both.len()
    );
    check(
        close * 100 >= both.len() * 99 && p99 <= 4,
        format!(
            "lit heightmap terrain matches the CPU mesh within 2/255 on 99% of pixels (p99 {p99})"
        ),
    )?;
    // The caster's shadow and the point light reach the heightmap terrain as they reach the
    // CPU mesh.
    let shaded = |with: &[u8], without: &[u8]| {
        both.iter()
            .filter(|&&i| (0..3).any(|c| with[i * 4 + c] + 8 < without[i * 4 + c]))
            .count()
    };
    let (gpu_shadow, cpu_shadow) = (shaded(&terrain, &open), shaded(&mesh, &mesh_open));
    check(
        gpu_shadow > 100 && gpu_shadow.abs_diff(cpu_shadow) * 20 <= cpu_shadow,
        format!(
            "the caster's shadow falls on the heightmap terrain ({gpu_shadow} px, CPU mesh {cpu_shadow} px)"
        ),
    )?;
    let mut dark = layer();
    dark.material = material();
    let mut unlit = MeshRenderer::headless(W, H).map_err(|e| e.to_string())?;
    unlit
        .set_surface_maps(None, true)
        .map_err(|e| e.to_string())?;
    unlit.set_landscape(false, false);
    unlit
        .set_shadow_cascades(Some(ShadowCascades::default()))
        .map_err(|e| e.to_string())?;
    unlit
        .set_heightmap(Some(&dark))
        .map_err(|e| e.to_string())?;
    let (no_local, _) = lit_frame(&mut unlit, eye, &[])?;
    let brightened = |with: &[u8], without: &[u8]| {
        both.iter()
            .filter(|&&i| (0..3).all(|c| with[i * 4 + c] > without[i * 4 + c] + 8))
            .count()
    };
    let lit_px = brightened(&open, &no_local);
    let near_light = |i: usize| terrain_depth[i] < 1.0 && open[i * 4] > no_local[i * 4] + 8;
    let (with_light, without_light) = (mean(&open, near_light), mean(&no_local, near_light));
    check(
        lit_px > 200,
        format!(
            "the clustered point light brightens {lit_px} px of heightmap terrain ({without_light:.1} -> {with_light:.1})"
        ),
    )?;
    Ok(())
}

/// Section 6: terrain drawn in a frame that also holds an imported glTF draw.
fn imported(terrain: &Frame) -> Result<(), String> {
    let eye = [0.0, 3.0, 2.0];
    let mesh = cube();
    let uvs = vec![[0.0, 0.0]; mesh.vertices().len()];
    let geometry = TexturedGeometry::new(mesh, uvs).map_err(|e| e.to_string())?;
    let mut renderer = renderer();
    renderer
        .set_heightmap(Some(&layer()))
        .map_err(|e| e.to_string())?;
    renderer
        .set_imported_draws(&[ImportedDraw {
            geometry,
            material: Arc::new(GltfMaterial::default()),
            model: [
                0.6, 0., 0., 0., 0., 0.6, 0., 0., 0., 0., 0.6, 0., 1.5, 0.0, -5.0, 1.,
            ],
        }])
        .map_err(|e| e.to_string())?;
    let mixed = render(&mut renderer, eye, &[]);
    let pixels = (W * H) as usize;
    let covered = (0..pixels)
        .filter(|&i| mixed.depth[i] < terrain.depth[i])
        .count();
    let moved = (0..pixels)
        .filter(|&i| mixed.depth[i] >= terrain.depth[i])
        .filter(|&i| {
            mixed.depth[i] != terrain.depth[i]
                || mixed.rgba[i * 4..i * 4 + 4] != terrain.rgba[i * 4..i * 4 + 4]
                || mixed.normal[i * 4..i * 4 + 4] != terrain.normal[i * 4..i * 4 + 4]
        })
        .count();
    check(
        covered > 50 && moved == 0,
        format!(
            "an imported draw covers {covered} px and leaves every other terrain pixel unchanged ({moved} differ)"
        ),
    )
}
