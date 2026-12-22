use extrem_nav::{
    NavDataError, NavMesh, NavMeshConfig, NavMeshQuery, Obstacle, OffMeshLink, QueryFilter,
    TileSettings, TiledNavMesh, TriangleMesh, build_nav_mesh,
};

#[derive(Default, Clone)]
struct Level {
    vertices: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl Level {
    fn quad(&mut self, corners: [[f32; 3]; 4]) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(corners);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn cuboid(&mut self, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
        self.quad([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]]);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]]);
        self.quad([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]]);
        self.quad([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]);
    }
}

/// A yard with crates and a terrace reached by a ladder.
fn yard() -> Level {
    let mut level = Level::default();
    level.quad([
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 30.0],
        [30.0, 0.0, 30.0],
        [30.0, 0.0, 0.0],
    ]);
    level.cuboid([6.0, 0.0, 6.0], [9.0, 2.0, 8.0]);
    level.cuboid([14.0, 0.0, 17.0], [16.0, 2.0, 22.0]);
    level.cuboid([22.0, 0.0, 2.0], [29.0, 3.0, 12.0]);
    level
}

const LADDER: [OffMeshLink; 1] = [OffMeshLink {
    start: [21.0, 0.0, 7.0],
    end: [22.8, 3.0, 7.0],
    radius: 0.8,
    bidirectional: true,
    area: 6,
    user_id: 9,
}];

fn config() -> NavMeshConfig {
    NavMeshConfig {
        cell_size: 0.3,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.4,
        agent_max_climb: 0.4,
        min_region_area: 8,
        ..NavMeshConfig::default()
    }
}

fn input(level: &Level) -> TriangleMesh<'_> {
    TriangleMesh {
        links: &LADDER,
        ..TriangleMesh::new(&level.vertices, &level.indices)
    }
}

fn path_polygons(mesh: &NavMesh) -> Vec<u32> {
    let query = NavMeshQuery::new(mesh, 4096);
    let filter = QueryFilter::default();
    let (s, sp) = query
        .find_nearest_polygon([2.0, 0.0, 2.0], [0.5, 1.0, 0.5], &filter)
        .unwrap();
    let (e, ep) = query
        .find_nearest_polygon([26.0, 3.0, 8.0], [0.5, 1.0, 0.5], &filter)
        .unwrap();
    let path = query.find_path(s, e, sp, ep, &filter).unwrap();
    assert!(path.complete);
    path.polygons
}

#[test]
fn meshes_round_trip_exactly() {
    let level = yard();
    let mesh = build_nav_mesh(&input(&level), &config()).unwrap();
    assert_eq!(mesh.report().links, 1);
    let bytes = mesh.to_bytes();
    let back = NavMesh::from_bytes(&bytes).unwrap();
    assert_eq!(back, mesh);
    assert_eq!(back.to_bytes(), bytes);
    assert_eq!(path_polygons(&back), path_polygons(&mesh));
}

#[test]
fn damaged_mesh_data_is_refused() {
    let level = yard();
    let bytes = build_nav_mesh(&input(&level), &config())
        .unwrap()
        .to_bytes();
    assert_eq!(
        NavMesh::from_bytes(&bytes[..3]),
        Err(NavDataError::Truncated)
    );
    let mut wrong = bytes.clone();
    wrong[0] = b'Q';
    assert_eq!(NavMesh::from_bytes(&wrong), Err(NavDataError::WrongMagic));
    let mut future = bytes.clone();
    future[4] = 99;
    assert_eq!(
        NavMesh::from_bytes(&future),
        Err(NavDataError::UnsupportedVersion(99))
    );
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(matches!(
        NavMesh::from_bytes(&longer),
        Err(NavDataError::Invalid(_))
    ));
    // Every truncation and every single-byte corruption either decodes or
    // fails cleanly; none panics.
    for cut in (0..bytes.len()).step_by(7) {
        assert!(NavMesh::from_bytes(&bytes[..cut]).is_err());
    }
    for at in (8..bytes.len()).step_by(5) {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0xa5;
        if let Ok(mesh) = NavMesh::from_bytes(&damaged) {
            let query = NavMeshQuery::new(&mesh, 256);
            let _ = query.find_nearest_polygon(
                [5.0, 0.0, 5.0],
                [2.0, 2.0, 2.0],
                &QueryFilter::default(),
            );
        }
    }
}

