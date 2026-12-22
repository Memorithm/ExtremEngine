use extrem_animation::gltf::import_skinned_glb;
use extrem_animation::skin::deform;
use extrem_animation::{LocalPose, ModelPose};
use extrem_character::{CharacterOptions, RgbaImage, character_from_image};
use extrem_engine::skinned_character::{PosePalette, SkinnedCharacter, morphed_vertices};
use extrem_gpu::GpuContext;
use extrem_gpu::skinning::SkinningMethod;
use extrem_math::{Quat, Vec3};

fn asset() -> extrem_animation::gltf::SkinnedAsset {
    let mut image = RgbaImage::filled(192, 224, [248, 248, 248, 255]).unwrap();
    for (x0, x1, y0, y1) in [
        (83, 109, 16, 44),
        (90, 102, 43, 61),
        (72, 120, 55, 121),
        (20, 72, 61, 76),
        (120, 172, 61, 76),
        (72, 91, 119, 197),
        (101, 120, 119, 197),
    ] {
        for y in y0..y1 {
            for x in x0..x1 {
                image.set_pixel(x, y, [43, 76, 130, 255]);
            }
        }
    }
    let character = character_from_image(&image, &CharacterOptions::default()).unwrap();
    import_skinned_glb(&character.to_glb("hero").unwrap()).unwrap()
}

fn bent(asset: &extrem_animation::gltf::SkinnedAsset) -> LocalPose {
    let mut pose = LocalPose::from_bind_pose(&asset.skeleton);
    let elbow = asset.joint("forearm.L").unwrap();
    let t = &mut pose.transforms[elbow.0];
    t.rotation = (t.rotation * Quat::from_axis_angle(Vec3::Z, 0.7)).normalized();
    pose
}

#[test]
fn palettes_and_morphs_match_the_cpu_reference() {
    let asset = asset();
    let pose = bent(&asset);
    let PosePalette::Matrices(flat) =
        PosePalette::new(&asset, &pose, SkinningMethod::Linear).unwrap()
    else {
        panic!("linear palette expected");
    };
    let expected = ModelPose::from_local_pose(&pose, &asset.skeleton)
        .unwrap()
        .matrix_palette(&asset.skeleton)
        .unwrap();
    assert_eq!(flat.len(), expected.len());
    assert!(flat.iter().zip(&expected).all(|(a, b)| *a == b.data));
    assert!(matches!(
        PosePalette::new(&asset, &pose, SkinningMethod::DualQuaternion).unwrap(),
        PosePalette::DualQuaternions(q) if q.len() == asset.skeleton.len()
    ));
    // A morph moves only its own vertices.
    assert!(!asset.morphs.is_empty());
    let mut weights = vec![0.; asset.morphs.len()];
    weights[0] = 1.;
    let morphed = morphed_vertices(&asset, &weights).unwrap();
    let moved: Vec<u32> = (0..asset.vertices.len() as u32)
        .filter(|&i| {
            (morphed[i as usize].position - asset.vertices[i as usize].position).length() > 0.
        })
        .collect();
    assert!(!moved.is_empty());
    assert!(
        moved
            .iter()
            .all(|i| asset.morphs.targets()[0].vertices.contains(i))
    );
}

#[test]
fn gpu_character_follows_poses_and_morphs() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the character playback check");
        return;
    };
    let asset = asset();
    let pose = bent(&asset);
    let mut character = SkinnedCharacter::new(&gpu, asset.clone()).unwrap();
    let mut weights = vec![0.; asset.morphs.len()];
    weights[0] = 1.;
    character.set_morph_weights(&gpu, &weights).unwrap();
    assert_eq!(character.morph_weights(), weights.as_slice());
    character
        .set_pose(&gpu, &pose, SkinningMethod::Linear)
        .unwrap();
    character.submit(&gpu);
    let out = character.skin().read(gpu.device(), gpu.queue()).unwrap();
    let palette = ModelPose::from_local_pose(&pose, &asset.skeleton)
        .unwrap()
        .matrix_palette(&asset.skeleton)
        .unwrap();
    let reference = deform(&morphed_vertices(&asset, &weights).unwrap(), &palette).unwrap();
    assert_eq!(out.len(), reference.len());
    for (g, r) in out.iter().zip(&reference) {
        let p = Vec3::new(g.0[0], g.0[1], g.0[2]);
        assert!((p - r.position).length() < 1e-4);
    }
    assert_eq!(
        character
            .skin()
            .read_rejected(gpu.device(), gpu.queue())
            .unwrap(),
        0
    );
    // Wrong weight count is refused and the shape is kept.
    assert!(character.set_morph_weights(&gpu, &[1.]).is_err());
    assert_eq!(character.morph_weights(), weights.as_slice());
}
