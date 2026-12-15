// Scenarios run once per partition; see `scenarios!` in build.rs.

#[test]
fn flat_floor_is_covered_inside_the_agent_radius() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 10.0, 10.0, 0.0);
    let nav = build(&level);
    assert_well_formed(&nav);
    assert_eq!(components(&nav), 1);
    let area = nav.total_area_xz();
    // The level edge is a drop: its last column is a ledge, then the radius
    // (two cells) is kept from it, leaving 8.5 × 8.5 m.
    assert!((area - 72.25).abs() < 2.0, "area {area}");
    assert!(nav.vertices().iter().all(|v| v[1].abs() <= 0.1));
    assert!(contains_xz(&nav, 5.0, 5.0));
    assert!(!contains_xz(&nav, 0.2, 5.0));
    assert!(nav.polygons().iter().all(|p| p.area == WALKABLE_AREA));
}

#[test]
fn tall_obstacle_carves_a_hole_with_clearance() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 12.0, 12.0, 0.0);
    level.cuboid([5.0, 0.0, 5.0], [7.0, 3.0, 7.0]);
    // The closed pillar also has a floor inside it and a top; both are
    // smaller than this region limit.
    let cfg = NavMeshConfig {
        min_region_area: 16,
        ..config()
    };
    let nav = build_nav_mesh(&level.mesh(), &cfg).unwrap();
    assert_well_formed(&nav);
    assert_eq!(components(&nav), 1, "the floor surrounds the pillar");
    assert!(!contains_xz(&nav, 6.0, 6.0), "pillar top is out of reach");
    // The outline may cut the rounded corners by up to the simplification
    // error (1.3 cells), never by the whole radius.
    assert!(!contains_xz(&nav, 4.8, 6.0), "radius kept from the pillar");
    assert!(contains_xz(&nav, 4.2, 6.0));
    assert!(contains_xz(&nav, 8.5, 6.0));
    let area = nav.total_area_xz();
    // 10.5 × 10.5 m minus the 2 × 2 m footprint grown by the radius.
    assert!((area - (110.25 - 9.0)).abs() < 4.0, "area {area}");
}

#[test]
fn steep_ramp_is_rejected_and_gentle_ramp_is_walkable() {
    for (rise, walkable) in [(1.0f32, true), (8.0, false)] {
        let mut level = Level::default();
        // 4 m wide ramp, 6 m long, rising along +X.
        level.quad(
            [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 4.0],
                [6.0, rise, 4.0],
                [6.0, rise, 0.0],
            ],
            WALKABLE_AREA,
        );
        let nav = build(&level);
        assert_well_formed(&nav);
        assert_eq!(nav.polygons().is_empty(), !walkable, "rise {rise}");
    }
}

#[test]
fn low_ceiling_blocks_the_floor_beneath() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 12.0, 12.0, 0.0);
    // A 1 m high slab: too low to walk under, standable on top.
    level.cuboid([4.0, 1.0, 0.0], [8.0, 1.2, 12.0]);
    let nav = build(&level);
    assert_well_formed(&nav);
    let under = nav.polygons().iter().any(|p| {
        p.vertices.iter().all(|&v| {
            let w = nav.vertices()[v as usize];
            w[1] < 0.5 && (4.6..=7.4).contains(&w[0])
        })
    });
    assert!(!under, "no floor polygon under the slab");
    // Slab top and the two floor halves.
    assert_eq!(components(&nav), 3);
}

#[test]
fn high_ceiling_keeps_both_storeys() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 12.0, 12.0, 0.0);
    level.cuboid([3.0, 2.5, 3.0], [9.0, 2.7, 9.0]);
    let nav = build(&level);
    assert_well_formed(&nav);
    let lower = nav.polygons().iter().any(|p| {
        let c = centroid(&nav, p);
        c[1] < 0.3 && (4.0..8.0).contains(&c[0]) && (4.0..8.0).contains(&c[2])
    });
    let upper = nav.polygons().iter().any(|p| centroid(&nav, p)[1] > 2.5);
    assert!(lower && upper);
}

#[test]
fn steps_connect_only_within_climb_height() {
    for (step, connected) in [(0.3f32, true), (0.8, false)] {
        let mut level = Level::default();
        level.floor(0.0, 0.0, 6.0, 6.0, 0.0);
        level.cuboid([6.0, 0.0, 0.0], [12.0, step, 6.0]);
        let nav = build(&level);
        assert_well_formed(&nav);
        assert_eq!(components(&nav) == 1, connected, "step {step}");
    }
}

#[test]
fn null_area_triangles_are_solid_but_never_walkable() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 6.0, 6.0, 0.0);
    level.quad(
        [
            [6.0, 0.0, 0.0],
            [6.0, 0.0, 6.0],
            [12.0, 0.0, 6.0],
            [12.0, 0.0, 0.0],
        ],
        NULL_AREA,
    );
    let nav = build(&level);
    assert_well_formed(&nav);
    assert!(contains_xz(&nav, 3.0, 3.0));
    assert!(!contains_xz(&nav, 9.0, 3.0));
}

#[test]
fn custom_area_ids_reach_the_polygons() {
    let mut level = Level::default();
    level.quad(
        [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 8.0],
            [8.0, 0.0, 8.0],
            [8.0, 0.0, 0.0],
        ],
        5,
    );
    let nav = build(&level);
    assert!(!nav.polygons().is_empty());
    assert!(nav.polygons().iter().all(|p| p.area == 5));
}

