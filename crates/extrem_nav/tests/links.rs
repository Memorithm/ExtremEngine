use extrem_nav::{
    AgentParams, CornerKind, Crowd, MoveState, NavMesh, NavMeshConfig, NavMeshError, NavMeshQuery,
    OffMeshLink, PolyPath, QueryFilter, TileSettings, TiledNavMesh, TriangleMesh, build_nav_mesh,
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

    fn cuboid(&mut self, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
        self.quad([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]]);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]]);
        self.quad([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]);
        self.quad([[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]]);
        self.quad([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]);
    }
}

/// Ground on the west half, a 3 m high terrace on the east half.
fn terrace() -> Level {
    let mut level = Level::default();
    level.quad([
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 0.0, 0.0],
    ]);
    level.cuboid([10.0, 0.0, 0.0], [20.0, 3.0, 10.0]);
    level
}

const JUMP_AREA: u8 = 5;
const LADDER_AREA: u8 = 6;

/// A one-way jump down at z = 3 and a two-way ladder at z = 8.
fn links() -> [OffMeshLink; 2] {
    [
        OffMeshLink {
            start: [10.8, 3.0, 3.0],
            end: [9.0, 0.0, 3.0],
            radius: 0.8,
            bidirectional: false,
            area: JUMP_AREA,
            user_id: 1,
        },
        OffMeshLink {
            start: [9.0, 0.0, 8.0],
            end: [10.8, 3.0, 8.0],
            radius: 0.8,
            bidirectional: true,
            area: LADDER_AREA,
            user_id: 2,
        },
    ]
}

fn config() -> NavMeshConfig {
    NavMeshConfig {
        cell_size: 0.25,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.4,
        agent_max_climb: 0.4,
        min_region_area: 8,
        ..NavMeshConfig::default()
    }
}

fn build(links: &[OffMeshLink]) -> NavMesh {
    let level = terrace();
    let input = TriangleMesh {
        links,
        ..TriangleMesh::new(&level.vertices, &level.indices)
    };
    build_nav_mesh(&input, &config()).expect("navigation mesh")
}

fn plan(mesh: &NavMesh, from: [f32; 3], to: [f32; 3], filter: &QueryFilter) -> Option<PolyPath> {
    let query = NavMeshQuery::new(mesh, 4096);
    let extents = [0.5, 1.0, 0.5];
    let (start, sp) = query.find_nearest_polygon(from, extents, filter)?;
    let (end, ep) = query.find_nearest_polygon(to, extents, filter)?;
    query
        .find_path(start, end, sp, ep, filter)
        .filter(|p| p.complete)
}

const GROUND: [f32; 3] = [3.0, 0.0, 5.0];
const TOP: [f32; 3] = [16.0, 3.0, 5.0];

fn link_ref(mesh: &NavMesh, user_id: u32) -> u32 {
    let i = mesh
        .links()
        .iter()
        .position(|l| l.user_id == user_id)
        .expect("attached link");
    (mesh.polygons().len() + i) as u32
}

#[test]
fn links_connect_floors_the_mesh_keeps_apart() {
    let filter = QueryFilter::default();
    let plain = build(&[]);
    assert!(plan(&plain, GROUND, TOP, &filter).is_none());

    let mesh = build(&links());
    assert_eq!(mesh.report().links, 2);
    assert_eq!(mesh.report().unattached_links, 0);
    assert_eq!(mesh.polygons().len(), plain.polygons().len());
    let ladder = link_ref(&mesh, 2);
    let jump = link_ref(&mesh, 1);

    // Up only by the ladder.
    let up = plan(&mesh, GROUND, TOP, &filter).expect("path up");
    assert!(up.polygons.contains(&ladder) && !up.polygons.contains(&jump));
    let query = NavMeshQuery::new(&mesh, 4096);
    let (_, sp) = query
        .find_nearest_polygon(GROUND, [0.5, 1.0, 0.5], &filter)
        .unwrap();
    let (_, ep) = query
        .find_nearest_polygon(TOP, [0.5, 1.0, 0.5], &filter)
        .unwrap();
    let corners = query.find_straight_path(sp, ep, &up.polygons).unwrap();
    let k = corners
        .iter()
        .position(|c| c.kind == CornerKind::OffMeshLink)
        .expect("link corner");
    assert_eq!(corners[k].polygon, ladder);
    let link = mesh.link(ladder).unwrap();
    assert_eq!(corners[k].position, link.start);
    assert_eq!(corners[k + 1].position, link.end);
    assert_eq!(corners.last().unwrap().kind, CornerKind::End);
    assert!((corners.last().unwrap().position[1] - 3.0).abs() < 0.3);

    // Down by the jump, which is closer; by the ladder when jumps cost more.
    let down = plan(&mesh, [16.0, 3.0, 2.0], [3.0, 0.0, 2.0], &filter).unwrap();
    assert!(down.polygons.contains(&jump));
    let mut careful = QueryFilter::default();
    careful.set_excluded(JUMP_AREA, true);
    let down = plan(&mesh, [16.0, 3.0, 2.0], [3.0, 0.0, 2.0], &careful).unwrap();
    assert!(down.polygons.contains(&ladder) && !down.polygons.contains(&jump));
    careful.set_excluded(LADDER_AREA, true);
    assert!(plan(&mesh, [16.0, 3.0, 2.0], [3.0, 0.0, 2.0], &careful).is_none());
}

