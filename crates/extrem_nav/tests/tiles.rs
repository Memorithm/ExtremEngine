use extrem_nav::{
    CornerKind, NavMesh, NavMeshConfig, NavMeshError, NavMeshQuery, Obstacle, Partition,
    QueryFilter, TileSettings, TiledNavMesh, TriangleMesh, build_nav_mesh,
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

    fn floor(&mut self, x0: f32, z0: f32, x1: f32, z1: f32) {
        self.quad([[x0, 0.0, z0], [x0, 0.0, z1], [x1, 0.0, z1], [x1, 0.0, z0]]);
    }

    fn cuboid(&mut self, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
        self.quad([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]]);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]]);
        self.quad([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]]);
        self.quad([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]);
    }

    fn mesh(&self) -> TriangleMesh<'_> {
        TriangleMesh::new(&self.vertices, &self.indices)
    }
}

fn config(partition: Partition) -> NavMeshConfig {
    NavMeshConfig {
        cell_size: 0.25,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.4,
        agent_max_climb: 0.4,
        min_region_area: 8,
        max_edge_length: 6.0,
        partition,
        ..NavMeshConfig::default()
    }
}

fn settings() -> TileSettings {
    TileSettings {
        tile_cells: 32,
        bounds: Some(([0.0, -1.0, 0.0], [40.0, 6.0, 40.0])),
    }
}

/// A 40 m square with scattered crates, seeded.
fn yard(seed: u64) -> Level {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 40.0, 40.0);
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as f32 / (1u64 << 31) as f32
    };
    for _ in 0..14 {
        let (x, z) = (3.0 + next() * 32.0, 3.0 + next() * 32.0);
        let (w, d) = (0.6 + next() * 3.0, 0.6 + next() * 3.0);
        level.cuboid([x, 0.0, z], [x + w, 2.5, z + d]);
    }
    level
}

fn path_length(mesh: &NavMesh, from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    let query = NavMeshQuery::new(mesh, 65536);
    let filter = QueryFilter::default();
    let extents = [1.0, 2.0, 1.0];
    let (start, sp) = query.find_nearest_polygon(from, extents, &filter)?;
    let (end, ep) = query.find_nearest_polygon(to, extents, &filter)?;
    let path = query.find_path(start, end, sp, ep, &filter)?;
    if !path.complete {
        return None;
    }
    let corners = query.find_straight_path(sp, ep, &path.polygons)?;
    assert_eq!(corners.last().map(|c| c.kind), Some(CornerKind::End));
    Some(
        corners
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0].position, w[1].position);
                ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
            })
            .sum(),
    )
}

/// Convex polygons, symmetric links and detail meshes covering each polygon.
fn assert_well_formed(mesh: &NavMesh) {
    let v = mesh.vertices();
    let mut winding = 0.0f32;
    for (i, p) in mesh.polygons().iter().enumerate() {
        let n = p.vertices.len();
        assert!(n >= 3);
        for k in 0..n {
            let [a, b, c] = [k, (k + 1) % n, (k + 2) % n].map(|j| v[p.vertices[j] as usize]);
            let cross = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
            if winding == 0.0 && cross != 0.0 {
                winding = cross.signum();
            }
            assert!(cross * winding >= -1e-4, "polygon {i} is not convex");
            if let Some(o) = p.neighbors[k] {
                assert!(
                    mesh.polygons()[o as usize]
                        .neighbors
                        .contains(&Some(i as u32)),
                    "link {i} -> {o} is one-sided"
                );
            }
        }
        let detail = mesh.detail(i);
        for (k, &vi) in p.vertices.iter().enumerate() {
            assert_eq!(detail.vertices[k], v[vi as usize], "polygon {i}");
        }
        let covered: f32 = detail
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| detail.vertices[usize::from(t[k])]);
                ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs() * 0.5
            })
            .sum();
        let area = mesh.polygon_area_xz(i);
        assert!(
            (covered - area).abs() <= 1e-3 * area.max(1.0),
            "detail of polygon {i} covers {covered} of {area}"
        );
    }
    let report = mesh.report();
    assert_eq!(report.skipped_contours, 0);
    assert_eq!(report.triangulation_failures, 0);
}

