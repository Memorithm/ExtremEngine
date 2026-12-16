use extrem_nav::{
    AreaVolume, CornerKind, NavMesh, NavMeshConfig, NavMeshQuery, QueryFilter, TriangleMesh,
    WALKABLE_AREA, build_nav_mesh,
};

#[derive(Default)]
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

    fn floor(&mut self, x0: f32, z0: f32, x1: f32, z1: f32, y: f32) {
        self.quad([[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]]);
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

fn config() -> NavMeshConfig {
    NavMeshConfig {
        cell_size: 0.25,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.5,
        agent_max_climb: 0.4,
        min_region_area: 8,
        max_edge_length: 6.0,
        detail_sample_distance: 1.5,
        detail_sample_max_error: 0.1,
        ..NavMeshConfig::default()
    }
}

fn build(level: &Level, volumes: &[AreaVolume]) -> NavMesh {
    let mut mesh = TriangleMesh::new(&level.vertices, &level.indices);
    mesh.volumes = volumes;
    build_nav_mesh(&mesh, &config()).expect("navigation mesh")
}

const EXTENTS: [f32; 3] = [1.0, 2.0, 1.0];

/// A 20 m plaza split by a 2 m wall from z = 0 to z = 14.
fn walled_plaza() -> Level {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 20.0, 0.0);
    level.cuboid([9.0, 0.0, 0.0], [11.0, 3.0, 14.0]);
    level
}

fn segment_crosses_rect(a: [f32; 3], b: [f32; 3], min: [f32; 2], max: [f32; 2]) -> bool {
    (0..=200).any(|k| {
        let t = k as f32 / 200.0;
        let x = a[0] + (b[0] - a[0]) * t;
        let z = a[2] + (b[2] - a[2]) * t;
        x > min[0] && x < max[0] && z > min[1] && z < max[1]
    })
}

fn path_length(points: &[[f32; 3]]) -> f32 {
    points
        .windows(2)
        .map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt())
        .sum()
}

#[test]
fn open_ground_gives_a_straight_line() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 16.0, 16.0, 0.0);
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (start, start_pos) = query
        .find_nearest_polygon([2.0, 0.3, 2.0], EXTENTS, &filter)
        .unwrap();
    let (end, end_pos) = query
        .find_nearest_polygon([14.0, 0.3, 14.0], EXTENTS, &filter)
        .unwrap();
    assert!((start_pos[1]).abs() < 0.15 && (start_pos[0] - 2.0).abs() < 1e-4);
    let path = query
        .find_path(start, end, start_pos, end_pos, &filter)
        .unwrap();
    assert!(path.complete && !path.out_of_nodes);
    let corners = query
        .find_straight_path(start_pos, end_pos, &path.polygons)
        .unwrap();
    assert_eq!(corners.len(), 2, "{corners:?}");
    assert_eq!(corners[0].kind, CornerKind::Start);
    assert_eq!(corners[1].kind, CornerKind::End);
    let ray = query.raycast(start, start_pos, end_pos, &filter).unwrap();
    assert_eq!(ray.t, None);
    assert_eq!(ray.polygons.last(), Some(&end));
}

