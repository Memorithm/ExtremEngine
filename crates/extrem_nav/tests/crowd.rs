use extrem_nav::{
    AgentParams, Crowd, CrowdError, MoveState, NavMesh, NavMeshConfig, NavMeshQuery, QueryFilter,
    TriangleMesh, build_nav_mesh,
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
}

fn build(level: &Level) -> NavMesh {
    let config = NavMeshConfig {
        cell_size: 0.25,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.4,
        agent_max_climb: 0.4,
        min_region_area: 8,
        max_edge_length: 6.0,
        ..NavMeshConfig::default()
    };
    build_nav_mesh(&TriangleMesh::new(&level.vertices, &level.indices), &config)
        .expect("navigation mesh")
}

fn params() -> AgentParams {
    AgentParams {
        radius: 0.4,
        height: 1.8,
        max_speed: 2.0,
        max_acceleration: 8.0,
        collision_query_range: 4.0,
        path_optimization_range: 12.0,
        ..AgentParams::default()
    }
}

const DT: f32 = 1.0 / 30.0;

fn dist2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn on_mesh(query: &NavMeshQuery<'_>, p: [f32; 3]) -> bool {
    query
        .find_nearest_polygon(p, [0.5, 2.0, 0.5], &QueryFilter::default())
        .is_some_and(|(_, q)| dist2d(p, q) < 0.02)
}

#[test]
fn an_agent_walks_around_a_wall_to_its_target() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 20.0);
    level.cuboid([9.0, 0.0, 0.0], [11.0, 3.0, 14.0]);
    let nav = build(&level);
    let check = NavMeshQuery::new(&nav, 4096);
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 8);
    let id = crowd.add_agent([4.0, 0.0, 4.0], params()).unwrap();
    assert_eq!(
        crowd.request_move_target(id, [16.0, 0.0, 4.0]).unwrap(),
        MoveState::Moving
    );
    let mut previous_speed = 0.0f32;
    let mut arrived_at = None;
    for tick in 0..900 {
        crowd.update(DT).unwrap();
        let agent = crowd.agent(id).unwrap();
        let p = agent.position();
        assert!(on_mesh(&check, p), "tick {tick}: {p:?} left the mesh");
        assert!(
            !(p[0] > 9.0 && p[0] < 11.0 && p[2] < 14.0),
            "tick {tick}: inside the wall"
        );
        let v = agent.velocity();
        let speed = (v[0] * v[0] + v[2] * v[2]).sqrt();
        assert!(speed <= 2.0 + 1e-3, "tick {tick}: speed {speed}");
        assert!((speed - previous_speed).abs() <= 8.0 * DT + 1e-3);
        previous_speed = speed;
        if dist2d(p, [16.0, 0.0, 4.0]) < 0.2 && speed < 0.05 {
            arrived_at = Some(tick);
            break;
        }
    }
    // About 26 m at 2 m/s: 13 s plus acceleration and arrival.
    let tick = arrived_at.expect("agent arrives");
    assert!(
        tick > 13 * 30 && tick < 20 * 30,
        "arrived after {tick} ticks"
    );
}

/// Two agents swap ends of a 3 m wide corridor. Returns their closest
/// approach and whether both arrived.
fn corridor_swap(avoid: bool) -> (f32, bool) {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 20.0, 3.8);
    let nav = build(&level);
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 8);
    let mut p = params();
    if !avoid {
        p.avoidance = None;
        p.separation_weight = 0.0;
    }
    let a = crowd.add_agent([2.0, 0.0, 1.9], p.clone()).unwrap();
    let b = crowd.add_agent([18.0, 0.0, 1.9], p).unwrap();
    crowd.request_move_target(a, [18.0, 0.0, 1.9]).unwrap();
    crowd.request_move_target(b, [2.0, 0.0, 1.9]).unwrap();
    let mut closest = f32::MAX;
    for _ in 0..900 {
        crowd.update(DT).unwrap();
        let (pa, pb) = (
            crowd.agent(a).unwrap().position(),
            crowd.agent(b).unwrap().position(),
        );
        closest = closest.min(dist2d(pa, pb));
    }
    let (pa, pb) = (
        crowd.agent(a).unwrap().position(),
        crowd.agent(b).unwrap().position(),
    );
    let arrived = dist2d(pa, [18.0, 0.0, 1.9]) < 0.5 && dist2d(pb, [2.0, 0.0, 1.9]) < 0.5;
    (closest, arrived)
}

