//! Height detail inside navigation polygons.
//!
//! Polygon vertices sit on the voxel floor, but a polygon's plane can miss
//! the floor between them (a hill top, a dip). For each polygon this stage
//! samples the floor heights covered by its region, inserts samples along
//! the edges and inside the polygon wherever the surface deviates by more
//! than the allowed error, and triangulates the result (Delaunay inside,
//! fan along the hull).

use crate::compact::CompactHeightfield;
use crate::polymesh::RawPolyMesh;

/// Edge vertex limit of one polygon edge, samples included.
const MAX_VERTS_PER_EDGE: usize = 32;
/// Vertex limit of one detail sub-mesh; local indices fit in a byte.
const MAX_VERTS: usize = 127;
/// Triangle limit of one detail sub-mesh.
const MAX_TRIS: usize = 255;
const UNSET_HEIGHT: u16 = u16::MAX;
const UNDEF: i32 = -1;
const HULL: i32 = -2;

/// The detail triangle edge lies on the polygon boundary.
pub const DETAIL_EDGE_BOUNDARY: u8 = 1;

/// Detail triangles of one polygon. Local vertex indices below the polygon
/// vertex count refer to the polygon's own vertices, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DetailSubmesh {
    /// World positions: the polygon vertices first, then added samples.
    pub vertices: Vec<[f32; 3]>,
    /// Local indices and, in the fourth byte, two boundary flag bits per
    /// edge (edge `k` uses bits `2k..2k+2`).
    pub triangles: Vec<[u8; 4]>,
}

pub(crate) struct DetailParams {
    /// Sample spacing in world units; `0.0` keeps only the hull.
    pub sample_distance: f32,
    /// Largest height error before a sample is added, in world units.
    pub sample_max_error: f32,
    /// Cells searched around a sample without floor data.
    pub height_search_radius: i32,
}

/// Floor heights (in voxels) over a polygon's cell bounding box.
struct HeightPatch {
    xmin: i32,
    zmin: i32,
    width: i32,
    depth: i32,
    data: Vec<u16>,
}

impl HeightPatch {
    fn new(chf: &CompactHeightfield, poly: &[[i32; 3]], region: u16) -> Self {
        let mut xmin = i32::MAX;
        let mut zmin = i32::MAX;
        let mut xmax = i32::MIN;
        let mut zmax = i32::MIN;
        for v in poly {
            xmin = xmin.min(v[0]);
            xmax = xmax.max(v[0]);
            zmin = zmin.min(v[2]);
            zmax = zmax.max(v[2]);
        }
        // Outline vertices sit on cell corners: cover the cells on both sides.
        let xmin = (xmin - 1).max(0);
        let zmin = (zmin - 1).max(0);
        let xmax = (xmax + 1).min(chf.width as i32);
        let zmax = (zmax + 1).min(chf.depth as i32);
        let width = (xmax - xmin).max(1);
        let depth = (zmax - zmin).max(1);
        let mut patch = Self {
            xmin,
            zmin,
            width,
            depth,
            data: vec![UNSET_HEIGHT; (width * depth) as usize],
        };

        let mut queue = std::collections::VecDeque::new();
        for hz in 0..depth {
            for hx in 0..width {
                let (x, z) = ((xmin + hx) as usize, (zmin + hz) as usize);
                if x >= chf.width || z >= chf.depth {
                    continue;
                }
                if let Some(i) = chf.column(x, z).find(|&i| chf.spans[i].reg == region) {
                    patch.data[(hx + hz * width) as usize] = chf.spans[i].y;
                    queue.push_back((x, z, i));
                }
            }
        }
        // Spread the region's floor to the neighbouring cells it links to,
        // nearest first, so that edge samples just outside find a height.
        while let Some((x, z, i)) = queue.pop_front() {
            for dir in 0..4 {
                let Some((nx, nz, ni)) = chf.neighbor(x, z, i, dir) else {
                    continue;
                };
                let (hx, hz) = (nx as i32 - xmin, nz as i32 - zmin);
                if hx < 0 || hz < 0 || hx >= width || hz >= depth {
                    continue;
                }
                let slot = &mut patch.data[(hx + hz * width) as usize];
                if *slot == UNSET_HEIGHT {
                    *slot = chf.spans[ni].y;
                    queue.push_back((nx, nz, ni));
                }
            }
        }
        patch
    }

