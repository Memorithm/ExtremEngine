use super::*;
use crate::npc::routine::{Activity, Book, Character};
use crate::npc::{Condition, Facts};
use extrem_math::Vec3;
use extrem_nav::{CornerKind, QueryFilter};
use extrem_terrain::{ControlWord, RegionCoord, TerrainConfig};
use extrem_voxel::TerrainSettings;
use extrem_voxel::generator::FlatGenerator;

fn config() -> NavMeshConfig {
    NavMeshConfig {
        cell_size: 0.25,
        agent_radius: 0.5,
        ..NavMeshConfig::default()
    }
}

fn path_length(mesh: &NavMesh, from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    let query = NavMeshQuery::new(mesh, 8192);
    let filter = QueryFilter::default();
    let extents = [1.0, 4.0, 1.0];
    let (start, start_point) = query.find_nearest_polygon(from, extents, &filter)?;
    let (end, end_point) = query.find_nearest_polygon(to, extents, &filter)?;
    let path = query.find_path(start, end, start_point, end_point, &filter)?;
    if !path.complete {
        return None;
    }
    let corners = query.find_straight_path(start_point, end_point, &path.polygons)?;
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

#[test]
fn height_map_terrain_follows_the_surface_and_respects_navigable_flags() {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    for gx in 0..=64 {
        for gz in 0..=64 {
            let _ = terrain.set_vertex_height(gx, gz, 1.0 + gx as f32 * 0.05 + gz as f32 * 0.02);
        }
    }
    let mut geometry = NavGeometry::new();
    let added = geometry
        .add_terrain(&terrain, &GeometryRequest::whole())
        .unwrap();
    assert_eq!(added, geometry.triangle_count());
    let mesh = geometry.build(&config(), &[]).unwrap();
    let from = [10.0, 0.0, 10.0];
    let to = [50.0, 0.0, 10.0];
    let open = path_length(&mesh, from, to).expect("open slope is crossable");
    assert!(
        (open - 40.0).abs() < 0.5,
        "straight crossing measured {open} m"
    );

    let query = NavMeshQuery::new(&mesh, 1024);
    let filter = QueryFilter::default();
    let (poly, point) = query
        .find_nearest_polygon([37.3, 0.0, 21.6], [1.0, 10.0, 1.0], &filter)
        .unwrap();
    let height = query.polygon_height(poly, point[0], point[2]).unwrap();
    let expected = terrain.height_at(37.3, 21.6).unwrap();
    assert!((height - expected).abs() < 0.3, "{height} vs {expected}");

    // A non-navigable band across the slope, open only beyond z = 48.
    for gx in 30..=33 {
        for gz in 0..=48 {
            terrain
                .set_vertex_control(gx, gz, ControlWord::default().with_navigable(false))
                .unwrap();
        }
    }
    let mut geometry = NavGeometry::new();
    geometry
        .add_terrain(&terrain, &GeometryRequest::whole())
        .unwrap();
    assert!(geometry.areas().contains(&NULL_AREA));
    let mesh = geometry.build(&config(), &[]).unwrap();
    let detour = path_length(&mesh, from, to).expect("gap beyond the band");
    assert!(detour > 80.0, "path went through the band: {detour} m");
}

#[test]
fn voxel_terrain_blocks_become_walkable_ground() {
    let settings = TerrainSettings {
        block_size_po2: 3,
        view_distance: 2,
        vertical_view_distance: 1,
        max_loads_per_update: 1000,
        max_meshes_per_update: 1000,
        worker_threads: 1,
        ..TerrainSettings::default()
    };
    let mut terrain = VoxelTerrain::new(
        settings,
        FlatGenerator {
            height: 3.5,
            voxel_type: 1,
        },
    )
    .unwrap();
    terrain.update(Vec3::ZERO);
    let mut geometry = NavGeometry::new();
    assert!(geometry.add_voxel_terrain(&terrain) > 0);
    let mesh = geometry.build(&config(), &[]).unwrap();
    assert!(
        mesh.total_area_xz() > 100.0,
        "area {}",
        mesh.total_area_xz()
    );
    let query = NavMeshQuery::new(&mesh, 1024);
    let filter = QueryFilter::default();
    let (poly, point) = query
        .find_nearest_polygon([2.0, 3.5, 2.0], [1.0, 2.0, 1.0], &filter)
        .expect("ground under the origin");
    let height = query.polygon_height(poly, point[0], point[2]).unwrap();
    assert!((height - 3.5).abs() < 0.6, "ground at {height}");
    assert!(path_length(&mesh, [-6.0, 3.5, -6.0], [6.0, 3.5, 6.0]).is_some());
}

fn floor() -> NavMesh {
    let mut geometry = NavGeometry::new();
    let corners = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 20.0],
        [20.0, 0.0, 20.0],
        [20.0, 0.0, 0.0],
    ];
    geometry.add_triangles(&corners, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    // Out-of-range triangles are ignored.
    assert_eq!(
        geometry.add_triangles(&corners, &[[0, 1, 9]], WALKABLE_AREA),
        0
    );
    geometry.build(&config(), &[]).unwrap()
}

