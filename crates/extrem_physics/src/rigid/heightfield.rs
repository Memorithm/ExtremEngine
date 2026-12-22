//! Regular-grid height field for terrain.

use super::RigidError;
use super::math::Aabb;
use super::mesh::{edge_is_active, ray_triangle, triangle_normal};
use extrem_math::Vec3;

/// Height samples on a regular grid in the body's XZ plane. Sample `(x, z)` sits at
/// `(x * spacing, heights[z * columns + x], z * spacing)`. Each quad is split along the
/// diagonal from sample `(x, z)` to `(x + 1, z + 1)`; `holes[z * (columns - 1) + x]` removes
/// quad `(x, z)`. Faces point up; contacts are only generated from above.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField {
    columns: u32,
    rows: u32,
    spacing: f32,
    heights: Vec<f32>,
    holes: Vec<bool>,
    min_height: f32,
    max_height: f32,
}

impl HeightField {
    pub fn new(
        columns: u32,
        rows: u32,
        spacing: f32,
        heights: Vec<f32>,
        holes: Option<Vec<bool>>,
    ) -> Result<Self, RigidError> {
        if columns < 2
            || rows < 2
            || !spacing.is_finite()
            || spacing <= 0.0
            || heights.len() != columns as usize * rows as usize
            || heights.iter().any(|h| !h.is_finite())
        {
            return Err(RigidError::InvalidShape);
        }
        let quads = (columns as usize - 1) * (rows as usize - 1);
        let holes = holes.unwrap_or_else(|| vec![false; quads]);
        if holes.len() != quads {
            return Err(RigidError::InvalidShape);
        }
        let mut field = Self {
            columns,
            rows,
            spacing,
            heights,
            holes,
            min_height: 0.0,
            max_height: 0.0,
        };
        field.refresh_bounds();
        Ok(field)
    }

    fn refresh_bounds(&mut self) {
        self.min_height = self.heights.iter().copied().fold(f32::INFINITY, f32::min);
        self.max_height = self
            .heights
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
    }

    pub fn columns(&self) -> u32 {
        self.columns
    }

    pub fn rows(&self) -> u32 {
        self.rows
    }

    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    pub(crate) fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub(crate) fn holes(&self) -> &[bool] {
        &self.holes
    }

    pub fn height(&self, x: u32, z: u32) -> f32 {
        self.heights[(z * self.columns + x) as usize]
    }

    pub fn is_hole(&self, x: u32, z: u32) -> bool {
        self.holes[(z * (self.columns - 1) + x) as usize]
    }

    /// Replaces a rectangle of samples starting at `(x0, z0)`; `heights` is row-major with
    /// `width` columns. Hole flags of the touched quads are replaced when `holes` is given
    /// (`(width - 1) * (depth - 1)` entries).
    pub fn update_region(
        &mut self,
        x0: u32,
        z0: u32,
        width: u32,
        depth: u32,
        heights: &[f32],
        holes: Option<&[bool]>,
    ) -> Result<(), RigidError> {
        let fits = x0.checked_add(width).is_some_and(|e| e <= self.columns)
            && z0.checked_add(depth).is_some_and(|e| e <= self.rows);
        if !fits
            || heights.len() != width as usize * depth as usize
            || heights.iter().any(|h| !h.is_finite())
        {
            return Err(RigidError::InvalidShape);
        }
        if let Some(h) = holes {
            if width < 2 || depth < 2 || h.len() != (width as usize - 1) * (depth as usize - 1) {
                return Err(RigidError::InvalidShape);
            }
        }
        for z in 0..depth {
            for x in 0..width {
                self.heights[((z0 + z) * self.columns + x0 + x) as usize] =
                    heights[(z * width + x) as usize];
            }
        }
        if let Some(h) = holes {
            for z in 0..depth - 1 {
                for x in 0..width - 1 {
                    self.holes[((z0 + z) * (self.columns - 1) + x0 + x) as usize] =
                        h[(z * (width - 1) + x) as usize];
                }
            }
        }
        self.refresh_bounds();
        Ok(())
    }

    pub fn local_aabb(&self) -> Aabb {
        Aabb::new(
            Vec3::new(0.0, self.min_height, 0.0),
            Vec3::new(
                (self.columns - 1) as f32 * self.spacing,
                self.max_height,
                (self.rows - 1) as f32 * self.spacing,
            ),
        )
    }

    fn sample(&self, x: u32, z: u32) -> Vec3 {
        Vec3::new(
            x as f32 * self.spacing,
            self.height(x, z),
            z as f32 * self.spacing,
        )
    }

    fn quad_exists(&self, x: i64, z: i64) -> bool {
        x >= 0
            && z >= 0
            && x < self.columns as i64 - 1
            && z < self.rows as i64 - 1
            && !self.is_hole(x as u32, z as u32)
    }

    /// Triangle `2 * quad + k` with `quad = z * (columns - 1) + x`.
    pub(crate) fn triangle(&self, index: u32) -> [Vec3; 3] {
        let quad = index / 2;
        let x = quad % (self.columns - 1);
        let z = quad / (self.columns - 1);
        self.quad_triangle(x as i64, z as i64, index % 2)
    }

    fn quad_triangle(&self, x: i64, z: i64, k: u32) -> [Vec3; 3] {
        let (x, z) = (x as u32, z as u32);
        let p00 = self.sample(x, z);
        let p10 = self.sample(x + 1, z);
        let p01 = self.sample(x, z + 1);
        let p11 = self.sample(x + 1, z + 1);
        if k == 0 {
            [p00, p11, p10]
        } else {
            [p00, p01, p11]
        }
    }

