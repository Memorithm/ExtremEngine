use extrem_animation::JointId;
use extrem_animation::dual_quat::{DualQuat, deform_dual_quaternion};
use extrem_animation::skin::{SkinVertex, deform};
use extrem_gpu::GpuContext;
use extrem_gpu::skinning::{
    GpuSkin, MorphTargetData, SkinPalette, SkinVertexData, SkinningError, morph_cpu, skin_cpu,
};
use extrem_math::{Mat4, Quat, Transform, Vec3};

/// Cylinder of radius 0.2 along +X from 0 to 2, bound to two joints that
/// meet at x = 1 with a smooth weight ramp.
fn tube() -> Vec<SkinVertexData> {
    let mut out = Vec::new();
    for i in 0..=20 {
        let x = i as f32 * 0.1;
        let w1 = ((x - 0.6) / 0.8).clamp(0., 1.);
        for k in 0..12 {
            let a = k as f32 / 12. * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            out.push(SkinVertexData {
                position: [x, 0.2 * c, 0.2 * s],
                normal: [0., c, s],
                joints: [0, 1, 0, 0],
                weights: [1. - w1, w1, 0., 0.],
            });
        }
    }
    out
}

/// Joint 1 sits at x = 1; its skinning matrix applies `rotation` about it.
fn palette(rotation: Quat) -> (Vec<Mat4>, Vec<DualQuat>) {
    let pivot = Vec3::new(1., 0., 0.);
    let moved = Transform {
        translation: pivot,
        rotation,
        scale: Vec3::ONE,
    };
    let skinning = moved
        .to_mat4()
        .multiply(Mat4::translation(Vec3::new(-1., 0., 0.)));
    let matrices = vec![Mat4::IDENTITY, skinning];
    let quats = matrices
        .iter()
        .map(|m| DualQuat::from_matrix(m).unwrap())
        .collect();
    (matrices, quats)
}

fn reference_vertices(v: &[SkinVertexData]) -> Vec<SkinVertex> {
    v.iter()
        .map(|v| SkinVertex {
            position: Vec3::new(v.position[0], v.position[1], v.position[2]),
            normal: Vec3::new(v.normal[0], v.normal[1], v.normal[2]),
            influences: [
                (JointId(v.joints[0] as usize), v.weights[0]),
                (JointId(v.joints[1] as usize), v.weights[1]),
                (JointId(v.joints[2] as usize), v.weights[2]),
                (JointId(v.joints[3] as usize), v.weights[3]),
            ],
        })
        .collect()
}

fn close(a: [f32; 3], b: Vec3, tol: f32) {
    let d = ((a[0] - b.x).powi(2) + (a[1] - b.y).powi(2) + (a[2] - b.z).powi(2)).sqrt();
    assert!(d < tol, "{a:?} vs {b:?}");
}

#[test]
fn cpu_paths_match_the_animation_reference() {
    let vertices = tube();
    let reference = reference_vertices(&vertices);
    let rotation =
        (Quat::from_axis_angle(Vec3::Z, 1.1) * Quat::from_axis_angle(Vec3::X, 0.7)).normalized();
    let (matrices, quats) = palette(rotation);
    let flat: Vec<[f32; 16]> = matrices.iter().map(|m| m.data).collect();
    let packed: Vec<[f32; 8]> = quats.iter().map(DualQuat::to_array).collect();

    let lbs = skin_cpu(&vertices, 2, SkinPalette::Matrices(&flat)).unwrap();
    let lbs_ref = deform(&reference, &matrices).unwrap();
    for (a, b) in lbs.iter().zip(&lbs_ref) {
        close(a.0, b.position, 1e-5);
        close(a.1, b.normal, 1e-4);
    }
    let dqs = skin_cpu(&vertices, 2, SkinPalette::DualQuaternions(&packed)).unwrap();
    let dqs_ref = deform_dual_quaternion(&reference, &quats).unwrap();
    for (a, b) in dqs.iter().zip(&dqs_ref) {
        close(a.0, b.position, 1e-5);
        close(a.1, b.normal, 1e-4);
    }
    // Fully bound vertices agree between methods.
    for (i, v) in vertices.iter().enumerate() {
        if v.weights[0] == 1. || v.weights[1] == 1. {
            close(
                lbs[i].0,
                Vec3::new(dqs[i].0[0], dqs[i].0[1], dqs[i].0[2]),
                1e-4,
            );
        }
    }
}

