//! Convex collision shapes, their mass properties and local queries.

use super::RigidError;
use super::heightfield::HeightField;
use super::math::{Aabb, Mat3, abs_v, axis, max_v, min_v, neg};
use super::mesh::{TriangleMesh, ray_triangle, triangle_normal};
use extrem_math::{Quat, Vec3};
use std::sync::Arc;

/// Largest number of input points accepted by [`ConvexHull::new`].
pub const MAX_HULL_POINTS: usize = 64;

/// Default rounding radius of boxes, clamped to a tenth of the smallest half extent.
pub const DEFAULT_BOX_CONVEX_RADIUS: f32 = 0.05;

/// Mass, centre of mass and inertia tensor about the centre of mass, in shape space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProperties {
    pub mass: f32,
    pub center_of_mass: Vec3,
    pub inertia: Mat3,
}

impl MassProperties {
    /// Rescales to a new mass, keeping the distribution of matter.
    pub fn with_mass(self, mass: f32) -> Self {
        let factor = if self.mass > 0.0 {
            mass / self.mass
        } else {
            0.0
        };
        Self {
            mass,
            center_of_mass: self.center_of_mass,
            inertia: self.inertia.scale(factor),
        }
    }
}

/// One face of a convex hull: outward unit normal, plane offset and counter-clockwise vertex loop.
#[derive(Clone, Debug, PartialEq)]
pub struct HullFace {
    pub normal: Vec3,
    pub distance: f32,
    pub vertices: Vec<u16>,
}

/// Convex polyhedron computed from a point cloud.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexHull {
    points: Vec<Vec3>,
    faces: Vec<HullFace>,
    volume: f32,
    center_of_mass: Vec3,
    /// Inertia about the centre of mass for a unit density.
    unit_inertia: Mat3,
}

impl ConvexHull {
    /// Builds the convex hull of up to [`MAX_HULL_POINTS`] points.
    pub fn new(input: &[Vec3]) -> Result<Self, RigidError> {
        if input.len() < 4 || input.len() > MAX_HULL_POINTS {
            return Err(RigidError::InvalidShape);
        }
        if input.iter().any(|p| !p.is_finite()) {
            return Err(RigidError::InvalidShape);
        }
        let mut lo = input[0];
        let mut hi = input[0];
        for &p in input {
            lo = min_v(lo, p);
            hi = max_v(hi, p);
        }
        let scale = (hi - lo).length();
        if scale <= 1.0e-4 {
            return Err(RigidError::InvalidShape);
        }
        let tolerance = scale * 1.0e-4;
        let mut points: Vec<Vec3> = Vec::with_capacity(input.len());
        for &p in input {
            if !points.iter().any(|q| (*q - p).length() <= tolerance) {
                points.push(p);
            }
        }
        let n = points.len();
        let mut planes: Vec<(Vec3, f32)> = Vec::new();
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let raw = (points[j] - points[i]).cross(points[k] - points[i]);
                    if raw.length() <= tolerance * scale {
                        continue;
                    }
                    let normal = raw.normalized();
                    let d = normal.dot(points[i]);
                    let mut above = false;
                    let mut below = false;
                    for &p in &points {
                        let s = normal.dot(p) - d;
                        above |= s > tolerance;
                        below |= s < -tolerance;
                        if above && below {
                            break;
                        }
                    }
                    let plane = match (above, below) {
                        (false, _) => (normal, d),
                        (true, false) => (neg(normal), -d),
                        (true, true) => continue,
                    };
                    let duplicate = planes.iter().any(|(pn, pd)| {
                        pn.dot(plane.0) > 1.0 - 1.0e-5 && (pd - plane.1).abs() <= tolerance
                    });
                    if !duplicate {
                        planes.push(plane);
                    }
                }
            }
        }
        if planes.len() < 4 {
            return Err(RigidError::InvalidShape);
        }
        // Collect vertices of every face, then keep only hull vertices.
        let mut used = vec![false; n];
        let mut raw_faces: Vec<(Vec3, f32, Vec<usize>)> = Vec::with_capacity(planes.len());
        for (normal, d) in planes {
            let mut loop_indices: Vec<usize> = (0..n)
                .filter(|&i| (normal.dot(points[i]) - d).abs() <= tolerance)
                .collect();
            let centroid = loop_indices
                .iter()
                .fold(Vec3::ZERO, |acc, &i| acc + points[i])
                / loop_indices.len() as f32;
            let (u, v) = super::math::orthonormal_basis(normal);
            loop_indices.sort_by(|&a, &b| {
                let pa = points[a] - centroid;
                let pb = points[b] - centroid;
                let aa = pa.dot(v).atan2(pa.dot(u));
                let ab = pb.dot(v).atan2(pb.dot(u));
                aa.total_cmp(&ab)
            });
            for &i in &loop_indices {
                used[i] = true;
            }
            raw_faces.push((normal, d, loop_indices));
        }
        let mut remap = vec![u16::MAX; n];
        let mut hull_points = Vec::new();
        for i in 0..n {
            if used[i] {
                remap[i] = hull_points.len() as u16;
                hull_points.push(points[i]);
            }
        }
        let faces: Vec<HullFace> = raw_faces
            .into_iter()
            .map(|(normal, distance, indices)| HullFace {
                normal,
                distance,
                vertices: indices.into_iter().map(|i| remap[i]).collect(),
            })
            .collect();
        let (volume, center_of_mass, unit_inertia) = hull_mass(&hull_points, &faces);
        if volume.is_nan()
            || volume <= 0.0
            || !center_of_mass.is_finite()
            || !unit_inertia.is_finite()
        {
            return Err(RigidError::InvalidShape);
        }
        Ok(Self {
            points: hull_points,
            faces,
            volume,
            center_of_mass,
            unit_inertia,
        })
    }

    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    pub fn faces(&self) -> &[HullFace] {
        &self.faces
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }
}

