//! World-space triangles and a bounding volume hierarchy built with a binned
//! surface-area heuristic. Construction is sequential and fully deterministic.
use crate::geometry::Material;
use crate::scene::Scene;
use extrem_math::Vec3;

const BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const STACK: usize = 64;

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    /// Unit direction.
    pub direction: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub t: f32,
    /// Barycentric weights of vertices 1 and 2.
    pub u: f32,
    pub v: f32,
    pub triangle: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Triangle {
    pub v0: Vec3,
    pub e1: Vec3,
    pub e2: Vec3,
    pub normals: [Vec3; 3],
    pub material: u32,
}

impl Triangle {
    fn bounds(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        b.grow(self.v0);
        b.grow(self.v0 + self.e1);
        b.grow(self.v0 + self.e2);
        b
    }

    fn centroid(&self) -> Vec3 {
        self.v0 + (self.e1 + self.e2) * (1.0 / 3.0)
    }

    /// Geometric unit normal, oriented like the counter-clockwise winding.
    pub fn geometric_normal(&self) -> Vec3 {
        self.e1.cross(self.e2).normalized()
    }

    pub fn shading_normal(&self, u: f32, v: f32) -> Vec3 {
        let n = self.normals[0] * (1.0 - u - v) + self.normals[1] * u + self.normals[2] * v;
        if n.length_squared() > 1e-12 {
            n.normalized()
        } else {
            self.geometric_normal()
        }
    }

    #[inline]
    fn intersect(&self, ray: &Ray, t_max: f32) -> Option<(f32, f32, f32)> {
        let p = ray.direction.cross(self.e2);
        let det = self.e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let s = ray.origin - self.v0;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(self.e1);
        let v = ray.direction.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = self.e2.dot(q) * inv;
        (t > 0.0 && t < t_max).then_some((t, u, v))
    }
}

#[derive(Clone, Copy, Debug)]
struct Aabb {
    min: Vec3,
    max: Vec3,
}

impl Aabb {
    const EMPTY: Self = Self {
        min: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
        max: Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
    };

    fn grow(&mut self, p: Vec3) {
        self.min = Vec3::new(
            self.min.x.min(p.x),
            self.min.y.min(p.y),
            self.min.z.min(p.z),
        );
        self.max = Vec3::new(
            self.max.x.max(p.x),
            self.max.y.max(p.y),
            self.max.z.max(p.z),
        );
    }

    fn merge(&mut self, other: &Self) {
        self.grow(other.min);
        self.grow(other.max);
    }

    fn area(&self) -> f32 {
        let d = self.max - self.min;
        if d.x < 0.0 {
            return 0.0;
        }
        2.0 * (d.x * d.y + d.y * d.z + d.z * d.x)
    }

    #[inline]
    fn hit(&self, origin: Vec3, inv: Vec3, t_max: f32) -> Option<f32> {
        let tx1 = (self.min.x - origin.x) * inv.x;
        let tx2 = (self.max.x - origin.x) * inv.x;
        let ty1 = (self.min.y - origin.y) * inv.y;
        let ty2 = (self.max.y - origin.y) * inv.y;
        let tz1 = (self.min.z - origin.z) * inv.z;
        let tz2 = (self.max.z - origin.z) * inv.z;
        let near = tx1.min(tx2).max(ty1.min(ty2)).max(tz1.min(tz2)).max(0.0);
        let far = tx1.max(tx2).min(ty1.max(ty2)).min(tz1.max(tz2)).min(t_max);
        (near <= far).then_some(near)
    }
}

