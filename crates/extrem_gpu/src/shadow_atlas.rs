//! Shadow atlas for local lights: one square depth texture shared by every
//! shadowed spot and point light.
//!
//! Each light asks for a tile size from its screen importance. Tiles are
//! powers of two placed on an aligned grid, so they never overlap. A light
//! keeps its tiles from one update to the next while its requested size is
//! unchanged, so shadows do not jump between frames. When the atlas is full,
//! the least important lights are given smaller tiles and, as a last resort,
//! no shadow. Spot lights use one tile and point lights six, one per cube
//! face. Matrices map world positions to tile clip space with depth in
//! `[0, 1]`.
//!
//! This module plans atlas layouts and projection matrices. The renderer uses
//! the same projection for its dedicated single-spot depth layer; the general
//! multi-light atlas is not yet attached to the shaded frame.
use crate::mesh_data::MeshError;
use std::collections::HashMap;

/// How a local light projects its shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocalShadowKind {
    /// Cone around a unit `direction` with half-angle `outer` in radians,
    /// `0.01..=1.45`.
    Spot { direction: [f32; 3], outer: f32 },
    /// Omnidirectional light, rendered as six cube faces.
    Point,
}

/// One shadowed local light for this update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalShadowRequest {
    /// Caller identity, stable across frames. Unique within one update.
    pub id: u64,
    pub kind: LocalShadowKind,
    pub position: [f32; 3],
    /// Distance beyond which the light has no effect, in metres, `0.05..=10000`.
    pub range: f32,
    /// Share of the largest tile the light deserves, `0..=1`, typically its
    /// projected screen coverage. Zero asks for the smallest tile.
    pub importance: f32,
}

/// Square region of the atlas, in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AtlasTile {
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

/// One rendered view of a local light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowView {
    pub tile: AtlasTile,
    /// World to tile clip space, column-major.
    pub matrix: [f32; 16],
    /// Atlas UV rectangle `[u0, v0, u1, v1]` inset by one texel, within
    /// which filtered lookups stay inside the tile.
    pub uv: [f32; 4],
}

/// Shadow views of one light; empty when the atlas had no room left.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalShadow {
    pub id: u64,
    pub views: Vec<ShadowView>,
}

/// Tile planner for the local light shadow atlas.
#[derive(Debug)]
pub struct ShadowAtlas {
    size: u32,
    min_tile: u32,
    max_tile: u32,
    kept: HashMap<u64, (u32, Vec<AtlasTile>)>,
}

impl ShadowAtlas {
    /// `size`, `min_tile` and `max_tile` are powers of two with
    /// `64 <= min_tile <= max_tile <= size <= 16384`.
    pub fn new(size: u32, min_tile: u32, max_tile: u32) -> Result<Self, MeshError> {
        let pow2 = |v: u32| v.is_power_of_two();
        if !(pow2(size) && pow2(min_tile) && pow2(max_tile))
            || !(64 <= min_tile && min_tile <= max_tile && max_tile <= size && size <= 16384)
        {
            return Err(MeshError::InvalidExtent);
        }
        Ok(Self {
            size,
            min_tile,
            max_tile,
            kept: HashMap::new(),
        })
    }

