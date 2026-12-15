//! Convex polygons built from region outlines.

use std::collections::BTreeMap;

use crate::contour::{Contour, ContourVertex};

const EAR: u32 = 0x8000_0000;
const INDEX_MASK: u32 = 0x0fff_ffff;

#[derive(Clone, Debug, Default)]
pub(crate) struct RawPolyMesh {
    /// Vertices in voxel units.
    pub vertices: Vec<[i32; 3]>,
    pub polygons: Vec<RawPolygon>,
    pub triangulation_failures: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct RawPolygon {
    pub vertices: Vec<u32>,
    pub neighbors: Vec<Option<u32>>,
    pub region: u16,
    pub area: u8,
}

pub(crate) fn build_poly_mesh(contours: &[Contour], max_verts: usize) -> RawPolyMesh {
    let mut mesh = RawPolyMesh::default();
    let mut lookup: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();

    for contour in contours {
        let verts = &contour.vertices;
        if verts.len() < 3 {
            continue;
        }
        let mut indices: Vec<u32> = (0..verts.len() as u32).collect();
        let (triangles, complete) = triangulate(verts, &mut indices);
        if !complete {
            mesh.triangulation_failures += 1;
        }
        let global: Vec<u32> = verts
            .iter()
            .map(|v| add_vertex(&mut mesh.vertices, &mut lookup, [v[0], v[1], v[2]]))
            .collect();

        let mut polys: Vec<Vec<u32>> = triangles
            .iter()
            .map(|t| [global[t[0]], global[t[1]], global[t[2]]])
            .filter(|t| t[0] != t[1] && t[0] != t[2] && t[1] != t[2])
            .map(|t| t.to_vec())
            .collect();

        if max_verts > 3 {
            merge_polygons(&mut polys, &mesh.vertices, max_verts);
        }
        for vertices in polys {
            let n = vertices.len();
            mesh.polygons.push(RawPolygon {
                vertices,
                neighbors: vec![None; n],
                region: contour.region,
                area: contour.area,
            });
        }
    }
    build_adjacency(&mut mesh.polygons);
    mesh
}

/// Shares vertices with the same column corner whose heights differ by at
/// most two voxels.
fn add_vertex(
    vertices: &mut Vec<[i32; 3]>,
    lookup: &mut BTreeMap<(i32, i32), Vec<u32>>,
    v: [i32; 3],
) -> u32 {
    let bucket = lookup.entry((v[0], v[2])).or_default();
    for &index in bucket.iter() {
        if (vertices[index as usize][1] - v[1]).abs() <= 2 {
            return index;
        }
    }
    let index = vertices.len() as u32;
    vertices.push(v);
    bucket.push(index);
    index
}

fn area2(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> i64 {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[2]) - i64::from(a[2]))
        - (i64::from(c[0]) - i64::from(a[0])) * (i64::from(b[2]) - i64::from(a[2]))
}

fn left(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) < 0
}

fn left_on(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) <= 0
}

fn collinear(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) == 0
}

fn same_xz(a: &ContourVertex, b: &ContourVertex) -> bool {
    a[0] == b[0] && a[2] == b[2]
}

fn intersect_prop(
    a: &ContourVertex,
    b: &ContourVertex,
    c: &ContourVertex,
    d: &ContourVertex,
) -> bool {
    if collinear(a, b, c) || collinear(a, b, d) || collinear(c, d, a) || collinear(c, d, b) {
        return false;
    }
    (left(a, b, c) ^ left(a, b, d)) && (left(c, d, a) ^ left(c, d, b))
}

fn between(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    if !collinear(a, b, c) {
        return false;
    }
    let axis = if a[0] != b[0] { 0 } else { 2 };
    (a[axis] <= c[axis] && c[axis] <= b[axis]) || (a[axis] >= c[axis] && c[axis] >= b[axis])
}

fn intersect(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex, d: &ContourVertex) -> bool {
    intersect_prop(a, b, c, d)
        || between(a, b, c)
        || between(a, b, d)
        || between(c, d, a)
        || between(c, d, b)
}

struct Ring<'a> {
    verts: &'a [ContourVertex],
    indices: &'a [u32],
    n: usize,
}