#[test]
fn tiles_match_a_whole_build() {
    for partition in [Partition::Watershed, Partition::Monotone, Partition::Layers] {
        for seed in 0..4 {
            let level = yard(seed);
            let whole = build_nav_mesh(&level.mesh(), &config(partition)).unwrap();
            let tiled =
                TiledNavMesh::build(&level.mesh(), &config(partition), &settings()).unwrap();
            assert_eq!(tiled.tile_grid(), (5, 5));
            let mesh = tiled.mesh();
            assert_well_formed(mesh);
            let (a, b) = (whole.total_area_xz(), mesh.total_area_xz());
            assert!(
                (a - b).abs() < 0.01 * a,
                "{partition:?} seed {seed}: whole {a} m², tiled {b} m²"
            );
            for (from, to) in [
                ([1.0, 0.0, 1.0], [39.0, 0.0, 39.0]),
                ([1.0, 0.0, 39.0], [39.0, 0.0, 1.0]),
                ([20.0, 0.0, 0.8], [20.0, 0.0, 39.2]),
            ] {
                let w = path_length(&whole, from, to);
                let t = path_length(mesh, from, to);
                match (w, t) {
                    // Corridor search follows the polygons, so either
                    // build can find the longer route; tiling must not
                    // make it notably longer.
                    (Some(w), Some(t)) => assert!(
                        t < 1.05 * w,
                        "{partition:?} seed {seed}: whole path {w} m, tiled {t} m"
                    ),
                    _ => assert_eq!(w.is_some(), t.is_some(), "{partition:?} seed {seed}"),
                }
            }
        }
    }
}

#[test]
fn tile_sides_are_linked_across() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 40.0, 40.0);
    let tiled =
        TiledNavMesh::build(&level.mesh(), &config(Partition::Watershed), &settings()).unwrap();
    let mesh = tiled.mesh();
    assert_well_formed(mesh);
    // A straight walk along a diagonal crosses many tile sides without
    // meeting a wall.
    let query = NavMeshQuery::new(mesh, 4096);
    let filter = QueryFilter::default();
    let (start, p) = query
        .find_nearest_polygon([1.0, 0.0, 1.5], [1.0, 1.0, 1.0], &filter)
        .unwrap();
    let hit = query.raycast(start, p, [38.5, 0.0, 39.0], &filter).unwrap();
    assert_eq!(hit.t, None, "ray stopped at {:?}", hit.t);
    let length = path_length(mesh, [1.0, 0.0, 1.5], [38.5, 0.0, 39.0]).unwrap();
    let straight = (37.5f32 * 37.5 + 37.5 * 37.5).sqrt();
    assert!((length - straight).abs() < 0.05, "{length} vs {straight}");
}

#[test]
fn obstacles_rebuild_only_the_tiles_they_cover() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 40.0, 8.0);
    let settings = TileSettings {
        tile_cells: 32,
        bounds: Some(([0.0, -1.0, 0.0], [40.0, 6.0, 8.0])),
    };
    let mut tiled =
        TiledNavMesh::build(&level.mesh(), &config(Partition::Watershed), &settings).unwrap();
    let from = [1.0, 0.0, 4.0];
    let to = [39.0, 0.0, 4.0];
    let open = path_length(tiled.mesh(), from, to).unwrap();
    assert!((open - 38.0).abs() < 0.05);

    // A pillar in the middle of the corridor, inside tile (2, 0).
    let pillar = tiled
        .add_obstacle(Obstacle::Cylinder {
            base: [20.0, -0.5, 4.0],
            radius: 2.5,
            height: 3.0,
        })
        .unwrap();
    assert_eq!(tiled.pending_tiles(), vec![(2, 0)]);
    assert_eq!(tiled.update().unwrap(), vec![(2, 0)]);
    assert_well_formed(tiled.mesh());
    let around = path_length(tiled.mesh(), from, to).unwrap();
    assert!(around > open + 0.3, "{around} m around the pillar");
    let query = NavMeshQuery::new(tiled.mesh(), 1024);
    assert!(
        query
            .find_nearest_polygon([20.0, 0.0, 4.0], [0.5, 1.0, 0.5], &QueryFilter::default())
            .is_none(),
        "floor left under the pillar"
    );

    // A wall across the corridor closes it.
    let wall = tiled
        .add_obstacle(Obstacle::Box {
            min: [31.0, -0.5, -1.0],
            max: [31.5, 3.0, 9.0],
        })
        .unwrap();
    tiled.update().unwrap();
    assert_eq!(path_length(tiled.mesh(), from, to), None);

    assert!(tiled.remove_obstacle(wall));
    assert!(tiled.remove_obstacle(pillar));
    assert!(!tiled.remove_obstacle(pillar));
    tiled.update().unwrap();
    let back = path_length(tiled.mesh(), from, to).unwrap();
    assert!((back - open).abs() < 1e-3);
    assert_eq!(tiled.obstacles().count(), 0);
}

