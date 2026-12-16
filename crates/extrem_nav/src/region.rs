//! Partition of the walkable floor into regions that outline into simple
//! polygons.
//!
//! Three partitions are available:
//!
//! - **Watershed** grows regions from the centres of open spaces outwards,
//!   following a distance-to-boundary field. Regions are compact and may
//!   contain holes, which the outline stage bridges.
//! - **Monotone** sweeps rows: a run of spans joins the region in the
//!   previous row only when it is the sole run touching it. Regions keep one
//!   interval per row, so the partition is fast and hole-free, but long and
//!   thin.
//! - **Layers** starts from the monotone sweep and joins neighbouring regions
//!   as long as no two of them stack in the same column, giving few large
//!   regions that never overlap themselves.
//!
//! Watershed and monotone results are then filtered: connected groups
//! smaller than `min_region_area` spans disappear, and regions up to
//! `merge_region_area` spans join their smallest compatible neighbour.

use crate::compact::CompactHeightfield;
use crate::{NULL_AREA, NavMeshError, Partition};

/// Region ids stay below this value.
const MAX_REGION_ID: u32 = crate::compact::FIRST_BORDER_REGION as u32 - 1;
const NULL_NEIGHBOR: u16 = u16::MAX;
/// Expansion rounds per watershed level before seeding new regions.
const EXPAND_ITERATIONS: usize = 8;

/// Assigns region ids to every walkable span and returns the region count.
pub(crate) fn build_regions(
    chf: &mut CompactHeightfield,
    partition: Partition,
    min_region_area: u32,
    merge_region_area: u32,
    keep: Option<&[bool]>,
) -> Result<u16, NavMeshError> {
    let (mut regions, next_id) = match partition {
        Partition::Watershed => watershed(chf)?,
        Partition::Monotone | Partition::Layers => monotone_sweep(chf)?,
    };
    // Regions holding a span flagged by `keep` are never dropped as too
    // small: they continue beyond the area being partitioned.
    let mut kept = vec![false; next_id as usize];
    if let Some(keep) = keep {
        for (&r, &k) in regions.iter().zip(keep) {
            if k && r != 0 {
                kept[usize::from(r)] = true;
            }
        }
    }
    let count = match partition {
        Partition::Layers => merge_layers(chf, &mut regions, next_id, min_region_area, &kept),
        _ => merge_and_filter(
            chf,
            &mut regions,
            next_id,
            min_region_area,
            merge_region_area,
            &kept,
        ),
    };
    for (span, region) in chf.spans.iter_mut().zip(regions) {
        span.reg = region;
    }
    Ok(count)
}

fn allocate(next_id: &mut u32) -> Result<u16, NavMeshError> {
    if *next_id > MAX_REGION_ID {
        return Err(NavMeshError::TooManyRegions);
    }
    *next_id += 1;
    Ok((*next_id - 1) as u16)
}

#[derive(Clone, Copy, Default)]
struct Sweep {
    id: u16,
    /// Spans of this run connected to `neighbor` in the previous row.
    samples: u32,
    neighbor: u16,
}

fn monotone_sweep(chf: &CompactHeightfield) -> Result<(Vec<u16>, u32), NavMeshError> {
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
                let same_area = |&(_, _, ai): &(usize, usize, usize)| chf.areas[ai] == chf.areas[i];
                let mut run = 0usize;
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
                allocate(&mut next_id)?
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
    Ok((regions, next_id))
}

type Entry = (usize, usize, usize);

