use extrem_math::Vec3;
use extrem_terrain::{
    Brush, BrushOp, ControlWord, Falloff, InstanceCell, InstanceTransform, Instancer, RegionCoord,
    ScatterSettings, Terrain, TerrainConfig, TerrainError,
};

fn ground() -> Terrain {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    terrain.add_region(RegionCoord::new(1, 0)).unwrap();
    terrain
}

fn settings() -> ScatterSettings {
    ScatterSettings {
        density: 0.25,
        ..ScatterSettings::default()
    }
}

#[test]
fn scatter_is_deterministic_spaced_and_on_the_surface() {
    let mut terrain = ground();
    for gx in 0..128 {
        for gz in 0..64 {
            terrain.set_vertex_height(gx, gz, gx as f32 * 0.1).unwrap();
        }
    }
    let mut a = Instancer::new(16.0).unwrap();
    let added = a
        .scatter(&terrain, [40.0, 30.0], 15.0, 3, &settings())
        .unwrap();
    // About density * area = 0.25 * pi * 15^2 ~= 177.
    assert!((120..=230).contains(&added), "{added}");
    assert_eq!(a.len(), added);

    let mut b = Instancer::new(16.0).unwrap();
    b.scatter(&terrain, [40.0, 30.0], 15.0, 3, &settings())
        .unwrap();
    assert_eq!(a, b);

    let all: Vec<InstanceTransform> = a.cells().flat_map(|(_, items)| items.to_vec()).collect();
    for item in &all {
        let h = terrain.height_at(item.position.x, item.position.z).unwrap();
        assert!((h - item.position.y).abs() < 1e-4);
        assert!((0.8..=1.2).contains(&item.scale));
    }
    for (i, p) in all.iter().enumerate() {
        for q in &all[i + 1..] {
            let d = (p.position - q.position).length();
            assert!(d >= 1.0 - 1e-3, "instances {d} apart");
        }
    }

    // Repainting the same spot adds nothing.
    assert_eq!(
        a.scatter(&terrain, [40.0, 30.0], 15.0, 3, &settings())
            .unwrap(),
        0
    );
    // Another layer is independent.
    assert!(
        a.scatter(&terrain, [40.0, 30.0], 15.0, 4, &settings())
            .unwrap()
            > 0
    );
}

#[test]
fn scatter_respects_holes_slopes_and_navigation() {
    let mut terrain = ground();
    let brush = Brush {
        radius: 6.0,
        strength: 1.0,
        falloff: Falloff::Constant,
        allocate_regions: false,
    };
    terrain
        .apply_brush([20.0, 20.0], &brush, BrushOp::SetHole(true))
        .unwrap();
    terrain
        .apply_brush([50.0, 20.0], &brush, BrushOp::SetNavigable(false))
        .unwrap();
    for gx in 80..90 {
        for gz in 0..64 {
            terrain
                .set_vertex_height(gx, gz, (gx - 80) as f32 * 3.0)
                .unwrap();
        }
    }
    let mut instancer = Instancer::default();
    let nav = ScatterSettings {
        navigable_only: true,
        ..settings()
    };
    instancer
        .scatter(&terrain, [20.0, 20.0], 4.0, 0, &nav)
        .unwrap();
    instancer
        .scatter(&terrain, [50.0, 20.0], 4.0, 0, &nav)
        .unwrap();
    instancer
        .scatter(&terrain, [85.0, 30.0], 3.0, 0, &nav)
        .unwrap();
    assert!(instancer.is_empty());

    assert!(matches!(
        instancer.scatter(
            &terrain,
            [0.0, 0.0],
            1.0,
            0,
            &ScatterSettings {
                density: 0.0,
                ..settings()
            }
        ),
        Err(TerrainError::NonFiniteValue)
    ));
}

#[test]
fn erase_thins_and_clears_by_layer() {
    let terrain = ground();
    let mut instancer = Instancer::new(8.0).unwrap();
    let grass = instancer
        .scatter(&terrain, [30.0, 30.0], 10.0, 1, &settings())
        .unwrap();
    let rocks = instancer
        .scatter(&terrain, [30.0, 30.0], 10.0, 2, &settings())
        .unwrap();

    let thinned = instancer.erase([30.0, 30.0], 20.0, Some(1), 0.5).unwrap();
    assert!(
        thinned > grass / 4 && thinned < grass * 3 / 4,
        "{thinned} of {grass}"
    );
    let cleared = instancer.erase([30.0, 30.0], 20.0, Some(1), 1.0).unwrap();
    assert_eq!(thinned + cleared, grass);
    assert_eq!(instancer.len(), rocks);
    assert_eq!(
        instancer.erase([30.0, 30.0], 20.0, None, 1.0).unwrap(),
        rocks
    );
    assert!(instancer.is_empty());
    assert_eq!(instancer.cells().count(), 0);
}

#[test]
fn snapping_follows_sculpting_and_drops_instances_over_new_holes() {
    let mut terrain = ground();
    let mut instancer = Instancer::new(8.0).unwrap();
    instancer
        .insert(
            0,
            InstanceTransform {
                position: Vec3::new(10.2, 0.5, 10.2),
                yaw: 0.0,
                scale: 1.0,
                tint: [255; 4],
            },
        )
        .unwrap();
    let cell = InstanceCell {
        layer: 0,
        x: 1,
        z: 1,
    };
    let revision = instancer.cell_revision(cell).unwrap();
    instancer
        .insert(
            0,
            InstanceTransform {
                position: Vec3::new(30.5, 0.0, 30.5),
                yaw: 0.0,
                scale: 1.0,
                tint: [255; 4],
            },
        )
        .unwrap();

    let before = terrain.clone();
    for gx in 0..64 {
        for gz in 0..64 {
            terrain.set_vertex_height(gx, gz, 4.0).unwrap();
        }
    }
    terrain
        .set_vertex_control(30, 30, ControlWord::default().with_hole(true))
        .unwrap();
    let removed = instancer.snap_to_terrain(&terrain, &before, [0.0, 0.0], [64.0, 64.0]);
    assert_eq!(removed, 1);
    assert_eq!(instancer.len(), 1);
    // The 0.5 offset above the old ground is kept.
    assert!((instancer.cell(cell)[0].position.y - 4.5).abs() < 1e-5);
    assert!(instancer.cell_revision(cell).unwrap() > revision);
}

#[test]
fn documents_round_trip_and_reject_misfiled_instances() {
    let terrain = ground();
    let mut instancer = Instancer::new(8.0).unwrap();
    instancer
        .scatter(&terrain, [30.0, 30.0], 6.0, 1, &settings())
        .unwrap();
    let text = ron::to_string(&instancer).unwrap();
    let restored: Instancer = ron::from_str(&text).unwrap();
    let restored = restored.validated().unwrap();
    assert_eq!(restored.len(), instancer.len());
    assert_eq!(
        restored.cells().collect::<Vec<_>>(),
        instancer.cells().collect::<Vec<_>>()
    );

    let first_x = instancer.cells().next().unwrap().0.x;
    let tampered = text.replacen(&format!("x:{first_x},"), &format!("x:{},", first_x + 7), 1);
    assert_ne!(tampered, text);
    let tampered: Instancer = ron::from_str(&tampered).unwrap();
    assert_eq!(
        tampered.validated(),
        Err(TerrainError::CoordinateOutOfRange)
    );
}