    fn get(&self, hx: i32, hz: i32) -> u16 {
        if hx < 0 || hz < 0 || hx >= self.width || hz >= self.depth {
            return UNSET_HEIGHT;
        }
        self.data[(hx + hz * self.width) as usize]
    }
}

/// Floor height near a local position, in local world units.
struct Sampler<'a> {
    patch: &'a HeightPatch,
    cell_size: f32,
    cell_height: f32,
    search_radius: i32,
}

impl Sampler<'_> {
    fn height(&self, fx: f32, fy: f32, fz: f32) -> f32 {
        let ics = 1.0 / self.cell_size;
        let ix = (fx * ics + 0.01).floor() as i32 - self.patch.xmin;
        let iz = (fz * ics + 0.01).floor() as i32 - self.patch.zmin;
        let ix = ix.clamp(0, self.patch.width - 1);
        let iz = iz.clamp(0, self.patch.depth - 1);
        let h = self.patch.get(ix, iz);
        if h != UNSET_HEIGHT {
            return f32::from(h) * self.cell_height;
        }
        // Nearest ring with data, then the height closest to the estimate.
        for radius in 1..=self.search_radius {
            let mut best: Option<f32> = None;
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs() != radius && dz.abs() != radius {
                        continue;
                    }
                    let h = self.patch.get(ix + dx, iz + dz);
                    if h == UNSET_HEIGHT {
                        continue;
                    }
                    let y = f32::from(h) * self.cell_height;
                    if best.is_none_or(|b| (y - fy).abs() < (b - fy).abs()) {
                        best = Some(y);
                    }
                }
            }
            if let Some(y) = best {
                return y;
            }
        }
        fy
    }
}

fn dist2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    (dx * dx + dz * dz).sqrt()
}

fn cross2(p1: [f32; 3], p2: [f32; 3], p3: [f32; 3]) -> f32 {
    let (u1, v1) = (p2[0] - p1[0], p2[2] - p1[2]);
    let (u2, v2) = (p3[0] - p1[0], p3[2] - p1[2]);
    u1 * v2 - v1 * u2
}

/// Squared 3D distance from `pt` to segment `p`–`q`.
fn dist_pt_seg_sq(pt: [f32; 3], p: [f32; 3], q: [f32; 3]) -> f32 {
    let pq = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let d = [pt[0] - p[0], pt[1] - p[1], pt[2] - p[2]];
    let len = pq[0] * pq[0] + pq[1] * pq[1] + pq[2] * pq[2];
    let mut t = pq[0] * d[0] + pq[1] * d[1] + pq[2] * d[2];
    if len > 0.0 {
        t /= len;
    }
    let t = t.clamp(0.0, 1.0);
    let e = [
        p[0] + t * pq[0] - pt[0],
        p[1] + t * pq[1] - pt[1],
        p[2] + t * pq[2] - pt[2],
    ];
    e[0] * e[0] + e[1] * e[1] + e[2] * e[2]
}

/// Squared XZ distance from `pt` to segment `p`–`q`.
fn dist_pt_seg_2d_sq(pt: [f32; 3], p: [f32; 3], q: [f32; 3]) -> f32 {
    dist_pt_seg_sq([pt[0], 0.0, pt[2]], [p[0], 0.0, p[2]], [q[0], 0.0, q[2]])
}