fn watershed(chf: &CompactHeightfield) -> Result<(Vec<u16>, u32), NavMeshError> {
    let (dist, max_dist) = chf.distance_field();
    let n = chf.spans.len();
    let mut regions = vec![0u16; n];
    let mut region_dist = vec![0u16; n];
    let mut next_id: u32 = 1;

    let mut level = max_dist.saturating_add(1) & !1;
    while level > 0 {
        level = level.saturating_sub(2);
        let mut stack: Vec<Option<Entry>> = Vec::new();
        for z in 0..chf.depth {
            for x in 0..chf.width {
                for i in chf.column(x, z) {
                    if chf.areas[i] != NULL_AREA && regions[i] == 0 && dist[i] >= level {
                        stack.push(Some((x, z, i)));
                    }
                }
            }
        }
        expand_regions(
            chf,
            &mut regions,
            &mut region_dist,
            &mut stack,
            Some(EXPAND_ITERATIONS),
        );
        for &(x, z, i) in stack.iter().flatten() {
            if regions[i] != 0 {
                continue;
            }
            if next_id > MAX_REGION_ID {
                return Err(NavMeshError::TooManyRegions);
            }
            let id = next_id as u16;
            let mut flood = Flood {
                chf,
                dist: &dist,
                regions: &mut regions,
                region_dist: &mut region_dist,
            };
            if flood.run((x, z, i), level, id) {
                allocate(&mut next_id)?;
            }
        }
    }

    // Give every remaining reachable span to the closest region.
    let mut stack = Vec::new();
    for z in 0..chf.depth {
        for x in 0..chf.width {
            for i in chf.column(x, z) {
                if chf.areas[i] != NULL_AREA && regions[i] == 0 {
                    stack.push(Some((x, z, i)));
                }
            }
        }
    }
    expand_regions(chf, &mut regions, &mut region_dist, &mut stack, None);
    Ok((regions, next_id))
}

/// Grows existing regions into the listed spans, one ring per round,
/// choosing the neighbour closest to its region's seed. Stops when a round
/// makes no progress or after `max_rounds`.
fn expand_regions(
    chf: &CompactHeightfield,
    regions: &mut [u16],
    region_dist: &mut [u16],
    stack: &mut [Option<Entry>],
    max_rounds: Option<usize>,
) {
    let mut rounds = 0;
    let mut dirty: Vec<(usize, u16, u16)> = Vec::new();
    loop {
        dirty.clear();
        for slot in stack.iter_mut() {
            let Some((x, z, i)) = *slot else {
                continue;
            };
            if regions[i] != 0 {
                *slot = None;
                continue;
            }
            let area = chf.areas[i];
            let mut best: Option<(u16, u16)> = None;
            for dir in 0..4 {
                let Some((_, _, ai)) = chf.neighbor(x, z, i, dir) else {
                    continue;
                };
                if chf.areas[ai] != area || regions[ai] == 0 {
                    continue;
                }
                let d = region_dist[ai].saturating_add(2);
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((regions[ai], d));
                }
            }
            if let Some((r, d)) = best {
                *slot = None;
                dirty.push((i, r, d));
            }
        }
        if dirty.is_empty() {
            return;
        }
        for &(i, r, d) in &dirty {
            regions[i] = r;
            region_dist[i] = d;
        }
        rounds += 1;
        if max_rounds.is_some_and(|max| rounds >= max) {
            return;
        }
    }
}

struct Flood<'a> {
    chf: &'a CompactHeightfield,
    dist: &'a [u16],
    regions: &'a mut [u16],
    region_dist: &'a mut [u16],
}

impl Flood<'_> {
    /// Region of the span across `dir`, if it has the same area.
    fn other(&self, x: usize, z: usize, i: usize, dir: usize, area: u8) -> Option<Entry> {
        self.chf
            .neighbor(x, z, i, dir)
            .filter(|&(_, _, ai)| self.chf.areas[ai] == area)
    }

    /// Floods a new region from `seed` through spans at least `level - 2`
    /// away from boundaries, stopping where another region is adjacent.
    fn run(&mut self, seed: Entry, level: u16, id: u16) -> bool {
        let area = self.chf.areas[seed.2];
        let low = level.saturating_sub(2);
        self.regions[seed.2] = id;
        self.region_dist[seed.2] = 0;
        let mut stack = vec![seed];
        let mut count = 0;
        while let Some((x, z, i)) = stack.pop() {
            let foreign = |r: u16| r != 0 && r != id;
            let mut touches_other = false;
            for dir in 0..4 {
                if let Some((ax, az, ai)) = self.other(x, z, i, dir, area) {
                    if foreign(self.regions[ai]) {
                        touches_other = true;
                        break;
                    }
                    let diagonal = self.other(ax, az, ai, (dir + 1) & 3, area);
                    if diagonal.is_some_and(|(_, _, ai2)| foreign(self.regions[ai2])) {
                        touches_other = true;
                        break;
                    }
                }
            }
            if touches_other {
                self.regions[i] = 0;
                continue;
            }
            count += 1;
            for dir in 0..4 {
                if let Some((ax, az, ai)) = self.other(x, z, i, dir, area) {
                    if self.dist[ai] >= low && self.regions[ai] == 0 {
                        self.regions[ai] = id;
                        self.region_dist[ai] = 0;
                        stack.push((ax, az, ai));
                    }
                }
            }
        }
        count > 0
    }
}