fn axis(v: Vec3, a: usize) -> f32 {
    match a {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    bounds: Aabb,
    /// First triangle for a leaf, left child for an interior node.
    first: u32,
    /// Triangle count; zero marks an interior node whose right child is `first + 1`.
    count: u32,
}

/// Acceleration structure over every triangle of a scene.
pub struct Bvh {
    pub(crate) triangles: Vec<Triangle>,
    pub(crate) materials: Vec<Material>,
    nodes: Vec<Node>,
}

impl Bvh {
    pub fn build(scene: &Scene) -> Self {
        let mut triangles = Vec::with_capacity(scene.triangle_count());
        let mut materials = Vec::with_capacity(scene.objects.len());
        for (index, object) in scene.objects.iter().enumerate() {
            materials.push(object.material);
            let shape = &object.shape;
            let positions: Vec<Vec3> = shape
                .positions
                .iter()
                .map(|&p| object.world_position(p))
                .collect();
            let normals: Vec<Vec3> = shape
                .normals
                .iter()
                .map(|&n| object.world_normal(n))
                .collect();
            for tri in shape.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                let t = Triangle {
                    v0: positions[a],
                    e1: positions[b] - positions[a],
                    e2: positions[c] - positions[a],
                    normals: [normals[a], normals[b], normals[c]],
                    material: index as u32,
                };
                // Degenerate triangles can never be hit; drop them.
                if t.e1.cross(t.e2).length_squared() > 1e-20 {
                    triangles.push(t);
                }
            }
        }
        let mut bvh = Self {
            triangles,
            materials,
            nodes: Vec::new(),
        };
        let count = bvh.triangles.len();
        let centroids: Vec<Vec3> = bvh.triangles.iter().map(Triangle::centroid).collect();
        let mut order: Vec<u32> = (0..count as u32).collect();
        bvh.nodes.push(Node {
            bounds: Aabb::EMPTY,
            first: 0,
            count: count as u32,
        });
        bvh.subdivide(0, &mut order, &centroids);
        let triangles = order.iter().map(|&i| bvh.triangles[i as usize]).collect();
        bvh.triangles = triangles;
        bvh
    }

    fn subdivide(&mut self, node: usize, order: &mut [u32], centroids: &[Vec3]) {
        let first = self.nodes[node].first as usize;
        let count = self.nodes[node].count as usize;
        let range = &order[first..first + count];
        let mut bounds = Aabb::EMPTY;
        let mut centre_bounds = Aabb::EMPTY;
        for &i in range {
            bounds.merge(&self.triangles[i as usize].bounds());
            centre_bounds.grow(centroids[i as usize]);
        }
        self.nodes[node].bounds = bounds;
        if count <= LEAF_SIZE {
            return;
        }
        // Binned surface-area heuristic over the three axes.
        let mut best = (f32::INFINITY, 0usize, 0.0f32);
        for a in 0..3 {
            let lo = axis(centre_bounds.min, a);
            let hi = axis(centre_bounds.max, a);
            if hi - lo <= 1e-9 {
                continue;
            }
            let scale = BINS as f32 / (hi - lo);
            let mut bins = [(Aabb::EMPTY, 0u32); BINS];
            for &i in range {
                let b = (((axis(centroids[i as usize], a) - lo) * scale) as usize).min(BINS - 1);
                bins[b].0.merge(&self.triangles[i as usize].bounds());
                bins[b].1 += 1;
            }
            let mut left_area = [0.0; BINS - 1];
            let mut left_count = [0u32; BINS - 1];
            let mut acc = (Aabb::EMPTY, 0u32);
            for k in 0..BINS - 1 {
                acc.0.merge(&bins[k].0);
                acc.1 += bins[k].1;
                left_area[k] = acc.0.area();
                left_count[k] = acc.1;
            }
            let mut acc = (Aabb::EMPTY, 0u32);
            for k in (1..BINS).rev() {
                acc.0.merge(&bins[k].0);
                acc.1 += bins[k].1;
                let cost =
                    left_count[k - 1] as f32 * left_area[k - 1] + acc.1 as f32 * acc.0.area();
                if left_count[k - 1] > 0 && acc.1 > 0 && cost < best.0 {
                    best = (cost, a, lo + k as f32 / scale);
                }
            }
        }
        if best.0 >= count as f32 * bounds.area() && count <= 16 {
            return;
        }
        let range = &mut order[first..first + count];
        let mut mid = if best.0.is_finite() {
            partition(range, |i| axis(centroids[i as usize], best.1) < best.2)
        } else {
            0
        };
        if mid == 0 || mid == count {
            // Coincident centroids: split by index so recursion terminates.
            mid = count / 2;
        }
        let left = self.nodes.len();
        self.nodes.push(Node {
            bounds: Aabb::EMPTY,
            first: first as u32,
            count: mid as u32,
        });
        self.nodes.push(Node {
            bounds: Aabb::EMPTY,
            first: (first + mid) as u32,
            count: (count - mid) as u32,
        });
        self.nodes[node].first = left as u32;
        self.nodes[node].count = 0;
        self.subdivide(left, order, centroids);
        self.subdivide(left + 1, order, centroids);
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Closest hit strictly before `t_max`.
    pub fn intersect(&self, ray: &Ray, mut t_max: f32) -> Option<Hit> {
        let inv = inv_direction(ray.direction);
        let mut best = None;
        let mut stack = [0u32; STACK];
        let mut top = 0usize;
        let mut node = 0usize;
        self.nodes[0].bounds.hit(ray.origin, inv, t_max)?;
        loop {
            let n = &self.nodes[node];
            if n.count > 0 {
                let first = n.first as usize;
                for (offset, tri) in self.triangles[first..first + n.count as usize]
                    .iter()
                    .enumerate()
                {
                    if let Some((t, u, v)) = tri.intersect(ray, t_max) {
                        t_max = t;
                        best = Some(Hit {
                            t,
                            u,
                            v,
                            triangle: (first + offset) as u32,
                        });
                    }
                }
            } else {
                let a = n.first as usize;
                let b = a + 1;
                let ha = self.nodes[a].bounds.hit(ray.origin, inv, t_max);
                let hb = self.nodes[b].bounds.hit(ray.origin, inv, t_max);
                match (ha, hb) {
                    (Some(ta), Some(tb)) => {
                        let (near, far) = if ta <= tb { (a, b) } else { (b, a) };
                        if top < STACK {
                            stack[top] = far as u32;
                            top += 1;
                        }
                        node = near;
                        continue;
                    }
                    (Some(_), None) => {
                        node = a;
                        continue;
                    }
                    (None, Some(_)) => {
                        node = b;
                        continue;
                    }
                    (None, None) => {}
                }
            }
            if top == 0 {
                return best;
            }
            top -= 1;
            node = stack[top] as usize;
        }
    }

    /// Any hit strictly before `t_max`.
    pub fn occluded(&self, ray: &Ray, t_max: f32) -> bool {
        let inv = inv_direction(ray.direction);
        let mut stack = [0u32; STACK];
        let mut top = 1usize;
        while top > 0 {
            top -= 1;
            let n = &self.nodes[stack[top] as usize];
            if n.bounds.hit(ray.origin, inv, t_max).is_none() {
                continue;
            }
            if n.count > 0 {
                let first = n.first as usize;
                if self.triangles[first..first + n.count as usize]
                    .iter()
                    .any(|tri| tri.intersect(ray, t_max).is_some())
                {
                    return true;
                }
            } else if top + 2 <= STACK {
                stack[top] = n.first;
                stack[top + 1] = n.first + 1;
                top += 2;
            }
        }
        false
    }

    /// Reference brute-force closest hit, used to check the hierarchy.
    pub fn intersect_exhaustive(&self, ray: &Ray, mut t_max: f32) -> Option<Hit> {
        let mut best = None;
        for (index, tri) in self.triangles.iter().enumerate() {
            if let Some((t, u, v)) = tri.intersect(ray, t_max) {
                t_max = t;
                best = Some(Hit {
                    t,
                    u,
                    v,
                    triangle: index as u32,
                });
            }
        }
        best
    }

    /// Unit geometric normal of a hit triangle.
    pub fn geometric_normal(&self, hit: &Hit) -> Vec3 {
        self.triangles[hit.triangle as usize].geometric_normal()
    }

    /// Material of a hit triangle.
    pub fn material(&self, hit: &Hit) -> Material {
        self.materials[self.triangles[hit.triangle as usize].material as usize]
    }
}

fn inv_direction(d: Vec3) -> Vec3 {
    let inv = |c: f32| {
        if c.abs() > 1e-20 {
            1.0 / c
        } else {
            1e20_f32.copysign(c)
        }
    };
    Vec3::new(inv(d.x), inv(d.y), inv(d.z))
}

/// Stable-free in-place partition; returns the count of elements satisfying `pred`.
fn partition(items: &mut [u32], pred: impl Fn(u32) -> bool) -> usize {
    let mut mid = 0;
    for i in 0..items.len() {
        if pred(items[i]) {
            items.swap(i, mid);
            mid += 1;
        }
    }
    mid
}