/// Signed XZ distance to the polygon: negative inside.
fn dist_to_poly(poly: &[[f32; 3]], p: [f32; 3]) -> f32 {
    let n = poly.len();
    let mut dmin = f32::MAX;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (vi, vj) = (poly[i], poly[j]);
        if (vi[2] > p[2]) != (vj[2] > p[2])
            && p[0] < (vj[0] - vi[0]) * (p[2] - vi[2]) / (vj[2] - vi[2]) + vi[0]
        {
            inside = !inside;
        }
        dmin = dmin.min(dist_pt_seg_2d_sq(p, vj, vi));
        j = i;
    }
    let d = dmin.sqrt();
    if inside { -d } else { d }
}

/// Vertical distance from `p` to the triangle under it, if any.
fn dist_pt_tri(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<f32> {
    let v0 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let v1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v2 = [p[0] - a[0], p[2] - a[2]];
    let dot00 = v0[0] * v0[0] + v0[2] * v0[2];
    let dot01 = v0[0] * v1[0] + v0[2] * v1[2];
    let dot02 = v0[0] * v2[0] + v0[2] * v2[1];
    let dot11 = v1[0] * v1[0] + v1[2] * v1[2];
    let dot12 = v1[0] * v2[0] + v1[2] * v2[1];
    let denom = dot00 * dot11 - dot01 * dot01;
    if denom.abs() < f32::EPSILON {
        return None;
    }
    let inv = 1.0 / denom;
    let u = (dot11 * dot02 - dot01 * dot12) * inv;
    let v = (dot00 * dot12 - dot01 * dot02) * inv;
    const EPS: f32 = 1e-4;
    (u >= -EPS && v >= -EPS && u + v <= 1.0 + EPS).then(|| {
        let y = a[1] + v0[1] * u + v1[1] * v;
        (y - p[1]).abs()
    })
}

fn dist_to_tri_mesh(p: [f32; 3], verts: &[[f32; 3]], tris: &[[usize; 3]]) -> Option<f32> {
    tris.iter()
        .filter_map(|t| dist_pt_tri(p, verts[t[0]], verts[t[1]], verts[t[2]]))
        .min_by(f32::total_cmp)
}

/// Smallest width of the polygon over all its edges.
fn poly_min_extent(poly: &[[f32; 3]]) -> f32 {
    let n = poly.len();
    let mut min = f32::MAX;
    for i in 0..n {
        let ni = (i + 1) % n;
        let max = (0..n)
            .filter(|&j| j != i && j != ni)
            .map(|j| dist_pt_seg_2d_sq(poly[j], poly[i], poly[ni]))
            .fold(0.0f32, f32::max);
        min = min.min(max);
    }
    min.sqrt()
}

fn jitter_x(i: usize) -> f32 {
    ((i as u32).wrapping_mul(0x8da6_b343) & 0xffff) as f32 / 65535.0 * 2.0 - 1.0
}

fn jitter_z(i: usize) -> f32 {
    ((i as u32).wrapping_mul(0xd816_3841) & 0xffff) as f32 / 65535.0 * 2.0 - 1.0
}

/// Fan triangulation of the hull, starting from the original vertex whose
/// ear has the shortest perimeter and always taking the shorter diagonal.
fn triangulate_hull(verts: &[[f32; 3]], hull: &[usize], poly_count: usize) -> Vec<[usize; 3]> {
    let n = hull.len();
    let next = |i: usize| (i + 1) % n;
    let prev = |i: usize| (i + n - 1) % n;
    let (mut start, mut left, mut right) = (0, 1, n - 1);
    let mut dmin = f32::MAX;
    for i in 0..n {
        if hull[i] >= poly_count {
            continue;
        }
        let (pi, ni) = (prev(i), next(i));
        let (pv, cv, nv) = (verts[hull[pi]], verts[hull[i]], verts[hull[ni]]);
        let d = dist2d(pv, cv) + dist2d(cv, nv) + dist2d(nv, pv);
        if d < dmin {
            start = i;
            left = ni;
            right = pi;
            dmin = d;
        }
    }
    let mut tris = vec![[hull[start], hull[left], hull[right]]];
    while next(left) != right {
        let (nleft, nright) = (next(left), prev(right));
        let (cvl, nvl) = (verts[hull[left]], verts[hull[nleft]]);
        let (cvr, nvr) = (verts[hull[right]], verts[hull[nright]]);
        let dleft = dist2d(cvl, nvl) + dist2d(nvl, cvr);
        let dright = dist2d(cvr, nvr) + dist2d(cvl, nvr);
        if dleft < dright {
            tris.push([hull[left], hull[nleft], hull[right]]);
            left = nleft;
        } else {
            tris.push([hull[left], hull[nright], hull[right]]);
            right = nright;
        }
    }
    tris
}

/// Edge `[s, t, left face, right face]` of the incremental Delaunay build.
type Edge = [i32; 4];

struct Delaunay<'a> {
    pts: &'a [[f32; 3]],
    edges: Vec<Edge>,
    faces: i32,
    max_edges: usize,
}

