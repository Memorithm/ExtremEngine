use extrem_nav::{
    AreaVolume, NULL_AREA, NavMesh, NavMeshConfig, NavMeshError, Partition, TriangleMesh,
    WALKABLE_AREA, build_nav_mesh,
};

/// Level geometry assembled from upward quads and boxes.
#[derive(Default)]
struct Level {
    vertices: Vec<[f32; 3]>,
    indices: Vec<u32>,
    areas: Vec<u8>,
}

impl Level {
    /// Quad from corners given counter-clockwise seen from above.
    fn quad(&mut self, corners: [[f32; 3]; 4], area: u8) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(corners);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        self.areas.extend([area, area]);
    }

    /// Horizontal floor facing up.
    fn floor(&mut self, x0: f32, z0: f32, x1: f32, z1: f32, y: f32) {
        self.quad(
            [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]],
            WALKABLE_AREA,
        );
    }

    /// Closed axis-aligned box.
    fn cuboid(&mut self, min: [f32; 3], max: [f32; 3]) {
        let [x0, y0, z0] = min;
        let [x1, y1, z1] = max;
        let a = WALKABLE_AREA;
        self.quad([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], a);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], a);
        self.quad([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]], a);
        self.quad([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]], a);
        self.quad([[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]], a);
        self.quad([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], a);
    }

    fn mesh(&self) -> TriangleMesh<'_> {
        TriangleMesh {
            vertices: &self.vertices,
            indices: &self.indices,
            areas: Some(&self.areas),
            volumes: &[],
        }
    }
}

fn base_config(partition: Partition) -> NavMeshConfig {
    NavMeshConfig {
        partition,
        merge_region_area: 400,
        median_area_filter: false,
        cell_size: 0.25,
        cell_height: 0.1,
        agent_height: 1.8,
        agent_radius: 0.5,
        agent_max_climb: 0.4,
        agent_max_slope_degrees: 45.0,
        min_region_area: 8,
        max_edge_length: 6.0,
        max_simplification_error: 1.3,
        max_verts_per_polygon: 6,
    }
}

/// Every polygon is convex, non-degenerate and wound like its neighbours;
/// adjacency is symmetric across identical shared edges.
fn assert_well_formed(nav: &NavMesh) {
    let report = nav.report();
    assert_eq!(report.skipped_contours, 0, "{report:?}");
    assert_eq!(report.triangulation_failures, 0, "{report:?}");
    let mut winding = 0.0f32;
    for (p, poly) in nav.polygons().iter().enumerate() {
        let n = poly.vertices.len();
        assert!((3..=6).contains(&n));
        assert_eq!(poly.neighbors.len(), n);
        assert!(nav.polygon_area_xz(p) > 0.0);
        for i in 0..n {
            let a = nav.vertices()[poly.vertices[i] as usize];
            let b = nav.vertices()[poly.vertices[(i + 1) % n] as usize];
            let c = nav.vertices()[poly.vertices[(i + 2) % n] as usize];
            let cross = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
            if winding == 0.0 && cross != 0.0 {
                winding = cross.signum();
            }
            assert!(cross * winding >= 0.0, "polygon {p} is not convex");
            if let Some(q) = poly.neighbors[i] {
                let other = &nav.polygons()[q as usize];
                let m = other.vertices.len();
                let back = (0..m).find(|&j| other.neighbors[j] == Some(p as u32));
                let j = back.expect("symmetric adjacency");
                let shared = [other.vertices[j], other.vertices[(j + 1) % m]];
                assert!(
                    shared == [poly.vertices[(i + 1) % n], poly.vertices[i]]
                        || shared == [poly.vertices[i], poly.vertices[(i + 1) % n]]
                );
            }
        }
    }
}

/// Number of polygon groups connected through adjacency.
fn components(nav: &NavMesh) -> usize {
    let n = nav.polygons().len();
    let mut seen = vec![false; n];
    let mut count = 0;
    for start in 0..n {
        if seen[start] {
            continue;
        }
        count += 1;
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(p) = stack.pop() {
            for q in nav.polygons()[p].neighbors.iter().flatten() {
                let q = *q as usize;
                if !seen[q] {
                    seen[q] = true;
                    stack.push(q);
                }
            }
        }
    }
    count
}

fn contains_xz(nav: &NavMesh, x: f32, z: f32) -> bool {
    nav.polygons().iter().any(|poly| {
        let n = poly.vertices.len();
        let mut sign = 0.0f32;
        (0..n).all(|i| {
            let a = nav.vertices()[poly.vertices[i] as usize];
            let b = nav.vertices()[poly.vertices[(i + 1) % n] as usize];
            let cross = (b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2]);
            if cross == 0.0 {
                return true;
            }
            if sign == 0.0 {
                sign = cross.signum();
            }
            cross.signum() == sign
        })
    })
}

fn centroid(nav: &NavMesh, poly: &extrem_nav::NavPolygon) -> [f32; 3] {
    let mut c = [0.0; 3];
    for &v in &poly.vertices {
        for (sum, coord) in c.iter_mut().zip(nav.vertices()[v as usize]) {
            *sum += coord;
        }
    }
    c.map(|x| x / poly.vertices.len() as f32)
}

macro_rules! scenarios {
    ($name:ident, $partition:expr) => {
        mod $name {
            use super::*;

            fn config() -> NavMeshConfig {
                base_config($partition)
            }

            fn build(level: &Level) -> NavMesh {
                build_nav_mesh(&level.mesh(), &config()).expect("navigation mesh")
            }

            include!("scenarios/common.rs");
        }
    };
}

scenarios!(watershed, Partition::Watershed);
scenarios!(monotone, Partition::Monotone);
scenarios!(layers, Partition::Layers);

