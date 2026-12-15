//! Open space above walkable column tops, with links between neighbouring
//! floor cells that a character can step across.

use crate::heightfield::{DIR_X, DIR_Z, Heightfield, SPAN_MAX};
use crate::{NULL_AREA, NavMeshError};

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
}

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
}
