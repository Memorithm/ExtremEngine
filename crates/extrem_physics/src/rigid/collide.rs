//! Narrow phase: distance query, penetration depth and contact manifolds between convex shapes.

use super::math::{neg, orthonormal_basis};
use super::mesh::triangle_normal;
use super::shape::{Placed, Shape};
use extrem_math::{Quat, Vec3};

const GJK_MAX_ITERATIONS: usize = 64;
const EPA_MAX_ITERATIONS: usize = 64;
const EPA_MAX_FACES: usize = 256;

#[derive(Clone, Copy, Debug)]
struct Vertex {
    w: Vec3,
    a: Vec3,
    b: Vec3,
}

fn support_pair(a: &Placed<'_>, b: &Placed<'_>, dir: Vec3, core: bool) -> Vertex {
    let (pa, pb) = if core {
        (a.core_support(dir), b.core_support(neg(dir)))
    } else {
        (a.support(dir), b.support(neg(dir)))
    };
    Vertex {
        w: pa - pb,
        a: pa,
        b: pb,
    }
}

/// Result of the distance query between two convex sets.
#[derive(Clone, Debug)]
pub(crate) struct Distance {
    pub overlap: bool,
    pub distance: f32,
    pub point_a: Vec3,
    pub point_b: Vec3,
    simplex: Vec<Vertex>,
}

fn segment_closest(a: Vec3, b: Vec3) -> (Vec3, [f32; 2], u8) {
    let ab = b - a;
    let denom = ab.length_squared();
    if denom <= 1.0e-20 {
        return (a, [1.0, 0.0], 0b01);
    }
    let t = -a.dot(ab) / denom;
    if t <= 0.0 {
        (a, [1.0, 0.0], 0b01)
    } else if t >= 1.0 {
        (b, [0.0, 1.0], 0b10)
    } else {
        (a + ab * t, [1.0 - t, t], 0b11)
    }
}

/// Closest point of triangle `abc` to the origin, barycentric weights and used-vertex mask.
fn triangle_closest(a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3], u8) {
    let ab = b - a;
    let ac = c - a;
    let ap = neg(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0], 0b001);
    }
    let bp = neg(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0], 0b010);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0], 0b011);
    }
    let cp = neg(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0], 0b100);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w], 0b101);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w], 0b110);
    }
    let sum = va + vb + vc;
    if sum.is_nan() || sum.abs() <= 1.0e-20 {
        // Degenerate triangle: best of its edges.
        let candidates = [
            (segment_closest(a, b), [0usize, 1]),
            (segment_closest(a, c), [0, 2]),
            (segment_closest(b, c), [1, 2]),
        ];
        let mut best = (a, [1.0, 0.0, 0.0], 0b001_u8);
        let mut best_d = f32::MAX;
        for ((p, l, mask), idx) in candidates {
            let d = p.length_squared();
            if d < best_d {
                best_d = d;
                let mut lambdas = [0.0; 3];
                let mut m = 0_u8;
                for k in 0..2 {
                    lambdas[idx[k]] = l[k];
                    if mask & (1 << k) != 0 {
                        m |= 1 << idx[k];
                    }
                }
                best = (p, lambdas, m);
            }
        }
        return best;
    }
    let denom = 1.0 / sum;
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w], 0b111)
}