    /// Side of the atlas texture in texels.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Plans this update. Results follow request order.
    pub fn update(
        &mut self,
        requests: &[LocalShadowRequest],
    ) -> Result<Vec<LocalShadow>, MeshError> {
        let mut ids = std::collections::HashSet::new();
        for r in requests {
            validate(r)?;
            if !ids.insert(r.id) {
                return Err(MeshError::InvalidLight);
            }
        }
        let cells = self.size / self.min_tile;
        let mut grid = Grid::new(cells);
        let faces = |r: &LocalShadowRequest| match r.kind {
            LocalShadowKind::Spot { .. } => 1,
            LocalShadowKind::Point => 6,
        };
        let wanted: Vec<u32> = requests.iter().map(|r| self.wanted(r)).collect();
        let mut tiles: Vec<Option<Vec<AtlasTile>>> = vec![None; requests.len()];
        // Keep unchanged allocations first so they never move.
        for (i, r) in requests.iter().enumerate() {
            if let Some((size, kept)) = self.kept.get(&r.id) {
                if *size == wanted[i] && kept.len() == faces(r) {
                    for t in kept {
                        grid.fill(t, self.min_tile, true);
                    }
                    tiles[i] = Some(kept.clone());
                }
            }
        }
        // Then place the rest, most important first, shrinking when full.
        let mut order: Vec<usize> = (0..requests.len())
            .filter(|&i| tiles[i].is_none())
            .collect();
        order.sort_by(|&a, &b| {
            requests[b]
                .importance
                .total_cmp(&requests[a].importance)
                .then(requests[a].id.cmp(&requests[b].id))
        });
        for i in order {
            let mut size = wanted[i];
            while size >= self.min_tile {
                let mut placed = Vec::new();
                for _ in 0..faces(&requests[i]) {
                    match grid.find(size / self.min_tile) {
                        Some((x, y)) => {
                            let t = AtlasTile {
                                x: x * self.min_tile,
                                y: y * self.min_tile,
                                size,
                            };
                            grid.fill(&t, self.min_tile, true);
                            placed.push(t);
                        }
                        None => break,
                    }
                }
                if placed.len() == faces(&requests[i]) {
                    tiles[i] = Some(placed);
                    break;
                }
                for t in &placed {
                    grid.fill(t, self.min_tile, false);
                }
                size /= 2;
            }
        }
        self.kept.clear();
        let mut out = Vec::with_capacity(requests.len());
        for (i, r) in requests.iter().enumerate() {
            let Some(placed) = tiles[i].take() else {
                out.push(LocalShadow {
                    id: r.id,
                    views: Vec::new(),
                });
                continue;
            };
            let matrices = matrices(r)?;
            let views = placed
                .iter()
                .zip(matrices)
                .map(|(&tile, matrix)| ShadowView {
                    tile,
                    matrix,
                    uv: self.uv(tile),
                })
                .collect();
            // Only the requested size is remembered: a shrunken light is
            // placed again, at full size if room has been freed.
            if placed[0].size == wanted[i] {
                self.kept.insert(r.id, (wanted[i], placed));
            }
            out.push(LocalShadow { id: r.id, views });
        }
        Ok(out)
    }

    fn wanted(&self, r: &LocalShadowRequest) -> u32 {
        let ideal = (r.importance * self.max_tile as f32).max(1.0) as u32;
        let floor = 1u32 << (31 - ideal.leading_zeros());
        floor.clamp(self.min_tile, self.max_tile)
    }

    fn uv(&self, t: AtlasTile) -> [f32; 4] {
        let s = self.size as f32;
        [
            (t.x + 1) as f32 / s,
            (t.y + 1) as f32 / s,
            (t.x + t.size - 1) as f32 / s,
            (t.y + t.size - 1) as f32 / s,
        ]
    }
}

fn validate(r: &LocalShadowRequest) -> Result<(), MeshError> {
    let finite = r.position.iter().all(|v| v.is_finite());
    let kind_ok = match r.kind {
        LocalShadowKind::Spot { direction, outer } => {
            let len = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
            (len - 1.0).abs() < 1e-3 && (0.01..=1.45).contains(&outer)
        }
        LocalShadowKind::Point => true,
    };
    if finite
        && kind_ok
        && (0.05..=10_000.0).contains(&r.range)
        && (0.0..=1.0).contains(&r.importance)
    {
        Ok(())
    } else {
        Err(MeshError::InvalidLight)
    }
}

/// Occupancy of the atlas at the smallest tile granularity.
struct Grid {
    side: u32,
    used: Vec<bool>,
}

impl Grid {
    fn new(side: u32) -> Self {
        Self {
            side,
            used: vec![false; (side * side) as usize],
        }
    }

    fn fill(&mut self, t: &AtlasTile, cell: u32, value: bool) {
        let (x0, y0, n) = (t.x / cell, t.y / cell, t.size / cell);
        for y in y0..y0 + n {
            for x in x0..x0 + n {
                self.used[(y * self.side + x) as usize] = value;
            }
        }
    }

