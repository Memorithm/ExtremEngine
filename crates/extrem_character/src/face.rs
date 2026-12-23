//! Facial expressions as morph targets.
//!
//! Each shape is a smooth displacement field placed on the face landmarks
//! that the face geometry uses (eyes, brows, nose, mouth, cheeks), applied
//! only to vertices skinned to the head and jaw. Normal offsets come from
//! re-shading the displaced triangles, so lighting follows the shape.
//! Expressions and visemes are named mixes of these shapes, and drivers
//! let the face joints of the rig (jaw, eyelids, brows, lip corners) play
//! them from ordinary joint animation.

use crate::mesh::{FaceLayout, SkinnedMesh};
use crate::rig::{CharacterRig, Side};
use crate::silhouette::BodyMeasurements;
use extrem_animation::face::{Expression, Viseme, viseme_name};
use extrem_animation::morph::{MorphDriver, MorphSet, MorphTarget};
use extrem_math::Vec3;

/// Morph targets with their presets and joint drivers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceShapes {
    pub morphs: MorphSet,
    /// Emotions, a blink and one expression per viseme (`viseme:<name>`).
    pub expressions: Vec<Expression>,
    /// Face joints that play the shapes when animated.
    pub drivers: Vec<MorphDriver>,
}

/// Weight of `p` in an ellipsoidal bump of radii `r` around `c`, smooth and
/// zero outside.
fn bump(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let d = p - c;
    let d2 = (d.x / r.x).powi(2) + (d.y / r.y).powi(2) + (d.z / r.z).powi(2);
    if d2 < 1.0 { (1.0 - d2).powi(2) } else { 0.0 }
}

type Field<'a> = Box<dyn Fn(Vec3, Vec3) -> Vec3 + 'a>;

/// Names of every target, in export order.
pub const TARGETS: [&str; 19] = [
    "mouth_open",
    "mouth_smile.L",
    "mouth_smile.R",
    "mouth_frown.L",
    "mouth_frown.R",
    "mouth_pucker",
    "mouth_wide",
    "lips_press",
    "brow_raise.L",
    "brow_raise.R",
    "brow_lower.L",
    "brow_lower.R",
    "eye_close.L",
    "eye_close.R",
    "eye_wide.L",
    "eye_wide.R",
    "cheek_puff",
    "nose_wrinkle",
    "jaw_clench",
];

