use std::collections::HashSet;

use extrem_math::Vec3;
use extrem_terrain::{
    Brush, BrushOp, ControlWord, LodSettings, RegionCoord, Terrain, TerrainConfig, TerrainError,
    TerrainPalette, TerrainPatch,
};

fn world(regions: &[(i32, i32)]) -> Terrain {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    for &(x, z) in regions {
        terrain.add_region(RegionCoord::new(x, z)).unwrap();
    }
    terrain
}

/// Marks every vertex covered by each patch's quads and checks that no
/// vertex quad is covered twice and that the union is complete.
fn assert_partition(terrain: &Terrain, patches: &[TerrainPatch]) {
    let mut covered = HashSet::new();
    for patch in patches {
        let span = patch.span();
        for z in 0..span {
            for x in 0..span {
                let key = (patch.origin.0 + x, patch.origin.1 + z);
                assert!(covered.insert(key), "quad {key:?} covered twice");
            }
        }
    }
    let size = i64::from(terrain.config().region_size());
    assert_eq!(
        covered.len() as i64,
        terrain.region_count() as i64 * size * size
    );
}

#[test]
fn far_camera_keeps_one_coarse_patch_per_region() {
    let terrain = world(&[(0, 0), (1, 0), (-3, 2)]);
    let patches = terrain
        .select_patches(
            Vec3::new(10_000.0, 500.0, 10_000.0),
            &LodSettings::default(),
        )
        .unwrap();
    assert_eq!(patches.len(), 3);
    assert!(patches.iter().all(|p| p.stride == 2 && p.cells == 32));
    assert_partition(&terrain, &patches);
}

#[test]
fn near_camera_refines_to_full_detail_and_partitions_the_world() {
    let terrain = world(&[(0, 0), (1, 0), (0, 1), (1, 1)]);
    let settings = LodSettings {
        patch_cells: 8,
        detail_distance: 1.5,
        max_patches: 256,
    };
    let camera = Vec3::new(64.0, 2.0, 64.0);
    let patches = terrain.select_patches(camera, &settings).unwrap();
    assert_partition(&terrain, &patches);

    let nearest = patches
        .iter()
        .find(|p| {
            let (min, max) = p.world_rect(1.0);
            (min[0]..max[0]).contains(&63.5) && (min[1]..max[1]).contains(&63.5)
        })
        .unwrap();
    assert_eq!(nearest.stride, 1);
    let coarsest = patches.iter().map(|p| p.stride).max().unwrap();
    assert!(coarsest > 1, "distant patches stay coarse");

    // Deterministic order.
    assert_eq!(terrain.select_patches(camera, &settings).unwrap(), patches);
}

#[test]
fn patch_budget_is_respected() {
    let terrain = world(&[(0, 0), (1, 0), (0, 1), (1, 1)]);
    let settings = LodSettings {
        patch_cells: 4,
        detail_distance: 4.0,
        max_patches: 40,
    };
    let patches = terrain
        .select_patches(Vec3::new(64.0, 0.0, 64.0), &settings)
        .unwrap();
    assert!(patches.len() <= 40);
    assert_partition(&terrain, &patches);

    let too_small = LodSettings {
        max_patches: 2,
        ..settings
    };
    assert_eq!(
        terrain.select_patches(Vec3::ZERO, &too_small),
        Err(TerrainError::InvalidLodSettings)
    );
    let bad_cells = LodSettings {
        patch_cells: 12,
        ..settings
    };
    assert!(terrain.select_patches(Vec3::ZERO, &bad_cells).is_err());
}