impl Delaunay<'_> {
    fn find_edge(&self, s: i32, t: i32) -> Option<usize> {
        self.edges
            .iter()
            .position(|e| (e[0] == s && e[1] == t) || (e[0] == t && e[1] == s))
    }

    fn add_edge(&mut self, s: i32, t: i32, l: i32, r: i32) -> bool {
        if self.edges.len() >= self.max_edges {
            return false;
        }
        if self.find_edge(s, t).is_none() {
            self.edges.push([s, t, l, r]);
        }
        true
    }

    fn update_left_face(&mut self, e: usize, s: i32, t: i32, f: i32) {
        let edge = &mut self.edges[e];
        if edge[0] == s && edge[1] == t && edge[2] == UNDEF {
            edge[2] = f;
        } else if edge[1] == s && edge[0] == t && edge[3] == UNDEF {
            edge[3] = f;
        }
    }

    fn overlaps(&self, s1: i32, t1: i32) -> bool {
        let p = |i: i32| self.pts[i as usize];
        self.edges.iter().any(|e| {
            let (s0, t0) = (e[0], e[1]);
            if s0 == s1 || s0 == t1 || t0 == s1 || t0 == t1 {
                return false;
            }
            let (a, b, c, d) = (p(s0), p(t0), p(s1), p(t1));
            let a1 = cross2(a, b, d);
            let a2 = cross2(a, b, c);
            if a1 * a2 < 0.0 {
                let a3 = cross2(c, d, a);
                let a4 = a3 + a2 - a1;
                if a3 * a4 < 0.0 {
                    return true;
                }
            }
            false
        })
    }

    fn circumcircle(&self, a: i32, b: i32, c: i32) -> ([f32; 3], f32) {
        let (p1, p2, p3) = (
            self.pts[a as usize],
            self.pts[b as usize],
            self.pts[c as usize],
        );
        let v2 = [p2[0] - p1[0], 0.0, p2[2] - p1[2]];
        let v3 = [p3[0] - p1[0], 0.0, p3[2] - p1[2]];
        let cp = cross2([0.0; 3], v2, v3);
        if cp.abs() > 1e-6 {
            let v2sq = v2[0] * v2[0] + v2[2] * v2[2];
            let v3sq = v3[0] * v3[0] + v3[2] * v3[2];
            let cx = (v2sq * v3[2] - v3sq * v2[2]) / (2.0 * cp);
            let cz = (v3sq * v2[0] - v2sq * v3[0]) / (2.0 * cp);
            let r = (cx * cx + cz * cz).sqrt();
            ([cx + p1[0], 0.0, cz + p1[2]], r)
        } else {
            (p1, 0.0)
        }
    }

    fn complete_facet(&mut self, e: usize) -> bool {
        let edge = self.edges[e];
        let (s, t) = if edge[2] == UNDEF {
            (edge[0], edge[1])
        } else if edge[3] == UNDEF {
            (edge[1], edge[0])
        } else {
            return true;
        };
        let npts = self.pts.len() as i32;
        let mut pt = npts;
        let mut circle = ([0.0f32; 3], -1.0f32);
        let tol = 0.001;
        for u in 0..npts {
            if u == s || u == t {
                continue;
            }
            if cross2(
                self.pts[s as usize],
                self.pts[t as usize],
                self.pts[u as usize],
            ) <= 1e-5
            {
                continue;
            }
            if circle.1 < 0.0 {
                pt = u;
                circle = self.circumcircle(s, t, u);
                continue;
            }
            let d = dist2d(circle.0, self.pts[u as usize]);
            if d > circle.1 * (1.0 + tol) {
                continue;
            }
            if d >= circle.1 * (1.0 - tol) && (self.overlaps(s, u) || self.overlaps(t, u)) {
                continue;
            }
            pt = u;
            circle = self.circumcircle(s, t, u);
        }
        if pt < npts {
            let face = self.faces;
            self.update_left_face(e, s, t, face);
            match self.find_edge(pt, s) {
                None => {
                    if !self.add_edge(pt, s, face, UNDEF) {
                        return false;
                    }
                }
                Some(k) => self.update_left_face(k, pt, s, face),
            }
            match self.find_edge(t, pt) {
                None => {
                    if !self.add_edge(t, pt, face, UNDEF) {
                        return false;
                    }
                }
                Some(k) => self.update_left_face(k, t, pt, face),
            }
            self.faces += 1;
        } else {
            self.update_left_face(e, s, t, HULL);
        }
        true
    }
}