fn fields(f: FaceLayout) -> Vec<(String, Field<'static>)> {
    let (c, rx, ry, depth, front) = (f.center, f.rx, f.ry, f.depth, f.front);
    let mouth_y = c.y - 0.63 * ry;
    let brow_y = f.eye_y + 0.2 * ry;
    let lips = Vec3::new(0.0, mouth_y, front - 0.05 * depth);
    let lips_r = Vec3::new(0.42 * rx, 0.2 * ry, 0.6 * depth);
    let mut out: Vec<(String, Field<'static>)> = Vec::new();
    let mut add = |name: String, field: Field<'static>| out.push((name, field));

    add(
        "mouth_open".into(),
        Box::new(move |p, _| {
            let groove = bump(p, lips, Vec3::new(0.34 * rx, 0.07 * ry, 0.5 * depth));
            let lower = bump(
                p,
                lips - Vec3::Y * (0.12 * ry),
                Vec3::new(0.36 * rx, 0.14 * ry, 0.6 * depth),
            );
            Vec3::new(0.0, -0.12 * ry * lower, -0.14 * depth * groove)
        }),
    );
    for side in Side::BOTH {
        let sx = side_sign(side);
        let corner = Vec3::new(sx * 0.3 * rx, mouth_y, front - 0.12 * depth);
        let corner_r = Vec3::new(0.24 * rx, 0.2 * ry, 0.6 * depth);
        let cheek = Vec3::new(sx * 0.42 * rx, mouth_y + 0.3 * ry, front - 0.15 * depth);
        let cheek_r = Vec3::new(0.26 * rx, 0.2 * ry, 0.6 * depth);
        add(
            side.name("mouth_smile"),
            Box::new(move |p, _| {
                Vec3::new(sx * 0.08 * rx, 0.12 * ry, -0.05 * depth) * bump(p, corner, corner_r)
                    + Vec3::new(0.0, 0.07 * ry, 0.06 * depth) * bump(p, cheek, cheek_r)
            }),
        );
        add(
            side.name("mouth_frown"),
            Box::new(move |p, _| {
                Vec3::new(-sx * 0.02 * rx, -0.12 * ry, -0.02 * depth) * bump(p, corner, corner_r)
            }),
        );
    }
    add(
        "mouth_pucker".into(),
        Box::new(move |p, _| {
            let w = bump(p, lips, lips_r);
            Vec3::new(-0.45 * p.x, 0.0, 0.3 * depth) * w
        }),
    );
    add(
        "mouth_wide".into(),
        Box::new(move |p, _| {
            let w = bump(p, lips, lips_r);
            Vec3::new(0.35 * p.x, 0.0, -0.1 * depth) * w
        }),
    );
    add(
        "lips_press".into(),
        Box::new(move |p, _| {
            let w = bump(p, lips, Vec3::new(0.36 * rx, 0.1 * ry, 0.5 * depth));
            Vec3::new(0.0, 0.0, -0.08 * depth) * w
        }),
    );
    for side in Side::BOTH {
        let sx = side_sign(side);
        let brow = Vec3::new(sx * 0.36 * rx, brow_y, front - 0.15 * depth);
        let brow_r = Vec3::new(0.36 * rx, 0.26 * ry, 0.6 * depth);
        add(
            side.name("brow_raise"),
            Box::new(move |p, _| Vec3::Y * (0.12 * ry * bump(p, brow, brow_r))),
        );
        add(
            side.name("brow_lower"),
            Box::new(move |p, _| {
                Vec3::new(-sx * 0.04 * rx, -0.1 * ry, 0.03 * depth) * bump(p, brow, brow_r)
            }),
        );
    }
    for side in Side::BOTH {
        let sx = side_sign(side);
        let eye = Vec3::new(sx * 0.36 * rx, f.eye_y, front);
        let eye_r = Vec3::new(0.25 * rx, 0.2 * ry, 0.6 * depth);
        let eye_y = f.eye_y;
        add(
            side.name("eye_close"),
            Box::new(move |p, _| {
                let w = bump(p, eye, eye_r);
                let lid = if p.y > eye_y { -0.06 * ry } else { 0.02 * ry };
                Vec3::new(0.0, lid, 0.14 * depth) * w
            }),
        );
        add(
            side.name("eye_wide"),
            Box::new(move |p, _| {
                let w = bump(p, eye, eye_r);
                let lid = if p.y > eye_y { 0.05 * ry } else { -0.02 * ry };
                Vec3::new(0.0, lid, -0.05 * depth) * w
            }),
        );
    }
    add(
        "cheek_puff".into(),
        Box::new(move |p, n| {
            let r = Vec3::new(0.34 * rx, 0.3 * ry, 0.7 * depth);
            let at = |sx: f32| Vec3::new(sx * 0.52 * rx, mouth_y + 0.12 * ry, f.z + 0.6 * depth);
            n * (0.12 * rx * (bump(p, at(1.0), r) + bump(p, at(-1.0), r)))
        }),
    );
    add(
        "nose_wrinkle".into(),
        Box::new(move |p, _| {
            let nose = Vec3::new(0.0, f.eye_y - 0.3 * ry, front + 0.05 * depth);
            let w = bump(p, nose, Vec3::new(0.32 * rx, 0.3 * ry, 0.6 * depth));
            Vec3::new(0.0, 0.06 * ry, -0.02 * depth) * w
        }),
    );
    add(
        "jaw_clench".into(),
        Box::new(move |p, n| {
            let r = Vec3::new(0.25 * rx, 0.3 * ry, 0.6 * depth);
            let at = |sx: f32| Vec3::new(sx * 0.75 * rx, c.y - 0.45 * ry, f.z);
            n * (0.06 * rx * (bump(p, at(1.0), r) + bump(p, at(-1.0), r)))
        }),
    );
    out.sort_by_key(|(name, _)| TARGETS.iter().position(|t| t == name));
    out
}

fn side_sign(side: Side) -> f32 {
    match side {
        Side::Left => 1.0,
        Side::Right => -1.0,
    }
}

/// Area-weighted normals of the listed vertices.
fn shade(positions: &[Vec3], indices: &[u32], tris: &[usize], out: &mut [Vec3]) {
    for &t in tris {
        let [a, b, c] = [0, 1, 2].map(|k| indices[t * 3 + k] as usize);
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for v in [a, b, c] {
            out[v] += n;
        }
    }
}

fn normalized_or_zero(v: Vec3) -> Vec3 {
    if v.length_squared() > 1.0e-20 {
        v.normalized()
    } else {
        Vec3::ZERO
    }
}

/// Builds the expression shapes for `mesh`, fitted to `rig`.
pub fn build_face_shapes(
    m: &BodyMeasurements,
    rig: &CharacterRig,
    mesh: &SkinnedMesh,
) -> FaceShapes {
    let layout = FaceLayout::new(m);
    // Vertices skinned to the head, the jaw or the face joints.
    let face_joints: Vec<bool> = rig
        .skeleton()
        .joints()
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let name = j.name.as_str();
            name == "head"
                || ["jaw", "tongue", "eye", "brow", "lip_corner"]
                    .iter()
                    .any(|p| name.starts_with(p))
                || rig.skeleton().joints()[i]
                    .parent
                    .is_some_and(|p| rig.skeleton().joints()[p.0].name == "jaw")
        })
        .collect();
    let positions: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();
    let normals: Vec<Vec3> = mesh
        .normals
        .iter()
        .map(|n| Vec3::new(n[0], n[1], n[2]))
        .collect();
    let mask: Vec<f32> = mesh
        .joints
        .iter()
        .zip(&mesh.weights)
        .map(|(j, w)| {
            j.iter()
                .zip(w)
                .filter(|(j, _)| face_joints.get(usize::from(**j)).copied().unwrap_or(false))
                .map(|(_, w)| *w)
                .sum::<f32>()
        })
        .collect();
    // Triangles around each vertex, for re-shading.
    let mut vertex_tris: Vec<Vec<usize>> = vec![Vec::new(); positions.len()];
    for t in 0..mesh.indices.len() / 3 {
        for k in 0..3 {
            vertex_tris[mesh.indices[t * 3 + k] as usize].push(t);
        }
    }

    let mut targets = Vec::new();
    for (name, field) in fields(layout) {
        let mut moved = positions.clone();
        let mut offsets = vec![Vec3::ZERO; positions.len()];
        let mut any = vec![false; positions.len()];
        for (i, &p) in positions.iter().enumerate() {
            if mask[i] <= 0.0 {
                continue;
            }
            let d = field(p, normals[i]) * mask[i];
            if d.length_squared() > 1.0e-14 {
                offsets[i] = d;
                moved[i] = p + d;
                any[i] = true;
            }
        }
        // Re-shade every vertex of a triangle that moved, over all of its
        // triangles, so boundary normals see their whole neighbourhood.
        let mut affected = vec![false; positions.len()];
        for i in (0..positions.len()).filter(|&i| any[i]) {
            for &t in &vertex_tris[i] {
                for k in 0..3 {
                    affected[mesh.indices[t * 3 + k] as usize] = true;
                }
            }
        }
        let mut tris: Vec<usize> = (0..positions.len())
            .filter(|&i| affected[i])
            .flat_map(|i| vertex_tris[i].iter().copied())
            .collect();
        tris.sort_unstable();
        tris.dedup();
        let mut before = vec![Vec3::ZERO; positions.len()];
        let mut after = vec![Vec3::ZERO; positions.len()];
        shade(&positions, &mesh.indices, &tris, &mut before);
        shade(&moved, &mesh.indices, &tris, &mut after);
        let mut target = MorphTarget {
            name,
            vertices: Vec::new(),
            positions: Vec::new(),
            normals: Vec::new(),
        };
        for i in 0..positions.len() {
            let dn = if !affected[i] || before[i] == Vec3::ZERO {
                Vec3::ZERO
            } else {
                normalized_or_zero(after[i]) - normalized_or_zero(before[i])
            };
            if any[i] || dn.length_squared() > 1.0e-10 {
                target.vertices.push(i as u32);
                target.positions.push(offsets[i]);
                target.normals.push(dn);
            }
        }
        targets.push(target);
    }
    let morphs = MorphSet::new(positions.len(), targets).unwrap_or_default();
    FaceShapes {
        drivers: drivers(rig),
        expressions: expressions(),
        morphs,
    }
}

