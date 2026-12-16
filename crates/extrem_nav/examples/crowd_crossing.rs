//! Two groups of eight characters cross a square in opposite directions,
//! around a fountain, and report when they arrive and how close any two of
//! them came.
//!
//! `cargo run -p extrem_nav --example crowd_crossing`

use extrem_nav::{AgentParams, Crowd, NavMeshConfig, NavMeshQuery, TriangleMesh, build_nav_mesh};

fn main() {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut quad = |corners: [[f32; 3]; 4]| {
        let base = vertices.len() as u32;
        vertices.extend(corners);
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    quad([
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 24.0],
        [24.0, 0.0, 24.0],
        [24.0, 0.0, 0.0],
    ]);
    // Fountain basin, 4 m wide and 0.8 m high.
    let (a, b, h) = (10.0, 14.0, 0.8);
    quad([[a, h, a], [a, h, b], [b, h, b], [b, h, a]]);
    quad([[a, 0.0, a], [a, 0.0, b], [a, h, b], [a, h, a]]);
    quad([[b, 0.0, a], [b, h, a], [b, h, b], [b, 0.0, b]]);
    quad([[a, 0.0, a], [a, h, a], [b, h, a], [b, 0.0, a]]);
    quad([[a, 0.0, b], [b, 0.0, b], [b, h, b], [a, h, b]]);

    let config = NavMeshConfig {
        agent_radius: 0.4,
        ..NavMeshConfig::default()
    };
    let nav = build_nav_mesh(&TriangleMesh::new(&vertices, &indices), &config)
        .expect("square navigation mesh");
    let mut crowd = Crowd::new(NavMeshQuery::new(&nav, 4096), 16);
    let params = AgentParams {
        radius: 0.4,
        max_speed: 1.6,
        collision_query_range: 4.0,
        ..AgentParams::default()
    };
    let mut agents = Vec::new();
    for i in 0..8 {
        let z = 8.0 + i as f32;
        let west = crowd
            .add_agent([2.0, 0.0, z], params.clone())
            .expect("on mesh");
        let east = crowd
            .add_agent([22.0, 0.0, z], params.clone())
            .expect("on mesh");
        crowd
            .request_move_target(west, [22.0, 0.0, z])
            .expect("target");
        crowd
            .request_move_target(east, [2.0, 0.0, z])
            .expect("target");
        agents.push((west, [22.0, 0.0, z]));
        agents.push((east, [2.0, 0.0, z]));
    }

    let dt = 1.0 / 30.0;
    let mut arrived = vec![None; agents.len()];
    let mut closest = f32::MAX;
    for tick in 0..30 * 60 {
        crowd.update(dt).expect("valid step");
        let positions: Vec<[f32; 3]> = agents
            .iter()
            .map(|(id, _)| crowd.agent(*id).expect("agent").position())
            .collect();
        for (k, p) in positions.iter().enumerate() {
            for q in &positions[k + 1..] {
                closest = closest.min(((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt());
            }
            let goal = agents[k].1;
            if arrived[k].is_none()
                && ((p[0] - goal[0]).powi(2) + (p[2] - goal[2]).powi(2)).sqrt() < 0.5
            {
                arrived[k] = Some(tick as f32 * dt);
            }
        }
        if arrived.iter().all(Option::is_some) {
            break;
        }
    }
    let done: Vec<f32> = arrived.iter().flatten().copied().collect();
    println!(
        "{} of {} agents arrived, last after {:.1} s; closest approach {:.2} m (two radii: 0.80 m)",
        done.len(),
        agents.len(),
        done.iter().copied().fold(0.0, f32::max),
        closest
    );
}
