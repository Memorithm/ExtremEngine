//! Times the rigid world with several thread counts on many separate piles.
//!
//! `cargo run --release -p extrem_physics --example rigid_threads -- [piles]`

use extrem_math::Vec3;
use extrem_physics::rigid::{BodySettings, RigidError, RigidWorld, Shape, WorldSettings};
use std::time::Instant;

const STEPS: usize = 120;

fn build(piles: usize) -> Result<RigidWorld, RigidError> {
    let mut world = RigidWorld::new(WorldSettings::default())?;
    let side = (piles as f32).sqrt().ceil() as usize;
    let half = side as f32 * 1.5 + 5.0;
    world.add_body(
        BodySettings::fixed(Shape::cuboid(Vec3::new(half, 0.5, half))?)
            .with_position(Vec3::new(0.0, -0.5, 0.0)),
    )?;
    for pile in 0..piles {
        let x = (pile % side) as f32 * 3.0 - side as f32 * 1.5;
        let z = (pile / side) as f32 * 3.0 - side as f32 * 1.5;
        for level in 0..8 {
            let mut body = BodySettings::dynamic(Shape::cuboid(Vec3::new(0.4, 0.4, 0.4))?)
                .with_position(Vec3::new(x, 0.45 + level as f32 * 0.85, z));
            body.allow_sleeping = false;
            world.add_body(body)?;
        }
    }
    Ok(world)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let piles = match std::env::args().nth(1) {
        Some(text) => text.parse()?,
        None => 200,
    };
    let mut reference = None;
    for threads in [1, 2, 4, 8] {
        let mut world = build(piles)?;
        world.set_threads(threads);
        let start = Instant::now();
        for _ in 0..STEPS {
            world.step(1.0 / 60.0)?;
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / STEPS as f64;
        let state = world.save_state();
        let same = *reference.get_or_insert_with(|| state.clone()) == state;
        println!(
            "{threads} threads: {ms:.3} ms per step, {} contact points, identical: {same}",
            world.stats().contact_points
        );
    }
    Ok(())
}