fn delaunay_hull(pts: &[[f32; 3]], hull: &[usize]) -> Vec<[usize; 3]> {
    let mut dt = Delaunay {
        pts,
        edges: Vec::new(),
        faces: 0,
        max_edges: pts.len() * 10,
    };
    let n = hull.len();
    for i in 0..n {
        let j = (i + n - 1) % n;
        dt.add_edge(hull[j] as i32, hull[i] as i32, HULL, UNDEF);
    }
    let mut current = 0;
    while current < dt.edges.len() {
        if dt.edges[current][2] == UNDEF && !dt.complete_facet(current) {
            break;
        }
        if dt.edges[current][3] == UNDEF && !dt.complete_facet(current) {
            break;
        }
        current += 1;
    }

    let mut tris = vec![[UNDEF; 3]; dt.faces as usize];
    for e in &dt.edges {
        if e[3] >= 0 {
            let t = &mut tris[e[3] as usize];
            if t[0] == UNDEF {
                t[0] = e[0];
                t[1] = e[1];
            } else if t[0] == e[1] {
                t[2] = e[0];
            } else if t[1] == e[0] {
                t[2] = e[1];
            }
        }
        if e[2] >= 0 {
            let t = &mut tris[e[2] as usize];
            if t[0] == UNDEF {
                t[0] = e[1];
                t[1] = e[0];
            } else if t[0] == e[0] {
                t[2] = e[1];
            } else if t[1] == e[1] {
                t[2] = e[0];
            }
        }
    }
    tris.into_iter()
        .filter(|t| t.iter().all(|&v| v >= 0))
        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
        .collect()
}

/// Boundary flags of a triangle edge whose endpoints both lie on the hull
/// edge between consecutive hull vertices.
fn edge_on_hull(verts: &[[f32; 3]], a: usize, b: usize, poly: &[[f32; 3]]) -> bool {
    let n = poly.len();
    let thr = 0.001 * 0.001;
    (0..n).any(|i| {
        let (p, q) = (poly[(i + n - 1) % n], poly[i]);
        dist_pt_seg_2d_sq(verts[a], p, q) < thr && dist_pt_seg_2d_sq(verts[b], p, q) < thr
    })
}