#[test]
fn a_routine_walks_to_its_activity_and_completes_it() {
    const ARRIVED: u64 = 1;
    let mesh = floor();
    let mut movers = NpcMovers::new(&mesh, 8);
    movers.set_place(7, [15.0, 0.0, 15.0]);
    let book = Book::new(vec![Activity {
        id: 7,
        priority: 0,
        available: Condition::new(0, 0).unwrap(),
        arrived: Condition::new(ARRIVED, 0).unwrap(),
        travel_limit: 900,
        work_ticks: 10,
        relief: [800, 0, 0, 0],
    }])
    .unwrap();
    let mut routine = book
        .spawn(
            Character {
                accrual: [5, 0, 0, 0],
                weight: [1000, 0, 0, 0],
                variety: 0,
            },
            [600, 0, 0, 0],
        )
        .unwrap();
    movers
        .add("baker", [3.0, 0.0, 3.0], AgentParams::default())
        .unwrap();
    assert_eq!(
        movers.add("baker", [3.0, 0.0, 3.0], AgentParams::default()),
        Err(NpcMoveError::DuplicateActor)
    );

    let mut completed_at = None;
    let mut approached = false;
    for tick in 0..900 {
        let arrived = movers.arrived("baker", 7);
        let facts = Facts::from_masks(ARRIVED, if arrived { ARRIVED } else { 0 }).unwrap();
        let turn = routine.advance(facts);
        approached |= turn.order == Order::Approach(7);
        assert_eq!(turn.interrupted, None);
        if turn.completed == Some(7) {
            completed_at = Some(tick);
            break;
        }
        movers.follow("baker", turn.order).unwrap();
        movers.update(1.0 / 30.0).unwrap();
    }
    assert!(approached);
    let tick = completed_at.expect("activity completed");
    // About 17 m of walking plus 10 work steps.
    let walk = 17.0 / AgentParams::default().max_speed * 30.0;
    assert!(
        (tick as f32) > walk && (tick as f32) < walk * 1.5 + 10.0,
        "completed after {tick} steps, straight walk takes {walk}"
    );
    let p = movers.position("baker").unwrap();
    assert!(((p[0] - 15.0).powi(2) + (p[2] - 15.0).powi(2)).sqrt() <= movers.arrival_radius);
}