#[test]
fn replaced_geometry_revoxelizes_nearby_tiles() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 40.0, 40.0);
    let mut tiled =
        TiledNavMesh::build(&level.mesh(), &config(Partition::Watershed), &settings()).unwrap();
    let before = tiled.mesh().clone();
    let mut walled = level.clone();
    walled.cuboid([18.0, 0.0, 0.0], [19.0, 3.0, 30.0]);
    tiled
        .replace_geometry(&walled.mesh(), ([18.0, 0.0, 0.0], [19.0, 3.0, 30.0]))
        .unwrap();
    let pending = tiled.pending_tiles();
    assert!(pending.iter().all(|&(tx, _)| tx == 2), "{pending:?}");
    assert_eq!(pending.len(), 4);
    tiled.update().unwrap();
    assert_well_formed(tiled.mesh());
    let whole = build_nav_mesh(&walled.mesh(), &config(Partition::Watershed)).unwrap();
    let (a, b) = (whole.total_area_xz(), tiled.mesh().total_area_xz());
    assert!((a - b).abs() < 0.01 * a, "whole {a}, tiled {b}");
    assert!(tiled.mesh().total_area_xz() < before.total_area_xz());
    let detour = path_length(tiled.mesh(), [10.0, 0.0, 5.0], [28.0, 0.0, 5.0]).unwrap();
    assert!(detour > 40.0, "path crossed the wall: {detour} m");
}

#[test]
fn invalid_tiling_and_obstacles_are_refused() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 10.0, 10.0);
    let small = TileSettings {
        tile_cells: 4,
        bounds: None,
    };
    assert!(matches!(
        TiledNavMesh::build(&level.mesh(), &config(Partition::Watershed), &small),
        Err(NavMeshError::InvalidConfig(_))
    ));
    let mut tiled = TiledNavMesh::build(
        &level.mesh(),
        &config(Partition::Watershed),
        &TileSettings::default(),
    )
    .unwrap();
    assert_eq!(tiled.tile_grid(), (1, 1));
    assert_eq!(
        tiled.add_obstacle(Obstacle::Cylinder {
            base: [1.0, 0.0, 1.0],
            radius: -1.0,
            height: 2.0,
        }),
        Err(NavMeshError::InvalidVolume)
    );
    let mut tall = level.clone();
    tall.cuboid([1.0, 0.0, 1.0], [2.0, 50.0, 2.0]);
    assert_eq!(
        tiled.replace_geometry(&tall.mesh(), ([1.0, 0.0, 1.0], [2.0, 50.0, 2.0])),
        Err(NavMeshError::HeightRangeTooLarge)
    );
}