#[test]
fn patch_mesh_has_surface_skirts_and_colours() {
    let mut terrain = world(&[(0, 0), (1, 0)]);
    for gx in 0..128 {
        for gz in 0..64 {
            terrain
                .set_vertex_height(gx, gz, (gx as f32 * 0.2).sin())
                .unwrap();
        }
    }
    let patch = TerrainPatch {
        region: RegionCoord::new(0, 0),
        origin: (0, 0),
        stride: 2,
        cells: 8,
    };
    let palette = TerrainPalette::default();
    let mesh = terrain.build_patch_mesh(&patch, &palette, 0.5).unwrap();
    assert_eq!(mesh.surface_triangles, 8 * 8 * 2);
    // Four borders of eight segments, two triangles each.
    assert_eq!(mesh.indices.len() / 3, mesh.surface_triangles + 4 * 8 * 2);
    assert_eq!(mesh.positions.len(), mesh.normals.len());
    assert_eq!(mesh.positions.len(), mesh.colors.len());
    for index in 0..mesh.surface_triangles {
        let [a, b, c] = [0, 1, 2].map(|k| {
            let p = mesh.positions[mesh.indices[index * 3 + k] as usize];
            Vec3::new(p[0], p[1], p[2])
        });
        assert!((b - a).cross(c - a).y > 0.0);
    }
    // Surface vertices sit on the terrain.
    for position in mesh.positions.iter().take(81) {
        let h = terrain
            .vertex_height(position[0] as i64, position[2] as i64)
            .unwrap();
        assert!((h - position[1]).abs() < 1e-5);
    }

    let flat = terrain.build_patch_mesh(&patch, &palette, 0.0).unwrap();
    assert_eq!(flat.indices.len() / 3, flat.surface_triangles);
}

#[test]
fn patch_mesh_skips_holes_and_missing_neighbours() {
    let mut terrain = world(&[(0, 0)]);
    terrain
        .set_vertex_control(3, 3, ControlWord::default().with_hole(true))
        .unwrap();
    let edge = TerrainPatch {
        region: RegionCoord::new(0, 0),
        origin: (56, 0),
        stride: 1,
        cells: 8,
    };
    let mesh = terrain
        .build_patch_mesh(&edge, &TerrainPalette::default(), 0.0)
        .unwrap();
    // The last column needs region (1, 0), which does not exist.
    assert_eq!(mesh.surface_triangles, 7 * 8 * 2);

    let holed = TerrainPatch {
        origin: (0, 0),
        ..edge
    };
    let mesh = terrain
        .build_patch_mesh(&holed, &TerrainPalette::default(), 0.0)
        .unwrap();
    assert_eq!(mesh.surface_triangles, 8 * 8 * 2 - 2);
}

#[test]
fn palette_blends_layers_and_automatic_slopes() {
    let palette = TerrainPalette {
        layers: vec![[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        automatic_flat: 0,
        automatic_steep: 1,
        steep_threshold: 0.8,
    };
    let white = [255, 255, 255, 127];
    let manual = ControlWord::default()
        .with_automatic(false)
        .with_base_texture(0)
        .with_overlay_texture(1)
        .with_blend(255);
    assert_eq!(palette.shade(manual, white, Vec3::Y), [0.0, 0.0, 1.0]);
    let auto = ControlWord::default();
    assert_eq!(palette.shade(auto, white, Vec3::Y), [1.0, 0.0, 0.0]);
    let steep = Vec3::new(1.0, 0.2, 0.0).normalized();
    assert_eq!(palette.shade(auto, white, steep), [0.0, 0.0, 1.0]);
    // Unknown layer ids are flagged visibly.
    let unknown = manual.with_blend(0).with_base_texture(9);
    assert_eq!(palette.shade(unknown, white, Vec3::Y), [1.0, 0.0, 1.0]);
    // Black tint darkens everything.
    assert_eq!(palette.shade(auto, [0, 0, 0, 127], Vec3::Y), [0.0; 3]);
}

#[test]
fn revisions_track_changes_per_region() {
    let mut terrain = world(&[(0, 0), (1, 0)]);
    let a = terrain.region_revision(RegionCoord::new(0, 0)).unwrap();
    let b = terrain.region_revision(RegionCoord::new(1, 0)).unwrap();
    let brush = Brush {
        radius: 2.0,
        ..Brush::default()
    };
    terrain
        .apply_brush([10.0, 10.0], &brush, BrushOp::Raise)
        .unwrap();
    assert!(terrain.region_revision(RegionCoord::new(0, 0)).unwrap() > a);
    assert_eq!(terrain.region_revision(RegionCoord::new(1, 0)), Some(b));
    // Reads do not bump revisions.
    let _ = terrain.height_at(70.0, 3.0);
    assert_eq!(terrain.region_revision(RegionCoord::new(1, 0)), Some(b));
    terrain.remove_region(RegionCoord::new(1, 0));
    assert_eq!(terrain.region_revision(RegionCoord::new(1, 0)), None);
}