impl Ring<'_> {
    fn next(&self, i: usize) -> usize {
        if i + 1 >= self.n { 0 } else { i + 1 }
    }

    fn prev(&self, i: usize) -> usize {
        if i == 0 { self.n - 1 } else { i - 1 }
    }

    fn v(&self, i: usize) -> &ContourVertex {
        &self.verts[(self.indices[i] & INDEX_MASK) as usize]
    }

    /// The segment `i`–`j` crosses no polygon edge.
    fn diagonalie(&self, i: usize, j: usize, loose: bool) -> bool {
        let d0 = self.v(i);
        let d1 = self.v(j);
        for k in 0..self.n {
            let k1 = self.next(k);
            if k == i || k1 == i || k == j || k1 == j {
                continue;
            }
            let p0 = self.v(k);
            let p1 = self.v(k1);
            if same_xz(d0, p0) || same_xz(d1, p0) || same_xz(d0, p1) || same_xz(d1, p1) {
                continue;
            }
            let crosses = if loose {
                intersect_prop(d0, d1, p0, p1)
            } else {
                intersect(d0, d1, p0, p1)
            };
            if crosses {
                return false;
            }
        }
        true
    }

    /// The segment `i`–`j` leaves vertex `i` towards the polygon interior.
    fn in_cone(&self, i: usize, j: usize, loose: bool) -> bool {
        let pi = self.v(i);
        let pj = self.v(j);
        let pi1 = self.v(self.next(i));
        let pin1 = self.v(self.prev(i));
        if left_on(pin1, pi, pi1) {
            if loose {
                return left_on(pi, pj, pin1) && left_on(pj, pi, pi1);
            }
            return left(pi, pj, pin1) && left(pj, pi, pi1);
        }
        !(left_on(pi, pj, pi1) && left_on(pj, pi, pin1))
    }

    fn diagonal(&self, i: usize, j: usize, loose: bool) -> bool {
        self.in_cone(i, j, loose) && self.diagonalie(i, j, loose)
    }
}

/// Ear clipping that always removes the ear with the shortest new edge.
/// Returns the triangles found and whether the outline was fully covered.
fn triangulate(verts: &[ContourVertex], indices: &mut [u32]) -> (Vec<[usize; 3]>, bool) {
    let mut n = indices.len();
    let mut triangles = Vec::with_capacity(n.saturating_sub(2));
    for i in 0..n {
        let ring = Ring { verts, indices, n };
        let i1 = ring.next(i);
        let i2 = ring.next(i1);
        if ring.diagonal(i, i2, false) {
            indices[i1] |= EAR;
        }
    }

    while n > 3 {
        let mut best: Option<(i64, usize)> = None;
        for loose in [false, true] {
            let ring = Ring { verts, indices, n };
            for i in 0..n {
                let i1 = ring.next(i);
                let eligible = if loose {
                    ring.diagonal(i, ring.next(i1), true)
                } else {
                    indices[i1] & EAR != 0
                };
                if !eligible {
                    continue;
                }
                let p0 = ring.v(i);
                let p2 = ring.v(ring.next(i1));
                let dx = i64::from(p2[0] - p0[0]);
                let dz = i64::from(p2[2] - p0[2]);
                let len = dx * dx + dz * dz;
                if best.is_none_or(|(l, _)| len < l) {
                    best = Some((len, i));
                }
            }
            if best.is_some() {
                break;
            }
        }
        let Some((_, mut i)) = best else {
            return (triangles, false);
        };

        let ring = Ring { verts, indices, n };
        let mut i1 = ring.next(i);
        let i2 = ring.next(i1);
        triangles.push([
            (indices[i] & INDEX_MASK) as usize,
            (indices[i1] & INDEX_MASK) as usize,
            (indices[i2] & INDEX_MASK) as usize,
        ]);
        n -= 1;
        for k in i1..n {
            indices[k] = indices[k + 1];
        }
        if i1 >= n {
            i1 = 0;
        }
        let ring = Ring { verts, indices, n };
        i = ring.prev(i1);
        let prev_ear = ring.diagonal(ring.prev(i), i1, false);
        let next_ear = ring.diagonal(i, ring.next(i1), false);
        indices[i] = if prev_ear {
            indices[i] | EAR
        } else {
            indices[i] & !EAR
        };
        indices[i1] = if next_ear {
            indices[i1] | EAR
        } else {
            indices[i1] & !EAR
        };
    }
    triangles.push([
        (indices[0] & INDEX_MASK) as usize,
        (indices[1] & INDEX_MASK) as usize,
        (indices[2] & INDEX_MASK) as usize,
    ]);
    (triangles, true)
}

