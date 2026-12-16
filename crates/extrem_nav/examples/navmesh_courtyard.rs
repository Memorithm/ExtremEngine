//! Builds the navigation mesh of a small courtyard and prints what each
//! stage kept: a floor, a stair to a terrace, a footbridge over a passage,
//! a ramp too steep to climb and a few crates. It then plans a walk from
//! the gate to the terrace.
//!
//! `cargo run -p extrem_nav --example navmesh_courtyard`

use extrem_nav::{
    NavMeshConfig, NavMeshQuery, Partition, QueryFilter, TriangleMesh, build_nav_mesh,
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

fn courtyard() -> Level {
    let mut level = Level::default();
    level.quad([
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 30.0],
        [30.0, 0.0, 30.0],
        [30.0, 0.0, 0.0],
    ]);
    // Terrace reached by ten 0.2 m steps.
    level.cuboid([20.0, 0.0, 2.0], [28.0, 2.0, 12.0]);
    for step in 0..10 {
        let x = 16.0 + step as f32 * 0.4;
        level.cuboid([x, 0.0, 4.0], [x + 0.4, 0.2 * (step + 1) as f32, 7.0]);
    }
    // Footbridge 2.6 m above a passage between two walls.
    level.cuboid([4.0, 0.0, 14.0], [5.0, 3.0, 24.0]);
    level.cuboid([9.0, 0.0, 14.0], [10.0, 3.0, 24.0]);
    level.cuboid([4.0, 2.6, 18.0], [10.0, 2.8, 20.0]);
    // A 50° ramp nobody can climb.
    level.quad([
        [14.0, 0.0, 20.0],
        [14.0, 0.0, 24.0],
        [17.0, 3.6, 24.0],
        [17.0, 3.6, 20.0],
    ]);
    for (x, z) in [(3.0, 3.0), (12.0, 9.0), (22.0, 22.0), (25.0, 16.0)] {
        level.cuboid([x, 0.0, z], [x + 1.2, 1.0, z + 1.2]);
    }
    level
}

fn main() {
    let level = courtyard();
    println!("{} triangles", level.indices.len() / 3);
    for partition in [Partition::Watershed, Partition::Monotone, Partition::Layers] {
        let config = NavMeshConfig {
            partition,
            ..NavMeshConfig::default()
        };
        let nav = build_nav_mesh(&TriangleMesh::new(&level.vertices, &level.indices), &config)
            .expect("courtyard navigation mesh");
        let report = nav.report();
        let terrace = nav
            .polygons()
            .iter()
            .filter(|p| {
                p.vertices
                    .iter()
                    .all(|&v| (nav.vertices()[v as usize][1] - 2.0).abs() < 0.3)
            })
            .count();
        println!(
            "{partition:?}: grid {}×{}, {} walkable spans, {} regions, {} holes bridged, \
             {} polygons ({terrace} on the terrace), {} detail triangles, {:.1} m² walkable",
            report.grid_width,
            report.grid_depth,
            report.walkable_spans,
            report.regions,
            report.merged_holes,
            report.polygons,
            report.detail_triangles,
            nav.total_area_xz()
        );
        let query = NavMeshQuery::new(&nav, 4096);
        let filter = QueryFilter::default();
        let extents = [1.0, 2.0, 1.0];
        let (Some((start, a)), Some((end, b))) = (
            query.find_nearest_polygon([2.0, 0.0, 28.0], extents, &filter),
            query.find_nearest_polygon([24.0, 2.0, 7.0], extents, &filter),
        ) else {
            println!("  gate or terrace not on the mesh");
            continue;
        };
        let path = query
            .find_path(start, end, a, b, &filter)
            .expect("valid polygons");
        let corners = query
            .find_straight_path(a, b, &path.polygons)
            .expect("corridor");
        let walk: Vec<String> = corners
            .iter()
            .map(|c| {
                format!(
                    "({:.1}, {:.1}, {:.1})",
                    c.position[0], c.position[1], c.position[2]
                )
            })
            .collect();
        println!(
            "  gate → terrace: {} polygons, complete: {}, corners {}",
            path.polygons.len(),
            path.complete,
            walk.join(" → ")
        );
    }
}