fn area_at(nav: &NavMesh, x: f32, z: f32) -> Option<u8> {
    nav.polygons()
        .iter()
        .find(|poly| {
            let n = poly.vertices.len();
            let mut sign = 0.0f32;
            (0..n).all(|i| {
                let a = nav.vertices()[poly.vertices[i] as usize];
                let b = nav.vertices()[poly.vertices[(i + 1) % n] as usize];
                let cross = (b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2]);
                if cross == 0.0 {
                    return true;
                }
                if sign == 0.0 {
                    sign = cross.signum();
                }
                cross.signum() == sign
            })
        })
        .map(|p| p.area)
}

fn plaza() -> Level {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 16.0, 16.0, 0.0);
    level
}

#[test]
fn layers_bridge_the_hole_around_a_pillar() {
    let mut level = plaza();
    level.cuboid([7.0, 0.0, 7.0], [9.0, 3.0, 9.0]);
    let cfg = NavMeshConfig {
        min_region_area: 16,
        ..base_config(Partition::Layers)
    };
    let nav = build_nav_mesh(&level.mesh(), &cfg).unwrap();
    let report = nav.report();
    assert_eq!(report.regions, 1, "{report:?}");
    assert!(report.merged_holes >= 1, "{report:?}");
    assert_eq!(report.skipped_contours, 0);
    assert!(area_at(&nav, 8.0, 8.0).is_none());
    assert!(area_at(&nav, 3.0, 8.0).is_some());
    assert!(area_at(&nav, 12.0, 8.0).is_some());
}

#[test]
fn watershed_keeps_fewer_regions_than_the_raw_sweep() {
    let mut level = plaza();
    level.cuboid([4.0, 0.0, 4.0], [6.0, 3.0, 12.0]);
    level.cuboid([10.0, 0.0, 2.0], [12.0, 3.0, 6.0]);
    let raw = |partition| NavMeshConfig {
        merge_region_area: 0,
        ..base_config(partition)
    };
    let watershed = build_nav_mesh(&level.mesh(), &raw(Partition::Watershed)).unwrap();
    let monotone = build_nav_mesh(&level.mesh(), &raw(Partition::Monotone)).unwrap();
    assert!(
        watershed.report().regions < monotone.report().regions,
        "{:?} vs {:?}",
        watershed.report(),
        monotone.report()
    );
}

#[test]
fn volumes_relabel_the_floor_in_order() {
    let level = plaza();
    let volumes = [
        AreaVolume::Prism {
            points: vec![[2.0, 2.0], [2.0, 8.0], [8.0, 8.0], [8.0, 2.0]],
            min_y: -1.0,
            max_y: 1.0,
            area: 7,
        },
        AreaVolume::Cylinder {
            base: [12.0, -0.5, 12.0],
            radius: 2.5,
            height: 1.0,
            area: 9,
        },
        AreaVolume::Box {
            min: [10.0, -1.0, 2.0],
            max: [14.0, 1.0, 6.0],
            area: NULL_AREA,
        },
        // Too high above the floor: no effect.
        AreaVolume::Box {
            min: [2.0, 3.0, 10.0],
            max: [6.0, 4.0, 14.0],
            area: 11,
        },
    ];
    let mut mesh = level.mesh();
    mesh.volumes = &volumes;
    for partition in [Partition::Watershed, Partition::Monotone, Partition::Layers] {
        let nav = build_nav_mesh(&mesh, &base_config(partition)).unwrap();
        assert_well_formed(&nav);
        assert_eq!(area_at(&nav, 5.0, 5.0), Some(7), "{partition:?}");
        assert_eq!(area_at(&nav, 12.0, 12.0), Some(9), "{partition:?}");
        assert_eq!(area_at(&nav, 12.0, 4.0), None, "{partition:?}");
        assert_eq!(
            area_at(&nav, 4.0, 12.0),
            Some(WALKABLE_AREA),
            "{partition:?}"
        );
    }
}

#[test]
fn median_filter_removes_isolated_area_speckles() {
    let mut level = Level::default();
    level.floor(0.0, 0.0, 16.0, 16.0, 0.0);
    // Coplanar spans keep the highest area id. A 2 × 2 cell patch of another area in the middle of the plaza.
    level.quad(
        [
            [8.05, 0.0, 8.05],
            [8.05, 0.0, 8.45],
            [8.45, 0.0, 8.45],
            [8.45, 0.0, 8.05],
        ],
        100,
    );
    let speckle_kept = |median| {
        let cfg = NavMeshConfig {
            median_area_filter: median,
            min_region_area: 0,
            ..base_config(Partition::Watershed)
        };
        let nav = build_nav_mesh(&level.mesh(), &cfg).unwrap();
        nav.polygons().iter().any(|p| p.area == 100)
    };
    assert!(speckle_kept(false));
    assert!(!speckle_kept(true));
}

#[test]
fn degenerate_volumes_are_rejected() {
    let level = plaza();
    for volume in [
        AreaVolume::Prism {
            points: vec![[0.0, 0.0], [1.0, 1.0]],
            min_y: 0.0,
            max_y: 1.0,
            area: 3,
        },
        AreaVolume::Box {
            min: [0.0, 1.0, 0.0],
            max: [1.0, 0.0, 1.0],
            area: 3,
        },
        AreaVolume::Cylinder {
            base: [0.0, f32::NAN, 0.0],
            radius: 1.0,
            height: 1.0,
            area: 3,
        },
    ] {
        let volumes = [volume];
        let mut mesh = level.mesh();
        mesh.volumes = &volumes;
        assert_eq!(
            build_nav_mesh(&mesh, &base_config(Partition::Watershed)),
            Err(NavMeshError::InvalidVolume)
        );
    }
}