/// Closest point of a simplex to the origin. Returns the point, weights and used-vertex mask.
/// For a tetrahedron containing the origin, the mask is `0b1111`.
fn simplex_closest(s: &[Vertex]) -> (Vec3, [f32; 4], u8) {
    match s.len() {
        1 => (s[0].w, [1.0, 0.0, 0.0, 0.0], 0b1),
        2 => {
            let (p, l, m) = segment_closest(s[0].w, s[1].w);
            (p, [l[0], l[1], 0.0, 0.0], m)
        }
        3 => {
            let (p, l, m) = triangle_closest(s[0].w, s[1].w, s[2].w);
            (p, [l[0], l[1], l[2], 0.0], m)
        }
        _ => {
            let pts = [s[0].w, s[1].w, s[2].w, s[3].w];
            let faces = [[0usize, 1, 2, 3], [0, 2, 3, 1], [0, 3, 1, 2], [1, 3, 2, 0]];
            let mut best: Option<(Vec3, [f32; 4], u8)> = None;
            let mut best_d = f32::MAX;
            // A nearly flat tetrahedron cannot enclose the origin reliably: every face is
            // then a candidate.
            let mut scale = 0.0_f32;
            for a in 0..4 {
                for b in a + 1..4 {
                    scale = scale.max((pts[a] - pts[b]).length());
                }
            }
            let flat = 1.0e-5 * scale * scale * scale;
            for [i, j, k, opp] in faces {
                let n = (pts[j] - pts[i]).cross(pts[k] - pts[i]);
                let side_origin = n.dot(neg(pts[i]));
                let side_opp = n.dot(pts[opp] - pts[i]);
                let outside = side_opp.abs() <= 1.0e-12 + flat || side_origin * side_opp < 0.0;
                if !outside {
                    continue;
                }
                let (p, l, m) = triangle_closest(pts[i], pts[j], pts[k]);
                let d = p.length_squared();
                if d < best_d {
                    best_d = d;
                    let mut lambdas = [0.0; 4];
                    let mut mask = 0_u8;
                    for (slot, &idx) in [i, j, k].iter().enumerate() {
                        lambdas[idx] = l[slot];
                        if m & (1 << slot) != 0 {
                            mask |= 1 << idx;
                        }
                    }
                    best = Some((p, lambdas, mask));
                }
            }
            best.unwrap_or((Vec3::ZERO, [0.25; 4], 0b1111))
        }
    }
}

/// Distance between the cores (`core = true`) or full shapes of `a` and `b`.
pub(crate) fn distance(a: &Placed<'_>, b: &Placed<'_>, core: bool) -> Distance {
    let mut v = a.center() - b.center();
    if v.length_squared() <= 1.0e-12 {
        v = Vec3::X;
    }
    let mut simplex: Vec<Vertex> = Vec::with_capacity(4);
    let mut lambdas = [1.0_f32, 0.0, 0.0, 0.0];
    let mut dist_sq = f32::MAX;
    let mut overlap = false;
    for _ in 0..GJK_MAX_ITERATIONS {
        let vert = support_pair(a, b, neg(v), core);
        if !simplex.is_empty() {
            let vv = v.length_squared();
            if vv - v.dot(vert.w) <= 1.0e-6 * vv {
                break;
            }
            if simplex
                .iter()
                .any(|s| (s.w - vert.w).length_squared() <= 1.0e-14)
            {
                break;
            }
        }
        simplex.push(vert);
        let (closest, l, mask) = simplex_closest(&simplex);
        if mask == 0b1111 && simplex.len() == 4 {
            overlap = true;
            lambdas = l;
            break;
        }
        let mut reduced = Vec::with_capacity(4);
        let mut reduced_l = [0.0_f32; 4];
        for (i, s) in simplex.iter().enumerate() {
            if mask & (1 << i) != 0 {
                reduced_l[reduced.len()] = l[i];
                reduced.push(*s);
            }
        }
        let d = closest.length_squared();
        if d >= dist_sq {
            // No progress: keep the previous simplex and weights.
            simplex.pop();
            break;
        }
        simplex = reduced;
        lambdas = reduced_l;
        dist_sq = d;
        v = closest;
        if d <= 1.0e-12 {
            overlap = true;
            break;
        }
    }
    let mut point_a = Vec3::ZERO;
    let mut point_b = Vec3::ZERO;
    for (i, s) in simplex.iter().enumerate() {
        point_a += s.a * lambdas[i];
        point_b += s.b * lambdas[i];
    }
    Distance {
        overlap,
        distance: if overlap { 0.0 } else { dist_sq.sqrt() },
        point_a,
        point_b,
        simplex,
    }
}

/// Penetration of two overlapping shapes. `normal` points from `a` towards `b`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Penetration {
    pub normal: Vec3,
    pub depth: f32,
    pub point_a: Vec3,
    pub point_b: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct Face {
    idx: [usize; 3],
    normal: Vec3,
    dist: f32,
    alive: bool,
}

fn make_face(verts: &[Vertex], idx: [usize; 3]) -> Option<Face> {
    let a = verts[idx[0]].w;
    let n = (verts[idx[1]].w - a).cross(verts[idx[2]].w - a);
    let len = n.length();
    if len <= 1.0e-12 {
        return None;
    }
    let normal = n / len;
    Some(Face {
        idx,
        normal,
        dist: normal.dot(a),
        alive: true,
    })
}