#[test]
fn dual_quaternions_keep_volume_under_twist() {
    let vertices = tube();
    // Half a turn of twist around the bone axis.
    let (matrices, quats) = palette(Quat::from_axis_angle(Vec3::X, std::f32::consts::PI * 0.95));
    let flat: Vec<[f32; 16]> = matrices.iter().map(|m| m.data).collect();
    let packed: Vec<[f32; 8]> = quats.iter().map(DualQuat::to_array).collect();
    let lbs = skin_cpu(&vertices, 2, SkinPalette::Matrices(&flat)).unwrap();
    let dqs = skin_cpu(&vertices, 2, SkinPalette::DualQuaternions(&packed)).unwrap();
    let radius = |p: [f32; 3]| (p[1] * p[1] + p[2] * p[2]).sqrt();
    // The ring at x = 1 has equal weights.
    let ring: Vec<usize> = (0..vertices.len())
        .filter(|&i| (vertices[i].position[0] - 1.).abs() < 1e-4)
        .collect();
    let lbs_r = ring.iter().map(|&i| radius(lbs[i].0)).fold(0f32, f32::max);
    let dqs_r = ring
        .iter()
        .map(|&i| radius(dqs[i].0))
        .fold(f32::INFINITY, f32::min);
    assert!(lbs_r < 0.05, "linear blending collapses: {lbs_r}");
    assert!(
        (dqs_r - 0.2).abs() < 1e-3,
        "dual quaternion keeps radius: {dqs_r}"
    );
}

#[test]
fn invalid_inputs_are_refused() {
    let mut vertices = tube();
    let flat = [Mat4::IDENTITY.data; 2];
    assert_eq!(
        skin_cpu(&[], 2, SkinPalette::Matrices(&flat)),
        Err(SkinningError::Empty)
    );
    assert!(matches!(
        skin_cpu(&vertices, 1, SkinPalette::Matrices(&flat)),
        Err(SkinningError::Vertex(_, _) | SkinningError::PaletteLength { .. })
    ));
    let mut bad = flat;
    bad[1][3] = 0.5;
    assert_eq!(
        skin_cpu(&vertices, 2, SkinPalette::Matrices(&bad)),
        Err(SkinningError::Palette(1, "not affine"))
    );
    let dq = [[0., 0., 0., 2., 0., 0., 0., 0.]; 2];
    assert_eq!(
        skin_cpu(&vertices, 2, SkinPalette::DualQuaternions(&dq)),
        Err(SkinningError::Palette(0, "real part is not unit"))
    );
    vertices[5].weights = [0.5, 0.4, 0., 0.];
    assert_eq!(
        skin_cpu(&vertices, 2, SkinPalette::Matrices(&flat)),
        Err(SkinningError::Vertex(5, "weights do not sum to one"))
    );
    assert!(DualQuat::from_matrix(&Mat4::scale(Vec3::new(2., 1., 1.))).is_err());
    // Equal weights on opposite half turns collapse the linear part.
    let mut half = Mat4::IDENTITY.data;
    half[0] = -1.;
    half[5] = -1.;
    let singular = [Mat4::IDENTITY.data, half];
    let mut vertices = tube();
    vertices.truncate(1);
    vertices[0].weights = [0.5, 0.5, 0., 0.];
    assert_eq!(
        skin_cpu(&vertices, 2, SkinPalette::Matrices(&singular)),
        Err(SkinningError::Vertex(0, "singular blended matrix"))
    );
}

