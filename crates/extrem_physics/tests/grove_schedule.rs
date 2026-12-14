#![cfg(all(target_has_atomic = "64", not(target_family = "wasm")))]
use extrem_app::task_graph::{Claims, TaskPlan};
use extrem_ecs::World;
use extrem_math::coordinates::WorldPoint;
use extrem_physics::bark::{Backend, Tissue};
use extrem_physics::grove::Grove;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn parallel_phases_replay_in_slot_order() {
    let mut world = World::new();
    let mut serial: [Grove<2>; 8] = std::array::from_fn(|_| Grove::at(WorldPoint::default()));
    let mut parallel: [Mutex<Grove<2>>; 8] =
        std::array::from_fn(|_| Mutex::new(Grove::at(WorldPoint::default())));
    for (i, (a, b)) in serial.iter_mut().zip(&mut parallel).enumerate() {
        let e = world.spawn_empty();
        for g in [a, b.get_mut().unwrap()] {
            g.insert(
                &world,
                e,
                WorldPoint([i as i64 * 1000, 0, 0]),
                Tissue {
                    moisture: 145,
                    cavity: Some(8),
                },
            )
            .unwrap();
            assert!(g.strike(&world, e, 255 - i as u8));
        }
    }
    // Eight independent cells, followed by their rain phase.
    let mut deps = [0; 16];
    for (i, d) in deps[8..].iter_mut().enumerate() {
        *d = 1 << i;
    }
    let plan = TaskPlan::compile(&deps).unwrap();
    let apply = |id: usize, g: &mut Grove<2>, backend| {
        for _ in 0..60 {
            g.tick(if id < 8 { 0 } else { 255 }, 20, backend);
        }
    };
    plan.serial(|id| apply(id, &mut serial[id % 8], Backend::Portable));
    let calls: [AtomicUsize; 16] = std::array::from_fn(|_| AtomicUsize::new(0));
    for &mask in plan.waves() {
        let queues = Claims::<4>::new(mask).unwrap();
        std::thread::scope(|s| {
            for worker in 0..4 {
                let q = &queues;
                let data = &parallel;
                let counters = &calls;
                s.spawn(move || {
                    while let Some(id) = q.claim(worker) {
                        counters[id].fetch_add(1, Ordering::Relaxed);
                        apply(id, &mut data[id % 8].lock().unwrap(), Backend::Native);
                    }
                });
            }
        });
    }
    assert!(calls.iter().all(|n| n.load(Ordering::Relaxed) == 1));
    for (a, b) in serial.iter().zip(&parallel) {
        let b = b.lock().unwrap();
        let p = WorldPoint::default();
        assert!(a.visible(&world, p).eq(b.visible(&world, p)));
        assert!(a.visible(&world, p).next().unwrap().2.charred[8] > 0);
    }
}