#[derive(Clone, Default)]
struct RegionInfo {
    span_count: u32,
    id: u16,
    area: u8,
    remap: bool,
    visited: bool,
    /// The region occupies two floors of one column.
    overlap: bool,
    /// Neighbouring regions in order around the outline; 0 is a wall.
    connections: Vec<u16>,
    /// Regions found above or below this one.
    floors: Vec<u16>,
}

fn add_unique(list: &mut Vec<u16>, value: u16) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn neighbor_region(
    chf: &CompactHeightfield,
    regions: &[u16],
    x: usize,
    z: usize,
    i: usize,
    dir: usize,
) -> u16 {
    chf.neighbor(x, z, i, dir)
        .map_or(0, |(_, _, ai)| regions[ai])
}

/// Lists the regions met while walking the outline that starts at the
/// edge `dir` of span `i`.
fn walk_region_outline(
    chf: &CompactHeightfield,
    regions: &[u16],
    (mut x, mut z, mut i): Entry,
    mut dir: usize,
) -> Vec<u16> {
    let start = (i, dir);
    let own = regions[i];
    let mut current = neighbor_region(chf, regions, x, z, i, dir);
    let mut connections = vec![current];
    let limit = chf.spans.len().saturating_mul(8).max(64);
    for _ in 0..limit {
        let r = neighbor_region(chf, regions, x, z, i, dir);
        if r != own {
            if r != current {
                current = r;
                connections.push(r);
            }
            dir = (dir + 1) & 3;
        } else {
            let Some((nx, nz, ni)) = chf.neighbor(x, z, i, dir) else {
                break;
            };
            x = nx;
            z = nz;
            i = ni;
            dir = (dir + 3) & 3;
        }
        if (i, dir) == start {
            break;
        }
    }
    remove_adjacent_duplicates(&mut connections);
    connections
}

fn remove_adjacent_duplicates(list: &mut Vec<u16>) {
    let mut i = 0;
    while i < list.len() && list.len() > 1 {
        let ni = (i + 1) % list.len();
        if list[i] == list[ni] {
            list.remove(i);
        } else {
            i += 1;
        }
    }
}

fn gather_regions(chf: &CompactHeightfield, regions: &[u16], count: usize) -> Vec<RegionInfo> {
    let mut info: Vec<RegionInfo> = (0..count)
        .map(|i| RegionInfo {
            id: i as u16,
            ..RegionInfo::default()
        })
        .collect();
    for z in 0..chf.depth {
        for x in 0..chf.width {
            let column = chf.column(x, z);
            for i in column.clone() {
                let r = usize::from(regions[i]);
                if r == 0 || r >= count {
                    continue;
                }
                let reg = &mut info[r];
                reg.span_count += 1;
                for j in column.clone() {
                    let floor = regions[j];
                    if j == i || floor == 0 || usize::from(floor) >= count {
                        continue;
                    }
                    if usize::from(floor) == r {
                        reg.overlap = true;
                    }
                    add_unique(&mut reg.floors, floor);
                }
                if !reg.connections.is_empty() {
                    continue;
                }
                reg.area = chf.areas[i];
                let edge =
                    (0..4).find(|&dir| neighbor_region(chf, regions, x, z, i, dir) != regions[i]);
                if let Some(dir) = edge {
                    info[r].connections = walk_region_outline(chf, regions, (x, z, i), dir);
                }
            }
        }
    }
    info
}

fn can_merge(a: &RegionInfo, b: &RegionInfo) -> bool {
    if a.area != b.area {
        return false;
    }
    // Touching along two separate stretches would enclose a hole.
    if a.connections.iter().filter(|&&c| c == b.id).count() > 1 {
        return false;
    }
    !a.floors.contains(&b.id)
}

