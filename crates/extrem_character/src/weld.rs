//! Welded body surface: the body tubes become one signed distance field,
//! joined with a smooth union, and a single closed surface is extracted with
//! surface nets (one vertex per boundary cell, one quad per crossing edge).
//! Skin weights blend the chains of the two nearest parts, so the weights
//! stay continuous where the parts meet (shoulders, hips, neck).

use crate::mesh::{Chain, Ring, SkinnedMesh, ring_frames};
use extrem_animation::JointId;
use extrem_math::Vec3;

struct Segment {
    c0: Vec3,
    c1: Vec3,
    u0: Vec3,
    u1: Vec3,
    v0: Vec3,
    v1: Vec3,
    r0: (f32, f32),
    r1: (f32, f32),
}

impl Segment {
    fn distance(&self, p: Vec3) -> f32 {
        let axis = self.c1 - self.c0;
        let len2 = axis.length_squared().max(1e-12);
        let raw = (p - self.c0).dot(axis) / len2;
        let t = raw.clamp(0.0, 1.0);
        let c = self.c0.lerp(self.c1, t);
        let u = self.u0.lerp(self.u1, t).normalized();
        let v = self.v0.lerp(self.v1, t).normalized();
        let a = self.r0.0 + (self.r1.0 - self.r0.0) * t;
        let b = self.r0.1 + (self.r1.1 - self.r0.1) * t;
        let q = p - c;
        let (x, y) = (q.dot(u), q.dot(v));
        let r = ((x / a).powi(2) + (y / b).powi(2)).sqrt();
        let flat = (x * x + y * y).sqrt();
        let radial = if r > 1e-6 {
            flat * (1.0 - 1.0 / r)
        } else {
            -a.min(b)
        };
        let axial = (raw - t).abs() * len2.sqrt();
        if axial <= 0.0 {
            radial
        } else if radial > 0.0 {
            (radial * radial + axial * axial).sqrt()
        } else {
            axial.max(radial)
        }
    }
}

/// One body part as a distance field, with the joint chain that skins it.
pub(crate) struct Part<'a> {
    /// Carved out of the other parts instead of added to them.
    subtract: bool,
    segments: Vec<Segment>,
    min: Vec3,
    max: Vec3,
    chain: &'a Chain,
}

impl<'a> Part<'a> {
    pub(crate) fn new(rings: &[Ring], reference: Vec3, chain: &'a Chain, subtract: bool) -> Self {
        let frames = ring_frames(rings, reference);
        let mut segments = Vec::new();
        let mut min = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let mut max = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
        for (ring, _) in rings.iter().zip(&frames) {
            let r = ring.radius_ref.max(ring.radius_cross);
            let c = ring.center;
            min = Vec3::new(min.x.min(c.x - r), min.y.min(c.y - r), min.z.min(c.z - r));
            max = Vec3::new(max.x.max(c.x + r), max.y.max(c.y + r), max.z.max(c.z + r));
        }
        for i in 0..rings.len().saturating_sub(1) {
            let (a, b) = (rings[i], rings[i + 1]);
            segments.push(Segment {
                c0: a.center,
                c1: b.center,
                u0: frames[i].0,
                u1: frames[i + 1].0,
                v0: frames[i].1,
                v1: frames[i + 1].1,
                r0: (a.radius_ref, a.radius_cross),
                r1: (b.radius_ref, b.radius_cross),
            });
        }
        Self {
            subtract,
            segments,
            min,
            max,
            chain,
        }
    }

    /// Lower bound of the distance from `p` to this part.
    fn box_distance(&self, p: Vec3) -> f32 {
        let dx = (self.min.x - p.x).max(p.x - self.max.x).max(0.0);
        let dy = (self.min.y - p.y).max(p.y - self.max.y).max(0.0);
        let dz = (self.min.z - p.z).max(p.z - self.max.z).max(0.0);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    fn distance(&self, p: Vec3) -> f32 {
        self.segments
            .iter()
            .map(|s| s.distance(p))
            .fold(f32::MAX, f32::min)
    }
}

/// Polynomial smooth minimum with blend radius `k`.
fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

struct Field<'a> {
    parts: &'a [Part<'a>],
    blend: f32,
}

impl Field<'_> {
    fn distance(&self, p: Vec3) -> f32 {
        let mut d = f32::MAX;
        for part in self.parts.iter().filter(|part| !part.subtract) {
            if part.box_distance(p) > d + self.blend {
                continue;
            }
            let pd = part.distance(p);
            d = if d == f32::MAX {
                pd
            } else {
                smooth_min(d, pd, self.blend)
            };
        }
        // Carved parts: smooth maximum with their complement.
        for part in self.parts.iter().filter(|part| part.subtract) {
            if part.box_distance(p) > self.blend {
                continue;
            }
            d = -smooth_min(-d, part.distance(p), self.blend);
        }
        d
    }

    fn gradient(&self, p: Vec3, step: f32) -> Vec3 {
        let dx = self.distance(p + Vec3::X * step) - self.distance(p - Vec3::X * step);
        let dy = self.distance(p + Vec3::Y * step) - self.distance(p - Vec3::Y * step);
        let dz = self.distance(p + Vec3::Z * step) - self.distance(p - Vec3::Z * step);
        Vec3::new(dx, dy, dz).normalized()
    }

    /// Influences blended from the two nearest parts.
    fn weights(&self, p: Vec3) -> Vec<(JointId, f32)> {
        let mut nearest = [(f32::MAX, usize::MAX); 2];
        for (index, part) in self.parts.iter().enumerate() {
            if part.subtract || part.box_distance(p) > nearest[1].0 {
                continue;
            }
            let d = part.distance(p);
            if d < nearest[0].0 {
                nearest[1] = nearest[0];
                nearest[0] = (d, index);
            } else if d < nearest[1].0 {
                nearest[1] = (d, index);
            }
        }
        let first = self.parts[nearest[0].1].chain.weights(p);
        if nearest[1].1 == usize::MAX {
            return first;
        }
        let s = ((nearest[1].0 - nearest[0].0) / self.blend).clamp(0.0, 1.0);
        let w = 0.5 + 0.5 * s;
        let mut out: Vec<(JointId, f32)> = first.into_iter().map(|(j, x)| (j, x * w)).collect();
        if w < 1.0 {
            let second = self.parts[nearest[1].1].chain.weights(p);
            out.extend(second.into_iter().map(|(j, x)| (j, x * (1.0 - w))));
        }
        out
    }
}

