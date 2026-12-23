use super::*;
use extrem_character::{CharacterOptions, RgbaImage, character_from_image};

#[test]
fn studio_linked_skin_survives_save_reload_and_animates_the_runtime_npc() -> Result<()> {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "extrem-linked-npc-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
    )));
    let project = scratch.0.join("Projets").join("PNJ test");
    let dir = project.join("Scenes");
    let export = project.join("Assets/Personnages/Export-001");
    std::fs::create_dir_all(&dir)?;
    std::fs::create_dir_all(&export)?;
    std::fs::write(project.join("project.extrem"), "Extrem 1\nPavillon\n")?;
    let mut image = RgbaImage::filled(192, 224, [248, 248, 248, 255])?;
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
    let character = character_from_image(&image, &CharacterOptions::default())?;
    std::fs::write(
        export.join("Personnage.glb"),
        character.to_glb("Personnage")?,
    )?;
    std::fs::write(export.join("Personnage.rig.json"), character.rig_json()?)?;
    let mut world = World::new();
    let mut scene = Scene::new("Studio 1");
    let mut add = |name, pos, scale, role| -> Result<_> {
        let id = scene.spawn_entity(
            &mut world,
            name,
            Transform {
                translation: pos,
                scale,
                ..Transform::IDENTITY
            },
        )?;
        world.insert(id, role)?;
        Ok(id)
    };
    let ground = add(
        "Sol",
        Vec3::new(0., -0.25, 0.),
        Vec3::new(14., 0.5, 14.),
        BodyRole::Fixed,
    )?;
    let npc = add(
        "PNJ",
        Vec3::new(-4., 0.55, 0.),
        Vec3::new(0.6, 1.1, 0.6),
        BodyRole::Npc,
    )?;
    add(
        "But",
        Vec3::new(4., 0.1, 0.),
        Vec3::new(0.3, 0.2, 0.3),
        BodyRole::NpcGoal,
    )?;
    let mut studio = Studio::install(&mut world, scene, dir.clone())?;
    studio.project = Some(projects::Entry {
        name: "PNJ test".into(),
        template: 0,
    });
    studio.editor.selection = Some(npc);
    let mut ui = ui::Ui::new();
    use crate::workbench::{Command, Menu, Panel};
    let size = Vec3::new(1180., 730., 1.);
    ui.workbench(&studio, size, Panel::Menu(Menu::Characters));
    let choice = Action::Workbench(Command::Invoke(workbench::Item::CharacterLink));
    let (x, y) = ui.target(choice).ok_or("Contrôle de liaison absent")?;
    let mut router = workbench::Workbench::default();
    router.route(
        Some(Action::Workbench(Command::Menu(Menu::Characters))),
        false,
        studio.view_preferences(),
    );
    let action = router
        .route(
            ui.hit(Vec3::new(x, y, 0.)),
            false,
            studio.view_preferences(),
        )
        .action;
    assert_eq!(action, Some(Action::LinkNpcCharacter(true)));
    studio.action(&mut world, action.unwrap())?;
    assert_eq!(world.get::<CharacterLink>(npc).unwrap().slot(), 1);
    studio.action(&mut world, Action::Undo)?;
    assert!(world.get::<CharacterLink>(npc).is_none());
    studio.action(&mut world, Action::Redo)?;
    assert_eq!(world.get::<CharacterLink>(npc).unwrap().slot(), 1);

    studio.write_version(&world)?;
    // A character-only document must already use the enhanced scene schema.
    assert!(lighting::encode(&studio, &world)?.starts_with("// Extrem Studio 9\n"));
    let (reopened, scene) = model::latest(&dir)?;
    assert_eq!(
        reopened
            .get::<CharacterLink>(scene.roots[1])
            .unwrap()
            .slot(),
        1
    );

    // A scene containing both independent features must retain both through
    // the same document parser and the same F5 extraction.
    studio.editor.selection = Some(ground);
    let material = crate::material_editor::Editor::new()?;
    studio.apply_material_graph(&mut world, &material.graph)?;
    studio.write_version(&world)?;
    // A newer export must not move this saved PNJ to another asset.
    std::fs::create_dir(export.with_file_name("Export-002"))?;
    let (mut original, scene) = model::latest(&dir)?;
    let npc = *scene
        .roots
        .iter()
        .find(|&&id| original.get::<BodyRole>(id) == Some(&BodyRole::Npc))
        .unwrap();
    assert_eq!(original.get::<CharacterLink>(npc).unwrap().slot(), 1);
    assert_eq!(
        lighting::surface(&original, scene.roots[0]).procedural_slot(),
        Some(0)
    );
    let studio = Studio::install(&mut original, scene, dir)?;
    studio.sync_lighting(&mut original)?;
    let before = *original.get::<Transform>(npc).unwrap();
    let proxy = Arc::clone(&original.get::<MeshInstance>(npc).unwrap().geometry);
    let (mut run, mut world) = Session::start(&studio, &original)?;
    assert!(
        world
            .iter::<PbrMaterial>()
            .any(|(_, mat)| { mat.pattern == SurfacePattern::Procedural(0) })
    );
    let (actor, mesh) = world
        .iter::<MeshInstance>()
        .find(|(_, mesh)| mesh.geometry.indices().len() == character.mesh.indices.len())
        .ok_or("Le PNJ F5 n’a pas reçu le maillage GLB")?;
    let first = Arc::clone(&mesh.geometry);
    assert!(!Arc::ptr_eq(&proxy, &first));
    assert_eq!(first.indices(), &character.mesh.indices);
    let mut extractor = extrem_engine::MeshExtractor::default();
    extractor.extract(&world)?;
    assert!(
        extractor
            .draws()
            .iter()
            .any(|draw| Arc::ptr_eq(&draw.mesh, &first))
    );
    let input = Input::default();
    let mut moved_and_deformed = false;
    let mut poses = std::collections::BTreeSet::from([Arc::as_ptr(&first)]);
    for _ in 0..180 {
        run.step(&mut world, &input);
        let mesh = &world.get::<MeshInstance>(actor).unwrap().geometry;
        let x = world.get::<Transform>(actor).unwrap().translation.x;
        poses.insert(Arc::as_ptr(mesh));
        moved_and_deformed |= x > -3.8
            && mesh
                .vertices()
                .iter()
                .zip(first.vertices())
                .any(|(a, b)| a.position != b.position);
    }
    assert!(moved_and_deformed);
    assert!((3..=9).contains(&poses.len()));
    assert!(!run.npc_fault);
    assert_eq!(*original.get::<Transform>(npc).unwrap(), before);
    assert!(Arc::ptr_eq(
        &original.get::<MeshInstance>(npc).unwrap().geometry,
        &proxy
    ));
    limp_skin(&studio, &mut original)?;
    std::fs::remove_file(export.join("Personnage.glb"))?;
    assert!(Session::start(&studio, &original).is_err());
    Ok(())
}