#[test]
fn small_islands_are_discarded() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 10.0, 10.0, 0.0);
    // A pedestal top barely larger than the agent footprint.
    level.cuboid([20.0, 0.0, 20.0], [21.3, 3.0, 21.3]);
    let nav = build(&level);
    assert_well_formed(&nav);
    assert!(nav.polygons().iter().all(|p| centroid(&nav, p)[1] < 1.0));
}

#[test]
fn identical_inputs_give_identical_meshes() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 16.0, 16.0, 0.0);
    level.cuboid([3.0, 0.0, 3.0], [5.0, 2.0, 9.0]);
    level.cuboid([9.0, 0.0, 6.0], [13.0, 0.3, 10.0]);
    let first = build(&level);
    let second = build(&level);
    assert_eq!(first, second);
    assert_well_formed(&first);
}

#[test]
fn invalid_input_is_rejected_before_allocation() {
    let vertices = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let cfg = config();
    let bad = |mesh: TriangleMesh<'_>| build_nav_mesh(&mesh, &cfg).unwrap_err();

    assert_eq!(
        bad(TriangleMesh::new(&vertices, &[0, 1])),
        NavMeshError::IndexCountNotMultipleOfThree(2)
    );
    assert_eq!(
        bad(TriangleMesh::new(&vertices, &[0, 1, 3])),
        NavMeshError::IndexOutOfRange {
            index: 3,
            vertex_count: 3
        }
    );
    assert_eq!(
        bad(TriangleMesh::new(&vertices, &[])),
        NavMeshError::EmptyGeometry
    );
    let nan = [[0.0, f32::NAN, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    assert_eq!(
        bad(TriangleMesh::new(&nan, &[0, 1, 2])),
        NavMeshError::NonFiniteVertex(0)
    );
    let mut mesh = TriangleMesh::new(&vertices, &[0, 2, 1]);
    mesh.areas = Some(&[1, 2]);
    assert_eq!(
        bad(mesh),
        NavMeshError::AreaCountMismatch {
            areas: 2,
            triangles: 1
        }
    );
    let huge = [[0.0, 0.0, 0.0], [1.0e6, 0.0, 0.0], [0.0, 0.0, 1.0e6]];
    assert!(matches!(
        bad(TriangleMesh::new(&huge, &[0, 2, 1])),
        NavMeshError::GridTooLarge { .. }
    ));

    for broken in [
        NavMeshConfig {
            cell_size: 0.0,
            ..cfg.clone()
        },
        NavMeshConfig {
            cell_height: f32::NAN,
            ..cfg.clone()
        },
        NavMeshConfig {
            agent_radius: -1.0,
            ..cfg.clone()
        },
        NavMeshConfig {
            agent_max_slope_degrees: 90.0,
            ..cfg.clone()
        },
        NavMeshConfig {
            max_verts_per_polygon: 2,
            ..cfg.clone()
        },
        NavMeshConfig {
            agent_height: 1.0e9,
            ..cfg.clone()
        },
    ] {
        assert!(matches!(
            build_nav_mesh(&TriangleMesh::new(&vertices, &[0, 2, 1]), &broken),
            Err(NavMeshError::InvalidConfig(_))
        ));
    }
}

#[test]
fn triangle_polygons_when_merging_is_disabled() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 8.0, 8.0, 0.0);
    let cfg = NavMeshConfig {
        max_verts_per_polygon: 3,
        ..config()
    };
    let nav = build_nav_mesh(&level.mesh(), &cfg).unwrap();
    assert!(nav.polygons().iter().all(|p| p.vertices.len() == 3));
    assert_well_formed(&nav);
}

#[test]
fn stairs_join_the_terrace_to_the_floor() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 12.0, 0.0);
    level.cuboid([12.0, 0.0, 2.0], [18.0, 1.6, 10.0]);
    for step in 0..8 {
        let x = 8.8 + step as f32 * 0.4;
        level.cuboid([x, 0.0, 4.0], [x + 0.4, 0.2 * (step + 1) as f32, 7.0]);
    }
    let nav = build(&level);
    assert_well_formed(&nav);
    assert!(nav.polygons().iter().any(|p| centroid(&nav, p)[1] > 1.4));
    assert_eq!(components(&nav), 1);
}

/// Scatters boxes of varied sizes and heights with a fixed generator and
/// checks every mesh for structural defects.
#[test]
fn scattered_obstacles_always_give_well_formed_meshes() {
    let mut state = 0x2545_f491_u32;
    let mut next = move |range: f32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32) * range
    };
    for _ in 0..24 {
        let mut level = Level::default();
        level.floor(0.0, 0.0, 24.0, 24.0, 0.0);
        for _ in 0..12 {
            let x = next(21.0);
            let z = next(21.0);
            let w = 0.5 + next(3.5);
            let d = 0.5 + next(3.5);
            let h = 0.1 + next(3.0);
            level.cuboid([x, 0.0, z], [x + w, h, z + d]);
        }
        let nav = build(&level);
        assert_well_formed(&nav);
        assert!(nav.total_area_xz() > 100.0);
    }
}