#[test]
fn agents_avoid_each_other_head_on() {
    let (with, arrived) = corridor_swap(true);
    assert!(arrived, "both agents pass each other");
    // Two radii of 0.4 m.
    assert!(with >= 0.8 * 0.95, "closest approach {with}");
    // Without avoidance a perfectly symmetric encounter blocks, but
    // collision resolution still keeps the agents apart.
    let (without, arrived) = corridor_swap(false);
    assert!(!arrived);
    assert!(without >= 0.8 * 0.95, "collision resolution: {without}");
}

#[test]
fn a_group_converges_without_overlapping() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 24.0, 24.0);
    let nav = build(&level);
    let check = NavMeshQuery::new(&nav, 4096);
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 32);
    let mut ids = Vec::new();
    for i in 0..16 {
        let (x, z) = (2.0 + (i % 4) as f32 * 1.5, 2.0 + (i / 4) as f32 * 1.5);
        ids.push(crowd.add_agent([x, 0.0, z], params()).unwrap());
    }
    for &id in &ids {
        crowd.request_move_target(id, [18.0, 0.0, 18.0]).unwrap();
    }
    let mut worst_overlap = 0.0f32;
    for _ in 0..1200 {
        crowd.update(DT).unwrap();
        let positions: Vec<[f32; 3]> = ids
            .iter()
            .map(|&i| crowd.agent(i).unwrap().position())
            .collect();
        for (i, a) in positions.iter().enumerate() {
            assert!(on_mesh(&check, *a));
            for b in &positions[i + 1..] {
                worst_overlap = worst_overlap.max(0.8 - dist2d(*a, *b));
            }
        }
    }
    assert!(
        worst_overlap < 0.25,
        "agents overlapped by {worst_overlap} m"
    );
    let gathered = ids
        .iter()
        .filter(|&&i| dist2d(crowd.agent(i).unwrap().position(), [18.0, 0.0, 18.0]) < 3.0)
        .count();
    assert!(gathered >= 12, "{gathered} of 16 agents near the goal");
}

#[test]
fn simulations_are_reproducible() {
    let run = || {
        let mut level = Level::default();
        level.floor(0.0, 0.0, 16.0, 16.0);
        level.cuboid([7.0, 0.0, 4.0], [9.0, 3.0, 12.0]);
        let nav = build(&level);
        let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 8);
        let a = crowd.add_agent([2.0, 0.0, 8.0], params()).unwrap();
        let b = crowd.add_agent([14.0, 0.0, 8.0], params()).unwrap();
        crowd.request_move_target(a, [14.0, 0.0, 7.0]).unwrap();
        crowd.request_move_target(b, [2.0, 0.0, 9.0]).unwrap();
        let mut trace = Vec::new();
        for _ in 0..300 {
            crowd.update(DT).unwrap();
            trace.push(crowd.agent(a).unwrap().position());
            trace.push(crowd.agent(b).unwrap().position());
        }
        trace
    };
    assert_eq!(run(), run());
}

#[test]
fn unreachable_targets_and_bad_inputs_are_reported() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 8.0, 8.0);
    level.floor(12.0, 0.0, 20.0, 8.0);
    let nav = build(&level);
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 1);
    let id = crowd.add_agent([2.0, 0.0, 4.0], params()).unwrap();
    assert_eq!(
        crowd.request_move_target(id, [18.0, 0.0, 4.0]).unwrap(),
        MoveState::Partial
    );
    for _ in 0..600 {
        crowd.update(DT).unwrap();
    }
    let p = crowd.agent(id).unwrap().position();
    assert!(p[0] > 7.0 && p[0] < 8.0, "stopped at the edge: {p:?}");

    assert_eq!(
        crowd.add_agent([2.0, 0.0, 2.0], params()).unwrap_err(),
        CrowdError::TooManyAgents
    );
    assert_eq!(crowd.update(0.0).unwrap_err(), CrowdError::InvalidStep);
    let mut far = Crowd::new(NavMeshQuery::new(&nav, 4096), 4);
    assert_eq!(
        far.add_agent([10.0, 0.0, 4.0], params()).unwrap_err(),
        CrowdError::OffMesh
    );
    let broken = AgentParams {
        max_speed: f32::NAN,
        ..params()
    };
    assert_eq!(
        far.add_agent([2.0, 0.0, 4.0], broken).unwrap_err(),
        CrowdError::InvalidParams
    );
    assert_eq!(
        crowd.remove_agent(id).map(|a| a.state()),
        Ok(MoveState::Partial)
    );
    assert!(crowd.agent(id).is_none());
}