/// Expanding-polytope penetration query on the full shapes, seeded by a distance simplex.
pub(crate) fn penetration(a: &Placed<'_>, b: &Placed<'_>, seed: &Distance) -> Option<Penetration> {
    let mut verts: Vec<Vertex> = seed.simplex.clone();
    if verts.is_empty() {
        verts.push(support_pair(a, b, Vec3::X, false));
    }
    let add_distinct = |verts: &mut Vec<Vertex>, dirs: &[Vec3], plane: Option<(Vec3, Vec3)>| {
        for &d in dirs {
            let v = support_pair(a, b, d, false);
            let distinct = match plane {
                Some((origin, n)) => n.dot(v.w - origin).abs() > 1.0e-6,
                None => verts.iter().all(|s| (s.w - v.w).length_squared() > 1.0e-10),
            };
            if distinct {
                verts.push(v);
                return true;
            }
        }
        false
    };
    if verts.len() == 1 {
        let dirs = [
            Vec3::X,
            neg(Vec3::X),
            Vec3::Y,
            neg(Vec3::Y),
            Vec3::Z,
            neg(Vec3::Z),
        ];
        if !add_distinct(&mut verts, &dirs, None) {
            return None;
        }
    }
    if verts.len() == 2 {
        let axis = (verts[1].w - verts[0].w).normalized();
        let (t1, t2) = orthonormal_basis(axis);
        let dirs = [
            t1,
            neg(t1),
            t2,
            neg(t2),
            (t1 + t2).normalized(),
            neg(t1 + t2).normalized(),
        ];
        let before = verts.len();
        for &d in &dirs {
            let v = support_pair(a, b, d, false);
            let off = v.w - verts[0].w;
            if off.cross(axis).length_squared() > 1.0e-10 {
                verts.push(v);
                break;
            }
        }
        if verts.len() == before {
            return None;
        }
    }
    if verts.len() == 3 {
        let n = (verts[1].w - verts[0].w)
            .cross(verts[2].w - verts[0].w)
            .normalized();
        let origin = verts[0].w;
        if n == Vec3::ZERO || !add_distinct(&mut verts, &[n, neg(n)], Some((origin, n))) {
            return None;
        }
    }
    verts.truncate(4);
    // Orient the tetrahedron outward.
    let mut faces: Vec<Face> = Vec::with_capacity(EPA_MAX_FACES);
    for (idx, opp) in [
        ([0usize, 1, 2], 3usize),
        ([0, 3, 1], 2),
        ([0, 2, 3], 1),
        ([1, 3, 2], 0),
    ] {
        let mut face = make_face(&verts, idx)?;
        if face.normal.dot(verts[opp].w - verts[idx[0]].w) > 0.0 {
            face = make_face(&verts, [idx[0], idx[2], idx[1]])?;
        }
        if face.dist < -1.0e-5 {
            // Origin outside the seed polytope: the shapes only touch.
            return None;
        }
        faces.push(face);
    }

    let mut best = 0usize;
    for _ in 0..EPA_MAX_ITERATIONS {
        best = usize::MAX;
        let mut best_dist = f32::MAX;
        for (i, f) in faces.iter().enumerate() {
            if f.alive && f.dist < best_dist {
                best_dist = f.dist;
                best = i;
            }
        }
        if best == usize::MAX {
            return None;
        }
        let face = faces[best];
        let v = support_pair(a, b, face.normal, false);
        let gain = face.normal.dot(v.w) - face.dist;
        if gain <= 1.0e-4_f32.max(1.0e-4 * face.dist) || faces.len() >= EPA_MAX_FACES - 8 {
            break;
        }
        let new_index = verts.len();
        verts.push(v);
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        for f in faces.iter_mut() {
            if f.alive && f.normal.dot(v.w - verts[f.idx[0]].w) > 1.0e-7 {
                f.alive = false;
                for e in 0..3 {
                    let edge = (f.idx[e], f.idx[(e + 1) % 3]);
                    if let Some(pos) = horizon.iter().position(|&h| h == (edge.1, edge.0)) {
                        horizon.swap_remove(pos);
                    } else {
                        horizon.push(edge);
                    }
                }
            }
        }
        if faces[best].alive {
            // Numerical trouble: the closest face is not visible from its own support point.
            break;
        }
        let mut broken = false;
        for (i, j) in horizon {
            match make_face(&verts, [i, j, new_index]) {
                Some(f) if f.dist >= -1.0e-5 => faces.push(f),
                _ => {
                    broken = true;
                    break;
                }
            }
        }
        if broken {
            // Keep the last valid closest face.
            faces[best].alive = true;
            break;
        }
    }
    let face = faces.get(best)?;
    let [i, j, k] = face.idx;
    let p = face.normal * face.dist;
    let (_, l, _) = triangle_closest(verts[i].w - p, verts[j].w - p, verts[k].w - p);
    let point_a = verts[i].a * l[0] + verts[j].a * l[1] + verts[k].a * l[2];
    let point_b = verts[i].b * l[0] + verts[j].b * l[1] + verts[k].b * l[2];
    Some(Penetration {
        normal: face.normal,
        depth: face.dist,
        point_a,
        point_b,
    })
}

