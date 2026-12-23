use super::*;
use crate::navigation::NavGeometry;
use crate::npc::routine::Order;
use extrem_nav::{NavMesh, NavMeshConfig, WALKABLE_AREA};
use extrem_physics::rigid::WorldSettings;

const DT: f32 = 1. / 60.;
const GOAL: u16 = 1;

fn floor() -> NavMesh {
    let mut geometry = NavGeometry::new();
    geometry.add_triangles(
        &[
            [-12., 0., -12.],
            [-12., 0., 12.],
            [12., 0., 12.],
            [12., 0., -12.],
        ],
        &[[0, 1, 2], [0, 2, 3]],
        WALKABLE_AREA,
    );
    let config = NavMeshConfig {
        cell_size: 0.25,
        agent_radius: 0.3,
        ..NavMeshConfig::default()
    };
    geometry.build(&config, &[]).unwrap()
}

struct Scene<'a> {
    world: RigidWorld,
    movers: NpcMovers<'a, u32>,
    bodies: NpcBodies<u32>,
    order: Order,
}

impl<'a> Scene<'a> {
    /// One character at the origin, going to (8, 0, 0).
    fn new(mesh: &'a NavMesh) -> Self {
        let mut world = RigidWorld::new(WorldSettings::default()).unwrap();
        world
            .add_body(
                BodySettings::fixed(Shape::cuboid(Vec3::new(20., 0.5, 20.)).unwrap())
                    .with_position(Vec3::Y * -0.5),
            )
            .unwrap();
        let mut movers = NpcMovers::new(mesh, 4);
        movers.set_place(GOAL, [8., 0., 0.]);
        movers.add(0, [0.; 3], AgentParams::default()).unwrap();
        let mut bodies = NpcBodies::new(NpcPhysicsSettings::default()).unwrap();
        let fall = Arc::new(RagdollSettings::humanoid(1.8, 70.).unwrap());
        let get_up = Arc::new(GetUp::humanoid(&fall));
        bodies
            .add(&mut world, &movers, 0, 1.8, fall, get_up)
            .unwrap();
        Self {
            world,
            movers,
            bodies,
            order: Order::Approach(GOAL),
        }
    }

    fn block(&mut self, half: Vec3, at: Vec3, mass: f32) -> BodyId {
        self.world
            .add_body(
                BodySettings::dynamic(Shape::cuboid(half).unwrap())
                    .with_position(at)
                    .with_mass(mass),
            )
            .unwrap()
    }

    /// Steps with a standing order; returns who fell or rose.
    fn run(&mut self, steps: usize) -> Vec<NpcPosture> {
        let mut seen = Vec::new();
        for _ in 0..steps {
            if self.movers.agent(0).is_some() {
                self.movers.follow(0, self.order).unwrap();
            }
            self.movers.update(DT).unwrap();
            self.bodies
                .update(&mut self.world, &mut self.movers, DT)
                .unwrap();
            self.world.step(DT).unwrap();
            seen.extend(self.bodies.changes().iter().map(|c| c.1));
        }
        seen
    }

    fn at(&self) -> Vec3 {
        self.bodies.position(0).unwrap()
    }

    fn arrived(&self) -> bool {
        self.movers.arrived(0, GOAL)
    }
}

#[test]
fn an_open_floor_is_crossed_as_before() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    let mut plain = NpcMovers::new(&mesh, 1);
    plain.set_place(GOAL, [8., 0., 0.]);
    plain.add(0u32, [0.; 3], AgentParams::default()).unwrap();
    plain.follow(0, Order::Approach(GOAL)).unwrap();
    for _ in 0..240 {
        plain.update(DT).unwrap();
        assert!(scene.run(1).is_empty());
        let gap = scene.at() - vec(plain.position(0).unwrap());
        assert!(gap.length() < 1e-3, "{gap:?}");
    }
    assert!(scene.arrived());
}

#[test]
fn a_light_crate_is_pushed_along() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    let id = scene.block(Vec3::new(0.4, 0.4, 0.4), Vec3::new(2., 0.4, 0.), 30.);
    let mut overlap = 0.0f32;
    for _ in 0..300 {
        assert!(scene.run(1).is_empty());
        let shape = Shape::capsule(0.5, 0.25).unwrap();
        let at = scene.at() + Vec3::Y * 1.05;
        let touching = scene
            .world
            .collide_shape(&shape, at, Quat::IDENTITY, &|b| b.id() == id)
            .unwrap();
        overlap = touching.iter().map(|c| c.depth).fold(overlap, f32::max);
    }
    let moved = scene.world.body(id).unwrap().position();
    assert!((moved - Vec3::new(2., 0.4, 0.)).length() > 0.5, "{moved:?}");
    assert!(overlap < 0.05, "{overlap}");
    scene.run(300);
    assert!(scene.arrived(), "{:?}", scene.at());
}

#[test]
fn a_heavy_block_is_walked_around() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    let from = Vec3::new(3., 1., 0.);
    let id = scene.block(Vec3::new(0.5, 1., 1.), from, 20_000.);
    let mut widest = 0.0f32;
    for _ in 0..900 {
        assert!(scene.run(1).is_empty());
        widest = widest.max(scene.at().z.abs());
    }
    assert!(scene.arrived(), "{:?}", scene.at());
    assert!(widest > 1.1, "{widest}");
    let moved = scene.world.body(id).unwrap().position() - from;
    assert!(moved.length() < 0.02, "{moved:?}");
}

