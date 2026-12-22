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
    let count = g.probe_count();
    let mut schedule = Schedule::default();
    let mut visited = Vec::new();
    while visited.len() < count as usize {
        visited.extend(schedule.next(&g, 7).into_iter().map(|(i, _)| i));
    }
    let unique: BTreeSet<_> = visited[..count as usize].iter().collect();
    assert_eq!(unique.len(), count as usize);
    let mut refreshed = visited.len();
    while !schedule.settled() {
        refreshed += schedule.next(&g, 7).len();
    }
    assert_eq!(refreshed as u32, g.settling_passes() * count);
    assert!(schedule.next(&g, 7).is_empty());
    // Any change of the scene starts over; so does an explicit restart.
    assert!(!schedule.next(&g, 8).is_empty() && !schedule.settled());
    schedule.restart();
    assert!(!schedule.settled());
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
