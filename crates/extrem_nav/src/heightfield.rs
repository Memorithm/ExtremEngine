//! Solid voxel columns rasterized from triangle geometry, and the filters that
//! decide which column tops a character may stand on.

use crate::NULL_AREA;

/// Exclusive upper limit for span heights, in voxels.
pub(crate) const SPAN_MAX: i32 = u16::MAX as i32;

/// Column offsets for the four grid directions: −X, +Z, +X, −Z.
/// Turning clockwise (seen from above) is `dir + 1`.
pub(crate) const DIR_X: [i32; 4] = [-1, 0, 1, 0];
pub(crate) const DIR_Z: [i32; 4] = [0, 1, 0, -1];

/// One solid interval of a column, from `smin` to `smax` voxels above the
/// grid origin. `area` describes the top surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub smin: u16,
    pub smax: u16,
    pub area: u8,
}

/// Sorted, non-overlapping solid spans for every column of the grid.
#[derive(Clone, Debug)]
pub(crate) struct Heightfield {
    pub width: usize,
    pub depth: usize,
    pub bmin: [f32; 3],
    pub bmax: [f32; 3],
    pub cell_size: f32,
    pub cell_height: f32,
    pub columns: Vec<Vec<Span>>,
}

type Poly = ([[f32; 3]; 12], usize);

impl Heightfield {
    pub fn new(
        width: usize,
        depth: usize,
        bmin: [f32; 3],
        bmax: [f32; 3],
        cell_size: f32,
        cell_height: f32,
    ) -> Self {
        Self {
            width,
            depth,
            bmin,
            bmax,
            cell_size,
            cell_height,
            columns: vec![Vec::new(); width * depth],
        }
    }

    pub fn span_count(&self) -> usize {
        self.columns.iter().map(Vec::len).sum()
    }

    /// Inserts a span and merges it with every span it touches. When merged
    /// tops lie within `merge_threshold` voxels, the higher area id wins.
    pub fn add_span(
        &mut self,
        x: usize,
        z: usize,
        smin: u16,
        smax: u16,
        area: u8,
        merge_threshold: i32,
    ) {
        let column = &mut self.columns[x + z * self.width];
        let mut new = Span { smin, smax, area };
        let mut i = 0;
        while i < column.len() {
            let cur = column[i];
            if cur.smin > new.smax {
                break;
            }
            if cur.smax < new.smin {
                i += 1;
                continue;
            }
            new.smin = new.smin.min(cur.smin);
            new.smax = new.smax.max(cur.smax);
            if (i32::from(new.smax) - i32::from(cur.smax)).abs() <= merge_threshold {
                new.area = new.area.max(cur.area);
            }
            column.remove(i);
        }
        column.insert(i, new);
    }