#[test]
fn mover_errors_are_typed() {
    let mesh = floor();
    let mut movers: NpcMovers<'_, u32> = NpcMovers::new(&mesh, 1);
    assert_eq!(
        movers.follow(1, Order::Idle),
        Err(NpcMoveError::UnknownActor)
    );
    movers
        .add(1, [5.0, 0.0, 5.0], AgentParams::default())
        .unwrap();
    assert_eq!(
        movers.follow(1, Order::Approach(3)),
        Err(NpcMoveError::UnknownPlace(3))
    );
    assert_eq!(
        movers.add(2, [6.0, 0.0, 6.0], AgentParams::default()),
        Err(NpcMoveError::Crowd(CrowdError::TooManyAgents))
    );
    movers.set_place(3, [15.0, 0.0, 15.0]);
    movers.follow(1, Order::Approach(3)).unwrap();
    assert!(!movers.arrived(1, 3));
    movers.remove(1).unwrap();
    assert_eq!(movers.remove(1), Err(NpcMoveError::UnknownActor));
}

#[test]
fn arrival_distinguishes_stacked_floors() {
    let mut geometry = NavGeometry::new();
    for height in [0.0, 4.0] {
        let corners = [
            [0.0, height, 0.0],
            [0.0, height, 20.0],
            [20.0, height, 20.0],
            [20.0, height, 0.0],
        ];
        geometry.add_triangles(&corners, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    }
    let mesh = geometry.build(&config(), &[]).unwrap();
    let mut movers = NpcMovers::new(&mesh, 2);
    movers.set_place(7, [10.0, 4.0, 10.0]);
    movers
        .add("downstairs", [10.0, 0.0, 10.0], AgentParams::default())
        .unwrap();
    movers
        .add("upstairs", [10.0, 4.0, 10.0], AgentParams::default())
        .unwrap();
    assert!(movers.position("downstairs").unwrap()[1] < 1.0);
    assert!(movers.position("upstairs").unwrap()[1] > 3.0);
    assert!(!movers.arrived("downstairs", 7));
    assert!(movers.arrived("upstairs", 7));
}

#[test]
fn repeated_approach_replans_when_the_registered_place_moves() {
    let mesh = floor();
    let mut movers = NpcMovers::new(&mesh, 1);
    let params = AgentParams::default();
    movers.add(1, [10.0, 0.0, 10.0], params).unwrap();
    movers.set_place(7, [17.0, 0.0, 10.0]);
    movers.follow(1, Order::Approach(7)).unwrap();
    for _ in 0..15 {
        movers.update(1.0 / 30.0).unwrap();
    }
    movers.set_place(7, [3.0, 0.0, 10.0]);
    for _ in 0..300 {
        movers.follow(1, Order::Approach(7)).unwrap();
        movers.update(1.0 / 30.0).unwrap();
    }
    assert!(movers.arrived(1, 7), "{:?}", movers.position(1));
}

#[test]
fn characters_cross_links_between_separate_floors() {
    let mut geometry = NavGeometry::new();
    let low = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 8.0],
        [8.0, 0.0, 8.0],
        [8.0, 0.0, 0.0],
    ];
    let high = [
        [12.0, 2.0, 0.0],
        [12.0, 2.0, 8.0],
        [20.0, 2.0, 8.0],
        [20.0, 2.0, 0.0],
    ];
    geometry.add_triangles(&low, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    geometry.add_triangles(&high, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    geometry.add_link(extrem_nav::OffMeshLink {
        start: [7.0, 0.0, 4.0],
        end: [13.0, 2.0, 4.0],
        radius: 1.0,
        bidirectional: true,
        area: WALKABLE_AREA,
        user_id: 0,
    });
    let mesh = geometry.build(&config(), &[]).unwrap();
    assert_eq!(mesh.report().links, 1);
    let mut movers = NpcMovers::new(&mesh, 2);
    movers.set_place(1, [18.0, 2.0, 4.0]);
    movers
        .add(0u8, [2.0, 0.0, 4.0], AgentParams::default())
        .unwrap();
    movers.follow(0, Order::Approach(1)).unwrap();
    for _ in 0..30 * 20 {
        movers.update(1.0 / 30.0).unwrap();
        if movers.arrived(0, 1) {
            break;
        }
    }
    assert!(movers.arrived(0, 1), "stopped at {:?}", movers.position(0));
}

#[test]
fn debug_lines_show_edges_links_paths_and_velocities() {
    let mut geometry = NavGeometry::new();
    let low = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 8.0],
        [8.0, 0.0, 8.0],
        [8.0, 0.0, 0.0],
    ];
    let high = [
        [12.0, 2.0, 0.0],
        [12.0, 2.0, 8.0],
        [20.0, 2.0, 8.0],
        [20.0, 2.0, 0.0],
    ];
    geometry.add_triangles(&low, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    geometry.add_triangles(&high, &[[0, 1, 2], [0, 2, 3]], WALKABLE_AREA);
    geometry.add_link(extrem_nav::OffMeshLink {
        start: [7.0, 0.0, 4.0],
        end: [13.0, 2.0, 4.0],
        radius: 1.0,
        bidirectional: true,
        area: WALKABLE_AREA,
        user_id: 0,
    });
    let mesh = geometry.build(&config(), &[]).unwrap();
    let mut lines = Vec::new();
    mesh_debug_lines(&mesh, 0.05, &mut lines);
    let count = |lines: &[NavDebugLine], kind| lines.iter().filter(|l| l.kind == kind).count();
    let edges: usize = mesh.polygons().iter().map(|p| p.vertices.len()).sum();
    let shared: usize = mesh
        .polygons()
        .iter()
        .map(|p| p.neighbors.iter().flatten().count())
        .sum();
    assert_eq!(count(&lines, NavDebugKind::SharedEdge) * 2, shared);
    assert_eq!(count(&lines, NavDebugKind::BoundaryEdge), edges - shared);
    assert_eq!(count(&lines, NavDebugKind::Link), 8);
    // The arc starts and ends on the link and rises above both ends.
    let arc: Vec<_> = lines
        .iter()
        .filter(|l| l.kind == NavDebugKind::Link)
        .collect();
    let link = mesh.links()[0];
    assert_eq!(arc[0].from, lifted(link.start, 0.05));
    assert_eq!(arc[7].to, lifted(link.end, 0.05));
    assert!(arc[4].from[1] > link.end[1] + 0.05);
    assert!(lines.iter().all(|l| l.from[1] >= -1e-3 && l.to[1] >= -1e-3));

    let mut movers = NpcMovers::new(&mesh, 2);
    movers.set_place(1, [18.0, 2.0, 4.0]);
    movers
        .add(0u8, [2.0, 0.0, 4.0], AgentParams::default())
        .unwrap();
    movers.follow(0, Order::Approach(1)).unwrap();
    for _ in 0..10 {
        movers.update(1.0 / 30.0).unwrap();
    }
    let mut agents = Vec::new();
    crowd_debug_lines(movers.crowd(), 0.05, &mut agents);
    assert!(count(&agents, NavDebugKind::Path) >= 1);
    assert_eq!(count(&agents, NavDebugKind::Velocity), 1);
    let first = agents
        .iter()
        .find(|l| l.kind == NavDebugKind::Path)
        .unwrap();
    assert_eq!(first.from, lifted(movers.position(0).unwrap(), 0.05));
    assert_ne!(NavDebugKind::Link.color(), NavDebugKind::Path.color());
}

