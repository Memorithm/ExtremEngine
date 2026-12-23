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

mod in_engine {
    use super::*;
    use extrem_engine::WgpuMeshRenderer;
    use extrem_engine::skinned_character::{
        CharacterAnimator, CharacterInstance, CharacterModel, CharacterPlaybackError,
        animate_characters, spawn_character,
    };
    use extrem_engine::{Camera, Engine, EngineConfig};
    use extrem_gpu::MeshRenderer;
    use extrem_math::Transform;

    const W: u32 = 96;
    const H: u32 = 128;

    fn model() -> CharacterModel {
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
        CharacterModel::from_glb(&character.to_glb("hero").unwrap()).unwrap()
    }

    // Temporary: stage markers that survive a process abort.
    fn probe(stage: &str) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "[character probe] {stage}");
    }

    fn differing(a: &[u8], b: &[u8]) -> usize {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 8))
            .count()
    }

    #[test]
    fn model_takes_its_colours_and_reach_from_the_file() {
        let model = model();
        let mesh = model.mesh();
        assert_eq!(mesh.vertices().len(), model.asset().vertices.len());
        // The drawn figure is blue: the texture reaches the vertex colours.
        let blue = mesh
            .vertices()
            .iter()
            .filter(|v| v.color[2] > v.color[0] + 0.05)
            .count();
        assert!(blue > mesh.vertices().len() / 4, "{blue} blue vertices");
        // Bounds hold a raised arm: wider than the rest shape.
        let aabb = mesh.local_aabb();
        let top = model
            .asset()
            .vertices
            .iter()
            .map(|v| v.position.y)
            .fold(f32::MIN, f32::max);
        assert!(aabb.max[1] > top + 0.1);
    }

    #[test]
    fn imported_character_is_drawn_and_follows_its_pose() {
        let Ok(gpu) = MeshRenderer::headless(W, H) else {
            eprintln!("no GPU adapter: skipping the in-engine character check");
            return;
        };
        probe(&format!("adapter {:?}", gpu.context().adapter().get_info()));
        let config = EngineConfig {
            viewport_aspect: W as f32 / H as f32,
            ..EngineConfig::default()
        };
        let mut engine = Engine::with_mesh_renderer(WgpuMeshRenderer::new(gpu), config);
        let camera = engine
            .world_mut()
            .spawn(Transform::from_translation(Vec3::new(0., 0.9, 3.2)));
        engine
            .world_mut()
            .insert(camera, Camera::default())
            .unwrap();
        probe("empty-tick");
        engine.tick(1. / 60.).unwrap();
        let empty = engine.renderer().gpu().read_rgba().unwrap();
        probe("after-empty-read");

        let model = model();
        probe("before-spawn");
        {
            // Temporary: split the first character frame into its parts.
            use extrem_engine::skinned_character::SkinnedCharacter;
            use extrem_gpu::{MeshDraw, MeshLight};
            let probe_model = &model;
            let mesh = probe_model.mesh().clone();
            let identity = [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ];
            let draw = MeshDraw {
                mesh: mesh.clone(),
                model: identity,
                color: [1.; 4],
                shininess: 0.,
            };
            let camera = (extrem_math::Mat4::perspective(0.8, W as f32 / H as f32, 0.1, 50.)
                .multiply(extrem_math::Mat4::translation(Vec3::new(0., -0.9, -3.2))))
            .data;
            let gpu = engine.renderer_mut().gpu_mut();
            let triangle = extrem_gpu::MeshData::new(
                vec![
                    extrem_gpu::MeshVertex {
                        position: [-0.5, 0.5, 0.],
                        color: [1., 0., 0.],
                    },
                    extrem_gpu::MeshVertex {
                        position: [0.5, 0.5, 0.],
                        color: [0., 1., 0.],
                    },
                    extrem_gpu::MeshVertex {
                        position: [0., 1.5, 0.],
                        color: [0., 0., 1.],
                    },
                ],
                vec![0, 1, 2],
            )
            .unwrap();
            let tri = MeshDraw {
                mesh: triangle,
                model: identity,
                color: [1.; 4],
                shininess: 0.,
            };
            gpu.render_materials(
                Some(camera),
                [0., 0.9, 3.2],
                MeshLight::default(),
                std::slice::from_ref(&tri),
                &[],
            )
            .unwrap();
            probe("triangle-drawn");
            let plain =
                extrem_gpu::MeshData::new(mesh.vertices().to_vec(), mesh.indices().to_vec())
                    .unwrap();
            gpu.render_materials(
                Some(camera),
                [0., 0.9, 3.2],
                MeshLight::default(),
                &[MeshDraw { mesh: plain, ..tri }],
                &[],
            )
            .unwrap();
            probe("plain-character-drawn");
            gpu.render_materials(
                Some(camera),
                [0., 0.9, 3.2],
                MeshLight::default(),
                std::slice::from_ref(&draw),
                &[],
            )
            .unwrap();
            probe("static-character-drawn");
            let skin = SkinnedCharacter::new(gpu.context(), probe_model.asset().clone()).unwrap();
            probe("skin-created");
            let mut encoder = gpu
                .context()
                .device()
                .create_command_encoder(&Default::default());
            skin.skin().encode(&mut encoder);
            gpu.context().queue().submit([encoder.finish()]);
            probe("skin-encoded");
            gpu.set_skinned_mesh(&mesh, Some(skin.skin())).unwrap();
            probe("skin-attached");
            gpu.render_materials(
                Some(camera),
                [0., 0.9, 3.2],
                MeshLight::default(),
                &[draw],
                &[],
            )
            .unwrap();
            probe("skinned-character-drawn");
            gpu.set_skinned_mesh(&mesh, None).unwrap();
            probe("skin-detached");
        }
        let hero = spawn_character(engine.world_mut(), &model, Transform::IDENTITY).unwrap();
        engine.tick(1. / 60.).unwrap();
        let renderer = engine.renderer();
        assert_eq!(renderer.character_count(), 1);
        assert_eq!(renderer.last_character_error(), None);
        assert!(matches!(renderer.last_mesh_result(), Some(Ok(_))));
        let rest = renderer.gpu().read_rgba().unwrap();
        probe("after-rest-read");
        assert!(differing(&empty, &rest) > 200, "character not drawn");

        // Raise the left arm and open the jaw through the instance.
        {
            let world = engine.world_mut();
            let instance = world.get_mut::<CharacterInstance>(hero).unwrap();
            let asset = std::sync::Arc::clone(instance.model().asset());
            let arm = asset.joint("upper_arm.L").unwrap();
            let t = &mut instance.pose.transforms[arm.0];
            t.rotation = (t.rotation * Quat::from_axis_angle(Vec3::Z, 1.2)).normalized();
            if !instance.morph_weights.is_empty() {
                instance.morph_weights[0] = 1.;
            }
        }
        engine.tick(1. / 60.).unwrap();
        assert_eq!(engine.renderer().last_character_error(), None);
        let raised = engine.renderer().gpu().read_rgba().unwrap();
        probe("after-raised-read");
        assert!(differing(&rest, &raised) > 20, "pose not shown");

        // An animator naming a missing clip keeps the pose and reports it.
        engine
            .world_mut()
            .insert(
                hero,
                CharacterAnimator {
                    clip: Some(7),
                    ..CharacterAnimator::default()
                },
            )
            .unwrap();
        assert_eq!(
            animate_characters(engine.world_mut(), 0.1),
            Err(CharacterPlaybackError::UnknownClip(7))
        );

        // Removing the character releases its skin.
        engine.world_mut().despawn(hero).unwrap();
        probe("after-despawn");
        engine.tick(1. / 60.).unwrap();
        assert_eq!(engine.renderer().character_count(), 0);
        let gone = engine.renderer().gpu().read_rgba().unwrap();
        probe("after-gone-read");
        assert!(differing(&empty, &gone) < 20);
    }
}