#[test]
fn gpu_pass_matches_the_cpu_arithmetic() {
    let Ok(ctx) = GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the skinning comparison");
        return;
    };
    let vertices = tube();
    let rotation =
        (Quat::from_axis_angle(Vec3::Y, 0.9) * Quat::from_axis_angle(Vec3::X, 2.)).normalized();
    let (matrices, quats) = palette(rotation);
    let flat: Vec<[f32; 16]> = matrices.iter().map(|m| m.data).collect();
    let packed: Vec<[f32; 8]> = quats.iter().map(DualQuat::to_array).collect();
    let mut skin = GpuSkin::new(ctx.device(), &vertices, 2).unwrap();
    for palette in [
        SkinPalette::Matrices(&flat),
        SkinPalette::DualQuaternions(&packed),
    ] {
        skin.upload(ctx.queue(), palette).unwrap();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        skin.encode(&mut encoder);
        ctx.queue().submit([encoder.finish()]);
        let gpu = skin.read(ctx.device(), ctx.queue()).unwrap();
        let cpu = skin_cpu(&vertices, 2, palette).unwrap();
        assert_eq!(gpu.len(), cpu.len());
        for (g, c) in gpu.iter().zip(&cpu) {
            close(g.0, Vec3::new(c.0[0], c.0[1], c.0[2]), 1e-4);
            close(g.1, Vec3::new(c.1[0], c.1[1], c.1[2]), 1e-3);
        }
    }
    assert_eq!(skin.read_rejected(ctx.device(), ctx.queue()).unwrap(), 0);
    // A singular blend keeps the rest vertex and is counted.
    let mut half = Mat4::IDENTITY.data;
    half[0] = -1.;
    half[5] = -1.;
    let singular = [Mat4::IDENTITY.data, half];
    let mut one = tube();
    one.truncate(1);
    one[0].weights = [0.5, 0.5, 0., 0.];
    let mut lone = GpuSkin::new(ctx.device(), &one, 2).unwrap();
    lone.upload(ctx.queue(), SkinPalette::Matrices(&singular))
        .unwrap();
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    lone.encode(&mut encoder);
    ctx.queue().submit([encoder.finish()]);
    assert_eq!(lone.read_rejected(ctx.device(), ctx.queue()).unwrap(), 1);
    let out = lone.read(ctx.device(), ctx.queue()).unwrap();
    assert_eq!(out[0].0, one[0].position);
    // A refused palette leaves the previous one in place.
    let bad = vec![[f32::NAN; 16]; 2];
    assert!(
        skin.upload(ctx.queue(), SkinPalette::Matrices(&bad))
            .is_err()
    );
    assert_eq!(
        skin.method(),
        Some(extrem_gpu::skinning::SkinningMethod::DualQuaternion)
    );
}

#[test]
fn previous_output_trails_by_one_pass_and_rest_vertices_can_change() {
    let Ok(ctx) = GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the previous-frame check");
        return;
    };
    let vertices = tube();
    let mut skin = GpuSkin::new(ctx.device(), &vertices, 2).unwrap();
    let run = |skin: &mut GpuSkin, angle: f32| {
        let (m, _) = palette(Quat::from_axis_angle(Vec3::Z, angle));
        let flat: Vec<[f32; 16]> = m.iter().map(|m| m.data).collect();
        skin.upload(ctx.queue(), SkinPalette::Matrices(&flat))
            .unwrap();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        skin.encode(&mut encoder);
        ctx.queue().submit([encoder.finish()]);
        (
            skin.read(ctx.device(), ctx.queue()).unwrap(),
            skin.read_previous(ctx.device(), ctx.queue()).unwrap(),
        )
    };
    // First pass: no motion.
    let (first, previous) = run(&mut skin, 0.3);
    assert_eq!(first, previous);
    // Second pass: the previous buffer holds the first result.
    let (second, previous) = run(&mut skin, 0.8);
    assert_eq!(previous, first);
    assert_ne!(second, first);
    // New rest vertices (e.g. after morphing) are used by the next pass.
    let mut moved = vertices.clone();
    for v in &mut moved {
        v.position[1] += 0.5;
    }
    skin.update_rest(ctx.queue(), &moved).unwrap();
    let (third, _) = run(&mut skin, 0.0);
    let (m, _) = palette(Quat::IDENTITY);
    let flat: Vec<[f32; 16]> = m.iter().map(|m| m.data).collect();
    let cpu = skin_cpu(&moved, 2, SkinPalette::Matrices(&flat)).unwrap();
    for (g, c) in third.iter().zip(&cpu) {
        close(g.0, Vec3::new(c.0[0], c.0[1], c.0[2]), 1e-4);
    }
    moved.pop();
    assert_eq!(
        skin.update_rest(ctx.queue(), &moved),
        Err(SkinningError::VertexCount {
            expected: vertices.len(),
            actual: vertices.len() - 1
        })
    );
}