fn settings() -> TileSettings {
    TileSettings {
        tile_cells: 32,
        bounds: Some(([0.0, -1.0, 0.0], [30.0, 6.0, 30.0])),
    }
}

#[test]
fn tiles_load_without_rebuilding_and_keep_working() {
    let level = yard();
    let mut tiled = TiledNavMesh::build(&input(&level), &config(), &settings()).unwrap();
    let pillar = tiled
        .add_obstacle(Obstacle::Cylinder {
            base: [12.0, -0.5, 12.0],
            radius: 1.0,
            height: 3.0,
        })
        .unwrap();
    tiled.update().unwrap();
    let bytes = tiled.save();

    let mut loaded = TiledNavMesh::load(&bytes, &input(&level)).unwrap();
    assert!(loaded.pending_tiles().is_empty());
    assert_eq!(loaded.mesh(), tiled.mesh());
    assert_eq!(loaded.save(), bytes);
    assert_eq!(loaded.obstacles().count(), 1);

    // Removing the saved obstacle rebuilds only its tile. The neighbours
    // restored without their floor take the new side vertices into their
    // saved detail, so polygons and paths are those built without saving.
    assert!(loaded.remove_obstacle(pillar));
    assert!(tiled.remove_obstacle(pillar));
    assert_eq!(loaded.update().unwrap(), tiled.update().unwrap());
    assert_eq!(loaded.mesh().vertices(), tiled.mesh().vertices());
    assert_eq!(loaded.mesh().polygons(), tiled.mesh().polygons());
    assert_eq!(path_polygons(loaded.mesh()), path_polygons(tiled.mesh()));
    assert_close_heights(loaded.mesh(), tiled.mesh());
}

/// Floor heights of `a` and `b` agree within 5 cm on a 0.5 m grid.
fn assert_close_heights(a: &NavMesh, b: &NavMesh) {
    let qa = NavMeshQuery::new(a, 64);
    let qb = NavMeshQuery::new(b, 64);
    let filter = QueryFilter::default();
    let mut compared = 0;
    for i in 0..60 {
        for j in 0..60 {
            let p = [i as f32 * 0.5, 0.5, j as f32 * 0.5];
            let extents = [0.05, 1.0, 0.05];
            let (Some((pa, ha)), Some((pb, hb))) = (
                qa.find_nearest_polygon(p, extents, &filter),
                qb.find_nearest_polygon(p, extents, &filter),
            ) else {
                continue;
            };
            assert_eq!(pa, pb, "{p:?}");
            assert!((ha[1] - hb[1]).abs() < 0.05, "{p:?}: {ha:?} {hb:?}");
            compared += 1;
        }
    }
    assert!(compared > 1000, "{compared}");
}

#[test]
fn tiles_refuse_other_geometry_and_damage() {
    let level = yard();
    let tiled = TiledNavMesh::build(&input(&level), &config(), &settings()).unwrap();
    let bytes = tiled.save();
    let mut other = level.clone();
    other.cuboid([2.0, 0.0, 20.0], [4.0, 2.0, 24.0]);
    assert_eq!(
        TiledNavMesh::load(&bytes, &input(&other)).err(),
        Some(NavDataError::GeometryMismatch)
    );
    assert_eq!(
        TiledNavMesh::load(&bytes[..bytes.len() - 1], &input(&level)).err(),
        Some(NavDataError::Truncated)
    );
    let mesh_bytes = tiled.mesh().to_bytes();
    assert_eq!(
        TiledNavMesh::load(&mesh_bytes, &input(&level)).err(),
        Some(NavDataError::WrongMagic)
    );
    for at in (8..bytes.len()).step_by(97) {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x5a;
        let _ = TiledNavMesh::load(&damaged, &input(&level));
    }
}