/// The same scene with a crate flying at the character: the exported mesh goes limp, lies
/// down, then gets up and walks again.
fn limp_skin(studio: &Studio, original: &mut World) -> Result<()> {
    let mut run_with_crate = {
        let (mut run, mut world) = Session::start(studio, original)?;
        let round = avatar::rounded()?;
        let pose = Transform {
            translation: Vec3::new(-3.6, 0.8, -1.5),
            scale: Vec3::ONE * 0.6,
            ..Transform::IDENTITY
        };
        let id = world.try_spawn(pose)?;
        world.insert(id, Material::Wood)?;
        let floor = [bounds(Transform {
            translation: Vec3::new(0., -0.25, 0.),
            scale: Vec3::new(14., 0.5, 14.),
            ..Transform::IDENTITY
        })?];
        let markers = [(id, BodyRole::Crate, pose)];
        let mut props =
            physical_props::Props::spawn(&mut world, &floor, &markers, &studio.cube, &round)?
                .ok_or("caisse absente")?;
        let physics = props.rigid().ok_or("physique")?;
        let citizens = run.citizens.as_mut().ok_or("PNJ")?;
        citizens.join_physics(physics, &studio.cube, &round)?;
        let body = physics
            .bodies()
            .find(|b| (b.position() - pose.translation).length() < 1e-4)
            .ok_or("corps")?
            .id();
        physics.set_linear_velocity(body, Vec3::new(-1., 2., 7.))?;
        run.physical = Some(props);
        (run, world)
    };
    let (run, world) = (&mut run_with_crate.0, &mut run_with_crate.1);
    let actor = world
        .iter::<Transform>()
        .find(|(_, t)| t.scale == Vec3::ONE * 1.1)
        .ok_or("PNJ absent")?
        .0;
    // Vertical extent of the mesh in the world, and longest edge.
    let shape = |world: &World| {
        let place = *world.get::<Transform>(actor).unwrap();
        let mesh = &world.get::<MeshInstance>(actor).unwrap().geometry;
        let points: Vec<Vec3> = mesh
            .vertices()
            .iter()
            .map(|v| place.transform_point(vec(v.position)))
            .collect();
        let low = points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let high = points.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        let edge = mesh
            .indices()
            .chunks_exact(3)
            .map(|t| (points[t[0] as usize] - points[t[1] as usize]).length())
            .fold(0., f32::max);
        (low, high, edge)
    };
    let (_, standing, edge) = shape(world);
    assert!(standing > 1.);
    let (mut lowest, mut last) = (standing, standing);
    for _ in 0..1800 {
        run.step(world, &Input::default());
        let (low, high, stretched) = shape(world);
        lowest = lowest.min(high);
        // Falling and getting up are movements, not a swap of poses.
        assert!((high - last).abs() < 0.2, "{last} {high}");
        last = high;
        assert!(low > -0.25, "{low}");
        assert!(stretched < 4. * edge + 0.05, "{stretched} {edge}");
        assert_eq!(world.get::<Visibility>(actor), None);
    }
    assert!(!run.npc_fault);
    assert!(lowest < 0.7 * standing, "{lowest} {standing}");
    let (_, high, _) = shape(world);
    assert!((high - standing).abs() < 0.15, "{high} {standing}");
    let x = world.get::<Transform>(actor).unwrap().translation.x;
    assert!(x > -2., "{x}");
    Ok(())
}