    /// First free aligned block of `n` cells, scanning rows of blocks.
    fn find(&self, n: u32) -> Option<(u32, u32)> {
        let mut y = 0;
        while y + n <= self.side {
            let mut x = 0;
            while x + n <= self.side {
                let free = (y..y + n)
                    .all(|yy| (x..x + n).all(|xx| !self.used[(yy * self.side + xx) as usize]));
                if free {
                    return Some((x, y));
                }
                x += n;
            }
            y += n;
        }
        None
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / n)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Perspective view from `eye` along `forward` with the given `up` hint,
/// vertical half-angle `half`, square aspect and depth 0 at `near`, 1 at `far`.
fn look(
    eye: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    half: f32,
    near: f32,
    far: f32,
) -> [f32; 16] {
    let f = normalize(forward);
    let s = normalize(cross(f, up));
    let u = cross(s, f);
    let focal = 1.0 / half.tan();
    let a = far / (near - far);
    let b = near * far / (near - far);
    // Rows of the view matrix are s, u, -f; the projection follows.
    let rows = [s, u, f.map(|c| -c)];
    let t = [-dot(s, eye), -dot(u, eye), dot(f, eye)];
    let mut m = [0.0f32; 16];
    for j in 0..3 {
        m[j * 4] = focal * rows[0][j];
        m[j * 4 + 1] = focal * rows[1][j];
        m[j * 4 + 2] = a * rows[2][j];
        m[j * 4 + 3] = -rows[2][j];
    }
    m[12] = focal * t[0];
    m[13] = focal * t[1];
    m[14] = a * t[2] + b;
    m[15] = -t[2];
    m
}

pub(crate) fn matrices(r: &LocalShadowRequest) -> Result<Vec<[f32; 16]>, MeshError> {
    let near = (r.range * 0.005).max(0.01).min(r.range * 0.5);
    let list = match r.kind {
        LocalShadowKind::Spot { direction, outer } => {
            let up = if direction[1].abs() > 0.95 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            // A small margin keeps the cone edge off the tile border.
            let half = (outer * 1.05 + 0.01).min(1.5);
            vec![look(r.position, direction, up, half, near, r.range)]
        }
        LocalShadowKind::Point => CUBE_FACES
            .iter()
            .map(|(f, up)| {
                look(
                    r.position,
                    *f,
                    *up,
                    std::f32::consts::FRAC_PI_4,
                    near,
                    r.range,
                )
            })
            .collect(),
    };
    for m in &list {
        crate::validate_matrix(m)?;
    }
    Ok(list)
}

/// Cube faces +X, -X, +Y, -Y, +Z, -Z with their up vectors.
pub const CUBE_FACES: [([f32; 3], [f32; 3]); 6] = [
    ([1., 0., 0.], [0., -1., 0.]),
    ([-1., 0., 0.], [0., -1., 0.]),
    ([0., 1., 0.], [0., 0., 1.]),
    ([0., -1., 0.], [0., 0., -1.]),
    ([0., 0., 1.], [0., -1., 0.]),
    ([0., 0., -1.], [0., -1., 0.]),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(id: u64, importance: f32) -> LocalShadowRequest {
        LocalShadowRequest {
            id,
            kind: LocalShadowKind::Spot {
                direction: [0.0, -1.0, 0.0],
                outer: 0.6,
            },
            position: [id as f32, 3.0, 0.0],
            range: 10.0,
            importance,
        }
    }

    fn point(id: u64, importance: f32) -> LocalShadowRequest {
        LocalShadowRequest {
            kind: LocalShadowKind::Point,
            ..spot(id, importance)
        }
    }

    fn clip(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
        let v = [p[0], p[1], p[2], 1.0];
        let c: [f32; 4] = std::array::from_fn(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum());
        if c[3] <= 0.0 {
            return [f32::NAN; 3];
        }
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    }

    fn overlap(a: &AtlasTile, b: &AtlasTile) -> bool {
        a.x < b.x + b.size && b.x < a.x + a.size && a.y < b.y + b.size && b.y < a.y + a.size
    }

    fn all_tiles(out: &[LocalShadow]) -> Vec<AtlasTile> {
        out.iter()
            .flat_map(|s| s.views.iter().map(|v| v.tile))
            .collect()
    }

    #[test]
    fn settings_and_requests_fail_closed() {
        assert!(ShadowAtlas::new(4096, 48, 1024).is_err());
        assert!(ShadowAtlas::new(1024, 512, 256).is_err());
        assert!(ShadowAtlas::new(32768, 64, 1024).is_err());
        let mut atlas = ShadowAtlas::new(2048, 64, 512).unwrap();
        let mut bad = spot(1, 0.5);
        bad.range = f32::NAN;
        assert_eq!(atlas.update(&[bad]), Err(MeshError::InvalidLight));
        assert_eq!(
            atlas.update(&[spot(1, 0.5), spot(1, 0.2)]),
            Err(MeshError::InvalidLight)
        );
        let mut skewed = spot(2, 0.5);
        skewed.kind = LocalShadowKind::Spot {
            direction: [0.0, -2.0, 0.0],
            outer: 0.6,
        };
        assert!(atlas.update(&[skewed]).is_err());
    }

    #[test]
    fn tiles_follow_importance_and_never_overlap() {
        let mut atlas = ShadowAtlas::new(4096, 64, 1024).unwrap();
        let requests = [spot(1, 1.0), point(2, 0.3), spot(3, 0.0), point(4, 0.6)];
        let out = atlas.update(&requests).unwrap();
        assert_eq!(out[0].views[0].tile.size, 1024);
        assert_eq!(out[1].views.len(), 6);
        assert_eq!(out[1].views[0].tile.size, 256);
        assert_eq!(out[2].views[0].tile.size, 64);
        assert_eq!(out[3].views[0].tile.size, 512);
        let tiles = all_tiles(&out);
        for (i, a) in tiles.iter().enumerate() {
            assert!(a.x + a.size <= 4096 && a.y + a.size <= 4096);
            for b in &tiles[i + 1..] {
                assert!(!overlap(a, b), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn unchanged_lights_keep_their_tiles() {
        let mut atlas = ShadowAtlas::new(4096, 64, 1024).unwrap();
        let first = atlas.update(&[spot(1, 0.4), point(2, 0.2)]).unwrap();
        // A new, more important light arrives and an old one changes order.
        let second = atlas
            .update(&[spot(9, 1.0), point(2, 0.2), spot(1, 0.4)])
            .unwrap();
        assert_eq!(second[1].views, first[1].views);
        assert_eq!(second[2].views, first[0].views);
        let tiles = all_tiles(&second);
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                assert!(!overlap(a, b));
            }
        }
    }

    #[test]
    fn a_full_atlas_shrinks_then_drops_the_least_important() {
        let mut atlas = ShadowAtlas::new(1024, 256, 1024).unwrap();
        // One full-size light fills the atlas; the next gets nothing.
        let out = atlas.update(&[spot(1, 1.0), spot(2, 0.9)]).unwrap();
        assert_eq!(out[0].views[0].tile.size, 1024);
        assert!(out[1].views.is_empty());
        // Two 512 requests plus a point light needing six faces: the point
        // light shrinks to 256 tiles to fit the two remaining quadrants.
        let out = atlas
            .update(&[spot(1, 0.5), spot(2, 0.5), point(3, 0.5)])
            .unwrap();
        assert_eq!(out[0].views[0].tile.size, 512);
        assert_eq!(out[1].views[0].tile.size, 512);
        assert!(out[2].views.iter().all(|v| v.tile.size == 256));
        assert_eq!(out[2].views.len(), 6);
    }

    #[test]
    fn spot_matrix_covers_the_cone() {
        let mut atlas = ShadowAtlas::new(2048, 64, 512).unwrap();
        let r = spot(1, 0.5);
        let out = atlas.update(&[r]).unwrap();
        let m = out[0].views[0].matrix;
        let axis = clip(&m, [1.0, -2.0, 0.0]);
        assert!(axis[0].abs() < 1e-5 && axis[1].abs() < 1e-5, "{axis:?}");
        assert!((0.0..1.0).contains(&axis[2]));
        // A point on the cone edge, 4 m down, projects inside the tile.
        let edge = clip(&m, [1.0 + 4.0 * 0.6f32.tan(), -1.0, 0.0]);
        let reach = edge[0].abs().max(edge[1].abs());
        assert!(reach < 1.0 && reach > 0.8, "{edge:?}");
        // Depth grows with distance and reaches 1 at the range.
        let far = clip(&m, [1.0, 3.0 - 10.0, 0.0]);
        assert!((far[2] - 1.0).abs() < 1e-4, "{far:?}");
        let uv = out[0].views[0].uv;
        assert!(uv[0] < uv[2] && uv[1] < uv[3]);
    }

    #[test]
    fn point_faces_partition_directions() {
        let mut atlas = ShadowAtlas::new(2048, 64, 512).unwrap();
        let r = point(1, 0.5);
        let out = atlas.update(&[r]).unwrap();
        for (face, (dir, _)) in CUBE_FACES.iter().enumerate() {
            let p = [
                r.position[0] + dir[0] * 2.0 + 0.3,
                r.position[1] + dir[1] * 2.0 + 0.2,
                r.position[2] + dir[2] * 2.0 - 0.1,
            ];
            let inside: Vec<usize> = out[0]
                .views
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    let c = clip(&v.matrix, p);
                    c[0].abs() <= 1.0 && c[1].abs() <= 1.0 && (0.0..=1.0).contains(&c[2])
                })
                .map(|(i, _)| i)
                .collect();
            assert_eq!(inside, vec![face]);
        }
    }
}
