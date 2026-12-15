//! Vary topology and initial stocks independently of the filmed scenarios.
use extrem_physics::bark::{Axis, Backend, Bond, Case, Site, Solid, Trial};
use extrem_physics::impact::Material;
const SEED: u64 = 0x1512_2026_0083;

#[test]
fn mixed_contacts_preserve_every_state_across_reordering_and_resume() {
    let mut state = SEED;
    // The same seed chooses the local and wide coordinate sets on every target.
    let mut draw = |n: u32| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 32) as u32) % n
    };
    let mut checked = 0;
    for run in 0..256 {
        let case = Case::ALL[run / 64];
        let count = 1 + run % 32;
        let mut nodes = Vec::new();
        let mut bonds = Vec::new();
        let mut initial = 0u64;
        for i in 0..count {
            let id = 65535 - i as u16;
            let (material, c) = [
                (Material::Steel, 1u64),
                (Material::Glass, 2),
                (Material::Masonry, 3),
                (Material::Soil, 4),
            ][draw(4) as usize];
            let mass = 1 + draw(16) as u8;
            let initial_temperature = draw(65536) as u16;
            let axis = [
                Axis::Stem,
                Axis::East,
                Axis::West,
                Axis::Root,
                Axis::Litter,
                Axis::Pocket,
            ][draw(6) as usize];
            let position = if run % 64 < 32 {
                [
                    draw(101) as i16 - 50,
                    1150 + draw(101) as i16,
                    draw(101) as i16 - 50,
                ]
            } else {
                std::array::from_fn(|_| draw(65536) as i16)
            };
            initial += c * u64::from(mass) * u64::from(initial_temperature);
            nodes.push(Solid {
                id,
                material,
                position,
                mass,
                initial_temperature,
            });
            // Two neighbours and one attachment cost at most 3 * 42 per site.
            bonds.push(Bond {
                a: Site::Solid(id),
                b: Site::Wood(axis, i as u8),
                weight: 1 + draw(42) as u8,
            });
            if i > 0 {
                bonds.push(Bond {
                    a: Site::Solid(id + 1),
                    b: Site::Solid(id),
                    weight: 1 + draw(42) as u8,
                });
            }
        }
        let mut a = Trial::coupled(case, &nodes, &bonds).unwrap();
        nodes.reverse();
        bonds.reverse();
        for edge in &mut bonds {
            std::mem::swap(&mut edge.a, &mut edge.b);
        }
        let mut b = Trial::coupled(case, &nodes, &bonds).unwrap();
        assert_eq!(a, b);
        let resume_step = 1 + draw(359);
        for step in 1..=360 {
            let water = a.tree().water();
            let fuel = a.tree().fuel();
            let before = if step == 1 {
                initial
            } else {
                u64::from(a.heat())
            };
            let balance = a.advance_at(step, Backend::Portable).unwrap();
            b.advance_at(step, Backend::Native).unwrap();
            assert_eq!(a, b);
            let stock: u64 = nodes
                .iter()
                .map(|n| u64::from(a.solid(n.id).unwrap().energy))
                .sum();
            assert_eq!(
                before + u64::from(balance.input) + u64::from(balance.reaction),
                stock
                    + u64::from(a.tree().heat())
                    + u64::from(balance.cooling)
                    + u64::from(balance.boundary)
                    + u64::from(balance.clipped)
            );
            assert_eq!(
                water + balance.water_in,
                a.tree().water() + balance.evaporated
            );
            assert_eq!(fuel, a.tree().fuel() + balance.consumed);
            if step == resume_step {
                let mut fresh = Trial::coupled(case, &nodes, &bonds).unwrap();
                fresh
                    .restore(&a.checkpoint().unwrap(), Backend::Native)
                    .unwrap();
                assert_eq!(a, fresh);
                b = fresh;
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 92160);
}