/// One contact point of a manifold, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactPoint {
    /// Point on the surface of body A.
    pub position_a: Vec3,
    /// Point on the surface of body B.
    pub position_b: Vec3,
    /// Penetration depth along the normal; negative values are speculative gaps.
    pub depth: f32,
}

/// Contact between two shapes. `normal` points from A towards B.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactManifold {
    pub normal: Vec3,
    pub points: Vec<ContactPoint>,
}

/// Full contact query between two placed convex shapes. Gaps up to `margin` produce
/// speculative points with negative depth.
pub(crate) fn collide(a: &Placed<'_>, b: &Placed<'_>, margin: f32) -> Option<ContactManifold> {
    let ra = a.shape.convex_radius();
    let rb = b.shape.convex_radius();
    let core = distance(a, b, true);
    let (normal, single) = if !core.overlap && core.distance > 1.0e-5 {
        let depth = ra + rb - core.distance;
        if depth < -margin {
            return None;
        }
        let n = (core.point_b - core.point_a) / core.distance;
        (
            n,
            ContactPoint {
                position_a: core.point_a + n * ra,
                position_b: core.point_b - n * rb,
                depth,
            },
        )
    } else {
        let full = if ra > 0.0 || rb > 0.0 {
            distance(a, b, false)
        } else {
            core
        };
        let pen = penetration(a, b, &full)?;
        (
            pen.normal,
            ContactPoint {
                position_a: pen.point_a,
                position_b: pen.point_b,
                depth: pen.depth,
            },
        )
    };
    if !normal.is_finite() || normal == Vec3::ZERO {
        return None;
    }
    let face_a = a.supporting_face(normal);
    let face_b = b.supporting_face(neg(normal));
    let mut points = manifold_between_faces(normal, &face_a, &face_b, margin);
    if points.is_empty() {
        points.push(single);
    }
    Some(ContactManifold { normal, points })
}

fn clip_by_plane(poly: &[Vec3], plane_point: Vec3, plane_normal: Vec3) -> Vec<Vec3> {
    // Keeps the half-space `dot(p - plane_point, plane_normal) <= 0`.
    if poly.len() == 2 {
        let d0 = (poly[0] - plane_point).dot(plane_normal);
        let d1 = (poly[1] - plane_point).dot(plane_normal);
        return match (d0 <= 0.0, d1 <= 0.0) {
            (true, true) => poly.to_vec(),
            (false, false) => Vec::new(),
            _ => {
                let t = d0 / (d0 - d1);
                let cut = poly[0] + (poly[1] - poly[0]) * t;
                if d0 <= 0.0 {
                    vec![poly[0], cut]
                } else {
                    vec![cut, poly[1]]
                }
            }
        };
    }
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        let dp = (p - plane_point).dot(plane_normal);
        let dq = (q - plane_point).dot(plane_normal);
        if dp <= 0.0 {
            out.push(p);
        }
        if (dp <= 0.0) != (dq <= 0.0) {
            let t = dp / (dp - dq);
            out.push(p + (q - p) * t);
        }
    }
    out
}

/// Clips `subject` against the prism spanned by `clipper` along `normal`.
fn clip_against(subject: &[Vec3], clipper: &[Vec3], normal: Vec3) -> Vec<Vec3> {
    let mut poly = subject.to_vec();
    if clipper.len() == 2 {
        let e = clipper[1] - clipper[0];
        poly = clip_by_plane(&poly, clipper[0], neg(e));
        if !poly.is_empty() {
            poly = clip_by_plane(&poly, clipper[1], e);
        }
        return poly;
    }
    let centroid = clipper.iter().fold(Vec3::ZERO, |acc, &p| acc + p) / clipper.len() as f32;
    for i in 0..clipper.len() {
        if poly.is_empty() {
            break;
        }
        let c0 = clipper[i];
        let c1 = clipper[(i + 1) % clipper.len()];
        let mut pn = (c1 - c0).cross(normal);
        if pn.dot(centroid - c0) > 0.0 {
            pn = neg(pn);
        }
        poly = clip_by_plane(&poly, c0, pn);
    }
    poly
}