/// Splices `b`'s outline into `a`'s where they touch.
fn merge_into(a: &mut RegionInfo, b: &mut RegionInfo) -> bool {
    let (Some(ia), Some(ib)) = (
        a.connections.iter().position(|&c| c == b.id),
        b.connections.iter().position(|&c| c == a.id),
    ) else {
        return false;
    };
    let (na, nb) = (a.connections.len(), b.connections.len());
    let mut merged = Vec::with_capacity(na + nb);
    merged.extend((0..na - 1).map(|k| a.connections[(ia + 1 + k) % na]));
    merged.extend((0..nb - 1).map(|k| b.connections[(ib + 1 + k) % nb]));
    a.connections = merged;
    remove_adjacent_duplicates(&mut a.connections);
    for &floor in &b.floors {
        add_unique(&mut a.floors, floor);
    }
    a.span_count += b.span_count;
    b.span_count = 0;
    b.connections.clear();
    true
}

fn replace_neighbor(reg: &mut RegionInfo, old: u16, new: u16) {
    let mut changed = false;
    for c in &mut reg.connections {
        if *c == old {
            *c = new;
            changed = true;
        }
    }
    for f in &mut reg.floors {
        if *f == old {
            *f = new;
        }
    }
    if changed {
        remove_adjacent_duplicates(&mut reg.connections);
    }
}

fn merge_and_filter(
    chf: &CompactHeightfield,
    regions: &mut [u16],
    next_id: u32,
    min_area: u32,
    merge_area: u32,
    kept: &[bool],
) -> u16 {
    let count = next_id as usize;
    let mut info = gather_regions(chf, regions, count);

    // Remove connected groups that are too small.
    for start in 1..count {
        if info[start].id == 0 || info[start].span_count == 0 || info[start].visited {
            continue;
        }
        info[start].visited = true;
        let mut stack = vec![start];
        let mut trace = Vec::new();
        let mut total = 0u32;
        while let Some(r) = stack.pop() {
            total = total.saturating_add(info[r].span_count);
            trace.push(r);
            for k in 0..info[r].connections.len() {
                let n = usize::from(info[r].connections[k]);
                if n == 0 || n >= count || info[n].visited || info[n].id == 0 {
                    continue;
                }
                info[n].visited = true;
                stack.push(n);
            }
        }
        if total < min_area && !trace.iter().any(|&r| kept[r]) {
            for r in trace {
                info[r].span_count = 0;
                info[r].id = 0;
            }
        }
    }

    // Merge small regions into their smallest compatible neighbour.
    loop {
        let mut merges = 0;
        for r in 1..count {
            let reg = &info[r];
            if reg.id == 0 || reg.overlap || reg.span_count == 0 {
                continue;
            }
            let touches_wall = reg.connections.contains(&0);
            if reg.span_count > merge_area && touches_wall {
                continue;
            }
            let mut target: Option<(u32, u16)> = None;
            for &c in &reg.connections {
                let other = &info[usize::from(c)];
                if c == 0 || other.id == 0 || other.overlap {
                    continue;
                }
                if target.is_none_or(|(size, _)| other.span_count < size)
                    && can_merge(reg, other)
                    && can_merge(other, reg)
                {
                    target = Some((other.span_count, other.id));
                }
            }
            let Some((_, target_id)) = target else {
                continue;
            };
            let old_id = reg.id;
            let mut source = std::mem::take(&mut info[r]);
            let merged = merge_into(&mut info[usize::from(target_id)], &mut source);
            info[r] = source;
            if merged {
                for other in info.iter_mut() {
                    if other.id == 0 {
                        continue;
                    }
                    if other.id == old_id {
                        other.id = target_id;
                    }
                    replace_neighbor(other, old_id, target_id);
                }
                merges += 1;
            }
        }
        if merges == 0 {
            break;
        }
    }
    compress_ids(&mut info, regions)
}

