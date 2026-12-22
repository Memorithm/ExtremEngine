use super::*;
use std::collections::BTreeSet;

fn grid() -> IrradianceProbes {
    IrradianceProbes::covering([-2.0, 0.0, -1.0], [2.0, 3.0, 1.0], 0.75).unwrap()
}

#[test]
fn covering_surrounds_the_box() {
    let g = grid();
    for c in 0..3 {
        let end = g.origin[c] + (g.counts[c] - 1) as f32 * g.spacing[c];
        let (min, max) = ([-2.0, 0.0, -1.0][c], [2.0, 3.0, 1.0][c]);
        assert!(g.origin[c] < min && end > max, "axis {c}");
        assert!(min - g.origin[c] <= 0.75 && end - max <= 0.75);
    }
    assert!(IrradianceProbes::covering([0.0; 3], [100.0; 3], 0.5).is_err());
    assert!(IrradianceProbes::covering([0.0; 3], [1.0; 3], f32::NAN).is_err());
    assert!(IrradianceProbes::covering([0.0; 3], [f32::NAN; 3], 1.0).is_err());
}

#[test]
fn invalid_settings_are_rejected() {
    let ok = grid();
    ok.validate().unwrap();
    for bad in [
        IrradianceProbes {
            origin: [f32::INFINITY, 0.0, 0.0],
            ..ok
        },
        IrradianceProbes {
            spacing: [0.0, 1.0, 1.0],
            ..ok
        },
        IrradianceProbes {
            counts: [1, 4, 4],
            ..ok
        },
        IrradianceProbes {
            counts: [u32::MAX, u32::MAX, 2],
            ..ok
        },
        IrradianceProbes {
            probes_per_frame: 0,
            ..ok
        },
        IrradianceProbes {
            probes_per_frame: MAX_PROBES_PER_FRAME + 1,
            ..ok
        },
        IrradianceProbes {
            hysteresis: 1.0,
            ..ok
        },
        IrradianceProbes {
            intensity: f32::NAN,
            ..ok
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
}

#[test]
fn every_probe_is_visited_once_a_pass_and_the_grid_settles() {
    let g = grid();
    let count = g.probe_count() as usize;
    let mut schedule = Schedule::default();
    let pass = |schedule: &mut Schedule, signature| {
        let mut visited = Vec::new();
        loop {
            let batch = schedule.next(&g, signature);
            visited.extend(batch.probes);
            if batch.completes || schedule.settled() {
                return visited;
            }
        }
    };
    for number in 0..=MOVABLE_PASSES {
        let visited = pass(&mut schedule, 7);
        assert_eq!(visited.len(), count);
        assert_eq!(visited.iter().collect::<BTreeSet<_>>().len(), count);
        // A quiet pass counts only once positions are frozen.
        schedule.report(schedule.epoch(), 0.0);
        assert_eq!(schedule.settled(), number == MOVABLE_PASSES);
    }
    assert!(schedule.next(&g, 7).probes.is_empty());
    // Any change of the scene starts over, and voids older measurements.
    let old = schedule.epoch();
    assert!(schedule.next(&g, 8).restarted && !schedule.settled());
    for _ in 0..=MOVABLE_PASSES {
        pass(&mut schedule, 8);
    }
    schedule.report(old, 0.0);
    schedule.report(schedule.epoch(), 2.0 * SETTLED_CHANGE);
    schedule.report(schedule.epoch(), f32::NAN);
    assert!(!schedule.settled());
    schedule.report(schedule.epoch(), SETTLED_CHANGE);
    assert!(schedule.settled());
    schedule.restart();
    assert!(!schedule.settled() && schedule.next(&g, 8).restarted);
    // Light that never quietens stops after a bounded number of passes.
    for _ in 0..MAX_PASSES {
        pass(&mut schedule, 8);
    }
    assert!(schedule.settled());
}

#[test]
fn stride_is_coprime_for_every_size() {
    for count in 1..600u32 {
        let stride = u64::from(spreading_stride(count));
        let seen: BTreeSet<_> = (0..u64::from(count))
            .map(|i| i * stride % u64::from(count))
            .collect();
        assert_eq!(seen.len(), count as usize);
    }
}