/// Volume, centroid and unit-density inertia of a closed polyhedron.
fn hull_mass(points: &[Vec3], faces: &[HullFace]) -> (f32, Vec3, Mat3) {
    let reference = points.iter().fold(Vec3::ZERO, |acc, &p| acc + p) / points.len() as f32;
    // Covariance of the canonical tetrahedron (0, e1, e2, e3).
    let canonical = Mat3::from_cols(
        Vec3::new(2.0, 1.0, 1.0),
        Vec3::new(1.0, 2.0, 1.0),
        Vec3::new(1.0, 1.0, 2.0),
    )
    .scale(1.0 / 120.0);
    let mut volume = 0.0_f32;
    let mut weighted = Vec3::ZERO;
    let mut covariance = Mat3::ZERO;
    for face in faces {
        let v = &face.vertices;
        for i in 1..v.len().saturating_sub(1) {
            let a = points[v[0] as usize] - reference;
            let b = points[v[i] as usize] - reference;
            let c = points[v[i + 1] as usize] - reference;
            let m = Mat3::from_cols(a, b, c);
            let det = m.determinant();
            volume += det / 6.0;
            weighted += (a + b + c) * (det / 24.0);
            covariance = covariance.add(&m.mul_mat(&canonical).mul_mat(&m.transpose()).scale(det));
        }
    }
    if volume <= 0.0 {
        return (volume, Vec3::ZERO, Mat3::ZERO);
    }
    let com_rel = weighted / volume;
    let shifted = covariance.add(&Mat3::outer(com_rel, com_rel).scale(-volume));
    let trace = shifted.cols[0].x + shifted.cols[1].y + shifted.cols[2].z;
    let inertia = Mat3::diagonal(Vec3::new(trace, trace, trace)).add(&shifted.scale(-1.0));
    (volume, reference + com_rel, inertia)
}