/// Two targets on the tube: a bulge of the ring at x = 1 and a lift of
/// the far end, which overlap on no vertex.
fn targets(count: usize) -> Vec<MorphTargetData> {
    let ring: Vec<u32> = (120..132).collect();
    let end: Vec<u32> = ((count - 12) as u32..count as u32).collect();
    vec![
        MorphTargetData {
            positions: ring.iter().map(|_| [0., 0.05, 0.]).collect(),
            normals: ring.iter().map(|_| [0.3, 0., 0.]).collect(),
            vertices: ring,
        },
        MorphTargetData {
            positions: end.iter().map(|_| [0., 0.2, 0.]).collect(),
            normals: end.iter().map(|_| [0., 0., 0.]).collect(),
            vertices: end,
        },
    ]
}

#[test]
fn morph_targets_are_validated_and_match_on_cpu() {
    let vertices = tube();
    let t = targets(vertices.len());
    let morphed = morph_cpu(&vertices, &t, &[1., -0.5]).unwrap();
    assert!((morphed[120].position[1] - (vertices[120].position[1] + 0.05)).abs() < 1e-6);
    let n = morphed[120].normal;
    assert!((n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.).abs() < 1e-5);
    let last = vertices.len() - 1;
    assert!((morphed[last].position[1] - (vertices[last].position[1] - 0.1)).abs() < 1e-6);
    assert_eq!(morphed[0], vertices[0]);
    assert_eq!(
        morph_cpu(&vertices, &t, &[1.]),
        Err(SkinningError::MorphWeightCount {
            expected: 2,
            actual: 1
        })
    );
    let mut bad = t.clone();
    bad[0].vertices.swap(0, 1);
    assert_eq!(
        morph_cpu(&vertices, &bad, &[0., 0.]),
        Err(SkinningError::Morph(0, "vertices not strictly increasing"))
    );
    let mut bad = t.clone();
    bad[1].vertices[11] = vertices.len() as u32;
    assert_eq!(
        morph_cpu(&vertices, &bad, &[0., 0.]),
        Err(SkinningError::Morph(1, "vertex outside the mesh"))
    );
}

#[test]
fn gpu_morphs_then_skins_in_one_pass() {
    let Ok(ctx) = GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the morph check");
        return;
    };
    let vertices = tube();
    let t = targets(vertices.len());
    let mut skin = GpuSkin::new(ctx.device(), &vertices, 2).unwrap();
    assert!(skin.set_morph_weights(ctx.queue(), &[1.]).is_err());
    skin.set_morph_targets(ctx.device(), &t).unwrap();
    assert_eq!(skin.morph_target_count(), 2);
    let (m, _) = palette(Quat::from_axis_angle(Vec3::Z, 0.7));
    let flat: Vec<[f32; 16]> = m.iter().map(|m| m.data).collect();
    skin.upload(ctx.queue(), SkinPalette::Matrices(&flat))
        .unwrap();
    for weights in [[0., 0.], [1., -0.5], [0.25, 1.]] {
        skin.set_morph_weights(ctx.queue(), &weights).unwrap();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        skin.encode(&mut encoder);
        ctx.queue().submit([encoder.finish()]);
        let gpu = skin.read(ctx.device(), ctx.queue()).unwrap();
        let morphed = morph_cpu(&vertices, &t, &weights).unwrap();
        let cpu = skin_cpu(&morphed, 2, SkinPalette::Matrices(&flat)).unwrap();
        for (g, c) in gpu.iter().zip(&cpu) {
            close(g.0, Vec3::new(c.0[0], c.0[1], c.0[2]), 1e-4);
            close(g.1, Vec3::new(c.1[0], c.1[1], c.1[2]), 1e-3);
        }
    }
    assert_eq!(skin.read_rejected(ctx.device(), ctx.queue()).unwrap(), 0);
}