/// Emotions, a blink and one expression per viseme, named like
/// [`extrem_animation::face::standard_expressions`] (`viseme:<name>`).
pub fn expressions() -> Vec<Expression> {
    let both = |base: &str, w: f32| [(format!("{base}.L"), w), (format!("{base}.R"), w)];
    let make = |name: &str, parts: Vec<(String, f32)>| Expression {
        name: name.to_owned(),
        morphs: parts,
        joints: Vec::new(),
    };
    let one = |n: &str, w: f32| (n.to_owned(), w);
    let mut list = vec![make("neutral", Vec::new())];
    list.push(make(
        "joy",
        [
            both("mouth_smile", 1.0),
            both("eye_close", 0.25),
            both("brow_raise", 0.2),
        ]
        .concat(),
    ));
    list.push(make(
        "sadness",
        [
            both("mouth_frown", 0.8),
            both("brow_raise", 0.5),
            both("eye_close", 0.3),
        ]
        .concat(),
    ));
    list.push(make(
        "anger",
        [
            both("brow_lower", 1.0).to_vec(),
            vec![
                one("lips_press", 0.6),
                one("nose_wrinkle", 0.4),
                one("jaw_clench", 0.7),
            ],
        ]
        .concat(),
    ));
    list.push(make(
        "surprise",
        [
            both("brow_raise", 1.0).to_vec(),
            both("eye_wide", 1.0).to_vec(),
            vec![one("mouth_open", 0.8)],
        ]
        .concat(),
    ));
    list.push(make(
        "fear",
        [
            both("brow_raise", 0.7).to_vec(),
            both("eye_wide", 0.8).to_vec(),
            vec![one("mouth_wide", 0.5), one("mouth_open", 0.3)],
        ]
        .concat(),
    ));
    list.push(make(
        "disgust",
        [
            both("mouth_frown", 0.4).to_vec(),
            both("brow_lower", 0.4).to_vec(),
            vec![one("nose_wrinkle", 1.0)],
        ]
        .concat(),
    ));
    list.push(make("blink", both("eye_close", 1.0).to_vec()));
    for (viseme, parts) in [
        (Viseme::Silence, vec![]),
        (Viseme::Bilabial, vec![one("lips_press", 1.0)]),
        (
            Viseme::Labiodental,
            vec![one("mouth_open", 0.15), one("lips_press", 0.4)],
        ),
        (
            Viseme::Dental,
            vec![one("mouth_open", 0.25), one("mouth_wide", 0.3)],
        ),
        (
            Viseme::Alveolar,
            vec![one("mouth_open", 0.3), one("mouth_wide", 0.2)],
        ),
        (Viseme::Velar, vec![one("mouth_open", 0.4)]),
        (
            Viseme::Postalveolar,
            vec![one("mouth_open", 0.3), one("mouth_pucker", 0.5)],
        ),
        (
            Viseme::Sibilant,
            vec![one("mouth_open", 0.1), one("mouth_wide", 0.6)],
        ),
        (Viseme::Nasal, vec![one("mouth_open", 0.2)]),
        (
            Viseme::Rhotic,
            vec![one("mouth_open", 0.25), one("mouth_pucker", 0.3)],
        ),
        (Viseme::OpenA, vec![one("mouth_open", 1.0)]),
        (
            Viseme::MidE,
            vec![one("mouth_open", 0.4), one("mouth_wide", 0.7)],
        ),
        (
            Viseme::CloseI,
            vec![one("mouth_open", 0.2), one("mouth_wide", 0.9)],
        ),
        (
            Viseme::RoundO,
            vec![one("mouth_open", 0.6), one("mouth_pucker", 0.6)],
        ),
        (
            Viseme::RoundU,
            vec![one("mouth_open", 0.2), one("mouth_pucker", 1.0)],
        ),
    ] {
        list.push(make(&format!("viseme:{}", viseme_name(viseme)), parts));
    }
    list
}