    /// Conservatively voxelizes one triangle into the columns it overlaps.
    pub fn rasterize_triangle(&mut self, tri: [[f32; 3]; 3], area: u8, merge_threshold: i32) {
        let mut tmin = tri[0];
        let mut tmax = tri[0];
        for v in &tri[1..] {
            for a in 0..3 {
                tmin[a] = tmin[a].min(v[a]);
                tmax[a] = tmax[a].max(v[a]);
            }
        }
        if (0..3).any(|a| tmin[a] > self.bmax[a] || tmax[a] < self.bmin[a]) {
            return;
        }

        let width = self.width as i32;
        let depth = self.depth as i32;
        let ics = 1.0 / self.cell_size;
        let ich = 1.0 / self.cell_height;
        let by = self.bmax[1] - self.bmin[1];

        let z0 = (((tmin[2] - self.bmin[2]) * ics).floor() as i32).clamp(-1, depth - 1);
        let z1 = (((tmax[2] - self.bmin[2]) * ics).floor() as i32).clamp(0, depth - 1);

        let mut rest: Poly = ([[0.0; 3]; 12], 3);
        rest.0[..3].copy_from_slice(&tri);

        for z in z0..=z1 {
            let cz = self.bmin[2] + z as f32 * self.cell_size;
            let (row, remaining) = divide_poly(&rest, cz + self.cell_size, 2);
            rest = remaining;
            if row.1 < 3 || z < 0 {
                continue;
            }
            let mut minx = row.0[0][0];
            let mut maxx = row.0[0][0];
            for v in &row.0[1..row.1] {
                minx = minx.min(v[0]);
                maxx = maxx.max(v[0]);
            }
            let x0 = ((minx - self.bmin[0]) * ics).floor() as i32;
            let x1 = ((maxx - self.bmin[0]) * ics).floor() as i32;
            if x1 < 0 || x0 >= width {
                continue;
            }
            let x0 = x0.clamp(-1, width - 1);
            let x1 = x1.clamp(0, width - 1);

            let mut row_rest = row;
            for x in x0..=x1 {
                let cx = self.bmin[0] + x as f32 * self.cell_size;
                let (cell, remaining) = divide_poly(&row_rest, cx + self.cell_size, 0);
                row_rest = remaining;
                if cell.1 < 3 || x < 0 {
                    continue;
                }
                let mut smin = cell.0[0][1];
                let mut smax = cell.0[0][1];
                for v in &cell.0[1..cell.1] {
                    smin = smin.min(v[1]);
                    smax = smax.max(v[1]);
                }
                smin -= self.bmin[1];
                smax -= self.bmin[1];
                if smax < 0.0 || smin > by {
                    continue;
                }
                let smin = smin.max(0.0);
                let smax = smax.min(by);
                let ismin = ((smin * ich).floor() as i32).clamp(0, SPAN_MAX - 1);
                let ismax = ((smax * ich).ceil() as i32).clamp(ismin + 1, SPAN_MAX - 1);
                self.add_span(
                    x as usize,
                    z as usize,
                    ismin as u16,
                    ismax as u16,
                    area,
                    merge_threshold,
                );
            }
        }
    }

    /// Lets characters step onto low obstacles (curbs, stair nosings) that
    /// sit directly on top of a walkable span.
    pub fn filter_low_hanging_obstacles(&mut self, walkable_climb: i32) {
        for column in &mut self.columns {
            let mut previous: Option<(bool, u8, u16)> = None;
            for span in column.iter_mut() {
                let walkable = span.area != NULL_AREA;
                let climbs_onto = previous.filter(|&(prev_walkable, _, prev_top)| {
                    !walkable
                        && prev_walkable
                        && i32::from(span.smax) - i32::from(prev_top) <= walkable_climb
                });
                if let Some((_, prev_area, _)) = climbs_onto {
                    span.area = prev_area;
                }
                previous = Some((walkable, span.area, span.smax));
            }
        }
    }

    /// Removes spans next to drops higher than `walkable_climb`, and spans
    /// whose reachable neighbours differ too much in height.
    pub fn filter_ledges(&mut self, walkable_height: i32, walkable_climb: i32) {
        let mut rejected = Vec::new();
        for z in 0..self.depth {
            for x in 0..self.width {
                let column = &self.columns[x + z * self.width];
                for (k, span) in column.iter().enumerate() {
                    if span.area == NULL_AREA {
                        continue;
                    }
                    let bot = i32::from(span.smax);
                    let top = column.get(k + 1).map_or(SPAN_MAX, |s| i32::from(s.smin));
                    if self.is_ledge(x, z, bot, top, walkable_height, walkable_climb) {
                        rejected.push((x + z * self.width, k));
                    }
                }
            }
        }
        for (column, k) in rejected {
            self.columns[column][k].area = NULL_AREA;
        }
    }