/// Append the welded surface of `parts` to `mesh`, sampled every `cell`
/// metres and joined with a smooth union of radius `blend`.
pub(crate) fn weld(parts: &[Part<'_>], cell: f32, blend: f32, mesh: &mut SkinnedMesh) {
    if parts.is_empty() {
        return;
    }
    let field = Field { parts, blend };
    let margin = 2.0 * cell + blend;
    let mut min = parts[0].min;
    let mut max = parts[0].max;
    for part in parts.iter().filter(|part| !part.subtract) {
        min = Vec3::new(
            min.x.min(part.min.x),
            min.y.min(part.min.y),
            min.z.min(part.min.z),
        );
        max = Vec3::new(
            max.x.max(part.max.x),
            max.y.max(part.max.y),
            max.z.max(part.max.z),
        );
    }
    let origin = min - Vec3::ONE * margin;
    let size = max + Vec3::ONE * margin - origin;
    let dims = [size.x, size.y, size.z].map(|s| (s / cell).ceil() as usize + 1);
    let [nx, ny, nz] = dims;
    let at = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let point = |i: usize, j: usize, k: usize| {
        origin + Vec3::new(i as f32 * cell, j as f32 * cell, k as f32 * cell)
    };
    let mut values = vec![0.0f32; nx * ny * nz];
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                values[at(i, j, k)] = field.distance(point(i, j, k));
            }
        }
    }

    // One vertex per cell whose corners change sign.
    const CORNERS: [[usize; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let cells = (nx - 1) * (ny - 1) * (nz - 1);
    let cell_at = |i: usize, j: usize, k: usize| (k * (ny - 1) + j) * (nx - 1) + i;
    let mut cell_vertex = vec![u32::MAX; cells];
    for k in 0..nz - 1 {
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let d = CORNERS.map(|c| values[at(i + c[0], j + c[1], k + c[2])]);
                let inside = d.iter().filter(|v| **v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut n = 0.0;
                for (a, b) in EDGES {
                    if (d[a] < 0.0) != (d[b] < 0.0) {
                        let t = d[a] / (d[a] - d[b]);
                        let pa = point(i + CORNERS[a][0], j + CORNERS[a][1], k + CORNERS[a][2]);
                        let pb = point(i + CORNERS[b][0], j + CORNERS[b][1], k + CORNERS[b][2]);
                        sum += pa.lerp(pb, t);
                        n += 1.0;
                    }
                }
                let p = sum / n;
                let index = mesh.push_vertex(p, &field.weights(p));
                let g = field.gradient(p, cell * 0.5);
                let g = if g == Vec3::ZERO { Vec3::Y } else { g };
                mesh.normals[index as usize] = [g.x, g.y, g.z];
                cell_vertex[cell_at(i, j, k)] = index;
            }
        }
    }

    // One quad per grid edge crossing the surface, joining the four cells
    // around that edge, wound so that it faces the outside.
    let mut quad = |cells: [(usize, usize, usize); 4], outward_positive: bool| {
        let v = cells.map(|(i, j, k)| cell_vertex[cell_at(i, j, k)]);
        if v.contains(&u32::MAX) {
            return;
        }
        if outward_positive {
            mesh.indices
                .extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
        } else {
            mesh.indices
                .extend_from_slice(&[v[0], v[2], v[1], v[0], v[3], v[2]]);
        }
    };
    for k in 1..nz - 1 {
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let here = values[at(i, j, k)] < 0.0;
                // Edge along +X from (i, j, k).
                if i + 1 < nx && here != (values[at(i + 1, j, k)] < 0.0) {
                    quad(
                        [(i, j - 1, k - 1), (i, j, k - 1), (i, j, k), (i, j - 1, k)],
                        here,
                    );
                }
                if j + 1 < ny && here != (values[at(i, j + 1, k)] < 0.0) {
                    quad(
                        [(i - 1, j, k - 1), (i - 1, j, k), (i, j, k), (i, j, k - 1)],
                        here,
                    );
                }
                if k + 1 < nz && here != (values[at(i, j, k + 1)] < 0.0) {
                    quad(
                        [(i - 1, j - 1, k), (i, j - 1, k), (i, j, k), (i - 1, j, k)],
                        here,
                    );
                }
            }
        }
    }
}
