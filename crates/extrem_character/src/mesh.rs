//! Skinned body mesh built from generalized cylinders around the rig.
//!
//! Each body part is a tube of elliptical rings following a joint chain. A
//! ring's skin weights come from its position along the chain: a bone owns
//! its segment and blends half-and-half with its neighbour at each joint, so
//! weights are continuous across joints. Texture coordinates project every
//! vertex onto the source image plane.

use crate::rig::{CharacterRig, FINGERS, Side};
use crate::silhouette::BodyMeasurements;
use extrem_animation::JointId;
use extrem_math::Vec3;

/// Triangle mesh with up to four joint influences per vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinnedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// Counter-clockwise triangles seen from outside.
    pub indices: Vec<u32>,
}

impl SkinnedMesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Signed enclosed volume; positive when triangles wind outward.
    pub fn signed_volume(&self) -> f32 {
        self.indices
            .chunks_exact(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|i| {
                    let p = self.positions[t[i] as usize];
                    Vec3::new(p[0], p[1], p[2])
                });
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Axis-aligned bounds of the positions.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for p in &self.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        (min, max)
    }

    /// Copy vertex `index` and return the copy's index.
    pub(crate) fn duplicate_vertex(&mut self, index: u32) -> u32 {
        let i = index as usize;
        self.positions.push(self.positions[i]);
        self.normals.push(self.normals[i]);
        self.uvs.push(self.uvs[i]);
        self.joints.push(self.joints[i]);
        self.weights.push(self.weights[i]);
        (self.positions.len() - 1) as u32
    }

    pub(crate) fn push_vertex(&mut self, position: Vec3, influences: &[(JointId, f32)]) -> u32 {
        // Merge repeated joints, then keep the four strongest.
        let mut merged: Vec<(JointId, f32)> = Vec::with_capacity(influences.len());
        for &(joint, weight) in influences {
            match merged.iter_mut().find(|(j, _)| *j == joint) {
                Some(entry) => entry.1 += weight,
                None => merged.push((joint, weight)),
            }
        }
        merged.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut joints = [0u16; 4];
        let mut weights = [0.0f32; 4];
        let mut used = 0;
        for &(joint, weight) in &merged {
            if weight <= 0.0 {
                continue;
            }
            if let Some(slot) = joints[..used]
                .iter()
                .position(|j| usize::from(*j) == joint.0)
            {
                weights[slot] += weight;
            } else if used < 4 {
                joints[used] = joint.0 as u16;
                weights[used] = weight;
                used += 1;
            }
        }
        let total: f32 = weights.iter().sum();
        for w in &mut weights {
            *w /= total;
        }
        self.positions.push([position.x, position.y, position.z]);
        self.normals.push([0.0; 3]);
        self.uvs.push([0.0; 2]);
        self.joints.push(joints);
        self.weights.push(weights);
        (self.positions.len() - 1) as u32
    }

    /// Face-averaged normals for every vertex (used before welded parts,
    /// which carry their own normals, are appended).
    fn finish_normals(&mut self) {
        let mut acc = vec![Vec3::ZERO; self.positions.len()];
        let point = |p: [f32; 3]| Vec3::new(p[0], p[1], p[2]);
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| point(self.positions[i as usize]));
            let n = (b - a).cross(c - a);
            for i in t {
                acc[*i as usize] += n;
            }
        }
        for (normal, sum) in self.normals.iter_mut().zip(acc) {
            let n = sum.normalized();
            let n = if n == Vec3::ZERO { Vec3::Y } else { n };
            *normal = [n.x, n.y, n.z];
        }
    }
}

/// Joint chain used to derive smooth weights along a body part. The last
/// entry is the end of the final bone and is owned by the previous joint.
pub(crate) struct Chain {
    joints: Vec<JointId>,
    points: Vec<Vec3>,
}

impl Chain {
    fn new(rig: &CharacterRig, names: &[String], tip: Vec3) -> Self {
        let joints: Vec<JointId> = names
            .iter()
            .map(|n| rig.joint(n).expect("rig joint"))
            .collect();
        let mut points: Vec<Vec3> = joints.iter().map(|j| rig.world_positions[j.0]).collect();
        points.push(tip);
        Self { joints, points }
    }

