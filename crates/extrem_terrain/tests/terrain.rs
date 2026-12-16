use extrem_math::Vec3;
use extrem_terrain::{
    Brush, BrushOp, ControlWord, Falloff, GeometryFilter, GeometryRequest, RegionCoord, Terrain,
    TerrainConfig, TerrainDocument, TerrainError,
};

fn terrain(spacing: f32) -> Terrain {
    Terrain::new(TerrainConfig::new(64, spacing).expect("valid config"))
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn config_rejects_invalid_layouts() {
    assert_eq!(
        TerrainConfig::new(100, 1.0),
        Err(TerrainError::InvalidRegionSize(100))
    );
    assert_eq!(
        TerrainConfig::new(32, 1.0),
        Err(TerrainError::InvalidRegionSize(32))
    );
    assert!(TerrainConfig::new(64, f32::NAN).is_err());
    assert!(TerrainConfig::new(64, 0.1).is_err());
    assert!(TerrainConfig::new(2048, 100.0).is_ok());
}

#[test]
fn vertices_map_to_regions_with_negative_coordinates() {
    let config = TerrainConfig::new(64, 2.0).unwrap();
    assert_eq!(
        config.locate_vertex(-1, 64),
        Some((RegionCoord::new(-1, 1), 63, 0))
    );
    assert_eq!(config.region_at(-0.5, 127.9), Some(RegionCoord::new(-1, 0)));
    assert_eq!(config.region_at(128.0, 0.0), Some(RegionCoord::new(1, 0)));
}

#[test]
fn unallocated_space_has_no_surface() {
    let mut terrain = terrain(1.0);
    assert_eq!(terrain.height_at(1.0, 1.0), None);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    assert_eq!(terrain.height_at(1.0, 1.0), Some(0.0));
    // Quads on the far edge need the neighbouring region's vertices.
    assert_eq!(terrain.height_at(63.5, 10.0), None);
    terrain.add_region(RegionCoord::new(1, 0)).unwrap();
    assert_eq!(terrain.height_at(63.5, 10.0), Some(0.0));
    assert_eq!(
        terrain.add_region(RegionCoord::new(1, 0)).err(),
        Some(TerrainError::RegionExists(RegionCoord::new(1, 0)))
    );
}

#[test]
fn height_interpolation_follows_the_quad_diagonal() {
    let mut terrain = terrain(2.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    terrain.set_vertex_height(1, 0, 4.0).unwrap();
    terrain.set_vertex_height(1, 1, 2.0).unwrap();
    terrain.set_vertex_height(0, 1, 8.0).unwrap();

    // Corners.
    assert!(approx(terrain.height_at(0.0, 0.0).unwrap(), 0.0));
    assert!(approx(terrain.height_at(1.999, 0.0).unwrap(), 4.0 * 0.9995));
    // Triangle (00, 10, 11): u = 0.75, v = 0.25.
    let h = terrain.height_at(1.5, 0.5).unwrap();
    assert!(approx(h, 0.75 * 4.0 + 0.25 * (2.0 - 4.0)), "{h}");
    // Triangle (00, 01, 11): u = 0.25, v = 0.75.
    let h = terrain.height_at(0.5, 1.5).unwrap();
    assert!(approx(h, 0.75 * 8.0 + 0.25 * (2.0 - 8.0)), "{h}");

    let normal = terrain.normal_at(1.5, 0.5).unwrap();
    assert!(approx(normal.length(), 1.0));
    assert!(normal.x < 0.0, "surface rises toward +X");
}

#[test]
fn holes_remove_the_quad_from_queries_and_geometry() {
    let mut terrain = terrain(1.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let full = terrain.extract_geometry(&GeometryRequest::whole()).unwrap();
    assert_eq!(full.triangle_count(), 63 * 63 * 2);

    terrain
        .set_vertex_control(5, 5, ControlWord::default().with_hole(true))
        .unwrap();
    assert_eq!(terrain.height_at(5.5, 5.5), None);
    assert!(terrain.height_at(4.5, 5.5).is_some());
    let holed = terrain.extract_geometry(&GeometryRequest::whole()).unwrap();
    assert_eq!(holed.triangle_count(), full.triangle_count() - 2);
}

#[test]
fn geometry_matches_height_queries_and_faces_up() {
    let mut terrain = terrain(1.5);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    terrain.add_region(RegionCoord::new(1, 0)).unwrap();
    for gx in 0..128 {
        for gz in 0..64 {
            let h = ((gx as f32) * 0.3).sin() * 3.0 + (gz as f32) * 0.1;
            terrain.set_vertex_height(gx, gz, h).unwrap();
        }
    }
    let geometry = terrain.extract_geometry(&GeometryRequest::whole()).unwrap();
    // Seams are shared: 128 x 64 vertices, 127 x 63 quads.
    assert_eq!(geometry.positions.len(), 128 * 64);
    assert_eq!(geometry.triangle_count(), 127 * 63 * 2);
    assert_eq!(geometry.triangle_flags.len(), geometry.triangle_count());

    for index in (0..geometry.triangle_count()).step_by(97) {
        let [a, b, c] = geometry.triangle(index);
        let normal = (b - a).cross(c - a);
        assert!(normal.y > 0.0, "triangle {index} is wound clockwise");
        let centroid = (a + b + c) / 3.0;
        let h = terrain.height_at(centroid.x, centroid.z).unwrap();
        assert!(approx(h, centroid.y), "{h} vs {}", centroid.y);
    }
}

#[test]
fn geometry_area_lod_and_navigation_filter() {
    let mut terrain = terrain(1.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();

    let area = terrain
        .extract_geometry(&GeometryRequest::area([10.0, 10.0], [19.9, 14.9]))
        .unwrap();
    assert_eq!(area.triangle_count(), 10 * 5 * 2);

    let coarse = terrain
        .extract_geometry(&GeometryRequest::whole().with_lod_step(4))
        .unwrap();
    // 64 / 4 = 16 coarse quads per side; the last row/column lacks a
    // neighbour region and is dropped.
    assert_eq!(coarse.triangle_count(), 15 * 15 * 2);
    assert!(
        terrain
            .extract_geometry(&GeometryRequest::whole().with_lod_step(3))
            .is_err()
    );

    let brush = Brush {
        radius: 3.0,
        strength: 1.0,
        falloff: Falloff::Constant,
        allocate_regions: false,
    };
    terrain
        .apply_brush([30.0, 30.0], &brush, BrushOp::SetNavigable(false))
        .unwrap();
    let all = terrain.extract_geometry(&GeometryRequest::whole()).unwrap();
    let walkable = terrain
        .extract_geometry(&GeometryRequest::whole().with_filter(GeometryFilter::NavigableOnly))
        .unwrap();
    assert_eq!(all.triangle_count(), 63 * 63 * 2);
    assert!(walkable.triangle_count() < all.triangle_count());
    assert_eq!(
        walkable.triangle_count(),
        all.triangle_flags.iter().filter(|f| f.navigable).count()
    );
}

#[test]
fn brushes_sculpt_and_revert_exactly() {
    let mut terrain = terrain(1.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let original = terrain.clone();
    let brush = Brush {
        radius: 6.0,
        strength: 2.0,
        falloff: Falloff::Smooth,
        allocate_regions: false,
    };

    let raise = terrain
        .apply_brush([32.0, 32.0], &brush, BrushOp::Raise)
        .unwrap();
    assert!(approx(terrain.vertex_height(32, 32).unwrap(), 2.0));
    assert!(terrain.vertex_height(36, 32).unwrap() > 0.0);
    assert!(terrain.vertex_height(32, 32).unwrap() > terrain.vertex_height(36, 32).unwrap());
    assert_eq!(terrain.vertex_height(40, 32), Some(0.0));

    let smooth = terrain
        .apply_brush(
            [32.0, 32.0],
            &Brush {
                strength: 1.0,
                ..brush
            },
            BrushOp::Smooth,
        )
        .unwrap();
    assert!(terrain.vertex_height(32, 32).unwrap() < 2.0);

    let flat = terrain
        .apply_brush(
            [32.0, 32.0],
            &Brush {
                strength: 1.0,
                falloff: Falloff::Constant,
                ..brush
            },
            BrushOp::Flatten { height: 1.0 },
        )
        .unwrap();
    assert!(approx(terrain.vertex_height(33, 33).unwrap(), 1.0));

    terrain.revert(&flat);
    terrain.revert(&smooth);
    terrain.revert(&raise);
    assert_eq!(terrain, original);
}

#[test]
fn painting_updates_control_words() {
    let mut terrain = terrain(1.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let brush = Brush {
        radius: 2.0,
        strength: 1.0,
        falloff: Falloff::Constant,
        allocate_regions: false,
    };
    terrain
        .apply_brush([10.0, 10.0], &brush, BrushOp::PaintBase { texture: 4 })
        .unwrap();
    terrain
        .apply_brush(
            [10.0, 10.0],
            &Brush {
                strength: 0.5,
                ..brush
            },
            BrushOp::SprayOverlay { texture: 9 },
        )
        .unwrap();
    let control = terrain.control_at(10.0, 10.0).unwrap();
    assert_eq!(control.base_texture(), 4);
    assert_eq!(control.overlay_texture(), 9);
    assert_eq!(control.blend(), 128);
    assert!(!control.is_automatic());
    assert!(control.is_navigable());
    assert!(terrain.control_at(20.0, 20.0).unwrap().is_automatic());

    terrain
        .apply_brush(
            [10.0, 10.0],
            &brush,
            BrushOp::Tint {
                color: [0, 0, 0, 255],
            },
        )
        .unwrap();
    assert_eq!(terrain.vertex(10, 10).unwrap().color, [0, 0, 0, 255]);
}

#[test]
fn brushes_can_allocate_regions_and_undo_allocation() {
    let mut terrain = terrain(1.0);
    let brush = Brush {
        radius: 4.0,
        strength: 1.0,
        falloff: Falloff::Linear,
        allocate_regions: true,
    };
    // Straddles four regions around the origin.
    let record = terrain
        .apply_brush([0.0, 0.0], &brush, BrushOp::Raise)
        .unwrap();
    assert_eq!(terrain.region_count(), 4);
    assert_eq!(record.touched_regions(&terrain).len(), 4);
    assert!(terrain.height_at(-0.5, -0.5).unwrap() > 0.0);
    terrain.revert(&record);
    assert_eq!(terrain.region_count(), 0);

    let skip = Brush {
        allocate_regions: false,
        ..brush
    };
    assert!(
        terrain
            .apply_brush([0.0, 0.0], &skip, BrushOp::Raise)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn raycast_hits_the_surface() {
    let mut terrain = terrain(1.0);
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    terrain.add_region(RegionCoord::new(1, 0)).unwrap();
    for gx in 0..128 {
        for gz in 0..64 {
            terrain.set_vertex_height(gx, gz, gx as f32 * 0.25).unwrap();
        }
    }

    let down = terrain
        .raycast(
            Vec3::new(20.3, 100.0, 20.7),
            Vec3::new(0.0, -1.0, 0.0),
            500.0,
        )
        .unwrap();
    assert!((down.position.y - 20.3 * 0.25).abs() < 1e-3);
    assert!((down.distance - (100.0 - 20.3 * 0.25)).abs() < 1e-2);
    assert!(down.normal.x < 0.0 && down.normal.y > 0.0);

    // Horizontal ray toward the slope.
    let side = terrain
        .raycast(Vec3::new(1.0, 10.0, 30.0), Vec3::new(1.0, 0.0, 0.0), 500.0)
        .unwrap();
    assert!((side.position.x - 40.0).abs() < 0.05, "{:?}", side.position);

    assert!(
        terrain
            .raycast(
                Vec3::new(20.0, 100.0, 20.0),
                Vec3::new(0.0, 1.0, 0.0),
                500.0
            )
            .is_none()
    );
    assert!(
        terrain
            .raycast(
                Vec3::new(20.0, 100.0, 20.0),
                Vec3::new(0.0, -1.0, 0.0),
                10.0
            )
            .is_none()
    );
    // Flat ground at zero.
    let mut flat = self::terrain(2.0);
    flat.add_region(RegionCoord::new(0, 0)).unwrap();
    let hit = flat
        .raycast(Vec3::new(5.0, 3.0, 5.0), Vec3::new(0.0, -1.0, 0.0), 10.0)
        .unwrap();
    assert!(hit.position.y.abs() < 1e-4);
}

#[test]
fn import_heights_spans_regions() {
    let mut terrain = terrain(1.0);
    let samples: Vec<f32> = (0..(80 * 3)).map(|i| i as f32).collect();
    terrain
        .import_heights((-10, 0), (80, 3), &samples, 0.5, 1.0)
        .unwrap();
    // Columns -10..70 cover regions -1, 0 and 1.
    assert_eq!(terrain.region_count(), 3);
    assert_eq!(terrain.vertex_height(-10, 0), Some(1.0));
    assert_eq!(
        terrain.vertex_height(69, 2),
        Some((2 * 80 + 79) as f32 * 0.5 + 1.0)
    );
    assert!(matches!(
        terrain.import_heights((0, 0), (2, 2), &[0.0; 3], 1.0, 0.0),
        Err(TerrainError::SampleCountMismatch { .. })
    ));
    assert_eq!(
        terrain.import_heights((0, 0), (1, 1), &[f32::NAN], 1.0, 0.0),
        Err(TerrainError::NonFiniteValue)
    );
}

#[test]
fn documents_round_trip_and_fail_closed() {
    let mut terrain = terrain(2.0);
    terrain.add_region(RegionCoord::new(-1, 2)).unwrap();
    terrain.set_vertex_height(-5, 130, 7.5).unwrap();
    terrain
        .set_vertex_control(-5, 130, ControlWord::default().with_base_texture(3))
        .unwrap();

    let text = ron::to_string(&terrain.to_document()).unwrap();
    let document: TerrainDocument = ron::from_str(&text).unwrap();
    let restored = Terrain::from_document(document.clone()).unwrap();
    assert_eq!(restored, terrain);

    let mut wrong_version = document.clone();
    wrong_version.version = 99;
    assert_eq!(
        Terrain::from_document(wrong_version),
        Err(TerrainError::UnsupportedVersion(99))
    );

    let mut duplicated = document.clone();
    duplicated.regions.push(duplicated.regions[0].clone());
    assert!(matches!(
        Terrain::from_document(duplicated),
        Err(TerrainError::DuplicateRegion(_))
    ));

    // A truncated height map is rejected rather than read out of bounds.
    let tampered_text = text.replacen("heights:[0.0,", "heights:[", 1);
    assert_ne!(tampered_text, text);
    let tampered: TerrainDocument = ron::from_str(&tampered_text).unwrap();
    assert!(matches!(
        Terrain::from_document(tampered),
        Err(TerrainError::MapLengthMismatch { .. })
    ));
}

#[test]
fn change_log_reports_rectangles_touched_since_a_revision() {
    use extrem_terrain::VertexRect;
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let after_alloc = terrain.revision();
    assert_eq!(
        terrain.changes_since(0).unwrap(),
        vec![VertexRect::new((0, 0), (63, 63))]
    );
    assert!(terrain.changes_since(after_alloc).unwrap().is_empty());

    terrain.set_vertex_height(10, 12, 1.0).unwrap();
    terrain.set_vertex_height(14, 11, 1.0).unwrap();
    assert_eq!(
        terrain.changes_since(after_alloc).unwrap(),
        vec![VertexRect::new((10, 11), (14, 12))]
    );

    let before_remove = terrain.revision();
    terrain.remove_region(RegionCoord::new(0, 0));
    assert_eq!(
        terrain.changes_since(before_remove).unwrap(),
        vec![VertexRect::new((0, 0), (63, 63))]
    );
}

#[test]
fn change_log_overflow_asks_for_a_full_rebuild() {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    for x in 0..1100 {
        terrain.add_region(RegionCoord::new(x, 0)).unwrap();
    }
    assert!(terrain.changes_since(0).is_none());
    let recent = terrain.revision() - 1;
    assert_eq!(terrain.changes_since(recent).unwrap().len(), 1);
}
