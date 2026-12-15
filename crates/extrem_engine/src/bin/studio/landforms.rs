//! Deterministic solid terrain and visual water for Studio project templates.

use super::terrain::SIDE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Montagne,
    Riviere,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    /// Top of the solid bed, in metres relative to the walking path.
    pub top: f32,
    /// Optional visual water surface, not a solid collider or fluid simulation.
    pub water: Option<f32>,
}

fn variant(seed: u16, salt: u32) -> u32 {
    // Small integer parameter spread. This only selects shapes and offsets;
    // it is not intended as a random or cryptographic primitive.
    let key = (u64::from(seed) * 2_913 + u64::from(salt)) % 65_521;
    let fold = (key * key + (key / 19) * (u64::from(salt % 251) + 3)) % 65_521;
    ((key << 16) | fold) as u32
}

fn mountain(seed: u16, marked: bool, col: usize, row: usize) -> f32 {
    let centre = SIDE / 2;
    let left = col < centre;
    let key = variant(seed, if left { 0x3e91 } else { 0xe7b3 });
    let peak_col = if left {
        1 + key as usize % 2
    } else {
        SIDE - 2 - key as usize % 2
    };
    let peak_row = 2 + (key >> 8) as usize % 5;
    let dx = col.abs_diff(peak_col);
    let dz = row.abs_diff(peak_row);
    // Quadratic falloff gives continuous shelves around each summit. A separate
    // shoulder limits the east/west rise near the protected walking corridor.
    let cap: usize = if marked { 44 } else { 32 };
    let radial = cap.saturating_sub(3 * dx * dx + 2 * dz * dz);
    let shoulder = col.abs_diff(centre) * if marked { 23 } else { 17 };
    radial.min(shoulder) as f32 * 0.25
}

fn river_column(seed: u16, marked: bool, row: usize) -> usize {
    let key = variant(seed, if marked { 0x9c5e } else { 0xed27 });
    let phase = key as usize % 12;
    let step = (phase
        + if key & 0x100 == 0 {
            row
        } else {
            SIDE - 1 - row
        })
        % 12;
    // The triangular wave changes by at most one column each row and runs on
    // a separate bank from the dry route. Neither relief can flood the route.
    ((6 - step.abs_diff(6)) / 2).min(SIDE / 2 - 1)
}

pub(super) fn cell(kind: Kind, seed: u16, marked: bool, col: usize, row: usize) -> Cell {
    debug_assert!(col < SIDE && row < SIDE);
    if col == SIDE / 2 {
        return Cell {
            top: 0.,
            water: None,
        };
    }
    match kind {
        Kind::Montagne => Cell {
            top: mountain(seed, marked, col, row),
            water: None,
        },
        Kind::Riviere => {
            let channel = river_column(seed, marked, row);
            let previous = river_column(seed, marked, row.saturating_sub(1));
            if col == channel || col == previous {
                return Cell {
                    top: -0.75,
                    water: Some(-0.25),
                };
            }
            let distance = col.abs_diff(channel).min(col.abs_diff(previous));
            let steps = distance.min(4) * if marked { 2 } else { 1 };
            Cell {
                top: steps as f32 * 0.25,
                water: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, VecDeque};

    #[test]
    fn all_seeds_and_reliefs_keep_dry_walkway_and_shaped_mountains() {
        let mut peaks = BTreeSet::new();
        for seed in 0..=9999 {
            for marked in [false, true] {
                for kind in [Kind::Montagne, Kind::Riviere] {
                    let mut high = 0_f32;
                    let mut high_at = (0, 0);
                    for row in 0..SIDE {
                        for col in 0..SIDE {
                            let a = cell(kind, seed, marked, col, row);
                            assert_eq!(a, cell(kind, seed, marked, col, row));
                            assert!((-0.75..=11.).contains(&a.top));
                            if col == SIDE / 2 {
                                assert_eq!(
                                    a,
                                    Cell {
                                        top: 0.,
                                        water: None
                                    }
                                );
                            }
                            if kind == Kind::Montagne {
                                assert_eq!(a.water, None);
                                if a.top > high {
                                    high = a.top;
                                    high_at = (col, row);
                                }
                            }
                        }
                    }
                    if kind == Kind::Montagne {
                        assert!(high >= if marked { 10. } else { 7. });
                        peaks.insert(high_at);
                    }
                }
            }
        }
        assert!(peaks.len() >= 10);
    }

    #[test]
    fn all_seeded_channels_are_four_connected_and_have_distinct_water_surfaces() {
        let mut layouts = BTreeSet::new();
        for seed in 0..=9999 {
            for marked in [false, true] {
                let mut wet = [[false; SIDE]; SIDE];
                let mut wet_count = 0;
                for (row, cells) in wet.iter_mut().enumerate() {
                    for (col, flag) in cells.iter_mut().enumerate() {
                        let c = cell(Kind::Riviere, seed, marked, col, row);
                        if let Some(level) = c.water {
                            assert!(col < SIDE / 2);
                            assert_eq!((c.top, level), (-0.75, -0.25));
                            *flag = true;
                            wet_count += 1;
                        } else {
                            assert!(c.top >= 0.);
                        }
                    }
                }
                assert!((SIDE..=2 * SIDE - 1).contains(&wet_count));
                assert!(wet.iter().all(|row| row.iter().any(|v| *v)));
                let mut seen = [[false; SIDE]; SIDE];
                let first = wet[0].iter().position(|v| *v).unwrap();
                let mut todo = VecDeque::from([(0_usize, first)]);
                seen[0][first] = true;
                let mut reached = 0;
                while let Some((r, c)) = todo.pop_front() {
                    reached += 1;
                    for (rr, cc) in [
                        (r.wrapping_sub(1), c),
                        (r + 1, c),
                        (r, c.wrapping_sub(1)),
                        (r, c + 1),
                    ] {
                        if rr < SIDE && cc < SIDE && wet[rr][cc] && !seen[rr][cc] {
                            seen[rr][cc] = true;
                            todo.push_back((rr, cc));
                        }
                    }
                }
                assert_eq!(reached, wet_count);
                layouts.insert(wet);
            }
        }
        assert!(layouts.len() >= 12);
    }
}