#[test]
fn neighbours_do_not_hold_agents_short_of_their_goals() {
    // Two lines of agents swap sides; every agent has its own goal one metre
    // from its neighbours' goals and must reach it despite separation.
    let mut level = Level::default();
    level.floor(0.0, 0.0, 24.0, 24.0);
    let nav = build(&level);
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 32);
    let mut goals = Vec::new();
    for i in 0..6 {
        let z = 9.0 + i as f32;
        for (from, to) in [(3.0, 21.0), (21.0, 3.0)] {
            let id = crowd.add_agent([from, 0.0, z], params()).unwrap();
            crowd.request_move_target(id, [to, 0.0, z]).unwrap();
            goals.push((id, [to, 0.0, z]));
        }
    }
    for _ in 0..1800 {
        crowd.update(DT).unwrap();
    }
    for (id, goal) in goals {
        let d = dist2d(crowd.agent(id).unwrap().position(), goal);
        assert!(d < 0.3, "agent {id} stopped {d} m from its goal");
    }
}

/// A maze of staggered walls, so that paths cross many polygons.
fn maze() -> NavMesh {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 30.0, 30.0);
    for k in 0..5 {
        let x = 4.0 + k as f32 * 5.0;
        let (z0, z1) = if k % 2 == 0 { (0.0, 24.0) } else { (6.0, 30.0) };
        level.cuboid([x, 0.0, z0], [x + 1.0, 3.0, z1]);
    }
    build(&level)
}

#[test]
fn spread_searches_find_the_same_corridors() {
    let nav = maze();
    let query = NavMeshQuery::new(&nav, 4096);
    let filter = QueryFilter::default();
    let extents = [0.5, 1.0, 0.5];
    let points = [
        [1.0, 0.0, 1.0],
        [28.0, 0.0, 28.0],
        [12.0, 0.0, 3.0],
        [22.0, 0.0, 27.0],
        [2.0, 0.0, 29.0],
        [17.0, 0.0, 15.0],
    ];
    let mut spread_over_frames = 0;
    for &from in &points {
        for &to in &points {
            let (s, sp) = query.find_nearest_polygon(from, extents, &filter).unwrap();
            let (e, ep) = query.find_nearest_polygon(to, extents, &filter).unwrap();
            let whole = query.find_path(s, e, sp, ep, &filter).unwrap();
            let mut search = query.begin_path(s, e, sp, ep, &filter).unwrap();
            let mut calls = 0;
            while !search.is_done() {
                let steps = query.continue_path(&mut search, 3);
                assert!(steps <= 3);
                calls += 1;
                assert!(calls < 10_000);
            }
            assert_eq!(query.continue_path(&mut search, 3), 0);
            assert_eq!(query.finish_path(&search), whole, "{from:?} -> {to:?}");
            assert_eq!(search.reached_end(), whole.complete);
            if calls > 1 {
                spread_over_frames += 1;
            }
        }
    }
    assert!(spread_over_frames >= 20, "{spread_over_frames}");

    // A search begun on another mesh stops with what it has.
    let other = build(&{
        let mut level = Level::default();
        level.floor(0.0, 0.0, 4.0, 4.0);
        level
    });
    let other_query = NavMeshQuery::new(&other, 64);
    let (s, sp) = query
        .find_nearest_polygon(points[0], extents, &filter)
        .unwrap();
    let (e, ep) = query
        .find_nearest_polygon(points[1], extents, &filter)
        .unwrap();
    let mut search = query.begin_path(s, e, sp, ep, &filter).unwrap();
    assert_eq!(other_query.continue_path(&mut search, 100), 0);
    assert!(search.is_done() && !search.reached_end());
    assert!(query.begin_path(s, 1_000_000, sp, ep, &filter).is_none());
}

#[test]
fn a_path_budget_spreads_requests_over_updates() {
    let nav = maze();
    let target = [28.0, 0.0, 28.0];
    let starts: Vec<[f32; 3]> = (0..6).map(|i| [1.5, 0.0, 1.0 + i as f32 * 1.2]).collect();
    let mut immediate = Crowd::new(NavMeshQuery::new(&nav, 4096), 8);
    let mut spread = Crowd::new(NavMeshQuery::new(&nav, 4096), 8);
    spread.set_path_budget(Some(8));
    let mut ids = Vec::new();
    for &p in &starts {
        let a = immediate.add_agent(p, params()).unwrap();
        let b = spread.add_agent(p, params()).unwrap();
        assert_eq!(a, b);
        ids.push(a);
        assert_eq!(
            immediate.request_move_target(a, target).unwrap(),
            MoveState::Moving
        );
        assert_eq!(
            spread.request_move_target(b, target).unwrap(),
            MoveState::Waiting
        );
    }
    assert_eq!(spread.pending_paths(), 6);
    // Two agents out of the way: one request is dropped by removal, the
    // other by reset.
    let removed = spread.add_agent([7.0, 0.0, 28.0], params()).unwrap();
    spread.request_move_target(removed, target).unwrap();
    spread.remove_agent(removed).unwrap();
    let reset = spread.add_agent([7.0, 0.0, 25.0], params()).unwrap();
    spread.request_move_target(reset, target).unwrap();
    spread.reset_move_target(reset).unwrap();
    assert_eq!(spread.agent(reset).unwrap().state(), MoveState::Idle);
    assert_eq!(spread.pending_paths(), 6);

    let mut updates = 0;
    while spread.pending_paths() > 0 {
        // Waiting agents keep their previous corridor: here, none.
        for &id in &ids {
            let agent = spread.agent(id).unwrap();
            if agent.state() == MoveState::Waiting {
                assert_eq!(agent.corridor().len(), 1);
            }
        }
        spread.update(DT).unwrap();
        updates += 1;
        assert!(updates < 1000);
    }
    assert!(updates > 6, "{updates} updates");
    assert_eq!(spread.agent(ids[0]).unwrap().state(), MoveState::Moving);
    for &id in &ids {
        assert_ne!(spread.agent(id).unwrap().state(), MoveState::Waiting);
    }
    let mut arrived = 0;
    for _ in 0..3000 {
        spread.update(DT).unwrap();
        immediate.update(DT).unwrap();
        arrived = ids
            .iter()
            .filter(|&&i| dist2d(spread.agent(i).unwrap().position(), target) < 2.5)
            .count();
        if arrived == ids.len() {
            break;
        }
    }
    assert_eq!(arrived, ids.len());
}