/// Renumbers surviving regions as 1..=n and rewrites span regions.
fn compress_ids(info: &mut [RegionInfo], regions: &mut [u16]) -> u16 {
    for reg in info.iter_mut() {
        reg.remap = reg.id != 0;
    }
    let mut next = 0u16;
    for i in 0..info.len() {
        if !info[i].remap {
            continue;
        }
        let old = info[i].id;
        next += 1;
        for reg in info[i..].iter_mut() {
            if reg.id == old {
                reg.id = next;
                reg.remap = false;
            }
        }
    }
    for r in regions.iter_mut() {
        if let Some(reg) = info.get(usize::from(*r)) {
            *r = reg.id;
        }
    }
    next
}

/// Joins monotone regions into layers that never stack on one column.
fn merge_layers(
    chf: &CompactHeightfield,
    regions: &mut [u16],
    next_id: u32,
    min_area: u32,
    kept: &[bool],
) -> u16 {
    let count = next_id as usize;
    let mut info: Vec<RegionInfo> = vec![RegionInfo::default(); count];
    let mut column_regions = Vec::new();
    for z in 0..chf.depth {
        for x in 0..chf.width {
            column_regions.clear();
            for i in chf.column(x, z) {
                let r = regions[i];
                if r == 0 || usize::from(r) >= count {
                    continue;
                }
                let reg = &mut info[usize::from(r)];
                reg.span_count += 1;
                reg.area = chf.areas[i];
                column_regions.push(r);
                for dir in 0..4 {
                    let nr = neighbor_region(chf, regions, x, z, i, dir);
                    if nr != 0 && usize::from(nr) < count && nr != r {
                        add_unique(&mut reg.connections, nr);
                    }
                }
            }
            for a in 0..column_regions.len() {
                for b in a + 1..column_regions.len() {
                    let (ra, rb) = (column_regions[a], column_regions[b]);
                    if ra != rb {
                        add_unique(&mut info[usize::from(ra)].floors, rb);
                        add_unique(&mut info[usize::from(rb)].floors, ra);
                    }
                }
            }
        }
    }

    // Layer ids never exceed the monotone ids they group.
    let mut layer_id: u16 = 1;
    for root in 1..count {
        if info[root].id != 0 || info[root].span_count == 0 {
            continue;
        }
        info[root].id = layer_id;
        let mut stack = vec![root];
        while let Some(r) = stack.pop() {
            for k in 0..info[r].connections.len() {
                let n = usize::from(info[r].connections[k]);
                if info[n].id != 0 || info[r].area != info[n].area {
                    continue;
                }
                if info[root].floors.contains(&(n as u16)) {
                    continue;
                }
                stack.push(n);
                info[n].id = layer_id;
                let floors = info[n].floors.clone();
                for floor in floors {
                    add_unique(&mut info[root].floors, floor);
                }
                info[root].span_count += info[n].span_count;
                info[n].span_count = 0;
            }
        }
        layer_id += 1;
    }

    let kept_layers: Vec<u16> = (1..count)
        .filter(|&i| kept[i])
        .map(|i| info[i].id)
        .collect();
    for i in 1..count {
        if info[i].span_count > 0
            && info[i].span_count < min_area
            && !kept_layers.contains(&info[i].id)
        {
            let small = info[i].id;
            for reg in info.iter_mut() {
                if reg.id == small {
                    reg.id = 0;
                }
            }
        }
    }
    compress_ids(&mut info, regions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_splices_outlines_at_the_shared_edge() {
        let mut a = RegionInfo {
            id: 1,
            connections: vec![0, 2, 3],
            span_count: 5,
            ..RegionInfo::default()
        };
        let mut b = RegionInfo {
            id: 2,
            connections: vec![0, 1],
            span_count: 3,
            ..RegionInfo::default()
        };
        assert!(can_merge(&a, &b) && can_merge(&b, &a));
        assert!(merge_into(&mut a, &mut b));
        assert_eq!(a.connections, vec![3, 0]);
        assert_eq!(a.span_count, 8);
        assert_eq!(b.span_count, 0);
    }

    #[test]
    fn regions_touching_twice_do_not_merge() {
        let a = RegionInfo {
            id: 1,
            connections: vec![2, 0, 2, 0],
            ..RegionInfo::default()
        };
        let b = RegionInfo {
            id: 2,
            connections: vec![1],
            ..RegionInfo::default()
        };
        assert!(!can_merge(&a, &b));
    }
}