/// Face joints that play the shapes. Right-side rotations about Y and Z are
/// mirrored, so their ranges flip sign.
fn drivers(rig: &CharacterRig) -> Vec<MorphDriver> {
    let mut list = vec![MorphDriver::new("jaw", Vec3::X, [0.0, 0.5], "mouth_open")];
    for side in Side::BOTH {
        let s = side_sign(side);
        let n = |base: &str| side.name(base);
        list.push(MorphDriver::new(
            &n("eyelid_upper"),
            Vec3::X,
            [0.0, 1.2],
            &n("eye_close"),
        ));
        list.push(MorphDriver::new(
            &n("eyelid_upper"),
            Vec3::X,
            [0.0, -0.3],
            &n("eye_wide"),
        ));
        list.push(MorphDriver::new(
            &n("brow"),
            Vec3::X,
            [0.0, -0.3],
            &n("brow_raise"),
        ));
        list.push(MorphDriver::new(
            &n("brow"),
            Vec3::X,
            [0.0, 0.3],
            &n("brow_lower"),
        ));
        list.push(MorphDriver::new(
            &n("lip_corner"),
            Vec3::Z,
            [0.0, 0.4 * s],
            &n("mouth_smile"),
        ));
        list.push(MorphDriver::new(
            &n("lip_corner"),
            Vec3::Z,
            [0.0, -0.4 * s],
            &n("mouth_frown"),
        ));
    }
    list.retain(|d| rig.joint(&d.joint).is_some());
    list
}