    fn is_ledge(
        &self,
        x: usize,
        z: usize,
        bot: i32,
        top: i32,
        walkable_height: i32,
        walkable_climb: i32,
    ) -> bool {
        let mut min_neighbor = SPAN_MAX;
        let mut accessible_min = bot;
        let mut accessible_max = bot;
        for dir in 0..4 {
            let nx = x as i32 + DIR_X[dir];
            let nz = z as i32 + DIR_Z[dir];
            if nx < 0 || nz < 0 || nx >= self.width as i32 || nz >= self.depth as i32 {
                min_neighbor = min_neighbor.min(-walkable_climb - bot);
                continue;
            }
            let neighbor = &self.columns[nx as usize + nz as usize * self.width];
            // Free space below the first neighbour span.
            let nbot = -walkable_climb;
            let ntop = neighbor.first().map_or(SPAN_MAX, |s| i32::from(s.smin));
            if top.min(ntop) - bot.max(nbot) > walkable_height {
                min_neighbor = min_neighbor.min(nbot - bot);
            }
            for (k, ns) in neighbor.iter().enumerate() {
                let nbot = i32::from(ns.smax);
                let ntop = neighbor.get(k + 1).map_or(SPAN_MAX, |s| i32::from(s.smin));
                if top.min(ntop) - bot.max(nbot) > walkable_height {
                    min_neighbor = min_neighbor.min(nbot - bot);
                    if (nbot - bot).abs() <= walkable_climb {
                        accessible_min = accessible_min.min(nbot);
                        accessible_max = accessible_max.max(nbot);
                    }
                }
            }
        }
        min_neighbor < -walkable_climb || accessible_max - accessible_min > walkable_climb
    }

    /// Removes walkable spans without enough head room above them.
    pub fn filter_low_height_spans(&mut self, walkable_height: i32) {
        for column in &mut self.columns {
            for k in 0..column.len() {
                let bot = i32::from(column[k].smax);
                let top = column.get(k + 1).map_or(SPAN_MAX, |s| i32::from(s.smin));
                if top - bot < walkable_height {
                    column[k].area = NULL_AREA;
                }
            }
        }
    }
}

/// Splits a convex polygon by the plane `v[axis] = offset`. The first result
/// keeps the part below the plane, the second the part above.
fn divide_poly(input: &Poly, offset: f32, axis: usize) -> (Poly, Poly) {
    let (verts, n) = input;
    let mut below: Poly = ([[0.0; 3]; 12], 0);
    let mut above: Poly = ([[0.0; 3]; 12], 0);
    let mut d = [0.0f32; 12];
    for i in 0..*n {
        d[i] = offset - verts[i][axis];
    }
    let mut j = n.wrapping_sub(1);
    for i in 0..*n {
        let in_a = d[j] >= 0.0;
        let in_b = d[i] >= 0.0;
        if in_a != in_b {
            let s = d[j] / (d[j] - d[i]);
            let mut p = [0.0; 3];
            for a in 0..3 {
                p[a] = verts[j][a] + (verts[i][a] - verts[j][a]) * s;
            }
            push(&mut below, p);
            push(&mut above, p);
            if d[i] > 0.0 {
                push(&mut below, verts[i]);
            } else if d[i] < 0.0 {
                push(&mut above, verts[i]);
            }
        } else {
            if d[i] >= 0.0 {
                push(&mut below, verts[i]);
                if d[i] != 0.0 {
                    j = i;
                    continue;
                }
            }
            push(&mut above, verts[i]);
        }
        j = i;
    }
    (below, above)
}

fn push(poly: &mut Poly, v: [f32; 3]) {
    // A triangle clipped by four axis-aligned planes has at most seven
    // vertices, so the buffer cannot overflow.
    poly.0[poly.1] = v;
    poly.1 += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touching_spans_merge_and_keep_top_area() {
        let mut hf = Heightfield::new(1, 1, [0.0; 3], [1.0; 3], 1.0, 0.1);
        hf.add_span(0, 0, 0, 5, 3, 1);
        hf.add_span(0, 0, 10, 12, 7, 1);
        hf.add_span(0, 0, 5, 9, 0, 1);
        assert_eq!(
            hf.columns[0],
            vec![
                Span {
                    smin: 0,
                    smax: 9,
                    area: 0
                },
                Span {
                    smin: 10,
                    smax: 12,
                    area: 7
                }
            ]
        );
        hf.add_span(0, 0, 8, 11, 1, 1);
        assert_eq!(
            hf.columns[0],
            vec![Span {
                smin: 0,
                smax: 12,
                area: 7
            }]
        );
    }

    #[test]
    fn divide_keeps_total_vertices_on_both_sides() {
        let mut tri: Poly = ([[0.0; 3]; 12], 3);
        tri.0[..3].copy_from_slice(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
        let (below, above) = divide_poly(&tri, 1.0, 0);
        assert_eq!(below.1, 4);
        assert_eq!(above.1, 3);
    }
}