    /// Influences for `p`, blending across joints within `blend` of a segment.
    pub(crate) fn weights(&self, p: Vec3) -> Vec<(JointId, f32)> {
        const BLEND: f32 = 0.25;
        let mut best = (f32::MAX, 0usize, 0.0f32);
        for i in 0..self.joints.len() {
            let (a, b) = (self.points[i], self.points[i + 1]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let d = (a + ab * t - p).length_squared();
            if d < best.0 {
                best = (d, i, t);
            }
        }
        let (_, i, t) = best;
        let owner = self.joints[i];
        if t < BLEND && i > 0 {
            let w = 0.5 * (1.0 - t / BLEND);
            vec![(self.joints[i - 1], w), (owner, 1.0 - w)]
        } else if t > 1.0 - BLEND && i + 1 < self.joints.len() {
            let w = 0.5 * (t - (1.0 - BLEND)) / BLEND;
            vec![(self.joints[i + 1], w), (owner, 1.0 - w)]
        } else {
            vec![(owner, 1.0)]
        }
    }
}

/// One cross-section of a tube.
#[derive(Clone, Copy)]
pub(crate) struct Ring {
    pub(crate) center: Vec3,
    /// Radius along the tube's reference direction and the one across it.
    pub(crate) radius_ref: f32,
    pub(crate) radius_cross: f32,
}

/// Per ring: ellipse axes `(u, v)` and tangent, with `u × v` along the tube.
pub(crate) fn ring_frames(rings: &[Ring], reference: Vec3) -> Vec<(Vec3, Vec3, Vec3)> {
    let count = rings.len();
    (0..count)
        .map(|i| {
            let prev = rings[i.saturating_sub(1)].center;
            let next = rings[(i + 1).min(count - 1)].center;
            let t = (next - prev).normalized();
            let mut u = reference - t * reference.dot(t);
            if u.length() < 1e-4 {
                u = Vec3::X - t * t.x;
            }
            let u = u.normalized();
            (u, t.cross(u), t)
        })
        .collect()
}

/// How the body surface is built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeshStyle {
    /// Separate closed tubes per body part, overlapping at the joints.
    Tubes,
    /// Welded surfaces: one for trunk and limbs, a finer one for the head
    /// and face, and a finer still one for each hand. `cell` and `blend` are
    /// fractions of the body height for the trunk: the sampling step and the
    /// radius of the smooth union between parts. The head uses about half
    /// of them; the hands use a step of at most three quarters of a finger radius.
    Welded { cell: f32, blend: f32 },
}

impl Default for MeshStyle {
    fn default() -> Self {
        Self::Welded {
            cell: 0.009,
            blend: 0.012,
        }
    }
}

/// Surfaces welded separately, each with its own sampling step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Body,
    Head,
    LeftHand,
    RightHand,
}

impl Group {
    const ALL: [Group; 4] = [Group::Body, Group::Head, Group::LeftHand, Group::RightHand];

    /// Sampling step and blend radius, as factors of the trunk's.
    fn scale(self) -> (f32, f32) {
        match self {
            Group::Body => (1.0, 1.0),
            Group::Head => (0.6, 0.4),
            Group::LeftHand | Group::RightHand => (0.3, 0.25),
        }
    }
}

struct PartSpec {
    rings: Vec<Ring>,
    reference: Vec3,
    chain: Chain,
    group: Group,
    subtract: bool,
}

struct TubeBuilder {
    parts: Vec<PartSpec>,
    group: Group,
}

impl TubeBuilder {
    /// Record a body part through `rings`; `reference` orients ellipses.
    fn tube(&mut self, rings: &[Ring], reference: Vec3, chain: Chain) {
        self.parts.push(PartSpec {
            rings: rings.to_vec(),
            reference,
            chain,
            group: self.group,
            subtract: false,
        });
    }

    /// Record a hollow carved out of the current group (welded style only).
    fn carve(&mut self, rings: &[Ring], reference: Vec3, chain: Chain) {
        self.parts.push(PartSpec {
            rings: rings.to_vec(),
            reference,
            chain,
            group: self.group,
            subtract: true,
        });
    }
}