/// Collision shape attached to a rigid body. Shapes are expressed in body space.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Sphere {
        radius: f32,
    },
    /// Box with slightly rounded edges; `convex_radius` speeds up and stabilises collision.
    Box {
        half_extents: Vec3,
        convex_radius: f32,
    },
    /// Capsule aligned with the local Y axis.
    Capsule {
        half_height: f32,
        radius: f32,
    },
    ConvexHull(Arc<ConvexHull>),
    /// Single triangle; static or kinematic bodies only.
    Triangle {
        vertices: [Vec3; 3],
    },
    /// Indexed triangle mesh; static or kinematic bodies only.
    Mesh(Arc<TriangleMesh>),
    /// Terrain height field; static or kinematic bodies only.
    HeightField(Arc<HeightField>),
    /// Convex children placed in body space.
    Compound(Arc<Compound>),
}

/// Child of a [`Compound`] shape.
#[derive(Clone, Debug, PartialEq)]
pub struct CompoundChild {
    pub shape: Shape,
    pub position: Vec3,
    pub rotation: Quat,
}

/// Rigid assembly of convex shapes.
#[derive(Clone, Debug, PartialEq)]
pub struct Compound {
    children: Vec<CompoundChild>,
    local_aabb: Aabb,
}

/// Largest number of children of a [`Compound`].
pub const MAX_COMPOUND_CHILDREN: usize = 65_535;

impl Compound {
    pub fn new(children: Vec<CompoundChild>) -> Result<Self, RigidError> {
        if children.is_empty() || children.len() > MAX_COMPOUND_CHILDREN {
            return Err(RigidError::InvalidShape);
        }
        let mut aabb: Option<Aabb> = None;
        let mut normalized = Vec::with_capacity(children.len());
        for child in children {
            if !child.shape.is_convex()
                || !child.position.is_finite()
                || !child.rotation.is_finite()
                || child.rotation.length_squared() <= 1.0e-12
            {
                return Err(RigidError::InvalidShape);
            }
            child.shape.validate()?;
            let rotation = child.rotation.normalized();
            let b = child
                .shape
                .world_aabb(child.position, &Mat3::from_quat(rotation));
            aabb = Some(match aabb {
                None => b,
                Some(a) => Aabb::new(min_v(a.min, b.min), max_v(a.max, b.max)),
            });
            normalized.push(CompoundChild {
                shape: child.shape,
                position: child.position,
                rotation,
            });
        }
        Ok(Self {
            children: normalized,
            local_aabb: aabb.unwrap_or(Aabb::new(Vec3::ZERO, Vec3::ZERO)),
        })
    }

    pub fn children(&self) -> &[CompoundChild] {
        &self.children
    }

    pub fn local_aabb(&self) -> Aabb {
        self.local_aabb
    }

    fn mass_properties(&self, density: f32) -> MassProperties {
        let parts: Vec<(MassProperties, Vec3, Mat3)> = self
            .children
            .iter()
            .map(|c| {
                let props = c.shape.mass_properties(density);
                let rot = Mat3::from_quat(c.rotation);
                (props, c.position + rot.mul_vec(props.center_of_mass), rot)
            })
            .collect();
        let mass: f32 = parts.iter().map(|p| p.0.mass).sum();
        let com = if mass > 0.0 {
            parts.iter().fold(Vec3::ZERO, |acc, p| acc + p.1 * p.0.mass) / mass
        } else {
            Vec3::ZERO
        };
        let mut inertia = Mat3::ZERO;
        for (props, c, rot) in parts {
            let d = c - com;
            let shift = Mat3::IDENTITY
                .scale(d.length_squared())
                .add(&Mat3::outer(d, d).scale(-1.0))
                .scale(props.mass);
            inertia = inertia.add(&props.inertia.rotated(&rot)).add(&shift);
        }
        MassProperties {
            mass,
            center_of_mass: com,
            inertia,
        }
    }
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

impl Shape {
    pub fn sphere(radius: f32) -> Result<Self, RigidError> {
        if !positive(radius) {
            return Err(RigidError::InvalidShape);
        }
        Ok(Self::Sphere { radius })
    }