#[test]
fn links_without_floor_at_an_end_are_reported() {
    let mut stray = links();
    stray[0].end = [9.0, 0.0, 30.0];
    let mesh = build(&stray);
    assert_eq!(mesh.report().links, 1);
    assert_eq!(mesh.report().unattached_links, 1);

    let mut bad = links();
    bad[1].area = 0;
    let level = terrace();
    let input = TriangleMesh {
        links: &bad,
        ..TriangleMesh::new(&level.vertices, &level.indices)
    };
    assert_eq!(
        build_nav_mesh(&input, &config()),
        Err(NavMeshError::InvalidLink)
    );
    bad[1].area = LADDER_AREA;
    bad[1].radius = f32::NAN;
    let input = TriangleMesh {
        links: &bad,
        ..TriangleMesh::new(&level.vertices, &level.indices)
    };
    assert_eq!(
        build_nav_mesh(&input, &config()),
        Err(NavMeshError::InvalidLink)
    );
}

fn walker() -> AgentParams {
    AgentParams {
        radius: 0.4,
        height: 1.8,
        max_speed: 2.0,
        max_acceleration: 8.0,
        ..AgentParams::default()
    }
}

#[test]
fn agents_climb_the_ladder_and_land_on_the_terrace() {
    let mesh = build(&links());
    let ladder = link_ref(&mesh, 2);
    let mut crowd = Crowd::new(NavMeshQuery::new(&mesh, 4096), 4);
    let id = crowd.add_agent(GROUND, walker()).unwrap();
    assert_eq!(
        crowd.request_move_target(id, TOP).unwrap(),
        MoveState::Moving
    );
    let mut crossed = Vec::new();
    let mut arrived = false;
    for _ in 0..30 * 30 {
        crowd.update(1.0 / 30.0).unwrap();
        let agent = crowd.agent(id).unwrap();
        if let Some((link, progress)) = agent.link() {
            assert_eq!(agent.state(), MoveState::OffMesh);
            assert_eq!(link, ladder);
            crossed.push(progress);
        }
        let p = agent.position();
        if ((p[0] - TOP[0]).powi(2) + (p[2] - TOP[2]).powi(2)).sqrt() < 0.3 {
            arrived = true;
            assert!((p[1] - 3.0).abs() < 0.3, "landed at height {}", p[1]);
            break;
        }
    }
    assert!(arrived, "agent did not reach the terrace");
    assert!(crossed.len() > 5, "crossing took {} steps", crossed.len());
    assert!(crossed.windows(2).all(|w| w[1] >= w[0]));
    assert_eq!(crowd.agent(id).unwrap().state(), MoveState::Moving);
}

#[test]
fn a_stop_order_during_a_crossing_stops_at_the_exit() {
    let mesh = build(&links());
    let mut crowd = Crowd::new(NavMeshQuery::new(&mesh, 4096), 4);
    let id = crowd.add_agent([16.0, 3.0, 2.0], walker()).unwrap();
    crowd.request_move_target(id, [3.0, 0.0, 2.0]).unwrap();
    let mut stopped = false;
    for _ in 0..30 * 30 {
        crowd.update(1.0 / 30.0).unwrap();
        if !stopped && crowd.agent(id).unwrap().link().is_some() {
            crowd.reset_move_target(id).unwrap();
            stopped = true;
        }
        if stopped && crowd.agent(id).unwrap().link().is_none() {
            break;
        }
    }
    assert!(stopped, "agent never jumped");
    let exit = mesh.link(link_ref(&mesh, 1)).unwrap().end;
    for _ in 0..30 {
        crowd.update(1.0 / 30.0).unwrap();
    }
    let agent = crowd.agent(id).unwrap();
    assert_eq!(agent.state(), MoveState::Idle);
    let p = agent.position();
    assert!(((p[0] - exit[0]).powi(2) + (p[2] - exit[2]).powi(2)).sqrt() < 0.05);
    assert!(p[1].abs() < 0.3);
}

#[test]
fn tiled_meshes_attach_links_too() {
    let level = terrace();
    let links = links();
    let input = TriangleMesh {
        links: &links,
        ..TriangleMesh::new(&level.vertices, &level.indices)
    };
    let tiled = TiledNavMesh::build(
        &input,
        &config(),
        &TileSettings {
            tile_cells: 16,
            bounds: None,
        },
    )
    .unwrap();
    assert_eq!(tiled.mesh().report().links, 2);
    assert!(plan(tiled.mesh(), GROUND, TOP, &QueryFilter::default()).is_some());
}
