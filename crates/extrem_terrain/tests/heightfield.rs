use extrem_terrain::{
    Brush, BrushOp, ControlWord, Falloff, RegionCoord, Terrain, TerrainConfig, TerrainError,
};

fn bumpy() -> Terrain {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.5).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    terrain.add_region(RegionCoord::new(1, 0)).unwrap();
    for gx in 0..128 {
        for gz in 0..64 {
            let h = (gx as f32 * 0.21).sin() * 4.0 + (gz as f32 * 0.13).cos() * 2.0;
            terrain.set_vertex_height(gx, gz, h).unwrap();
        }
    }
    terrain
        .set_vertex_control(10, 10, ControlWord::default().with_hole(true))
        .unwrap();
    terrain
}

#[test]
fn region_tile_matches_terrain_queries() {
    let terrain = bumpy();
    let tile = terrain.region_heightfield(RegionCoord::new(0, 0)).unwrap();
    assert_eq!((tile.columns, tile.rows), (65, 65));
    assert_eq!(tile.heights.len(), 65 * 65);
    assert_eq!(tile.holes.len(), 64 * 64);
    assert!(tile.holes[10 * 64 + 10]);
    // The last row has no region below it (z = 64 belongs to region (0, 1)).
    assert!(tile.holes[63 * 64]);
    // The last column reads region (1, 0), so it is solid.
    assert!(!tile.holes[5 * 64 + 63]);

    for step in 0..500 {
        let x = (step as f32 * 0.731) % 96.0;
        let z = (step as f32 * 0.377) % 96.0;
        assert_eq!(tile.height_at(x, z), terrain.height_at(x, z), "({x}, {z})");
    }
}

#[test]
fn partial_tiles_mark_missing_data_as_holes() {
    let terrain = bumpy();
    let tile = terrain.heightfield((-2, -2), 5, 5).unwrap();
    assert_eq!(tile.origin, [-3.0, -3.0]);
    // Only quad (2, 2) of the 4x4 quads lies fully on terrain.
    let solid: Vec<usize> = (0..16).filter(|&i| !tile.holes[i]).collect();
    assert_eq!(solid, vec![2 * 4 + 2, 2 * 4 + 3, 3 * 4 + 2, 3 * 4 + 3]);
    assert!(terrain.heightfield((0, 0), 1, 4).is_err());
    assert_eq!(
        terrain.region_heightfield(RegionCoord::new(5, 5)),
        Err(TerrainError::MissingRegion(RegionCoord::new(5, 5)))
    );
}

#[test]
fn revert_with_inverse_supports_redo_including_allocation() {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let before = terrain.clone();
    let brush = Brush {
        radius: 5.0,
        strength: 1.0,
        falloff: Falloff::Linear,
        allocate_regions: true,
    };
    let mut stroke = terrain
        .apply_brush([2.0, 2.0], &brush, BrushOp::Raise)
        .unwrap();
    stroke.append(
        terrain
            .apply_brush([3.0, 2.0], &brush, BrushOp::Smooth)
            .unwrap(),
    );
    assert_eq!(terrain.region_count(), 4);
    let after = terrain.clone();
    assert!(stroke.approx_bytes() > 0);

    let redo = terrain.revert_with_inverse(&stroke);
    assert_eq!(terrain, before);
    let undo = terrain.revert_with_inverse(&redo);
    assert_eq!(terrain, after);
    terrain.revert(&undo);
    assert_eq!(terrain, before);
}