    pub fn cuboid(half_extents: Vec3) -> Result<Self, RigidError> {
        if !positive(half_extents.x) || !positive(half_extents.y) || !positive(half_extents.z) {
            return Err(RigidError::InvalidShape);
        }
        let smallest = half_extents.x.min(half_extents.y).min(half_extents.z);
        Ok(Self::Box {
            half_extents,
            convex_radius: DEFAULT_BOX_CONVEX_RADIUS.min(0.1 * smallest),
        })
    }

    pub fn capsule(half_height: f32, radius: f32) -> Result<Self, RigidError> {
        if !positive(half_height) || !positive(radius) {
            return Err(RigidError::InvalidShape);
        }
        Ok(Self::Capsule {
            half_height,
            radius,
        })
    }

    pub fn convex_hull(points: &[Vec3]) -> Result<Self, RigidError> {
        Ok(Self::ConvexHull(Arc::new(ConvexHull::new(points)?)))
    }

    /// Single triangle, counter-clockwise when seen from its front.
    pub fn triangle(a: Vec3, b: Vec3, c: Vec3) -> Result<Self, RigidError> {
        let shape = Self::Triangle {
            vertices: [a, b, c],
        };
        shape.validate()?;
        Ok(shape)
    }

    pub fn mesh(positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<Self, RigidError> {
        Ok(Self::Mesh(Arc::new(TriangleMesh::new(
            positions, triangles,
        )?)))
    }

    pub fn height_field(field: HeightField) -> Self {
        Self::HeightField(Arc::new(field))
    }

    pub fn compound(children: Vec<CompoundChild>) -> Result<Self, RigidError> {
        Ok(Self::Compound(Arc::new(Compound::new(children)?)))
    }

    /// Whether the shape is a single convex volume or triangle handled directly by the
    /// narrow phase.
    pub fn is_convex(&self) -> bool {
        matches!(
            self,
            Self::Sphere { .. }
                | Self::Box { .. }
                | Self::Capsule { .. }
                | Self::ConvexHull(_)
                | Self::Triangle { .. }
        )
    }

    /// Whether a dynamic body may carry this shape (it must enclose a volume).
    pub fn can_be_dynamic(&self) -> bool {
        !matches!(
            self,
            Self::Triangle { .. } | Self::Mesh(_) | Self::HeightField(_)
        )
    }

    /// Re-checks the numeric contract, for shapes built field by field.
    pub fn validate(&self) -> Result<(), RigidError> {
        match self {
            Self::Sphere { radius } if positive(*radius) => Ok(()),
            Self::Box {
                half_extents,
                convex_radius,
            } if positive(half_extents.x)
                && positive(half_extents.y)
                && positive(half_extents.z)
                && convex_radius.is_finite()
                && *convex_radius >= 0.0
                && *convex_radius < half_extents.x.min(half_extents.y).min(half_extents.z) =>
            {
                Ok(())
            }
            Self::Capsule {
                half_height,
                radius,
            } if positive(*half_height) && positive(*radius) => Ok(()),
            Self::ConvexHull(_) | Self::Mesh(_) | Self::HeightField(_) | Self::Compound(_) => {
                Ok(())
            }
            Self::Triangle { vertices }
                if vertices.iter().all(|v| v.is_finite())
                    && triangle_normal(vertices) != Vec3::ZERO =>
            {
                Ok(())
            }
            _ => Err(RigidError::InvalidShape),
        }
    }

    pub fn volume(&self) -> f32 {
        use std::f32::consts::PI;
        match self {
            Self::Sphere { radius } => 4.0 / 3.0 * PI * radius.powi(3),
            Self::Box { half_extents, .. } => {
                8.0 * half_extents.x * half_extents.y * half_extents.z
            }
            Self::Capsule {
                half_height,
                radius,
            } => PI * radius * radius * (2.0 * half_height + 4.0 / 3.0 * radius),
            Self::ConvexHull(hull) => hull.volume,
            Self::Compound(c) => c.children.iter().map(|c| c.shape.volume()).sum(),
            Self::Triangle { .. } | Self::Mesh(_) | Self::HeightField(_) => 0.0,
        }
    }

    /// Mass properties for a uniform density in kg/m³.
    pub fn mass_properties(&self, density: f32) -> MassProperties {
        use std::f32::consts::PI;
        let mass = density * self.volume();
        match self {
            Self::Sphere { radius } => {
                let i = 0.4 * mass * radius * radius;
                MassProperties {
                    mass,
                    center_of_mass: Vec3::ZERO,
                    inertia: Mat3::diagonal(Vec3::new(i, i, i)),
                }
            }
            Self::Box { half_extents, .. } => {
                let s = abs_v(*half_extents) * 2.0;
                let k = mass / 12.0;
                MassProperties {
                    mass,
                    center_of_mass: Vec3::ZERO,
                    inertia: Mat3::diagonal(Vec3::new(
                        k * (s.y * s.y + s.z * s.z),
                        k * (s.x * s.x + s.z * s.z),
                        k * (s.x * s.x + s.y * s.y),
                    )),
                }
            }
            Self::Capsule {
                half_height,
                radius,
            } => {
                let r = *radius;
                let h = 2.0 * half_height;
                let cyl_mass = density * PI * r * r * h;
                let hemi_mass = density * 2.0 / 3.0 * PI * r.powi(3);
                let iy = cyl_mass * r * r / 2.0 + 2.0 * hemi_mass * 0.4 * r * r;
                let ix = cyl_mass * (r * r / 4.0 + h * h / 12.0)
                    + 2.0 * hemi_mass * (0.4 * r * r + h * h / 4.0 + 3.0 * h * r / 8.0);
                MassProperties {
                    mass,
                    center_of_mass: Vec3::ZERO,
                    inertia: Mat3::diagonal(Vec3::new(ix, iy, ix)),
                }
            }
            Self::ConvexHull(hull) => MassProperties {
                mass,
                center_of_mass: hull.center_of_mass,
                inertia: hull.unit_inertia.scale(density),
            },
            Self::Compound(c) => c.mass_properties(density),
            Self::Triangle { .. } | Self::Mesh(_) | Self::HeightField(_) => MassProperties {
                mass: 0.0,
                center_of_mass: Vec3::ZERO,
                inertia: Mat3::ZERO,
            },
        }
    }

    /// Radius of a sphere around the centre of mass that the shape surely contains; used to
    /// decide when a move is fast enough to need a sweep.
    pub(crate) fn inner_radius(&self) -> f32 {
        match self {
            Self::Sphere { radius } | Self::Capsule { radius, .. } => *radius,
            Self::Box { half_extents, .. } => {
                half_extents.x.min(half_extents.y).min(half_extents.z)
            }
            Self::ConvexHull(hull) => hull
                .faces
                .iter()
                .map(|f| f.distance - f.normal.dot(hull.center_of_mass))
                .fold(f32::INFINITY, f32::min)
                .max(0.0),
            Self::Compound(c) => c
                .children
                .iter()
                .map(|ch| ch.shape.inner_radius())
                .fold(f32::INFINITY, f32::min),
            Self::Triangle { .. } | Self::Mesh(_) | Self::HeightField(_) => 0.0,
        }
    }

    /// Rounding radius around the core used by the distance query.
    pub(crate) fn convex_radius(&self) -> f32 {
        match self {
            Self::Sphere { radius } | Self::Capsule { radius, .. } => *radius,
            Self::Box { convex_radius, .. } => *convex_radius,
            _ => 0.0,
        }
    }

    /// Furthest point of the shrunken core in direction `dir` (shape space).
    pub(crate) fn core_support(&self, dir: Vec3) -> Vec3 {
        let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
        match self {
            Self::Sphere { .. } => Vec3::ZERO,
            Self::Box {
                half_extents,
                convex_radius,
            } => {
                let c = *half_extents - Vec3::new(*convex_radius, *convex_radius, *convex_radius);
                Vec3::new(sign(dir.x) * c.x, sign(dir.y) * c.y, sign(dir.z) * c.z)
            }
            Self::Capsule { half_height, .. } => Vec3::new(0.0, sign(dir.y) * half_height, 0.0),
            Self::ConvexHull(hull) => {
                let mut best = hull.points[0];
                let mut best_dot = best.dot(dir);
                for &p in &hull.points[1..] {
                    let d = p.dot(dir);
                    if d > best_dot {
                        best_dot = d;
                        best = p;
                    }
                }
                best
            }
            Self::Triangle { vertices } => {
                let mut best = vertices[0];
                for &v in &vertices[1..] {
                    if v.dot(dir) > best.dot(dir) {
                        best = v;
                    }
                }
                best
            }
            // Non-convex shapes are decomposed before any support query.
            Self::Mesh(_) | Self::HeightField(_) | Self::Compound(_) => Vec3::ZERO,
        }
    }

    /// Furthest point of the full shape in direction `dir` (shape space).
    pub(crate) fn support(&self, dir: Vec3) -> Vec3 {
        let r = self.convex_radius();
        let core = self.core_support(dir);
        if r > 0.0 {
            core + dir.normalized() * r
        } else {
            core
        }
    }

    /// Polygon (or segment) of the surface whose normal best matches `dir`, in shape space.
    /// An empty result means the surface is curved in that direction.
    pub(crate) fn supporting_face(&self, dir: Vec3) -> Vec<Vec3> {
        match self {
            Self::Sphere { .. } => Vec::new(),
            Self::Box { half_extents, .. } => {
                let a = abs_v(dir);
                let i = if a.x >= a.y && a.x >= a.z {
                    0
                } else if a.y >= a.z {
                    1
                } else {
                    2
                };
                let s = if axis(dir, i) < 0.0 { -1.0 } else { 1.0 };
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                let he = *half_extents;
                let corner = |u: f32, v: f32| {
                    let mut c = [0.0_f32; 3];
                    c[i] = s * axis(he, i);
                    c[j] = u * axis(he, j);
                    c[k] = v * axis(he, k);
                    Vec3::new(c[0], c[1], c[2])
                };
                let mut face = vec![
                    corner(-1.0, -1.0),
                    corner(1.0, -1.0),
                    corner(1.0, 1.0),
                    corner(-1.0, 1.0),
                ];
                if s < 0.0 {
                    face.reverse();
                }
                face
            }
            Self::Capsule {
                half_height,
                radius,
            } => {
                let len = dir.length();
                if len <= f32::EPSILON || (dir.y / len).abs() > 0.1 {
                    return Vec::new();
                }
                let side = Vec3::new(dir.x, 0.0, dir.z).normalized() * *radius;
                vec![
                    Vec3::new(0.0, *half_height, 0.0) + side,
                    Vec3::new(0.0, -*half_height, 0.0) + side,
                ]
            }
            Self::ConvexHull(hull) => {
                let mut best = &hull.faces[0];
                let mut best_dot = best.normal.dot(dir);
                for face in &hull.faces[1..] {
                    let d = face.normal.dot(dir);
                    if d > best_dot {
                        best_dot = d;
                        best = face;
                    }
                }
                best.vertices
                    .iter()
                    .map(|&i| hull.points[i as usize])
                    .collect()
            }
            Self::Triangle { vertices } => vertices.to_vec(),
            Self::Mesh(_) | Self::HeightField(_) | Self::Compound(_) => Vec::new(),
        }
    }

    /// World bounds for a placement.
    pub(crate) fn world_aabb(&self, position: Vec3, rotation: &Mat3) -> Aabb {
        let local = match self {
            Self::Mesh(m) => Some(m.local_aabb()),
            Self::HeightField(h) => Some(h.local_aabb()),
            Self::Compound(c) => Some(c.local_aabb()),
            _ => None,
        };
        if let Some(local) = local {
            let center = (local.min + local.max) * 0.5;
            let half = (local.max - local.min) * 0.5;
            let mut extent = Vec3::ZERO;
            for (i, h) in [half.x, half.y, half.z].into_iter().enumerate() {
                extent += abs_v(rotation.cols[i]) * h;
            }
            let c = position + rotation.mul_vec(center);
            return Aabb::new(c - extent, c + extent);
        }
        let rt = rotation.transpose();
        let mut min = Vec3::ZERO;
        let mut max = Vec3::ZERO;
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        let mut lo = [0.0_f32; 3];
        let mut hi = [0.0_f32; 3];
        for (i, a) in axes.iter().enumerate() {
            let local_pos = self.support(rt.mul_vec(*a));
            let local_neg = self.support(rt.mul_vec(neg(*a)));
            hi[i] = axis(rotation.mul_vec(local_pos), i);
            lo[i] = axis(rotation.mul_vec(local_neg), i);
        }
        min.x = lo[0];
        min.y = lo[1];
        min.z = lo[2];
        max.x = hi[0];
        max.y = hi[1];
        max.z = hi[2];
        Aabb::new(min + position, max + position)
    }

    /// Ray `origin + t * dir`, `t` in `[0, 1]`, in shape space. Returns the hit fraction and
    /// outward normal. A ray starting inside the shape hits at `t = 0`.
    pub(crate) fn cast_ray(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let inside_normal = || neg(dir.normalized());
        match self {
            Self::Sphere { radius } => ray_sphere(origin, dir, Vec3::ZERO, *radius).map(|t| {
                if t == 0.0 {
                    (0.0, inside_normal())
                } else {
                    (t, (origin + dir * t).normalized())
                }
            }),
            Self::Box { half_extents, .. } => {
                let he = *half_extents;
                let mut t0 = 0.0_f32;
                let mut t1 = 1.0_f32;
                let mut normal = Vec3::ZERO;
                for i in 0..3 {
                    let o = axis(origin, i);
                    let d = axis(dir, i);
                    let h = axis(he, i);
                    if d.abs() < 1.0e-12 {
                        if o.abs() > h {
                            return None;
                        }
                        continue;
                    }
                    let a = (-h - o) / d;
                    let b = (h - o) / d;
                    let (near, far, sign) = if a < b { (a, b, -1.0) } else { (b, a, 1.0) };
                    if near > t0 {
                        t0 = near;
                        let mut n = [0.0_f32; 3];
                        n[i] = sign;
                        normal = Vec3::new(n[0], n[1], n[2]);
                    }
                    t1 = t1.min(far);
                    if t0 > t1 {
                        return None;
                    }
                }
                if normal == Vec3::ZERO {
                    Some((0.0, inside_normal()))
                } else {
                    Some((t0, normal))
                }
            }
            Self::Capsule {
                half_height,
                radius,
            } => {
                let hh = *half_height;
                let r = *radius;
                let clamped = Vec3::new(0.0, origin.y.clamp(-hh, hh), 0.0);
                if (origin - clamped).length_squared() <= r * r {
                    return Some((0.0, inside_normal()));
                }
                let mut best: Option<(f32, Vec3)> = None;
                let a = dir.x * dir.x + dir.z * dir.z;
                if a > 1.0e-12 {
                    let b = 2.0 * (origin.x * dir.x + origin.z * dir.z);
                    let c = origin.x * origin.x + origin.z * origin.z - r * r;
                    let disc = b * b - 4.0 * a * c;
                    if disc >= 0.0 {
                        let t = (-b - disc.sqrt()) / (2.0 * a);
                        let p = origin + dir * t;
                        if (0.0..=1.0).contains(&t) && p.y.abs() <= hh {
                            best = Some((t, Vec3::new(p.x, 0.0, p.z).normalized()));
                        }
                    }
                }
                for cap in [Vec3::new(0.0, hh, 0.0), Vec3::new(0.0, -hh, 0.0)] {
                    if let Some(t) = ray_sphere(origin, dir, cap, r)
                        .filter(|&t| best.is_none_or(|(bt, _)| t < bt))
                    {
                        best = Some((t, (origin + dir * t - cap).normalized()));
                    }
                }
                best
            }
            Self::ConvexHull(hull) => {
                let mut t0 = 0.0_f32;
                let mut t1 = 1.0_f32;
                let mut normal = Vec3::ZERO;
                for face in &hull.faces {
                    let s = face.normal.dot(origin) - face.distance;
                    let ds = face.normal.dot(dir);
                    if ds.abs() < 1.0e-12 {
                        if s > 0.0 {
                            return None;
                        }
                        continue;
                    }
                    let t = -s / ds;
                    if ds < 0.0 {
                        if t > t0 {
                            t0 = t;
                            normal = face.normal;
                        }
                    } else {
                        t1 = t1.min(t);
                    }
                    if t0 > t1 {
                        return None;
                    }
                }
                if normal == Vec3::ZERO {
                    Some((0.0, inside_normal()))
                } else {
                    Some((t0, normal))
                }
            }
            Self::Triangle { vertices } => ray_triangle(origin, dir, vertices).map(|(t, front)| {
                let n = triangle_normal(vertices);
                (t, if front { n } else { neg(n) })
            }),
            Self::Mesh(m) => m.cast_ray(origin, dir),
            Self::HeightField(h) => h.cast_ray(origin, dir),
            Self::Compound(c) => {
                let mut best: Option<(f32, Vec3)> = None;
                for child in &c.children {
                    let rot = Mat3::from_quat(child.rotation);
                    let rt = rot.transpose();
                    let hit = child
                        .shape
                        .cast_ray(rt.mul_vec(origin - child.position), rt.mul_vec(dir));
                    if let Some((t, n)) = hit {
                        if best.is_none_or(|(b, _)| t < b) {
                            best = Some((t, rot.mul_vec(n)));
                        }
                    }
                }
                best
            }
        }
    }
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let o = origin - center;
    let c = o.length_squared() - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let a = dir.length_squared();
    if a <= 1.0e-12 {
        return None;
    }
    let b = 2.0 * o.dot(dir);
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    (0.0..=1.0).contains(&t).then_some(t)
}

/// Shape placed in the world, used by the narrow phase.
pub(crate) struct Placed<'a> {
    pub shape: &'a Shape,
    pub position: Vec3,
    pub rotation: Mat3,
    pub quat: Quat,
}

impl<'a> Placed<'a> {
    pub fn new(shape: &'a Shape, position: Vec3, rotation: Quat) -> Self {
        Self {
            shape,
            position,
            rotation: Mat3::from_quat(rotation),
            quat: rotation,
        }
    }

