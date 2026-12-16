//! Static triangle geometry: indexed meshes with a bounding-volume hierarchy, and the
//! shared triangle helpers used by meshes and height fields.

use super::RigidError;
use super::math::{Aabb, axis, max_v, min_v};
use extrem_math::Vec3;
use std::collections::BTreeMap;

/// Edges whose two faces differ by less than this angle (cosine) are treated as flat.
pub(crate) const FLAT_EDGE_COS: f32 = 0.996_194_7; // 5 degrees

const LEAF_SIZE: usize = 4;

pub(crate) fn triangle_normal(t: &[Vec3; 3]) -> Vec3 {
    (t[1] - t[0]).cross(t[2] - t[0]).normalized()
}

pub(crate) fn triangle_aabb(t: &[Vec3; 3]) -> Aabb {
    Aabb::new(
        min_v(min_v(t[0], t[1]), t[2]),
        max_v(max_v(t[0], t[1]), t[2]),
    )
}

/// Whether the edge shared by a face (normal `n_self`) and a neighbour is a real convex crease.
/// `edge_point` lies on the edge; `far_neighbour` is the neighbour vertex off the edge.
pub(crate) fn edge_is_active(
    n_self: Vec3,
    n_neighbour: Vec3,
    edge_point: Vec3,
    far_neighbour: Vec3,
) -> bool {
    if n_self.dot(n_neighbour) > FLAT_EDGE_COS {
        return false;
    }
    // Concave creases never produce a normal other than a face normal.
    n_self.dot(far_neighbour - edge_point) < 0.0
}