/// Builds the detail triangles of one polygon, in coordinates local to
/// `origin` (the grid origin), and returns them in world space.
fn build_poly_detail(
    poly: &[[f32; 3]],
    params: &DetailParams,
    sampler: &Sampler<'_>,
) -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
    let nin = poly.len();
    let mut verts: Vec<[f32; 3]> = poly.to_vec();
    let mut hull: Vec<usize> = Vec::new();
    let sample_dist = params.sample_distance;
    let max_err_sq = params.sample_max_error * params.sample_max_error;
    let min_extent = poly_min_extent(poly);

    if sample_dist > 0.0 {
        let mut j = nin - 1;
        for i in 0..nin {
            let (mut vj, mut vi) = (poly[j], poly[i]);
            let swapped = if (vj[0] - vi[0]).abs() < 1e-6 {
                vj[2] > vi[2]
            } else {
                vj[0] > vi[0]
            };
            if swapped {
                std::mem::swap(&mut vj, &mut vi);
            }
            let d = [vi[0] - vj[0], vi[1] - vj[1], vi[2] - vj[2]];
            let len = (d[0] * d[0] + d[2] * d[2]).sqrt();
            let mut nn = 1 + (len / sample_dist).floor() as usize;
            nn = nn.min(MAX_VERTS_PER_EDGE - 1);
            if verts.len() + nn >= MAX_VERTS {
                nn = MAX_VERTS.saturating_sub(1 + verts.len()).max(1);
            }
            let edge: Vec<[f32; 3]> = (0..=nn)
                .map(|k| {
                    let u = k as f32 / nn as f32;
                    let p = [vj[0] + d[0] * u, vj[1] + d[1] * u, vj[2] + d[2] * u];
                    [p[0], sampler.height(p[0], p[1], p[2]), p[2]]
                })
                .collect();
            let mut idx = vec![0usize, nn];
            let mut k = 0;
            while k + 1 < idx.len() {
                let (a, b) = (idx[k], idx[k + 1]);
                let mut best: Option<(f32, usize)> = None;
                for (m, &p) in edge.iter().enumerate().take(b).skip(a + 1) {
                    let dev = dist_pt_seg_sq(p, edge[a], edge[b]);
                    if best.is_none_or(|(bd, _)| dev > bd) {
                        best = Some((dev, m));
                    }
                }
                match best {
                    Some((dev, m)) if dev > max_err_sq => idx.insert(k + 1, m),
                    _ => k += 1,
                }
            }
            hull.push(j);
            let inner = &idx[1..idx.len() - 1];
            if swapped {
                for &k in inner.iter().rev() {
                    hull.push(verts.len());
                    verts.push(edge[k]);
                }
            } else {
                for &k in inner {
                    hull.push(verts.len());
                    verts.push(edge[k]);
                }
            }
            j = i;
        }
    } else {
        hull.extend(0..nin);
    }

    if min_extent < sample_dist * 2.0 || sample_dist <= 0.0 {
        let tris = triangulate_hull(&verts, &hull, nin);
        return (verts, tris);
    }
    let mut tris = triangulate_hull(&verts, &hull, nin);

    // Interior samples on a grid, added one by one where the error is worst.
    let mut bmin = poly[0];
    let mut bmax = poly[0];
    for p in poly {
        for a in 0..3 {
            bmin[a] = bmin[a].min(p[a]);
            bmax[a] = bmax[a].max(p[a]);
        }
    }
    let x0 = (bmin[0] / sample_dist).floor() as i32;
    let x1 = (bmax[0] / sample_dist).ceil() as i32;
    let z0 = (bmin[2] / sample_dist).floor() as i32;
    let z1 = (bmax[2] / sample_dist).ceil() as i32;
    let mid_y = (bmax[1] + bmin[1]) * 0.5;
    let mut samples: Vec<([f32; 3], bool)> = Vec::new();
    for z in z0..z1 {
        for x in x0..x1 {
            let p = [x as f32 * sample_dist, mid_y, z as f32 * sample_dist];
            if dist_to_poly(poly, p) > -sample_dist * 0.5 {
                continue;
            }
            samples.push(([p[0], sampler.height(p[0], p[1], p[2]), p[2]], false));
        }
    }
    let jitter = sampler.cell_size * 0.1;
    for _ in 0..samples.len() {
        if verts.len() >= MAX_VERTS {
            break;
        }
        let mut best: Option<(f32, usize, [f32; 3])> = None;
        for (i, (s, added)) in samples.iter().enumerate() {
            if *added {
                continue;
            }
            let p = [
                s[0] + jitter_x(i) * jitter,
                s[1],
                s[2] + jitter_z(i) * jitter,
            ];
            let Some(d) = dist_to_tri_mesh(p, &verts, &tris) else {
                continue;
            };
            if best.is_none_or(|(bd, _, _)| d > bd) {
                best = Some((d, i, p));
            }
        }
        let Some((d, i, p)) = best else {
            break;
        };
        if d <= params.sample_max_error {
            break;
        }
        samples[i].1 = true;
        verts.push(p);
        let refined = delaunay_hull(&verts, &hull);
        if refined.is_empty() {
            verts.pop();
            break;
        }
        tris = refined;
    }
    tris.truncate(MAX_TRIS);
    (verts, tris)
}