    /// World transform of a body-space child.
    pub fn child(&self, shape: &'a Shape, position: Vec3, rotation: Quat) -> Placed<'a> {
        Placed::new(shape, self.to_world(position), self.quat * rotation)
    }

    pub fn to_local_point(&self, world: Vec3) -> Vec3 {
        self.rotation.transpose().mul_vec(world - self.position)
    }

    pub fn to_world_point(&self, local: Vec3) -> Vec3 {
        self.to_world(local)
    }

    /// Bounds of the shape in world space.
    pub fn aabb(&self) -> Aabb {
        self.shape.world_aabb(self.position, &self.rotation)
    }

    fn to_local_dir(&self, dir: Vec3) -> Vec3 {
        self.rotation.transpose().mul_vec(dir)
    }

    fn to_world(&self, local: Vec3) -> Vec3 {
        self.position + self.rotation.mul_vec(local)
    }

    pub fn core_support(&self, dir: Vec3) -> Vec3 {
        self.to_world(self.shape.core_support(self.to_local_dir(dir)))
    }

    pub fn support(&self, dir: Vec3) -> Vec3 {
        self.to_world(self.shape.support(self.to_local_dir(dir)))
    }

    pub fn supporting_face(&self, dir: Vec3) -> Vec<Vec3> {
        self.shape
            .supporting_face(self.to_local_dir(dir))
            .into_iter()
            .map(|p| self.to_world(p))
            .collect()
    }

    pub fn center(&self) -> Vec3 {
        self.position
    }
}
