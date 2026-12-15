//! Partition of the walkable floor into regions without holes.
//!
//! The sweep runs along +X inside each row and along +Z between rows. A run
//! of connected spans in a row joins the region above it only when it is the
//! sole run touching that region, so every region keeps a single interval per
//! row and has one outline.

use std::collections::BTreeSet;

use crate::compact::CompactHeightfield;
use crate::{NULL_AREA, NavMeshError};

const NULL_NEIGHBOR: u16 = u16::MAX;

#[derive(Clone, Copy, Default)]
struct Sweep {
    id: u16,
    /// Spans of this run connected to `neighbor` in the previous row.
    samples: u32,
    neighbor: u16,
}

/// Assigns region ids to every walkable span and returns the region count.
pub(crate) fn build_regions(
    chf: &mut CompactHeightfield,
    min_region_area: u32,
) -> Result<u16, NavMeshError> {
    let mut regions = vec![0u16; chf.spans.len()];
    let mut next_id: u32 = 1;
    let mut sweeps: Vec<Sweep> = Vec::new();
    let mut previous_count: Vec<u32> = Vec::new();

    for z in 0..chf.depth {
        previous_count.clear();
        previous_count.resize(next_id as usize + 1, 0);
        sweeps.clear();
        sweeps.push(Sweep::default());

        for x in 0..chf.width {
            for i in chf.column(x, z) {
                if chf.areas[i] == NULL_AREA {
                    continue;
                }
                let mut run = 0usize;
                let same_area = |&(_, _, ai): &(usize, usize, usize)| chf.areas[ai] == chf.areas[i];
                if let Some((_, _, ai)) = chf.neighbor(x, z, i, 0).filter(same_area) {
                    run = usize::from(regions[ai]);
                }
                if run == 0 {
                    run = sweeps.len();
                    if run >= usize::from(NULL_NEIGHBOR) {
                        return Err(NavMeshError::TooManyRegions);
                    }
                    sweeps.push(Sweep::default());
                }
                let below = chf
                    .neighbor(x, z, i, 3)
                    .filter(same_area)
                    .filter(|&(_, _, ai)| regions[ai] != 0);
                if let Some((_, _, ai)) = below {
                    let nr = regions[ai];
                    let sweep = &mut sweeps[run];
                    if sweep.neighbor == 0 || sweep.neighbor == nr {
                        sweep.neighbor = nr;
                        sweep.samples += 1;
                        previous_count[usize::from(nr)] += 1;
                    } else {
                        sweep.neighbor = NULL_NEIGHBOR;
                    }
                }
                // Row-local run ids until the row is complete.
                regions[i] = run as u16;
            }
        }

        for sweep in sweeps.iter_mut().skip(1) {
            let nr = sweep.neighbor;
            sweep.id = if nr != NULL_NEIGHBOR
                && nr != 0
                && previous_count[usize::from(nr)] == sweep.samples
            {
                nr
            } else {
                if next_id >= u32::from(NULL_NEIGHBOR) {
                    return Err(NavMeshError::TooManyRegions);
                }
                next_id += 1;
                (next_id - 1) as u16
            };
        }
        for x in 0..chf.width {
            for i in chf.column(x, z) {
                let run = usize::from(regions[i]);
                if run > 0 && run < sweeps.len() {
                    regions[i] = sweeps[run].id;
                }
            }
        }
    }

    remove_small_islands(chf, &mut regions, next_id as usize, min_region_area);
    let count = compact_ids(&mut regions, next_id as usize);
    for (span, region) in chf.spans.iter_mut().zip(regions) {
        span.reg = region;
    }
    Ok(count)
}

/// Removes groups of connected regions smaller than `min_area` spans.
fn remove_small_islands(
    chf: &CompactHeightfield,
    regions: &mut [u16],
    region_count: usize,
    min_area: u32,
) {
    let mut size = vec![0u32; region_count];
    let mut links: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); region_count];
    for z in 0..chf.depth {
        for x in 0..chf.width {
            for i in chf.column(x, z) {
                let r = regions[i];
                if r == 0 {
                    continue;
                }
                size[usize::from(r)] += 1;
                for dir in 0..4 {
                    if let Some((_, _, ai)) = chf.neighbor(x, z, i, dir) {
                        let nr = regions[ai];
                        if nr != 0 && nr != r {
                            links[usize::from(r)].insert(nr);
                        }
                    }
                }
            }
        }
    }

    let mut visited = vec![false; region_count];
    let mut removed = vec![false; region_count];
    for start in 1..region_count {
        if visited[start] || size[start] == 0 {
            continue;
        }
        let mut stack = vec![start];
        let mut island = Vec::new();
        let mut total = 0u32;
        visited[start] = true;
        while let Some(r) = stack.pop() {
            island.push(r);
            total = total.saturating_add(size[r]);
            for &n in &links[r] {
                let n = usize::from(n);
                if !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
        }
        if total < min_area {
            for r in island {
                removed[r] = true;
            }
        }
    }
    for r in regions.iter_mut() {
        if removed[usize::from(*r)] {
            *r = 0;
        }
    }
}

/// Renumbers surviving regions as 1..=n in sweep order.
fn compact_ids(regions: &mut [u16], region_count: usize) -> u16 {
    let mut remap = vec![0u16; region_count];
    let mut next = 0u16;
    for r in regions.iter_mut() {
        if *r == 0 {
            continue;
        }
        let slot = &mut remap[usize::from(*r)];
        if *slot == 0 {
            next += 1;
            *slot = next;
        }
        *r = *slot;
    }
    next
}