#[test]
fn path_turns_around_the_wall_end() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (start, a) = query
        .find_nearest_polygon([4.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let (end, b) = query
        .find_nearest_polygon([16.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let path = query.find_path(start, end, a, b, &filter).unwrap();
    assert!(path.complete);
    let corners = query.find_straight_path(a, b, &path.polygons).unwrap();
    assert!(corners.len() >= 3, "{corners:?}");
    let points: Vec<[f32; 3]> = corners.iter().map(|c| c.position).collect();
    for w in points.windows(2) {
        assert!(
            !segment_crosses_rect(w[0], w[1], [9.0, 0.0], [11.0, 14.0]),
            "{points:?}"
        );
    }
    // Around the wall end grown by the radius: 2 × √(4.5² + 10.5²) + 3.
    let length = path_length(&points);
    assert!(length > 25.0 && length < 27.5, "length {length}");
    // Corners hug the wall end.
    assert!(
        points
            .iter()
            .any(|p| p[2] > 14.0 && p[2] < 15.2 && p[0] > 8.0 && p[0] < 12.0),
        "{points:?}"
    );
}

#[test]
fn raycast_stops_at_the_wall_with_its_normal() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (start, a) = query
        .find_nearest_polygon([4.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let hit = query.raycast(start, a, [16.0, 0.0, 4.0], &filter).unwrap();
    let t = hit.t.expect("wall hit");
    let x = 4.0 + 12.0 * t;
    assert!((x - 8.5).abs() < 0.35, "hit at x = {x}");
    assert!(hit.normal[0] < -0.9, "{:?}", hit.normal);
}

#[test]
fn movement_slides_along_walls() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (start, a) = query
        .find_nearest_polygon([7.5, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let (reached, visited) = query
        .move_along_surface(start, a, [10.0, 0.0, 5.0], &filter)
        .unwrap();
    assert!((reached[0] - 8.5).abs() < 0.35, "{reached:?}");
    assert!((reached[2] - 5.0).abs() < 0.35, "{reached:?}");
    assert_eq!(visited.first(), Some(&start));
    // Free movement reaches the target exactly.
    let (free, _) = query
        .move_along_surface(start, a, [6.0, 0.0, 6.0], &filter)
        .unwrap();
    assert!((free[0] - 6.0).abs() < 1e-4 && (free[2] - 6.0).abs() < 1e-4);
}

#[test]
fn distance_to_wall_finds_the_nearest_edge() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (start, a) = query
        .find_nearest_polygon([7.0, 0.0, 7.0], EXTENTS, &filter)
        .unwrap();
    let wall = query
        .find_distance_to_wall(start, a, 10.0, &filter)
        .unwrap();
    // The wall side, shrunk by the radius, is at x = 8.5.
    assert!((wall.distance - 1.5).abs() < 0.35, "{wall:?}");
    assert!(wall.normal[0] < -0.9, "{wall:?}");
    assert!(
        query
            .find_distance_to_wall(start, a, 0.5, &filter)
            .is_none()
    );
}

#[test]
fn area_costs_and_exclusions_reroute_the_path() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 12.0, 0.0);
    const MUD: u8 = 20;
    let mud = [AreaVolume::Box {
        min: [8.0, -1.0, 0.0],
        max: [12.0, 1.0, 8.0],
        area: MUD,
    }];
    let nav = build(&level, &mud);
    let query = NavMeshQuery::new(&nav, 4096);
    let through_mud = |filter: &QueryFilter| {
        let (s, a) = query
            .find_nearest_polygon([3.0, 0.0, 4.0], EXTENTS, filter)
            .unwrap();
        let (e, b) = query
            .find_nearest_polygon([17.0, 0.0, 4.0], EXTENTS, filter)
            .unwrap();
        let path = query.find_path(s, e, a, b, filter).unwrap();
        let mud = path
            .polygons
            .iter()
            .any(|&p| nav.polygons()[p as usize].area == MUD);
        (path.complete, mud)
    };
    let plain = QueryFilter::default();
    assert_eq!(through_mud(&plain), (true, true));

    let mut costly = QueryFilter::default();
    assert!(costly.set_area_cost(MUD, 10.0));
    assert_eq!(through_mud(&costly), (true, false));

    let mut forbidden = QueryFilter::default();
    forbidden.set_excluded(MUD, true);
    assert!(!forbidden.passes(MUD) && forbidden.passes(WALKABLE_AREA));
    assert_eq!(through_mud(&forbidden), (true, false));
    assert!(!costly.set_area_cost(MUD, f32::NAN));
}

#[test]
fn unreachable_goal_gives_the_closest_partial_corridor() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 8.0, 8.0, 0.0);
    level.floor(12.0, 0.0, 20.0, 8.0, 0.0);
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (s, a) = query
        .find_nearest_polygon([2.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let (e, b) = query
        .find_nearest_polygon([18.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let path = query.find_path(s, e, a, b, &filter).unwrap();
    assert!(!path.complete);
    let last = *path.polygons.last().unwrap();
    let (closest, _) = query.closest_point_on_polygon(last, b).unwrap();
    assert!(closest[0] > 7.0, "{closest:?}");
}

#[test]
fn node_budget_is_reported() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2);
    let filter = QueryFilter::default();
    let (s, a) = query
        .find_nearest_polygon([2.0, 0.0, 2.0], EXTENTS, &filter)
        .unwrap();
    let (e, b) = query
        .find_nearest_polygon([18.0, 0.0, 2.0], EXTENTS, &filter)
        .unwrap();
    let path = query.find_path(s, e, a, b, &filter).unwrap();
    assert!(path.out_of_nodes && !path.complete);
}

#[test]
fn stairs_lead_to_the_terrace_height() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 12.0, 0.0);
    level.cuboid([12.0, 0.0, 2.0], [18.0, 1.6, 10.0]);
    for step in 0..8 {
        let x = 8.8 + step as f32 * 0.4;
        level.cuboid([x, 0.0, 4.0], [x + 0.4, 0.2 * (step + 1) as f32, 7.0]);
    }
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (s, a) = query
        .find_nearest_polygon([3.0, 0.0, 5.5], EXTENTS, &filter)
        .unwrap();
    let (e, b) = query
        .find_nearest_polygon([15.0, 1.6, 6.0], EXTENTS, &filter)
        .unwrap();
    assert!((b[1] - 1.6).abs() < 0.2, "{b:?}");
    let path = query.find_path(s, e, a, b, &filter).unwrap();
    assert!(path.complete);
    let corners = query.find_straight_path(a, b, &path.polygons).unwrap();
    assert!((corners.last().unwrap().position[1] - 1.6).abs() < 0.2);
}

