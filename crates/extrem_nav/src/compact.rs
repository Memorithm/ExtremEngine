//! Open space above walkable column tops, with links between neighbouring
//! floor cells that a character can step across.

use crate::heightfield::{DIR_X, DIR_Z, Heightfield, SPAN_MAX};
use crate::{AreaVolume, NULL_AREA, NavMeshError};

pub(crate) const NOT_CONNECTED: u8 = u8::MAX;

/// A walkable floor at height `y` with `h` voxels of free space above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompactSpan {
    pub y: u16,
    pub h: u16,
    /// Layer index of the connected span in each neighbouring column.
    pub con: [u8; 4],
    pub reg: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct CompactHeightfield {
    pub width: usize,
    pub depth: usize,
    /// First span index and span count of every column.
    pub cells: Vec<(u32, u32)>,
    pub spans: Vec<CompactSpan>,
    pub areas: Vec<u8>,
    pub bmin: [f32; 3],
    pub cell_size: f32,
    pub cell_height: f32,
}

/// First of the four regions given to the cells around a tile, one per side.
pub(crate) const FIRST_BORDER_REGION: u16 = u16::MAX - 3;

impl CompactHeightfield {
    pub fn build(
        hf: &Heightfield,
        walkable_height: i32,
        walkable_climb: i32,
    ) -> Result<Self, NavMeshError> {
        let mut cells = Vec::with_capacity(hf.width * hf.depth);
        let mut spans = Vec::new();
        let mut areas = Vec::new();
        for column in &hf.columns {
            let first = spans.len() as u32;
            for (k, span) in column.iter().enumerate() {
                if span.area == NULL_AREA {
                    continue;
                }
                let bot = i32::from(span.smax);
                let top = column.get(k + 1).map_or(SPAN_MAX, |s| i32::from(s.smin));
                spans.push(CompactSpan {
                    y: span.smax,
                    h: (top - bot).clamp(0, SPAN_MAX) as u16,
                    con: [NOT_CONNECTED; 4],
                    reg: 0,
                });
                areas.push(span.area);
            }
            cells.push((first, spans.len() as u32 - first));
        }

        let mut chf = Self {
            width: hf.width,
            depth: hf.depth,
            cells,
            spans,
            areas,
            bmin: hf.bmin,
            cell_size: hf.cell_size,
            cell_height: hf.cell_height,
        };
        for z in 0..chf.depth {
            for x in 0..chf.width {
                for i in chf.column(x, z) {
                    for dir in 0..4 {
                        chf.spans[i].con[dir] =
                            chf.find_connection(x, z, i, dir, walkable_height, walkable_climb)?;
                    }
                }
            }
        }
        Ok(chf)
    }

    fn find_connection(
        &self,
        x: usize,
        z: usize,
        i: usize,
        dir: usize,
        walkable_height: i32,
        walkable_climb: i32,
    ) -> Result<u8, NavMeshError> {
        let Some((nx, nz)) = self.step(x, z, dir) else {
            return Ok(NOT_CONNECTED);
        };
        let s = self.spans[i];
        let (sy, sh) = (i32::from(s.y), i32::from(s.h));
        for (k, ni) in self.column(nx, nz).enumerate() {
            let ns = self.spans[ni];
            let (ny, nh) = (i32::from(ns.y), i32::from(ns.h));
            let bot = sy.max(ny);
            let top = (sy + sh).min(ny + nh);
            if top - bot >= walkable_height && (ny - sy).abs() <= walkable_climb {
                if k >= usize::from(NOT_CONNECTED) {
                    return Err(NavMeshError::TooManyLayers { x: nx, z: nz });
                }
                return Ok(k as u8);
            }
        }
        Ok(NOT_CONNECTED)
    }

    pub fn column(&self, x: usize, z: usize) -> std::ops::Range<usize> {
        let (first, count) = self.cells[x + z * self.width];
        first as usize..(first + count) as usize
    }

    /// The neighbouring column in `dir`, if it is inside the grid.
    pub fn step(&self, x: usize, z: usize, dir: usize) -> Option<(usize, usize)> {
        let nx = x as i32 + DIR_X[dir];
        let nz = z as i32 + DIR_Z[dir];
        (nx >= 0 && nz >= 0 && nx < self.width as i32 && nz < self.depth as i32)
            .then_some((nx as usize, nz as usize))
    }

    /// The span connected to span `i` (in column `x`, `z`) across `dir`.
    pub fn neighbor(
        &self,
        x: usize,
        z: usize,
        i: usize,
        dir: usize,
    ) -> Option<(usize, usize, usize)> {
        let con = self.spans[i].con[dir];
        if con == NOT_CONNECTED {
            return None;
        }
        let (nx, nz) = self.step(x, z, dir)?;
        Some((nx, nz, self.column(nx, nz).start + usize::from(con)))
    }