/// Two-sided ray / triangle test for `origin + t * dir`, `t` in `[0, 1]`. Returns `t` and
/// whether the triangle was hit on its front face.
pub(crate) fn ray_triangle(origin: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<(f32, bool)> {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() <= 1.0e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let hit = e2.dot(q) * inv;
    (0.0..=1.0).contains(&hit).then_some((hit, det > 0.0))
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    aabb: Aabb,
    /// Leaf: first index into `order`; inner: index of the left child (right is `left + 1`).
    start: u32,
    /// Number of triangles for a leaf, `0` for an inner node.
    count: u32,
}

/// Indexed triangle mesh for static or kinematic bodies. Triangles are counter-clockwise when
/// seen from their solid side's exterior; contacts are only generated on front faces.
#[derive(Clone, Debug, PartialEq)]
pub struct TriangleMesh {
    positions: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    /// Bit `e` set when edge `e` (`v[e]` to `v[(e + 1) % 3]`) is an active crease.
    active_edges: Vec<u8>,
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl TriangleMesh {
    pub fn new(positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<Self, RigidError> {
        if positions.is_empty()
            || triangles.is_empty()
            || u32::try_from(triangles.len()).is_err()
            || positions.iter().any(|p| !p.is_finite())
            || triangles
                .iter()
                .any(|t| t.iter().any(|&i| i as usize >= positions.len()))
        {
            return Err(RigidError::InvalidShape);
        }
        // Weld identical positions so adjacency survives split vertices.
        let mut canonical: BTreeMap<[u32; 3], u32> = BTreeMap::new();
        let mut welded = Vec::with_capacity(positions.len());
        for (i, p) in positions.iter().enumerate() {
            let key = [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
            welded.push(*canonical.entry(key).or_insert(i as u32));
        }
        let mut edges: BTreeMap<(u32, u32), Vec<(u32, usize)>> = BTreeMap::new();
        for (ti, t) in triangles.iter().enumerate() {
            for e in 0..3 {
                let a = welded[t[e] as usize];
                let b = welded[t[(e + 1) % 3] as usize];
                edges
                    .entry((a.min(b), a.max(b)))
                    .or_default()
                    .push((ti as u32, e));
            }
        }
        let tri = |ti: u32| {
            let t = triangles[ti as usize];
            [
                positions[t[0] as usize],
                positions[t[1] as usize],
                positions[t[2] as usize],
            ]
        };
        let mut active_edges = vec![0b111_u8; triangles.len()];
        for users in edges.values() {
            if users.len() != 2 {
                continue;
            }
            let (t0, e0) = users[0];
            let (t1, e1) = users[1];
            let (v0, v1) = (tri(t0), tri(t1));
            let (n0, n1) = (triangle_normal(&v0), triangle_normal(&v1));
            if n0 == Vec3::ZERO || n1 == Vec3::ZERO {
                continue;
            }
            let far1 = v1[(e1 + 2) % 3];
            let far0 = v0[(e0 + 2) % 3];
            if !edge_is_active(n0, n1, v0[e0], far1) {
                active_edges[t0 as usize] &= !(1 << e0);
            }
            if !edge_is_active(n1, n0, v1[e1], far0) {
                active_edges[t1 as usize] &= !(1 << e1);
            }
        }
        let mut mesh = Self {
            positions: positions.to_vec(),
            triangles: triangles.to_vec(),
            active_edges,
            nodes: Vec::new(),
            order: (0..triangles.len() as u32).collect(),
        };
        mesh.build_tree();
        Ok(mesh)
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    pub(crate) fn triangle(&self, index: u32) -> [Vec3; 3] {
        let t = self.triangles[index as usize];
        [
            self.positions[t[0] as usize],
            self.positions[t[1] as usize],
            self.positions[t[2] as usize],
        ]
    }

    pub(crate) fn active_edges(&self, index: u32) -> u8 {
        self.active_edges[index as usize]
    }

    pub fn local_aabb(&self) -> Aabb {
        self.nodes[0].aabb
    }

    fn build_tree(&mut self) {
        let centroids: Vec<Vec3> = (0..self.triangles.len() as u32)
            .map(|i| {
                let t = self.triangle(i);
                (t[0] + t[1] + t[2]) / 3.0
            })
            .collect();
        let bounds: Vec<Aabb> = (0..self.triangles.len() as u32)
            .map(|i| triangle_aabb(&self.triangle(i)))
            .collect();
        self.nodes.push(Node {
            aabb: bounds[0],
            start: 0,
            count: 0,
        });
        // (node, first, count)
        let mut stack = vec![(0usize, 0usize, self.order.len())];
        while let Some((node, first, count)) = stack.pop() {
            let slice = &mut self.order[first..first + count];
            let mut aabb = bounds[slice[0] as usize];
            let mut cmin = centroids[slice[0] as usize];
            let mut cmax = cmin;
            for &i in slice.iter() {
                let b = bounds[i as usize];
                aabb = Aabb::new(min_v(aabb.min, b.min), max_v(aabb.max, b.max));
                cmin = min_v(cmin, centroids[i as usize]);
                cmax = max_v(cmax, centroids[i as usize]);
            }
            self.nodes[node].aabb = aabb;
            if count <= LEAF_SIZE {
                self.nodes[node].start = first as u32;
                self.nodes[node].count = count as u32;
                continue;
            }
            let extent = cmax - cmin;
            let split_axis = if extent.x >= extent.y && extent.x >= extent.z {
                0
            } else if extent.y >= extent.z {
                1
            } else {
                2
            };
            slice.sort_by(|&a, &b| {
                axis(centroids[a as usize], split_axis)
                    .total_cmp(&axis(centroids[b as usize], split_axis))
                    .then(a.cmp(&b))
            });
            let half = count / 2;
            let left = self.nodes.len();
            let placeholder = Node {
                aabb,
                start: 0,
                count: 0,
            };
            self.nodes.push(placeholder.clone());
            self.nodes.push(placeholder);
            self.nodes[node].start = left as u32;
            self.nodes[node].count = 0;
            stack.push((left + 1, first + half, count - half));
            stack.push((left, first, half));
        }
    }

    /// Indices of triangles whose bounds overlap `query`, in a fixed order.
    pub(crate) fn query(&self, query: &Aabb, out: &mut Vec<u32>) {
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            if !node.aabb.overlaps(query) {
                continue;
            }
            if node.count > 0 {
                for &t in &self.order[node.start as usize..(node.start + node.count) as usize] {
                    if triangle_aabb(&self.triangle(t)).overlaps(query) {
                        out.push(t);
                    }
                }
            } else {
                stack.push(node.start as usize + 1);
                stack.push(node.start as usize);
            }
        }
    }

    /// Closest front-face hit of `origin + t * dir`, `t` in `[0, 1]`, in mesh space.
    pub(crate) fn cast_ray(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let mut best: Option<(f32, u32)> = None;
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            let limit = best.map_or(1.0, |b| b.0);
            if node.aabb.ray_entry(origin, dir, limit).is_none() {
                continue;
            }
            if node.count > 0 {
                for &t in &self.order[node.start as usize..(node.start + node.count) as usize] {
                    if let Some((hit, front)) = ray_triangle(origin, dir, &self.triangle(t)) {
                        let better = match best {
                            None => true,
                            Some((bt, bi)) => hit < bt || (hit == bt && t < bi),
                        };
                        if front && better {
                            best = Some((hit, t));
                        }
                    }
                }
            } else {
                stack.push(node.start as usize + 1);
                stack.push(node.start as usize);
            }
        }
        best.map(|(t, i)| (t, triangle_normal(&self.triangle(i))))
    }
}