/// Signed offset along `normal` from `p` to the surface described by `face`.
fn offset_to_face(p: Vec3, face: &[Vec3], normal: Vec3) -> Option<f32> {
    if face.len() >= 3 {
        let pn = (face[1] - face[0]).cross(face[2] - face[0]);
        let denom = normal.dot(pn);
        if denom.abs() <= 1.0e-6 * pn.length() {
            return None;
        }
        Some((face[0] - p).dot(pn) / denom)
    } else {
        let e = face[1] - face[0];
        let len_sq = e.length_squared();
        let t = if len_sq > 1.0e-12 {
            ((p - face[0]).dot(e) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((face[0] + e * t - p).dot(normal))
    }
}

fn manifold_between_faces(
    normal: Vec3,
    face_a: &[Vec3],
    face_b: &[Vec3],
    margin: f32,
) -> Vec<ContactPoint> {
    if face_a.len() < 2 || face_b.len() < 2 {
        return Vec::new();
    }
    let mut points = Vec::new();
    if face_a.len() >= face_b.len() {
        // Clip B's face by A's; measure along the normal from B to A's surface.
        for p in clip_against(face_b, face_a, normal) {
            if let Some(t) = offset_to_face(p, face_a, normal).filter(|&t| t >= -margin) {
                points.push(ContactPoint {
                    position_a: p + normal * t,
                    position_b: p,
                    depth: t,
                });
            }
        }
    } else {
        for p in clip_against(face_a, face_b, normal) {
            if let Some(s) = offset_to_face(p, face_b, normal).filter(|&s| -s >= -margin) {
                points.push(ContactPoint {
                    position_a: p,
                    position_b: p + normal * s,
                    depth: -s,
                });
            }
        }
    }
    reduce_points(points, normal)
}

/// Keeps at most four points that preserve the contact area and the deepest point.
fn reduce_points(points: Vec<ContactPoint>, normal: Vec3) -> Vec<ContactPoint> {
    if points.len() <= 4 {
        return points;
    }
    let pos = |c: &ContactPoint| c.position_b;
    let mut i0 = 0;
    for (i, p) in points.iter().enumerate() {
        if p.depth > points[i0].depth {
            i0 = i;
        }
    }
    let p0 = pos(&points[i0]);
    let mut i1 = usize::MAX;
    let mut best = -1.0_f32;
    for (i, p) in points.iter().enumerate() {
        let d = (pos(p) - p0).length_squared();
        if i != i0 && d > best {
            best = d;
            i1 = i;
        }
    }
    let p1 = pos(&points[i1]);
    let area = |p: Vec3| (p1 - p0).cross(p - p0).dot(normal);
    let mut i2 = usize::MAX;
    let mut best = 0.0_f32;
    for (i, p) in points.iter().enumerate() {
        let a = area(pos(p));
        if i != i0 && i != i1 && a.abs() > best.abs() {
            best = a;
            i2 = i;
        }
    }
    let mut chosen = vec![points[i0], points[i1]];
    if i2 == usize::MAX {
        return chosen;
    }
    chosen.push(points[i2]);
    let mut i3 = usize::MAX;
    let mut best3 = 0.0_f32;
    for (i, p) in points.iter().enumerate() {
        let a = area(pos(p));
        if i != i0 && i != i1 && i != i2 && a * best < 0.0 && a.abs() > best3 {
            best3 = a.abs();
            i3 = i;
        }
    }
    if i3 != usize::MAX {
        chosen.push(points[i3]);
    }
    chosen
}

/// Contact manifolds between two placed shapes of any kind. Each manifold carries a key that
/// identifies the sub-shapes involved (compound children, triangle index), stable across steps.
pub(crate) fn collide_shapes(
    a: &Placed<'_>,
    b: &Placed<'_>,
    margin: f32,
    out: &mut Vec<(u64, ContactManifold)>,
) {
    collide_recursive(a, b, margin, 0, out);
}

fn collide_recursive(
    a: &Placed<'_>,
    b: &Placed<'_>,
    margin: f32,
    key: u64,
    out: &mut Vec<(u64, ContactManifold)>,
) {
    if !a.aabb().expanded(margin).overlaps(&b.aabb()) {
        return;
    }
    let concave = |s: &Shape| matches!(s, Shape::Mesh(_) | Shape::HeightField(_));
    if let Shape::Compound(c) = a.shape {
        for (i, child) in c.children().iter().enumerate() {
            let pa = a.child(&child.shape, child.position, child.rotation);
            collide_recursive(&pa, b, margin, key | ((i as u64) << 48), out);
        }
    } else if let Shape::Compound(c) = b.shape {
        for (i, child) in c.children().iter().enumerate() {
            let pb = b.child(&child.shape, child.position, child.rotation);
            collide_recursive(a, &pb, margin, key | ((i as u64) << 32), out);
        }
    } else if concave(b.shape) && a.shape.is_convex() {
        collide_triangles(a, b, margin, key, false, out);
    } else if concave(a.shape) && b.shape.is_convex() {
        collide_triangles(b, a, margin, key, true, out);
    } else if a.shape.is_convex() && b.shape.is_convex() {
        if let Some(m) = collide(a, b, margin) {
            out.push((key, m));
        }
    }
}

/// Barycentric weights of `p` projected on triangle `t`.
fn barycentric(p: Vec3, t: &[Vec3; 3]) -> [f32; 3] {
    let v0 = t[1] - t[0];
    let v1 = t[2] - t[0];
    let v2 = p - t[0];
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() <= 1.0e-20 {
        return [1.0 / 3.0; 3];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    [1.0 - v - w, v, w]
}

/// Whether a contact at `p` on a triangle should use the face normal: it lies inside the face
/// or only on flat (inactive) edges.
fn on_inactive_feature(p: Vec3, t: &[Vec3; 3], active: u8) -> bool {
    const EPS: f32 = 1.0e-3;
    let w = barycentric(p, t);
    // Edge e joins v[e] and v[(e + 1) % 3] and is opposite vertex (e + 2) % 3.
    let on_edge = [w[2] <= EPS, w[0] <= EPS, w[1] <= EPS];
    let touched: Vec<usize> = (0..3).filter(|&e| on_edge[e]).collect();
    if touched.is_empty() {
        // Inside the face: only the face normal is meaningful.
        return true;
    }
    touched.iter().all(|&e| active & (1 << e) == 0)
}

fn collide_triangles(
    convex: &Placed<'_>,
    concave: &Placed<'_>,
    margin: f32,
    key: u64,
    flipped: bool,
    out: &mut Vec<(u64, ContactManifold)>,
) {
    let rel_rot = concave.rotation.transpose().mul_mat(&convex.rotation);
    let rel_pos = concave.to_local_point(convex.position);
    let query = convex.shape.world_aabb(rel_pos, &rel_rot).expanded(margin);
    let mut triangles = Vec::new();
    match concave.shape {
        Shape::Mesh(m) => m.query(&query, &mut triangles),
        Shape::HeightField(h) => h.query(&query, &mut triangles),
        _ => return,
    }
    for index in triangles {
        let (local, active) = match concave.shape {
            Shape::Mesh(m) => (m.triangle(index), m.active_edges(index)),
            Shape::HeightField(h) => (h.triangle(index), h.active_edges(index)),
            _ => return,
        };
        let world = local.map(|p| concave.to_world_point(p));
        let face = triangle_normal(&world);
        if face == Vec3::ZERO {
            continue;
        }
        let centroid = (world[0] + world[1] + world[2]) / 3.0;
        let tri_shape = Shape::Triangle {
            vertices: world.map(|p| p - centroid),
        };
        let placed = Placed::new(&tri_shape, centroid, Quat::IDENTITY);
        let Some(mut m) = collide(convex, &placed, margin) else {
            continue;
        };
        // Normal points from the convex shape towards the triangle: front faces push back.
        let into_face = neg(face);
        if m.normal.dot(into_face) <= 0.0 {
            continue;
        }
        if m.normal.dot(into_face) < 1.0 - 1.0e-4 {
            let deepest = m.points.iter().copied().fold(m.points[0], |best, p| {
                if p.depth > best.depth { p } else { best }
            });
            if on_inactive_feature(deepest.position_b, &world, active) {
                m.normal = into_face;
                for p in m.points.iter_mut() {
                    p.depth = (p.position_a - p.position_b).dot(into_face);
                }
                m.points.retain(|p| p.depth >= -margin);
                if m.points.is_empty() {
                    continue;
                }
            }
        }
        if flipped {
            m.normal = neg(m.normal);
            for p in m.points.iter_mut() {
                std::mem::swap(&mut p.position_a, &mut p.position_b);
            }
        }
        out.push((key | index as u64, m));
    }
}

/// Calls `f` for every convex piece of `placed` whose bounds overlap `region` (world space):
/// the shape itself, compound children, or mesh and height-field triangles. Triangles come
/// with their outward face normal.
pub(crate) fn for_each_convex(
    placed: &Placed<'_>,
    region: &super::math::Aabb,
    f: &mut dyn FnMut(&Placed<'_>, Option<Vec3>),
) {
    if !placed.aabb().overlaps(region) {
        return;
    }
    match placed.shape {
        Shape::Compound(c) => {
            for child in c.children() {
                let p = placed.child(&child.shape, child.position, child.rotation);
                for_each_convex(&p, region, f);
            }
        }
        Shape::Mesh(_) | Shape::HeightField(_) => {
            // Region in the concave shape's space, through its eight corners.
            let mut lo = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
            let mut hi = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
            for i in 0..8 {
                let corner = Vec3::new(
                    if i & 1 == 0 {
                        region.min.x
                    } else {
                        region.max.x
                    },
                    if i & 2 == 0 {
                        region.min.y
                    } else {
                        region.max.y
                    },
                    if i & 4 == 0 {
                        region.min.z
                    } else {
                        region.max.z
                    },
                );
                let l = placed.to_local_point(corner);
                lo = super::math::min_v(lo, l);
                hi = super::math::max_v(hi, l);
            }
            let local = super::math::Aabb::new(lo, hi);
            let mut triangles = Vec::new();
            match placed.shape {
                Shape::Mesh(m) => m.query(&local, &mut triangles),
                Shape::HeightField(h) => h.query(&local, &mut triangles),
                _ => {}
            }
            for index in triangles {
                let local = match placed.shape {
                    Shape::Mesh(m) => m.triangle(index),
                    Shape::HeightField(h) => h.triangle(index),
                    _ => continue,
                };
                let world = local.map(|p| placed.to_world_point(p));
                let face = triangle_normal(&world);
                if face == Vec3::ZERO {
                    continue;
                }
                let centroid = (world[0] + world[1] + world[2]) / 3.0;
                let tri = Shape::Triangle {
                    vertices: world.map(|p| p - centroid),
                };
                f(&Placed::new(&tri, centroid, Quat::IDENTITY), Some(face));
            }
        }
        _ => f(placed, None),
    }
}

/// First time of impact of a convex shape moved by `displacement` against a convex target,
/// by conservative advancement. Returns the fraction, the contact point on the target and the
/// target's surface normal (pointing towards the moving shape).
pub(crate) fn cast_convex(
    moving: &Shape,
    position: Vec3,
    rotation: Quat,
    displacement: Vec3,
    target: &Placed<'_>,
    face: Option<Vec3>,
) -> Option<(f32, Vec3, Vec3)> {
    const TOLERANCE: f32 = 1.0e-3;
    let mut t = 0.0_f32;
    for _ in 0..40 {
        let placed = Placed::new(moving, position + displacement * t, rotation);
        let d = distance(&placed, target, false);
        if d.overlap || d.distance <= TOLERANCE {
            let normal = if d.overlap || d.distance <= 1.0e-6 {
                face.unwrap_or_else(|| neg(displacement.normalized()))
            } else {
                (d.point_a - d.point_b) / d.distance
            };
            if face.is_some_and(|f| f.dot(displacement) >= 0.0) {
                return None;
            }
            // Touching but moving apart is not an impact.
            if !d.overlap && d.distance > 1.0e-6 && displacement.dot(normal) >= 0.0 {
                return None;
            }
            return Some((t, d.point_b, normal));
        }
        let towards = (d.point_b - d.point_a) / d.distance;
        let closing = displacement.dot(towards);
        if closing <= 1.0e-9 {
            return None;
        }
        t += (d.distance - 0.5 * TOLERANCE) / closing;
        if t > 1.0 {
            return None;
        }
    }
    None
}

/// Whether two convex pieces overlap (touching counts).
pub(crate) fn convex_overlap(a: &Placed<'_>, b: &Placed<'_>) -> bool {
    let d = distance(a, b, false);
    d.overlap || d.distance <= 1.0e-5
}