#[test]
fn a_waiting_agent_keeps_walking_and_then_turns() {
    let nav = maze();
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 4);
    crowd.set_path_budget(Some(2));
    let id = crowd.add_agent([1.5, 0.0, 2.0], params()).unwrap();
    crowd.request_move_target(id, [2.0, 0.0, 22.0]).unwrap();
    while crowd.pending_paths() > 0 {
        crowd.update(DT).unwrap();
    }
    for _ in 0..60 {
        crowd.update(DT).unwrap();
    }
    let before = crowd.agent(id).unwrap().position();
    assert!(before[2] > 3.0, "{before:?}");
    // The new search takes many updates; the agent goes on meanwhile.
    let target = [28.0, 0.0, 28.0];
    assert_eq!(
        crowd.request_move_target(id, target).unwrap(),
        MoveState::Waiting
    );
    let mut waited = 0;
    while crowd.pending_paths() > 0 {
        crowd.update(DT).unwrap();
        waited += 1;
        assert!(waited < 2000);
    }
    let after = crowd.agent(id).unwrap();
    assert!(waited > 3, "{waited}");
    assert!(after.position()[2] > before[2] + 0.1);
    assert_eq!(after.state(), MoveState::Moving);
    let mut arrived = false;
    for _ in 0..3000 {
        crowd.update(DT).unwrap();
        if dist2d(crowd.agent(id).unwrap().position(), target) < 0.3 {
            arrived = true;
            break;
        }
    }
    assert!(arrived);
}

#[test]
fn a_displaced_agent_stays_on_the_mesh_and_keeps_its_target() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 12.0, 12.0);
    level.cuboid([5.0, 0.0, 0.0], [6.0, 2.0, 8.0]);
    let mesh = build(&level);
    let mut crowd = Crowd::new(NavMeshQuery::new(&mesh, 4096), 2);
    let id = crowd.add_agent([2.0, 0.0, 2.0], params()).unwrap();
    crowd.request_move_target(id, [10.0, 0.0, 2.0]).unwrap();
    for _ in 0..30 {
        crowd.update(DT).unwrap();
    }
    let goal = [2.5, 0.0, 6.0];
    let reached = crowd.displace_agent(id, goal).unwrap();
    assert!(dist2d(reached, goal) < 0.01, "{reached:?}");
    assert_eq!(crowd.agent(id).unwrap().position(), reached);
    // The wall stops repeated pushes against it.
    let mut reached = reached;
    for _ in 0..60 {
        reached = crowd
            .displace_agent(id, [reached[0] + 0.1, 0.0, 6.0])
            .unwrap();
    }
    assert!(reached[0] > 4.3, "{reached:?}");
    assert!(reached[0] < 4.8, "{reached:?}");
    assert!(on_mesh(crowd.query(), reached));
    assert_eq!(crowd.agent(id).unwrap().state(), MoveState::Moving);
    for _ in 0..600 {
        crowd.update(DT).unwrap();
    }
    let end = crowd.agent(id).unwrap().position();
    assert!(dist2d(end, [10.0, 0.0, 2.0]) < 0.2, "{end:?}");
    assert_eq!(
        crowd.displace_agent(id, [f32::NAN; 3]),
        Err(CrowdError::OffMesh)
    );
    assert_eq!(crowd.displace_agent(7, goal), Err(CrowdError::UnknownAgent));
}