#[test]
fn a_crowd_keeps_walking_after_an_obstacle_closes_its_way() {
    use extrem_nav::{AgentParams, Crowd, MoveState};

    let mut level = Level::default();
    level.floor(0.0, 0.0, 40.0, 40.0);
    let mut tiled =
        TiledNavMesh::build(&level.mesh(), &config(Partition::Watershed), &settings()).unwrap();
    let params = AgentParams {
        radius: 0.4,
        height: 1.8,
        max_speed: 3.0,
        ..AgentParams::default()
    };
    let goal = [38.0, 0.0, 20.0];
    let mut crowd = Crowd::new(NavMeshQuery::new(tiled.mesh(), 4096), 4);
    let walker = crowd.add_agent([2.0, 0.0, 20.0], params.clone()).unwrap();
    let bystander = crowd.add_agent([10.0, 0.0, 5.0], params).unwrap();
    crowd.request_move_target(walker, goal).unwrap();
    for _ in 0..60 {
        crowd.update(1.0 / 30.0).unwrap();
    }
    let before = crowd.agent(walker).unwrap().position();
    assert!(before[0] > 3.0 && before[0] < 12.0);

    // A wall across the yard, open beyond z = 32, and a crate dropped on the
    // bystander.
    let detached = crowd.detach();
    tiled
        .add_obstacle(Obstacle::Box {
            min: [20.0, -0.5, -1.0],
            max: [21.0, 3.0, 32.0],
        })
        .unwrap();
    tiled
        .add_obstacle(Obstacle::Box {
            min: [4.0, -0.5, 0.5],
            max: [16.0, 3.0, 9.5],
        })
        .unwrap();
    tiled.update().unwrap();
    let (mut crowd, lost) = detached.attach(tiled.mesh());
    assert_eq!(
        lost.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![bystander]
    );
    let agent = crowd.agent(walker).unwrap();
    assert_eq!(agent.state(), MoveState::Moving);
    let d = ((agent.position()[0] - before[0]).powi(2) + (agent.position()[2] - before[2]).powi(2))
        .sqrt();
    assert!(d < 1e-3, "walker moved by {d} m when reattached");

    let mut furthest_z = 0.0f32;
    let mut arrived = false;
    for _ in 0..30 * 40 {
        crowd.update(1.0 / 30.0).unwrap();
        let p = crowd.agent(walker).unwrap().position();
        assert!(
            !(p[0] > 19.7 && p[0] < 21.3 && p[2] < 32.3),
            "walker went through the wall at {p:?}"
        );
        furthest_z = furthest_z.max(p[2]);
        if ((p[0] - goal[0]).powi(2) + (p[2] - goal[2]).powi(2)).sqrt() < 0.3 {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "walker did not reach the goal");
    assert!(furthest_z > 32.0, "walker never went round the wall");
}

#[test]
fn zones_load_and_unload_without_voxelizing() {
    let level = yard(11);
    let config = config(Partition::Watershed);
    let mut tiled = TiledNavMesh::build(&level.mesh(), &config, &settings()).unwrap();
    let full = tiled.mesh().clone();
    let (columns, rows) = tiled.tile_grid();
    let from = [2.0, 0.0, 2.0];
    let to = [37.0, 0.0, 37.0];
    let whole = path_length(&full, from, to).unwrap();

    // Keep only the zone around the start.
    let zone = tiled.tiles_overlapping([0.0, 0.0], [12.0, 12.0]);
    assert_eq!(zone, vec![(0, 0), (1, 0), (0, 1), (1, 1)]);
    let mut stored = Vec::new();
    for tz in 0..rows {
        for tx in 0..columns {
            if !zone.contains(&(tx, tz)) {
                stored.push(tiled.unload_tile(tx, tz).unwrap());
            }
        }
    }
    assert!(tiled.unload_tile(columns - 1, rows - 1).is_none());
    assert!(!tiled.is_up_to_date());
    assert!(tiled.update().unwrap().is_empty());
    assert!(tiled.is_up_to_date());
    let size = tiled.tile_size();
    assert!(!tiled.mesh().polygons().is_empty());
    for v in tiled.mesh().vertices() {
        assert!(
            v[0] <= 2.0 * size + 0.01 && v[2] <= 2.0 * size + 0.01,
            "{v:?}"
        );
    }
    assert_well_formed(tiled.mesh());
    assert!(path_length(tiled.mesh(), from, to).is_none());

    // Bring everything back: no tile is rebuilt and the mesh is the same.
    let loaded_again: Vec<(usize, usize)> = stored
        .iter()
        .map(|bytes| tiled.load_tile(bytes).unwrap())
        .collect();
    assert_eq!(loaded_again.len(), columns * rows - 4);
    assert_eq!(
        tiled.load_tile(&stored[0]),
        Err(extrem_nav::NavDataError::Invalid("tile already loaded"))
    );
    assert!(tiled.update().unwrap().is_empty());
    assert_eq!(tiled.mesh().vertices(), full.vertices());
    assert_eq!(tiled.mesh().polygons(), full.polygons());
    let back = path_length(tiled.mesh(), from, to).unwrap();
    assert!((back - whole).abs() < 1e-3, "{back} vs {whole}");
}

#[test]
fn a_tile_changed_while_unloaded_is_rebuilt_on_load() {
    let level = yard(12);
    let config = config(Partition::Watershed);
    let mut tiled = TiledNavMesh::build(&level.mesh(), &config, &settings()).unwrap();
    let far = tiled.unload_tile(3, 3).unwrap();
    let near = tiled.unload_tile(0, 3).unwrap();
    let (lo, hi) = tiled.tile_bounds(3, 3);
    let pillar = Obstacle::Cylinder {
        base: [(lo[0] + hi[0]) * 0.5, -0.5, (lo[1] + hi[1]) * 0.5],
        radius: 1.5,
        height: 3.0,
    };
    tiled.add_obstacle(pillar).unwrap();
    // The obstacle waits for its tile to come back.
    assert!(tiled.update().unwrap().is_empty());
    assert_eq!(tiled.load_tile(&far).unwrap(), (3, 3));
    assert_eq!(tiled.load_tile(&near).unwrap(), (0, 3));
    assert_eq!(tiled.pending_tiles(), vec![(3, 3)]);
    assert_eq!(tiled.update().unwrap(), vec![(3, 3)]);

    let mut reference = TiledNavMesh::build(&level.mesh(), &config, &settings()).unwrap();
    reference.add_obstacle(pillar).unwrap();
    reference.update().unwrap();
    assert_eq!(tiled.mesh().vertices(), reference.mesh().vertices());
    assert_eq!(tiled.mesh().polygons(), reference.mesh().polygons());

    // Tile data from another layout is refused.
    let other = TiledNavMesh::build(
        &level.mesh(),
        &config,
        &TileSettings {
            tile_cells: 40,
            ..settings()
        },
    )
    .unwrap()
    .unload_tile(0, 0)
    .unwrap();
    assert_eq!(
        tiled.load_tile(&other),
        Err(extrem_nav::NavDataError::Invalid("tile layout"))
    );
    let far = tiled.unload_tile(3, 3).unwrap();
    assert_eq!(
        tiled.load_tile(&far[..far.len() - 2]),
        Err(extrem_nav::NavDataError::Truncated)
    );
}