#[test]
fn a_hard_hit_knocks_down_and_the_character_gets_up_and_resumes() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    let id = scene.block(Vec3::new(0.4, 0.4, 0.4), Vec3::new(0., 1., -2.), 80.);
    scene
        .world
        .set_linear_velocity(id, Vec3::new(0., 1., 7.))
        .unwrap();
    scene.order = Order::Idle;
    let seen = scene.run(60);
    assert_eq!(seen, [NpcPosture::Fell]);
    assert!(scene.bodies.ragdoll(0).is_some());
    assert_eq!(scene.movers.agent(0), None);
    // The hit carries the character along with it.
    assert!(scene.at().z > 0.3, "{:?}", scene.at());
    scene.order = Order::Approach(GOAL);
    let seen = scene.run(900);
    assert_eq!(seen, [NpcPosture::Rose]);
    assert!(scene.arrived(), "{:?}", scene.at());
    // Floor, block and character: nothing of the ragdoll is left.
    assert_eq!(scene.world.bodies().count(), 3);
}

#[test]
fn a_slow_or_light_touch_does_not_knock_down() {
    let mesh = floor();
    for (mass, speed) in [(80., 1.), (1., 9.)] {
        let mut scene = Scene::new(&mesh);
        scene.order = Order::Idle;
        let id = scene.block(Vec3::new(0.2, 0.2, 0.2), Vec3::new(0., 1., -0.7), mass);
        scene
            .world
            .set_linear_velocity(id, Vec3::Z * speed)
            .unwrap();
        assert!(scene.run(240).is_empty());
        // It did reach the character.
        assert!(scene.world.body(id).unwrap().position().z > -0.57);
    }
}

#[test]
fn bodies_come_and_go_with_their_actors() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    let fall = Arc::new(RagdollSettings::humanoid(1.8, 70.).unwrap());
    let get_up = Arc::new(GetUp::humanoid(&fall));
    let (world, movers) = (&mut scene.world, &mut scene.movers);
    let mut add = |actor, height| {
        let (fall, get_up) = (Arc::clone(&fall), Arc::clone(&get_up));
        scene.bodies.add(world, movers, actor, height, fall, get_up)
    };
    assert_eq!(add(0, 1.8), Err(NpcPhysicsError::DuplicateActor));
    assert_eq!(add(9, 1.8), Err(NpcPhysicsError::UnknownActor));
    assert_eq!(add(9, f32::NAN), Err(NpcPhysicsError::Invalid));
    scene
        .bodies
        .knock_down(&mut scene.world, &mut scene.movers, 0, Vec3::X)
        .unwrap();
    assert!(scene.world.bodies().count() > 10);
    scene.bodies.remove(&mut scene.world, 0).unwrap();
    assert_eq!(scene.world.bodies().count(), 1);
    let bad = NpcPhysicsSettings {
        mass: 0.,
        ..NpcPhysicsSettings::default()
    };
    assert!(NpcBodies::<u32>::new(bad).is_err());
}

/// Largest move of a part between two steps, over `steps`.
fn largest_jump(scene: &mut Scene<'_>, steps: usize) -> f32 {
    let mut last: Option<Vec<(Vec3, Quat)>> = None;
    let mut jump = 0.0f32;
    for _ in 0..steps {
        scene.run(1);
        let pose = scene.bodies.pose(&scene.world, 0).unwrap();
        if let (Some(a), Some(b)) = (&last, &pose) {
            for (a, b) in a.iter().zip(b) {
                jump = jump.max((a.0 - b.0).length());
            }
        }
        last = pose;
    }
    jump
}

#[test]
fn getting_up_is_continuous_and_happens_outside_the_crowd() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    scene.order = Order::Idle;
    let push = Vec3::new(0., 0., 3.);
    let (world, movers) = (&mut scene.world, &mut scene.movers);
    scene.bodies.knock_down(world, movers, 0, push).unwrap();
    while !scene.bodies.is_rising(0) {
        assert!(scene.run(1).is_empty());
    }
    assert!(scene.bodies.ragdoll(0).is_none());
    assert_eq!(scene.movers.agent(0), None);
    // Within 5 m/s for every part, including on the first step.
    let jump = largest_jump(&mut scene, 150);
    assert!(jump < 5. * DT, "{jump}");
    let head = scene.bodies.pose(&scene.world, 0).unwrap().unwrap()[2].0;
    assert!(head.y > 1.4, "{head:?}");
    assert_eq!(scene.run(30), [NpcPosture::Rose]);
    assert_eq!(scene.bodies.pose(&scene.world, 0).unwrap(), None);
    assert!(scene.movers.agent(0).is_some());
}

#[test]
fn a_hit_while_getting_up_knocks_down_again_from_that_pose() {
    let mesh = floor();
    let mut scene = Scene::new(&mesh);
    scene.order = Order::Idle;
    let (world, movers) = (&mut scene.world, &mut scene.movers);
    scene.bodies.knock_down(world, movers, 0, Vec3::Z).unwrap();
    while !scene.bodies.is_rising(0) {
        scene.run(1);
    }
    scene.run(90);
    let before = scene.bodies.pose(&scene.world, 0).unwrap().unwrap();
    let (world, movers) = (&mut scene.world, &mut scene.movers);
    scene.bodies.knock_down(world, movers, 0, Vec3::Z).unwrap();
    let after = scene.bodies.pose(&scene.world, 0).unwrap().unwrap();
    for (a, b) in before.iter().zip(&after) {
        assert!((a.0 - b.0).length() < 1e-4);
    }
    assert_eq!(scene.run(900), [NpcPosture::Rose]);
    assert_eq!(scene.world.bodies().count(), 2);
}