/// Rings of an ellipsoid with semi-axes `rx` (along X), `ry` (along Y) and
/// `rz` (along Z), stacked along Y.
fn ellipsoid(center: Vec3, rx: f32, ry: f32, rz: f32, count: usize) -> Vec<Ring> {
    (0..=count)
        .map(|i| {
            let phi = std::f32::consts::PI * (0.04 + 0.92 * i as f32 / count as f32);
            let s = phi.sin();
            Ring {
                center: center + Vec3::Y * (-ry * phi.cos()),
                radius_ref: rx * s,
                radius_cross: rz * s,
            }
        })
        .collect()
}

/// Emit a closed tube with `n` vertices per ring.
fn emit_tube(mesh: &mut SkinnedMesh, n: usize, rings: &[Ring], reference: Vec3, chain: &Chain) {
    let count = rings.len();
    let frames = ring_frames(rings, reference);
    let tangents: Vec<Vec3> = frames.iter().map(|f| f.2).collect();
    let mut starts = Vec::with_capacity(count);
    {
        for (ring, &(u, v, _)) in rings.iter().zip(&frames) {
            starts.push(mesh.positions.len() as u32);
            for k in 0..n {
                let angle = std::f32::consts::TAU * k as f32 / n as f32;
                let p = ring.center
                    + u * (ring.radius_ref * angle.cos())
                    + v * (ring.radius_cross * angle.sin());
                let w = chain.weights(ring.center);
                mesh.push_vertex(p, &w);
            }
        }
        for i in 0..count - 1 {
            for k in 0..n {
                let k1 = (k + 1) % n;
                let a = starts[i] + k as u32;
                let b = starts[i] + k1 as u32;
                let c = starts[i + 1] + k1 as u32;
                let d = starts[i + 1] + k as u32;
                mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        // Rounded caps: a centre vertex pushed slightly beyond each end.
        for (end, outward) in [(0usize, -1.0f32), (count - 1, 1.0)] {
            let ring = rings[end];
            let bulge = ring.radius_ref.min(ring.radius_cross) * 0.5;
            let centre_pos = ring.center + tangents[end] * (outward * bulge);
            let w = chain.weights(ring.center);
            let centre = mesh.push_vertex(centre_pos, &w);
            for k in 0..n {
                let a = starts[end] + k as u32;
                let b = starts[end] + ((k + 1) % n) as u32;
                if outward > 0.0 {
                    mesh.indices.extend_from_slice(&[centre, a, b]);
                } else {
                    mesh.indices.extend_from_slice(&[centre, b, a]);
                }
            }
        }
    }
}

/// Centre depth and half-depth at height `y`: from the side view when one
/// was measured and plausible, otherwise the front-view estimate.
fn side_depth(m: &BodyMeasurements, y: f32, z: f32, half_depth: f32) -> (f32, f32) {
    match m.depth.as_ref().and_then(|d| d.at(y)) {
        Some((front, back)) => {
            let measured = (front - back) * 0.5;
            if measured > half_depth * 0.3 && measured < half_depth * 2.5 {
                ((front + back) * 0.5, measured)
            } else {
                (z, half_depth)
            }
        }
        None => (z, half_depth),
    }
}

/// Where the face sits on the head ellipsoid, shared by the face geometry
/// and the expression shapes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FaceLayout {
    /// Head ellipsoid centre and half-extents.
    pub center: Vec3,
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    /// Head mid-depth and half-depth at the centre height (side view aware).
    pub z: f32,
    pub depth: f32,
    /// Depth of the front of the face.
    pub front: f32,
    pub eye_y: f32,
}

impl FaceLayout {
    pub fn new(m: &BodyMeasurements) -> Self {
        let rx = m.head_half_width;
        let ry = (m.head_top_y - m.neck_y) * 0.55;
        let rz = m.head_half_width * 1.12;
        let center = Vec3::new(0.0, m.head_top_y - ry, 0.004 * m.height);
        let (z, depth) = side_depth(m, center.y, center.z, rz);
        Self {
            center,
            rx,
            ry,
            rz,
            z,
            depth,
            front: z + depth,
            eye_y: center.y + 0.02 * ry,
        }
    }
}

/// Joints named `prefix0`, `prefix1`... in order, as long as they exist.
fn prefixed(rig: &CharacterRig, prefix: &str) -> Vec<String> {
    (0..)
        .map(|i| format!("{prefix}{i}"))
        .take_while(|n| rig.joint(n).is_some())
        .collect()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Piecewise-linear profile lookup on `(key, value)` pairs sorted by key.
fn profile(points: &[(f32, f32)], key: f32) -> f32 {
    if key <= points[0].0 {
        return points[0].1;
    }
    for pair in points.windows(2) {
        let ((k0, v0), (k1, v1)) = (pair[0], pair[1]);
        if key <= k1 {
            return lerp(v0, v1, (key - k0) / (k1 - k0).max(1e-6));
        }
    }
    points[points.len() - 1].1
}

/// Rings along a straight or bent polyline with radii from `radii` (one per
/// polyline point), `per_segment` rings per span.
fn rings_along(points: &[Vec3], radii: &[(f32, f32)], per_segment: usize) -> Vec<Ring> {
    let mut rings = Vec::new();
    for i in 0..points.len() - 1 {
        let last = i + 2 == points.len();
        let steps = if last { per_segment + 1 } else { per_segment };
        for s in 0..steps {
            let t = s as f32 / per_segment as f32;
            rings.push(Ring {
                center: points[i].lerp(points[i + 1], t),
                radius_ref: lerp(radii[i].0, radii[i + 1].0, t),
                radius_cross: lerp(radii[i].1, radii[i + 1].1, t),
            });
        }
    }
    rings
}

/// Build the textured, skinned body for `m` around `rig`.
pub fn build_body_mesh(
    m: &BodyMeasurements,
    rig: &CharacterRig,
    segments: usize,
    style: MeshStyle,
) -> SkinnedMesh {
    let mut mesh = SkinnedMesh::default();
    let segments = segments.max(6);
    let mut tb = TubeBuilder {
        parts: Vec::new(),
        group: Group::Body,
    };
    // Finger radius per hand (left, right): it sets the hands' grid.
    let mut hand_radius = [0.0f32; 2];
    let h = m.height;
    let pos = |name: &str| rig.position(name).expect("rig joint");
    let tip = |name: &str| rig.bone_tips[rig.joint(name).expect("rig joint").0];

    // Torso: elliptical sections from the crotch to the base of the neck.
    let width = [
        (m.crotch_y - 0.02 * h, m.hip_half_width * 0.92),
        (m.hip_y, m.hip_half_width),
        (m.waist_y, m.waist_half_width),
        (m.chest_y, m.chest_half_width),
        (m.shoulder_y - 0.03 * h, m.shoulder_half_width * 0.95),
        (m.shoulder_y + 0.012 * h, m.shoulder_half_width * 0.55),
    ];
    let depth_ratio = [
        (m.crotch_y, 0.68),
        (m.waist_y, 0.78),
        (m.chest_y, 0.72),
        (m.shoulder_y, 0.5),
    ];
    let mut torso_names = vec!["pelvis".to_string()];
    torso_names.extend(prefixed(rig, "spine."));
    torso_names.push("chest".into());
    let torso_chain = Chain::new(rig, &torso_names, pos("neck.0"));
    let (y0, y1) = (width[0].0, width[width.len() - 1].0);
    let rings: Vec<Ring> = (0..=14)
        .map(|i| {
            let y = lerp(y0, y1, i as f32 / 14.0);
            let half = profile(&width, y);
            let (z, depth) = side_depth(m, y, -0.008 * h, half * profile(&depth_ratio, y));
            Ring {
                center: Vec3::new(0.0, y, z),
                radius_ref: half,
                radius_cross: depth,
            }
        })
        .collect();
    tb.tube(&rings, Vec3::X, torso_chain);

    // Neck and head.
    let mut neck_names = vec!["chest".to_string()];
    neck_names.extend(prefixed(rig, "neck."));
    neck_names.push("head".into());
    let neck_chain = Chain::new(rig, &neck_names, tip("head"));
    let neck_r = m.neck_half_width;
    let neck = [
        Vec3::new(0.0, m.shoulder_y - 0.01 * h, -0.008 * h),
        Vec3::new(0.0, m.neck_y + 0.025 * h, 0.0),
    ];
    let neck_rings: Vec<Ring> = rings_along(&neck, &[(neck_r * 1.1, neck_r), (neck_r, neck_r)], 4)
        .into_iter()
        .map(|ring| {
            let (z, depth) = side_depth(m, ring.center.y, ring.center.z, ring.radius_cross);
            Ring {
                center: Vec3::new(ring.center.x, ring.center.y, z),
                radius_cross: depth,
                ..ring
            }
        })
        .collect();
    tb.tube(&neck_rings, Vec3::X, neck_chain);
    let face = FaceLayout::new(m);
    let (head_rx, head_ry, head_rz, head_c) = (face.rx, face.ry, face.rz, face.center);
    let head_rings: Vec<Ring> = (0..=12)
        .map(|i| {
            let phi = std::f32::consts::PI * (0.04 + 0.92 * i as f32 / 12.0);
            let s = phi.sin();
            let center = head_c + Vec3::Y * (-head_ry * phi.cos());
            let (z, depth) = side_depth(m, center.y, center.z, head_rz * s);
            Ring {
                center: Vec3::new(center.x, center.y, z),
                radius_ref: head_rx * s,
                radius_cross: depth,
            }
        })
        .collect();
    let head_chain = || Chain::new(rig, &["head".to_string()], tip("head"));
    tb.group = Group::Head;
    tb.tube(&head_rings, Vec3::X, head_chain());

    // Face, placed on the head ellipsoid: the front of the face is at
    // `front`, the eyes at the head's mid-height.
    let (head_z, head_depth, front) = (face.z, face.depth, face.front);
    let (rx, ry, eye_y) = (head_rx, head_ry, face.eye_y);
    // Nose: from the bridge between the eyes to the tip.
    let bridge = Vec3::new(0.0, eye_y - 0.08 * ry, front - 0.12 * head_depth);
    let nose_tip = Vec3::new(0.0, eye_y - 0.42 * ry, front + 0.14 * head_depth);
    tb.tube(
        &rings_along(
            &[bridge, nose_tip],
            &[(0.1 * rx, 0.08 * rx), (0.2 * rx, 0.16 * rx)],
            3,
        ),
        Vec3::X,
        head_chain(),
    );
    // Brow ridge across the forehead.
    let brow_y = eye_y + 0.2 * ry;
    let brow_z = front - 0.2 * head_depth;
    tb.tube(
        &rings_along(
            &[
                Vec3::new(-0.62 * rx, brow_y, brow_z - 0.12 * head_depth),
                Vec3::new(0.0, brow_y + 0.03 * ry, brow_z),
                Vec3::new(0.62 * rx, brow_y, brow_z - 0.12 * head_depth),
            ],
            &[
                (0.08 * ry, 0.1 * ry),
                (0.09 * ry, 0.11 * ry),
                (0.08 * ry, 0.1 * ry),
            ],
            3,
        ),
        Vec3::Y,
        head_chain(),
    );
    // Eye sockets carved under the brow.
    for sx in [-1.0f32, 1.0] {
        tb.carve(
            &ellipsoid(
                Vec3::new(sx * 0.36 * rx, eye_y, front + 0.04 * head_depth),
                0.2 * rx,
                0.13 * ry,
                0.16 * head_depth,
                6,
            ),
            Vec3::X,
            head_chain(),
        );
    }
    // Chin and jaw follow the jaw joint when there is one.
    let jaw_name = "jaw".to_string();
    let has_jaw = rig.joint(&jaw_name).is_some();
    let chin = Vec3::new(0.0, head_c.y - 0.8 * ry, head_z + 0.55 * head_depth);
    let jaw_chain = |tip_point: Vec3| {
        if has_jaw {
            Chain::new(rig, &["head".to_string(), jaw_name.clone()], tip_point)
        } else {
            head_chain()
        }
    };
    tb.tube(
        &ellipsoid(chin, 0.34 * rx, 0.2 * ry, 0.3 * head_depth, 6),
        Vec3::X,
        if has_jaw {
            Chain::new(rig, std::slice::from_ref(&jaw_name), chin)
        } else {
            head_chain()
        },
    );
    for sx in [-1.0f32, 1.0] {
        let angle = Vec3::new(
            sx * 0.78 * rx,
            head_c.y - 0.35 * ry,
            head_z - 0.05 * head_depth,
        );
        tb.tube(
            &rings_along(
                &[angle, chin],
                &[(0.2 * rx, 0.2 * rx), (0.22 * rx, 0.2 * rx)],
                4,
            ),
            Vec3::Y,
            jaw_chain(chin),
        );
    }
    // Ears on the sides of the head, flat across X.
    for sx in [-1.0f32, 1.0] {
        tb.tube(
            &ellipsoid(
                Vec3::new(
                    sx * 0.97 * rx,
                    eye_y - 0.08 * ry,
                    head_z - 0.08 * head_depth,
                ),
                0.1 * rx,
                0.3 * ry,
                0.2 * head_depth,
                6,
            ),
            Vec3::X,
            head_chain(),
        );
    }
    tb.group = Group::Body;

    // Arms with twist joints, palms and fingers.
    for side in Side::BOTH {
        tb.group = Group::Body;
        let n = |base: &str| side.name(base);
        let shoulder = pos(&n("upper_arm"));
        let elbow = pos(&n("forearm"));
        let wrist = pos(&n("hand"));
        let hand_id = rig.joint(&n("hand")).expect("hand");
        let back = rig.world[hand_id.0].rotation.rotate_vec3(Vec3::Y);
        let r = m.arm_radius;
        let arm_names: Vec<String> = [
            "clavicle",
            "upper_arm",
            "upper_arm_twist",
            "forearm",
            "forearm_twist",
            "hand",
        ]
        .iter()
        .map(|b| n(b))
        .collect();
        let arm_chain = Chain::new(rig, &arm_names, tip(&n("hand")));
        let forward = (elbow - shoulder).normalized();
        let start = shoulder - forward * (0.6 * r);
        tb.tube(
            &rings_along(
                &[start, shoulder, elbow, wrist],
                &[
                    (r, r),
                    (r * 1.05, r * 1.05),
                    (r * 0.8, r * 0.8),
                    (r * 0.6, r * 0.55),
                ],
                4,
            ),
            back,
            arm_chain,
        );

        // Palms and fingers are welded on their own, finer grid.
        tb.group = match side {
            Side::Left => Group::LeftHand,
            Side::Right => Group::RightHand,
        };
        let index_base = pos(&n("index.0"));
        let little_base = pos(&n("little.0"));
        let knuckles = index_base.lerp(little_base, 0.5);
        let palm_half = (index_base - little_base).length() * 0.5 + r * 0.25;
        let palm_chain = Chain::new(rig, &[n("forearm_twist"), n("hand")], knuckles);
        let thickness = palm_half * 0.35;
        // The reference axis across the palm is the back of the hand.
        tb.tube(
            &rings_along(
                &[wrist, knuckles],
                &[(thickness, palm_half * 0.8), (thickness * 0.8, palm_half)],
                3,
            ),
            back,
            palm_chain,
        );
        for finger in FINGERS {
            let joints: Vec<String> = (0..3).map(|i| n(&format!("{finger}.{i}"))).collect();
            let mut chain_names = vec![n("hand")];
            chain_names.extend(joints.iter().cloned());
            let tip_pos = tip(&joints[2]);
            let chain = Chain::new(rig, &chain_names, tip_pos);
            let base = pos(&joints[0]);
            let first = pos(&joints[1]) - base;
            let mut pts = vec![base - first * 0.3];
            pts.extend(joints.iter().map(|j| pos(j)));
            pts.push(tip_pos);
            // Thin enough to leave a clear gap between neighbouring fingers.
            let fr = first.length() * if finger == "thumb" { 0.26 } else { 0.2 };
            hand_radius[usize::from(side == Side::Right)] = first.length() * 0.2;
            let radii: Vec<(f32, f32)> = (0..pts.len())
                .map(|i| {
                    let k = 1.0 - 0.25 * i as f32 / (pts.len() - 1) as f32;
                    (fr * k, fr * k)
                })
                .collect();
            tb.tube(&rings_along(&pts, &radii, 2), back, chain);
        }
    }

    tb.group = Group::Body;

    // Legs and feet.
    for side in Side::BOTH {
        let n = |base: &str| side.name(base);
        let hip = pos(&n("thigh"));
        let knee = pos(&n("shin"));
        let ankle = pos(&n("foot"));
        let ball = pos(&n("toes"));
        let toe = tip(&n("toes"));
        let (tr, cr) = (m.thigh_radius, m.calf_radius);
        let leg_names = vec!["pelvis".to_string(), n("thigh"), n("shin"), n("foot")];
        let leg_chain = Chain::new(rig, &leg_names, ball);
        let top = hip + Vec3::Y * (0.03 * h);
        let mid_calf = knee.lerp(ankle, 0.35);
        tb.tube(
            &rings_along(
                &[top, hip, knee, mid_calf, ankle],
                &[
                    (tr * 0.95, tr * 0.95),
                    (tr, tr),
                    (cr * 0.95, cr * 0.95),
                    (cr, cr),
                    (cr * 0.6, cr * 0.6),
                ],
                3,
            ),
            Vec3::X,
            leg_chain,
        );
        let foot_chain = Chain::new(rig, &[n("shin"), n("foot"), n("toes")], toe);
        let foot_w = cr * 0.95;
        // Keep every section of the foot above the ground plane.
        let lift = |p: Vec3, r: f32| Vec3::new(p.x, p.y.max(r), p.z);
        let heel = lift(Vec3::new(ankle.x, 0.0, ankle.z - 0.045 * h), 0.025 * h);
        let arch = lift(ankle.lerp(ball, 0.5), 0.035 * h);
        tb.tube(
            &rings_along(
                &[heel, arch, lift(ball, 0.02 * h), lift(toe, 0.012 * h)],
                &[
                    (foot_w * 0.7, 0.025 * h),
                    (foot_w, 0.035 * h),
                    (foot_w * 1.05, 0.02 * h),
                    (foot_w * 0.8, 0.012 * h),
                ],
                3,
            ),
            Vec3::X,
            foot_chain,
        );
    }

    // Separate tubes first (face normals), then the welded surface, whose
    // vertices carry normals from the distance field.
    for part in &tb.parts {
        if style == MeshStyle::Tubes && !part.subtract {
            emit_tube(
                &mut mesh,
                segments,
                &part.rings,
                part.reference,
                &part.chain,
            );
        }
    }
    mesh.finish_normals();
    if let MeshStyle::Welded { cell, blend } = style {
        for group in Group::ALL {
            let parts: Vec<crate::weld::Part<'_>> = tb
                .parts
                .iter()
                .filter(|p| p.group == group)
                .map(|p| crate::weld::Part::new(&p.rings, p.reference, &p.chain, p.subtract))
                .collect();
            let (cell_k, blend_k) = group.scale();
            let mut step = (cell * cell_k).max(0.002) * h;
            let mut radius = (blend * blend_k).max(0.0) * h;
            // Hands: sample each finger with close to three cells across and
            // keep the blend well under the gap between fingers.
            let finger = match group {
                Group::LeftHand => hand_radius[0],
                Group::RightHand => hand_radius[1],
                _ => 0.0,
            };
            if finger > 0.0 {
                step = step.min(finger * 0.75).max(0.0005 * h);
                radius = radius.min(finger * 0.3);
            }
            crate::weld::weld(&parts, step, radius, &mut mesh);
        }
    }
    let uvs: Vec<[f32; 2]> = mesh
        .positions
        .iter()
        .map(|p| m.frame.uv(Vec3::new(p[0], p[1], p[2])))
        .collect();
    mesh.uvs = uvs;
    mesh
}