fn spawn_box(
    world: &mut World,
    cube: &std::sync::Arc<MeshData>,
    center: Vec3,
    size: Vec3,
) -> Entity {
    let entity = world
        .try_spawn(Transform {
            translation: center,
            scale: size,
            ..Transform::IDENTITY
        })
        .unwrap();
    world
        .insert(
            entity,
            MeshInstance {
                geometry: cube.clone(),
                color: [1.0; 4],
                shininess: 0.0,
            },
        )
        .unwrap();
    entity
}

#[test]
fn scene_meshes_become_walkable_ground_and_walls() {
    let cube = MeshData::unit_cube().unwrap();
    let mut world = World::new();
    spawn_box(
        &mut world,
        &cube,
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
    );
    // A wall across most of the yard, open at the +z end.
    spawn_box(
        &mut world,
        &cube,
        Vec3::new(0.0, 1.0, -2.0),
        Vec3::new(1.0, 2.0, 16.0),
    );
    // Decoration covering the whole yard, left out.
    let canopy = spawn_box(
        &mut world,
        &cube,
        Vec3::new(0.0, 1.2, 0.0),
        Vec3::new(20.0, 0.2, 20.0),
    );
    world.insert(canopy, NavExclude).unwrap();
    // A hidden crate still blocks.
    let hidden = spawn_box(
        &mut world,
        &cube,
        Vec3::new(-6.0, 0.5, 6.0),
        Vec3::new(2.0, 1.0, 2.0),
    );
    world
        .insert(hidden, extrem_scene::Visibility(false))
        .unwrap();
    let trap = spawn_box(
        &mut world,
        &cube,
        Vec3::new(6.0, 0.6, 6.0),
        Vec3::new(2.0, 1.2, 2.0),
    );
    world.insert(trap, NavArea(NULL_AREA)).unwrap();
    // Blocks higher than a step keep their own area: the trap only blocks,
    // the mud carries area 5. Within a step the floor's area wins, as on any
    // ledge.
    let mud = spawn_box(
        &mut world,
        &cube,
        Vec3::new(7.0, 0.6, -7.0),
        Vec3::new(4.0, 1.2, 4.0),
    );
    world.insert(mud, NavArea(5)).unwrap();
    // No transform at all.
    let lost = world.try_spawn(Transform::IDENTITY).unwrap();
    world.remove::<Transform>(lost).unwrap();
    world
        .insert(
            lost,
            MeshInstance {
                geometry: cube.clone(),
                color: [1.0; 4],
                shininess: 0.0,
            },
        )
        .unwrap();

    let mut geometry = NavGeometry::new();
    let stats = geometry.add_scene_meshes(&world);
    assert_eq!(
        stats,
        SceneMeshStats {
            meshes: 5,
            triangles: 60,
            excluded: 1,
            skipped: 1,
        }
    );
    let mesh = geometry.build(&config(), &[]).unwrap();
    let straight = 12.0;
    let around = path_length(&mesh, [-6.0, 0.0, -4.0], [6.0, 0.0, -4.0]).unwrap();
    assert!(around > straight + 8.0, "{around}");
    let query = NavMeshQuery::new(&mesh, 256);
    let filter = QueryFilter::default();
    for blocked in [[-6.0, 1.0, 6.0], [6.0, 1.2, 6.0]] {
        let found = query.find_nearest_polygon(blocked, [0.4, 2.0, 0.4], &filter);
        assert!(found.is_none(), "{blocked:?} -> {found:?}");
    }
    let (mud_poly, _) = query
        .find_nearest_polygon([7.0, 1.2, -7.0], [0.2, 0.3, 0.2], &filter)
        .unwrap();
    assert_eq!(mesh.polygons()[mud_poly as usize].area, 5);
}

#[test]
fn mirrored_scene_meshes_keep_their_floor() {
    let cube = MeshData::unit_cube().unwrap();
    let mut geometry = NavGeometry::new();
    let mirrored = Transform {
        translation: Vec3::new(0.0, -0.25, 0.0),
        scale: Vec3::new(-10.0, 0.5, 10.0),
        ..Transform::IDENTITY
    };
    assert_eq!(geometry.add_mesh(&cube, &mirrored, WALKABLE_AREA), 12);
    let broken = Transform {
        translation: Vec3::new(f32::NAN, 0.0, 0.0),
        ..Transform::IDENTITY
    };
    assert_eq!(geometry.add_mesh(&cube, &broken, WALKABLE_AREA), 0);
    let mesh = geometry.build(&config(), &[]).unwrap();
    let length = path_length(&mesh, [-3.0, 0.0, -3.0], [3.0, 0.0, 3.0]).unwrap();
    assert!((length - 72f32.sqrt()).abs() < 0.1, "{length}");
}