fn uleft(a: [i32; 3], b: [i32; 3], c: [i32; 3]) -> bool {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[2]) - i64::from(a[2]))
        - (i64::from(c[0]) - i64::from(a[0])) * (i64::from(b[2]) - i64::from(a[2]))
        < 0
}

/// Squared length of the shared edge if merging keeps the polygon convex
/// and within `max_verts`, with the shared edge position in each polygon.
fn merge_value(
    pa: &[u32],
    pb: &[u32],
    verts: &[[i32; 3]],
    max_verts: usize,
) -> Option<(i64, usize, usize)> {
    let na = pa.len();
    let nb = pb.len();
    if na + nb - 2 > max_verts {
        return None;
    }
    let mut shared = None;
    'search: for i in 0..na {
        let (a0, a1) = ordered(pa[i], pa[(i + 1) % na]);
        for j in 0..nb {
            if ordered(pb[j], pb[(j + 1) % nb]) == (a0, a1) {
                shared = Some((i, j));
                break 'search;
            }
        }
    }
    let (ea, eb) = shared?;
    let v = |i: u32| verts[i as usize];
    if !uleft(v(pa[(ea + na - 1) % na]), v(pa[ea]), v(pb[(eb + 2) % nb])) {
        return None;
    }
    if !uleft(v(pb[(eb + nb - 1) % nb]), v(pb[eb]), v(pa[(ea + 2) % na])) {
        return None;
    }
    let a = v(pa[ea]);
    let b = v(pa[(ea + 1) % na]);
    let dx = i64::from(a[0] - b[0]);
    let dz = i64::from(a[2] - b[2]);
    Some((dx * dx + dz * dz, ea, eb))
}

fn ordered(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

/// Greedily merges the pair with the longest shared edge until no merge
/// keeps a convex polygon.
fn merge_polygons(polys: &mut Vec<Vec<u32>>, verts: &[[i32; 3]], max_verts: usize) {
    loop {
        let mut best: Option<(i64, usize, usize, usize, usize)> = None;
        for j in 0..polys.len() {
            for k in j + 1..polys.len() {
                let candidate = merge_value(&polys[j], &polys[k], verts, max_verts);
                if let Some((value, ea, eb)) =
                    candidate.filter(|&(value, _, _)| best.is_none_or(|b| value > b.0))
                {
                    best = Some((value, j, k, ea, eb));
                }
            }
        }
        let Some((_, j, k, ea, eb)) = best else {
            return;
        };
        let pa = &polys[j];
        let pb = &polys[k];
        let (na, nb) = (pa.len(), pb.len());
        let mut merged = Vec::with_capacity(na + nb - 2);
        merged.extend((0..na - 1).map(|i| pa[(ea + 1 + i) % na]));
        merged.extend((0..nb - 1).map(|i| pb[(eb + 1 + i) % nb]));
        polys[j] = merged;
        polys.swap_remove(k);
    }
}

fn build_adjacency(polygons: &mut [RawPolygon]) {
    let mut edges: BTreeMap<(u32, u32), Vec<(u32, usize)>> = BTreeMap::new();
    for (p, poly) in polygons.iter().enumerate() {
        let n = poly.vertices.len();
        for e in 0..n {
            let key = ordered(poly.vertices[e], poly.vertices[(e + 1) % n]);
            edges.entry(key).or_default().push((p as u32, e));
        }
    }
    for owners in edges.values() {
        if let [(pa, ea), (pb, eb)] = owners[..] {
            polygons[pa as usize].neighbors[ea] = Some(pb);
            polygons[pb as usize].neighbors[eb] = Some(pa);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_outline_triangulates_completely() {
        // An L shape in the winding produced by the outline tracer.
        let outline: Vec<ContourVertex> = [[0, 0], [0, 4], [4, 4], [4, 2], [2, 2], [2, 0]]
            .iter()
            .map(|&[x, z]| [x, 0, z, 0])
            .collect();
        let mut indices: Vec<u32> = (0..outline.len() as u32).collect();
        let (triangles, complete) = triangulate(&outline, &mut indices);
        assert!(complete);
        assert_eq!(triangles.len(), 4);
    }
}