    pub fn walkable_span_count(&self) -> usize {
        self.areas.iter().filter(|&&a| a != NULL_AREA).count()
    }

    /// Clears every walkable span closer than `radius` cells to a wall or a
    /// drop, using a two-pass chamfer distance (2 straight, 3 diagonal).
    pub fn erode(&mut self, radius: i32) {
        let n = self.spans.len();
        let mut dist = vec![u8::MAX; n];
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    if self.areas[i] == NULL_AREA {
                        dist[i] = 0;
                        continue;
                    }
                    let open = (0..4)
                        .filter(|&dir| {
                            self.neighbor(x, z, i, dir)
                                .is_some_and(|(_, _, ni)| self.areas[ni] != NULL_AREA)
                        })
                        .count();
                    if open != 4 {
                        dist[i] = 0;
                    }
                }
            }
        }

        let relax = |dist: &mut [u8], i: usize, from: usize, cost: u8| {
            let candidate = dist[from].saturating_add(cost);
            if candidate < dist[i] {
                dist[i] = candidate;
            }
        };

        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    for (straight, diagonal) in [(0, 3), (3, 2)] {
                        if let Some((ax, az, ai)) = self.neighbor(x, z, i, straight) {
                            relax(&mut dist, i, ai, 2);
                            if let Some((_, _, aai)) = self.neighbor(ax, az, ai, diagonal) {
                                relax(&mut dist, i, aai, 3);
                            }
                        }
                    }
                }
            }
        }
        for z in (0..self.depth).rev() {
            for x in (0..self.width).rev() {
                for i in self.column(x, z) {
                    for (straight, diagonal) in [(2, 1), (1, 0)] {
                        if let Some((ax, az, ai)) = self.neighbor(x, z, i, straight) {
                            relax(&mut dist, i, ai, 2);
                            if let Some((_, _, aai)) = self.neighbor(ax, az, ai, diagonal) {
                                relax(&mut dist, i, aai, 3);
                            }
                        }
                    }
                }
            }
        }

        let threshold = radius.saturating_mul(2);
        for (area, d) in self.areas.iter_mut().zip(dist) {
            if i32::from(d) < threshold {
                *area = NULL_AREA;
            }
        }
    }

    /// Replaces each walkable area id by the median of its 3×3
    /// neighbourhood, which removes isolated speckles left by small
    /// triangles. Unconnected neighbours count as the span's own area.
    pub fn median_filter_areas(&mut self) {
        let mut filtered = self.areas.clone();
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    if self.areas[i] == NULL_AREA {
                        continue;
                    }
                    let own = self.areas[i];
                    let mut samples = [own; 9];
                    for dir in 0..4 {
                        if let Some((ax, az, ai)) = self.neighbor(x, z, i, dir) {
                            if self.areas[ai] != NULL_AREA {
                                samples[dir * 2] = self.areas[ai];
                            }
                            if let Some((_, _, ai2)) = self.neighbor(ax, az, ai, (dir + 1) & 3) {
                                if self.areas[ai2] != NULL_AREA {
                                    samples[dir * 2 + 1] = self.areas[ai2];
                                }
                            }
                        }
                    }
                    samples.sort_unstable();
                    filtered[i] = samples[4];
                }
            }
        }
        self.areas = filtered;
    }

    /// Gives `area` to walkable spans whose floor lies inside `volume`.
    /// Walkable spans outside the square `lo..hi` (in cells, on both axes).
    pub fn outside(&self, lo: usize, hi: usize) -> Vec<bool> {
        let mut outside = vec![false; self.spans.len()];
        for z in 0..self.depth {
            for x in 0..self.width {
                if (lo..hi).contains(&x) && (lo..hi).contains(&z) {
                    continue;
                }
                for i in self.column(x, z) {
                    outside[i] = self.areas[i] != NULL_AREA;
                }
            }
        }
        outside
    }

    /// Walkable spans not in `set` with a neighbour in `set`.
    pub fn touching(&self, set: &[bool]) -> Vec<bool> {
        let mut touching = vec![false; self.spans.len()];
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    if set[i] || self.areas[i] == NULL_AREA {
                        continue;
                    }
                    touching[i] = (0..4).any(|dir| {
                        self.neighbor(x, z, i, dir)
                            .is_some_and(|(_, _, ai)| set[ai])
                    });
                }
            }
        }
        touching
    }

    /// Gives the spans in `set` a border region, one per side of the square
    /// `lo..hi`, so that outlines stop where they begin and keep a vertex at
    /// each corner.
    pub fn mark_border(&mut self, set: &[bool], lo: usize, hi: usize) {
        for z in 0..self.depth {
            for x in 0..self.width {
                let side = if x < lo {
                    0
                } else if x >= hi {
                    1
                } else if z < lo {
                    2
                } else {
                    3
                };
                for i in self.column(x, z) {
                    if set[i] {
                        self.spans[i].reg = FIRST_BORDER_REGION + side;
                    }
                }
            }
        }
    }

    pub fn mark_volume(&mut self, volume: &AreaVolume) {
        let (vmin, vmax) = volume.bounds();
        let ics = 1.0 / self.cell_size;
        let ich = 1.0 / self.cell_height;
        let to_cell = |v: f32, origin: f32, inv: f32| ((v - origin) * inv).floor() as i64;
        let minx = to_cell(vmin[0], self.bmin[0], ics).max(0);
        let maxx = to_cell(vmax[0], self.bmin[0], ics).min(self.width as i64 - 1);
        let minz = to_cell(vmin[2], self.bmin[2], ics).max(0);
        let maxz = to_cell(vmax[2], self.bmin[2], ics).min(self.depth as i64 - 1);
        let miny = to_cell(vmin[1], self.bmin[1], ich);
        let maxy = to_cell(vmax[1], self.bmin[1], ich);
        if minx > maxx || minz > maxz {
            return;
        }
        for z in minz as usize..=maxz as usize {
            for x in minx as usize..=maxx as usize {
                let cx = self.bmin[0] + (x as f32 + 0.5) * self.cell_size;
                let cz = self.bmin[2] + (z as f32 + 0.5) * self.cell_size;
                for i in self.column(x, z) {
                    if self.areas[i] == NULL_AREA {
                        continue;
                    }
                    let y = i64::from(self.spans[i].y);
                    if y >= miny && y <= maxy && volume.contains_xz(cx, cz) {
                        self.areas[i] = volume.area();
                    }
                }
            }
        }
    }

    /// Chamfer distance, in half cells, from each span to the nearest
    /// boundary between areas, then smoothed by a 3×3 box filter.
    pub fn distance_field(&self) -> (Vec<u16>, u16) {
        let n = self.spans.len();
        let mut dist = vec![u16::MAX; n];
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    let area = self.areas[i];
                    let same = (0..4)
                        .filter(|&dir| {
                            self.neighbor(x, z, i, dir)
                                .is_some_and(|(_, _, ai)| self.areas[ai] == area)
                        })
                        .count();
                    if same != 4 {
                        dist[i] = 0;
                    }
                }
            }
        }
        let relax = |dist: &mut [u16], i: usize, from: usize, cost: u16| {
            let candidate = dist[from].saturating_add(cost);
            if candidate < dist[i] {
                dist[i] = candidate;
            }
        };
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    for (straight, diagonal) in [(0, 3), (3, 2)] {
                        if let Some((ax, az, ai)) = self.neighbor(x, z, i, straight) {
                            relax(&mut dist, i, ai, 2);
                            if let Some((_, _, aai)) = self.neighbor(ax, az, ai, diagonal) {
                                relax(&mut dist, i, aai, 3);
                            }
                        }
                    }
                }
            }
        }
        for z in (0..self.depth).rev() {
            for x in (0..self.width).rev() {
                for i in self.column(x, z) {
                    for (straight, diagonal) in [(2, 1), (1, 0)] {
                        if let Some((ax, az, ai)) = self.neighbor(x, z, i, straight) {
                            relax(&mut dist, i, ai, 2);
                            if let Some((_, _, aai)) = self.neighbor(ax, az, ai, diagonal) {
                                relax(&mut dist, i, aai, 3);
                            }
                        }
                    }
                }
            }
        }

        let threshold = 2u32;
        let mut blurred = dist.clone();
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.column(x, z) {
                    let cd = u32::from(dist[i]);
                    if cd <= threshold {
                        continue;
                    }
                    let mut sum = cd;
                    for dir in 0..4 {
                        match self.neighbor(x, z, i, dir) {
                            Some((ax, az, ai)) => {
                                sum += u32::from(dist[ai]);
                                sum += self
                                    .neighbor(ax, az, ai, (dir + 1) & 3)
                                    .map_or(cd, |(_, _, ai2)| u32::from(dist[ai2]));
                            }
                            None => sum += cd * 2,
                        }
                    }
                    blurred[i] = ((sum + 5) / 9).min(u32::from(u16::MAX)) as u16;
                }
            }
        }
        let max = blurred.iter().copied().max().unwrap_or(0);
        (blurred, max)
    }
}