    pub(crate) fn active_edges(&self, index: u32) -> u8 {
        let quad = index / 2;
        let x = (quad % (self.columns - 1)) as i64;
        let z = (quad / (self.columns - 1)) as i64;
        let k = index % 2;
        let me = self.quad_triangle(x, z, k);
        let n = triangle_normal(&me);
        // For each edge: neighbouring quad and triangle, plus the neighbour's far vertex slot.
        let neighbours: [(i64, i64, u32, usize); 3] = if k == 0 {
            // Edges: p00-p11 (diagonal), p11-p10 (x + 1 side), p10-p00 (z - 1 side).
            [(x, z, 1, 1), (x + 1, z, 1, 2), (x, z - 1, 1, 0)]
        } else {
            // Edges: p00-p01 (x - 1 side), p01-p11 (z + 1 side), p11-p00 (diagonal).
            [(x - 1, z, 0, 0), (x, z + 1, 0, 1), (x, z, 0, 2)]
        };
        let mut mask = 0u8;
        for (e, (nx, nz, nk, far)) in neighbours.into_iter().enumerate() {
            if !self.quad_exists(nx, nz) {
                mask |= 1 << e;
                continue;
            }
            let other = self.quad_triangle(nx, nz, nk);
            if edge_is_active(n, triangle_normal(&other), me[e], other[far]) {
                mask |= 1 << e;
            }
        }
        mask
    }

    /// Triangles whose quad overlaps `query` in a fixed order.
    pub(crate) fn query(&self, query: &Aabb, out: &mut Vec<u32>) {
        if query.max.y < self.min_height || query.min.y > self.max_height {
            return;
        }
        let cell = |v: f32, cells: u32| -> i64 {
            ((v / self.spacing).floor() as i64).clamp(0, cells as i64 - 1)
        };
        let (cx, cz) = (self.columns - 1, self.rows - 1);
        if query.max.x < 0.0
            || query.max.z < 0.0
            || query.min.x > cx as f32 * self.spacing
            || query.min.z > cz as f32 * self.spacing
        {
            return;
        }
        let (x0, x1) = (cell(query.min.x, cx), cell(query.max.x, cx));
        let (z0, z1) = (cell(query.min.z, cz), cell(query.max.z, cz));
        for z in z0..=z1 {
            for x in x0..=x1 {
                if self.is_hole(x as u32, z as u32) {
                    continue;
                }
                let (xu, zu) = (x as u32, z as u32);
                let hs = [
                    self.height(xu, zu),
                    self.height(xu + 1, zu),
                    self.height(xu, zu + 1),
                    self.height(xu + 1, zu + 1),
                ];
                let lo = hs.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = hs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                if query.max.y < lo || query.min.y > hi {
                    continue;
                }
                let quad = (z as u32) * cx + x as u32;
                out.push(quad * 2);
                out.push(quad * 2 + 1);
            }
        }
    }

    /// First hit from above of `origin + t * dir`, `t` in `[0, 1]`, walking the grid cells.
    pub(crate) fn cast_ray(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let bounds = self.local_aabb();
        let (t_enter, t_exit) = slab(&bounds, origin, dir)?;
        let (cx, cz) = ((self.columns - 1) as i64, (self.rows - 1) as i64);
        let start = origin + dir * t_enter;
        let mut x = ((start.x / self.spacing).floor() as i64).clamp(0, cx - 1);
        let mut z = ((start.z / self.spacing).floor() as i64).clamp(0, cz - 1);
        let step = |d: f32| if d > 0.0 { 1 } else { -1 };
        let next_boundary = |cell: i64, d: f32, o: f32| {
            let edge = if d > 0.0 { cell + 1 } else { cell } as f32 * self.spacing;
            if d.abs() < 1.0e-12 {
                f32::INFINITY
            } else {
                (edge - o) / d
            }
        };
        let (sx, sz) = (step(dir.x), step(dir.z));
        let mut t_x = next_boundary(x, dir.x, origin.x);
        let mut t_z = next_boundary(z, dir.z, origin.z);
        let dt_x = if dir.x.abs() < 1.0e-12 {
            f32::INFINITY
        } else {
            self.spacing / dir.x.abs()
        };
        let dt_z = if dir.z.abs() < 1.0e-12 {
            f32::INFINITY
        } else {
            self.spacing / dir.z.abs()
        };
        let max_cells = (cx + cz + 2) as usize;
        for _ in 0..max_cells {
            if self.quad_exists(x, z) {
                let mut best: Option<(f32, Vec3)> = None;
                for k in 0..2 {
                    let tri = self.quad_triangle(x, z, k);
                    if let Some((t, true)) = ray_triangle(origin, dir, &tri) {
                        if best.is_none_or(|(b, _)| t < b) {
                            best = Some((t, triangle_normal(&tri)));
                        }
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
            if t_x.min(t_z) > t_exit {
                return None;
            }
            if t_x < t_z {
                x += sx;
                t_x += dt_x;
            } else {
                z += sz;
                t_z += dt_z;
            }
            if x < 0 || z < 0 || x >= cx || z >= cz {
                return None;
            }
        }
        None
    }
}

fn slab(b: &Aabb, origin: Vec3, dir: Vec3) -> Option<(f32, f32)> {
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (o, d, lo, hi) in [
        (origin.x, dir.x, b.min.x, b.max.x),
        (origin.y, dir.y, b.min.y, b.max.y),
        (origin.z, dir.z, b.min.z, b.max.z),
    ] {
        if d.abs() < 1.0e-12 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (a, c) = ((lo - o) / d, (hi - o) / d);
        t0 = t0.max(a.min(c));
        t1 = t1.min(a.max(c));
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}