pub(crate) fn build_detail(
    chf: &CompactHeightfield,
    mesh: &RawPolyMesh,
    params: &DetailParams,
) -> Vec<DetailSubmesh> {
    let (cs, ch) = (chf.cell_size, chf.cell_height);
    let origin = chf.bmin;
    mesh.polygons
        .iter()
        .map(|polygon| {
            let voxel: Vec<[i32; 3]> = polygon
                .vertices
                .iter()
                .map(|&v| mesh.vertices[v as usize])
                .collect();
            // Local coordinates: X/Z from the grid origin, Y in world units
            // above it.
            let local: Vec<[f32; 3]> = voxel
                .iter()
                .map(|v| [v[0] as f32 * cs, v[1] as f32 * ch, v[2] as f32 * cs])
                .collect();
            let patch = HeightPatch::new(chf, &voxel, polygon.region);
            let sampler = Sampler {
                patch: &patch,
                cell_size: cs,
                cell_height: ch,
                search_radius: params.height_search_radius,
            };
            let (verts, tris) = build_poly_detail(&local, params, &sampler);
            let triangles = tris
                .iter()
                .map(|t| {
                    let mut flags = 0u8;
                    for k in 0..3 {
                        if edge_on_hull(&verts, t[k], t[(k + 1) % 3], &local) {
                            flags |= DETAIL_EDGE_BOUNDARY << (k * 2);
                        }
                    }
                    [t[0] as u8, t[1] as u8, t[2] as u8, flags]
                })
                .collect();
            let vertices = verts
                .iter()
                .map(|v| [v[0] + origin[0], v[1] + origin[1], v[2] + origin[2]])
                .collect();
            DetailSubmesh {
                vertices,
                triangles,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delaunay_covers_a_square_with_a_centre_point() {
        let pts = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 2.0],
            [2.0, 0.0, 2.0],
            [2.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ];
        let tris = delaunay_hull(&pts, &[0, 1, 2, 3]);
        assert_eq!(tris.len(), 4);
        let area: f32 = tris
            .iter()
            .map(|t| cross2(pts[t[0]], pts[t[1]], pts[t[2]]).abs() * 0.5)
            .sum();
        assert!((area - 4.0).abs() < 1e-4);
    }

    #[test]
    fn hull_fan_has_n_minus_two_triangles() {
        let pts = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 3.0],
            [1.0, 0.0, 4.0],
            [3.0, 0.0, 3.0],
            [3.0, 0.0, 0.0],
        ];
        let tris = triangulate_hull(&pts, &[0, 1, 2, 3, 4], 5);
        assert_eq!(tris.len(), 3);
    }
}