#[test]
fn random_points_are_uniform_over_the_mesh() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 16.0, 16.0, 0.0);
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let mut state = 0x9e37_79b9_u32;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as f32 / (1u32 << 24) as f32
    };
    let mut left = 0;
    let total = 2000;
    for _ in 0..total {
        let (poly, p) = query.find_random_point(&filter, &mut random).unwrap();
        let (_, over) = query.closest_point_on_polygon(poly, p).unwrap();
        assert!(over, "{p:?} outside polygon {poly}");
        if p[0] < 8.0 {
            left += 1;
        }
    }
    let share = left as f32 / total as f32;
    assert!((share - 0.5).abs() < 0.05, "left share {share}");
}

#[test]
fn polygons_around_a_circle_come_nearest_first() {
    let level = walled_plaza();
    let nav = build(&level, &[]);
    let query = NavMeshQuery::new(&nav, 2048);
    let filter = QueryFilter::default();
    let (s, a) = query
        .find_nearest_polygon([4.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let (goal, _) = query
        .find_nearest_polygon([16.0, 0.0, 4.0], EXTENTS, &filter)
        .unwrap();
    let near = query.find_polygons_around_circle(s, a, 2.0, &filter);
    let far = query.find_polygons_around_circle(s, a, 40.0, &filter);
    assert_eq!(near[0].0, s);
    assert!(near.len() < far.len());
    assert!(!near.iter().any(|n| n.0 == goal));
    assert!(far.iter().any(|n| n.0 == goal));
    assert!(far.windows(2).all(|w| w[0].2 <= w[1].2));
}

/// On scattered obstacles, every straight path found stays on the mesh and
/// is no longer than the corridor's edge-midpoint polyline.
#[test]
fn straight_paths_stay_on_the_mesh_among_obstacles() {
    let mut state = 0x2545_f491_u32;
    let mut next = move |range: f32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32) * range
    };
    let filter = QueryFilter::default();
    let mut checked = 0;
    for _ in 0..12 {
        let mut level = Level::default();
        level.floor(0.0, 0.0, 24.0, 24.0, 0.0);
        for _ in 0..10 {
            let (x, z) = (next(21.0), next(21.0));
            let (w, d) = (0.5 + next(3.5), 0.5 + next(3.5));
            level.cuboid([x, 0.0, z], [x + w, 3.0, z + d]);
        }
        let nav = build(&level, &[]);
        let query = NavMeshQuery::new(&nav, 4096);
        for _ in 0..10 {
            let pick = |p: [f32; 3]| query.find_nearest_polygon(p, [2.0, 2.0, 2.0], &filter);
            let (Some((s, a)), Some((e, b))) = (
                pick([next(24.0), 0.0, next(24.0)]),
                pick([next(24.0), 0.0, next(24.0)]),
            ) else {
                continue;
            };
            let path = query.find_path(s, e, a, b, &filter).unwrap();
            if !path.complete {
                continue;
            }
            let corners = query.find_straight_path(a, b, &path.polygons).unwrap();
            let points: Vec<[f32; 3]> = corners.iter().map(|c| c.position).collect();
            for w in points.windows(2) {
                let steps = (path_length(w) / 0.1).ceil().max(1.0) as usize;
                for k in 0..=steps {
                    let t = k as f32 / steps as f32;
                    let p = [
                        w[0][0] + (w[1][0] - w[0][0]) * t,
                        w[0][1] + (w[1][1] - w[0][1]) * t,
                        w[0][2] + (w[1][2] - w[0][2]) * t,
                    ];
                    let (_, on) = query
                        .find_nearest_polygon(p, [0.5, 2.0, 0.5], &filter)
                        .unwrap();
                    let gap = ((on[0] - p[0]).powi(2) + (on[2] - p[2]).powi(2)).sqrt();
                    assert!(gap < 0.02, "{p:?} is {gap} m off the mesh");
                }
            }
            let mut midpoints = vec![a];
            for pair in path.polygons.windows(2) {
                let (l, r) = query.portal(pair[0], pair[1]).unwrap();
                midpoints.push([(l[0] + r[0]) / 2.0, 0.0, (l[2] + r[2]) / 2.0]);
            }
            midpoints.push(b);
            assert!(path_length(&points) <= path_length(&midpoints) + 1e-3);
            checked += 1;
        }
    }
    assert!(checked > 60, "{checked} paths checked");
}
