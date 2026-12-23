//! End-to-end checks on synthetic front-view figures with known proportions.

use extrem_animation::JointId;
use extrem_animation::rig::{JointLimit, Rig, RigDefinition};
use extrem_animation::skin::{SkinVertex, deform};
use extrem_character::{CharacterOptions, RgbaImage, autoskin, character_from_image};
use extrem_math::{Mat4, Quat, Transform, Vec3};

const W: u32 = 600;
const TOP: f32 = 50.0;
const H: f32 = 500.0;
const CX: f32 = 300.0;

fn capsule(image: &mut RgbaImage, a: (f32, f32), b: (f32, f32), r: f32, color: [u8; 4]) {
    let (x0, x1) = (a.0.min(b.0) - r, a.0.max(b.0) + r);
    let (y0, y1) = (a.1.min(b.1) - r, a.1.max(b.1) + r);
    for y in y0.floor().max(0.0) as u32..=(y1.ceil() as u32).min(image.height() - 1) {
        for x in x0.floor().max(0.0) as u32..=(x1.ceil() as u32).min(image.width() - 1) {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let ab = (b.0 - a.0, b.1 - a.1);
            let len2 = (ab.0 * ab.0 + ab.1 * ab.1).max(1e-6);
            let t = (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / len2).clamp(0.0, 1.0);
            let q = (a.0 + ab.0 * t, a.1 + ab.1 * t);
            if (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) <= r * r {
                image.set_pixel(x, y, color);
            }
        }
    }
}

fn f(fraction: f32) -> f32 {
    TOP + fraction * H
}

/// Arm poses of the synthetic figure.
#[derive(Clone, Copy, PartialEq)]
enum Arms {
    Raised,
    Lowered,
    /// Elbow out at shoulder height, forearm hanging down.
    Bent,
}

/// Pixel coordinates of the drawn left elbow and wrist for `Arms::Bent`.
const BENT_ELBOW: (f32, f32) = (0.28, 0.25);
const BENT_WRIST: (f32, f32) = (0.30, 0.43);

fn figure(arms_raised: bool) -> RgbaImage {
    figure_with(if arms_raised {
        Arms::Raised
    } else {
        Arms::Lowered
    })
}

/// A figure drawn from capsules: head, neck, torso, legs and two arms.
fn figure_with(arms: Arms) -> RgbaImage {
    let mut image = RgbaImage::filled(W, 640, [245, 245, 240, 255]).unwrap();
    let skin = [205, 150, 120, 255];
    let shirt = [40, 90, 170, 255];
    let trousers = [50, 50, 60, 255];
    capsule(&mut image, (CX, f(0.06)), (CX, f(0.075)), 0.05 * H, skin);
    capsule(&mut image, (CX, f(0.12)), (CX, f(0.17)), 0.028 * H, skin);
    let profile = [
        (0.17, 0.10),
        (0.19, 0.12),
        (0.28, 0.10),
        (0.38, 0.08),
        (0.48, 0.10),
        (0.52, 0.09),
    ];
    for y in f(0.17) as u32..=f(0.52) as u32 {
        let fy = (y as f32 + 0.5 - TOP) / H;
        let mut half = profile[0].1;
        for pair in profile.windows(2) {
            if fy >= pair[0].0 && fy <= pair[1].0 {
                let t = (fy - pair[0].0) / (pair[1].0 - pair[0].0);
                half = pair[0].1 + (pair[1].1 - pair[0].1) * t;
            }
        }
        let color = if fy < 0.42 { shirt } else { trousers };
        for x in (CX - half * H) as u32..=(CX + half * H) as u32 {
            image.set_pixel(x, y, color);
        }
    }
    for side in [1.0f32, -1.0] {
        capsule(
            &mut image,
            (CX + side * 0.055 * H, f(0.5)),
            (CX + side * 0.058 * H, f(0.72)),
            0.045 * H,
            trousers,
        );
        capsule(
            &mut image,
            (CX + side * 0.058 * H, f(0.72)),
            (CX + side * 0.06 * H, f(0.965)),
            0.034 * H,
            trousers,
        );
        capsule(
            &mut image,
            (CX + side * 0.06 * H, f(0.975)),
            (CX + side * 0.065 * H, f(0.98)),
            0.02 * H,
            [20, 20, 20, 255],
        );
        let shoulder = (CX + side * 0.11 * H, f(0.19));
        match arms {
            Arms::Raised => capsule(
                &mut image,
                shoulder,
                (CX + side * 0.45 * H, f(0.19)),
                0.025 * H,
                skin,
            ),
            Arms::Lowered => capsule(
                &mut image,
                shoulder,
                (CX + side * 0.17 * H, f(0.55)),
                0.025 * H,
                skin,
            ),
            Arms::Bent => {
                let elbow = (CX + side * BENT_ELBOW.0 * H, f(BENT_ELBOW.1));
                let wrist = (CX + side * BENT_WRIST.0 * H, f(BENT_WRIST.1));
                let tip = (CX + side * 0.305 * H, f(0.5));
                capsule(&mut image, shoulder, elbow, 0.025 * H, skin);
                capsule(&mut image, elbow, wrist, 0.022 * H, skin);
                capsule(&mut image, wrist, tip, 0.018 * H, skin);
            }
        }
    }
    image
}

fn frac_from_top(y_world: f32, height: f32) -> f32 {
    1.0 - y_world / height
}

#[test]
fn landmarks_match_drawn_proportions() {
    for raised in [true, false] {
        let options = CharacterOptions::default();
        let c = character_from_image(&figure(raised), &options).unwrap();
        let m = &c.measurements;
        let height = options.height;
        assert!(
            (m.head_top_y - height).abs() < 0.02 * height,
            "head top {}",
            m.head_top_y
        );
        let crotch = frac_from_top(m.crotch_y, height);
        assert!((crotch - 0.52).abs() < 0.04, "crotch at {crotch}");
        let neck = frac_from_top(m.neck_y, height);
        assert!((0.1..0.2).contains(&neck), "neck at {neck}");
        for side in [1.0f32, -1.0] {
            let tip = m.hand_tip(side);
            assert!(tip.x * side > 0.0, "hand on wrong side");
            let tip_from_top = frac_from_top(tip.y, height);
            if raised {
                assert!(tip.x.abs() > 0.38 * height, "raised hand x {}", tip.x);
                assert!(
                    (tip_from_top - 0.19).abs() < 0.05,
                    "raised hand y {tip_from_top}"
                );
            } else {
                assert!(
                    (0.48..0.65).contains(&tip_from_top),
                    "lowered hand y {tip_from_top}"
                );
            }
        }
        assert!((m.left.ankle.x - 0.06 * height).abs() < 0.03 * height);
        assert!((m.right.ankle.x + 0.06 * height).abs() < 0.03 * height);
    }
}

#[test]
fn rig_is_the_standard_humanoid_fitted_to_the_picture() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    assert!(c.rig.len() >= 70, "only {} joints", c.rig.len());
    for name in [
        "pelvis",
        "head",
        "eye.L",
        "index.2.R",
        "thumb.0.L",
        "toes.R",
        "shin.L",
        "forearm_twist.L",
    ] {
        assert!(c.rig.joint(name).is_some(), "missing {name}");
    }
    assert!(matches!(
        c.rig.limit("shin.L"),
        Some(JointLimit::Hinge { .. })
    ));
    assert!(matches!(
        c.rig.limit("upper_arm.R"),
        Some(JointLimit::BallSocket { .. })
    ));
    let hand = c.rig.position("hand.L").unwrap();
    let elbow = c.rig.position("forearm.L").unwrap();
    assert!(hand.x > elbow.x && elbow.x > 0.0);
    let ankle = c.rig.position("foot.R").unwrap();
    assert!(ankle.x < 0.0 && ankle.y < 0.1 * 1.75);
    // The exchange format round-trips through validation unchanged.
    let json = c.rig_json().unwrap();
    let parsed: RigDefinition = serde_json::from_str(&json).unwrap();
    let again = Rig::from_definition(parsed).unwrap();
    assert_eq!(again.definition(), c.rig.definition());
}

#[test]
fn mesh_is_closed_outward_and_fully_weighted() {
    let options = CharacterOptions::default();
    let c = character_from_image(&figure(false), &options).unwrap();
    let mesh = &c.mesh;
    assert!(mesh.vertex_count() > 2000);
    assert!(
        mesh.indices
            .iter()
            .all(|i| (*i as usize) < mesh.vertex_count())
    );
    assert!(mesh.signed_volume() > 0.0);
    for (w, n) in mesh.weights.iter().zip(&mesh.normals) {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-3);
    }
    assert!(mesh.uvs.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    let (min, max) = mesh.bounds();
    assert!(min[1] > -0.02 && min[1] < 0.03, "feet at {}", min[1]);
    assert!(
        (max[1] - options.height).abs() < 0.05 * options.height,
        "top at {}",
        max[1]
    );
}

fn palette(c: &extrem_character::Character, posed: &[(JointId, Quat)]) -> Vec<Mat4> {
    let joints = c.rig.skeleton().joints();
    let mut world: Vec<Transform> = Vec::with_capacity(joints.len());
    for (index, joint) in joints.iter().enumerate() {
        let mut local = joint.bind_pose;
        if let Some((_, q)) = posed.iter().find(|(id, _)| id.0 == index) {
            local.rotation = (local.rotation * *q).normalized();
        }
        let w = match joint.parent {
            Some(p) => Transform::combine(world[p.0], local),
            None => local,
        };
        world.push(w);
    }
    world
        .iter()
        .zip(joints)
        .map(|(w, j)| w.to_mat4().multiply(j.inverse_bind_matrix))
        .collect()
}

fn skin_vertices(c: &extrem_character::Character) -> Vec<SkinVertex> {
    (0..c.mesh.vertex_count())
        .map(|i| {
            let p = c.mesh.positions[i];
            let n = c.mesh.normals[i];
            let j = c.mesh.joints[i];
            let w = c.mesh.weights[i];
            SkinVertex {
                position: Vec3::new(p[0], p[1], p[2]),
                normal: Vec3::new(n[0], n[1], n[2]),
                influences: [0, 1, 2, 3].map(|k| (JointId(usize::from(j[k])), w[k])),
            }
        })
        .collect()
}

#[test]
fn bind_pose_is_rest_and_elbow_bends_only_the_forearm() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let vertices = skin_vertices(&c);
    let rest = deform(&vertices, &palette(&c, &[])).unwrap();
    for (v, d) in vertices.iter().zip(&rest) {
        assert!((v.position - d.position).length() < 1e-4);
    }
    let elbow = c.rig.joint("forearm.L").unwrap();
    let Some(JointLimit::Hinge { axis, .. }) = c.rig.limit("forearm.L") else {
        panic!("elbow must be a hinge");
    };
    let axis = *axis;
    let bent = deform(
        &vertices,
        &palette(
            &c,
            &[(elbow, Quat::from_axis_angle(axis, 90f32.to_radians()))],
        ),
    )
    .unwrap();
    let hand_x = c.rig.position("hand.L").unwrap().x;
    let mut moved_hand = 0;
    for (v, d) in vertices.iter().zip(&bent) {
        let delta = (v.position - d.position).length();
        if v.position.x < 0.0 || v.position.y < 1.0 {
            assert!(delta < 1e-4, "right side or lower body moved");
        }
        if v.position.x > hand_x {
            assert!(delta > 0.05, "hand did not follow the forearm");
            moved_hand += 1;
        }
    }
    assert!(moved_hand > 100);
}

#[test]
fn glb_export_is_well_formed() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let glb = c.to_glb("hero").unwrap();
    assert_eq!(&glb[..4], b"glTF");
    let u32_at = |o: usize| u32::from_le_bytes(glb[o..o + 4].try_into().unwrap()) as usize;
    assert_eq!(u32_at(4), 2);
    assert_eq!(u32_at(8), glb.len());
    let json_len = u32_at(12);
    assert_eq!(&glb[16..20], b"JSON");
    let doc: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let bin_start = 20 + json_len;
    let bin_len = u32_at(bin_start);
    assert_eq!(&glb[bin_start + 4..bin_start + 8], b"BIN\0");
    assert_eq!(bin_start + 8 + bin_len, glb.len());
    assert_eq!(
        doc["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
        bin_len
    );
    assert_eq!(
        doc["skins"][0]["joints"].as_array().unwrap().len(),
        c.rig.len()
    );
    assert_eq!(doc["nodes"].as_array().unwrap().len(), c.rig.len() + 1);
    assert_eq!(
        doc["scenes"][0]["extras"]["extrem.rig"]["format"],
        "extrem.rig"
    );
    let vertices = c.mesh.vertex_count() as u64;
    let attributes = &doc["meshes"][0]["primitives"][0]["attributes"];
    for key in ["POSITION", "NORMAL", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"] {
        let accessor = attributes[key].as_u64().unwrap() as usize;
        assert_eq!(
            doc["accessors"][accessor]["count"].as_u64().unwrap(),
            vertices
        );
    }
    for view in doc["bufferViews"].as_array().unwrap() {
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(offset % 4, 0);
        assert!(offset + view["byteLength"].as_u64().unwrap() as usize <= bin_len);
    }
    let image_view = doc["images"][0]["bufferView"].as_u64().unwrap() as usize;
    let offset = doc["bufferViews"][image_view]["byteOffset"]
        .as_u64()
        .unwrap() as usize;
    let png = &glb[bin_start + 8 + offset..];
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn automatic_weights_bind_external_geometry() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let (joints, weights) = autoskin::bone_distance_weights(&c.rig, &c.mesh.positions);
    assert_eq!(joints.len(), c.mesh.vertex_count());
    for w in &weights {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    }
    let foot = c.rig.position("foot.L").unwrap();
    let (j, w) = autoskin::bone_distance_weights(&c.rig, &[[foot.x, foot.y - 0.01, foot.z + 0.03]]);
    let dominant = j[0][(0..4).max_by(|a, b| w[0][*a].total_cmp(&w[0][*b])).unwrap()];
    let name = &c.rig.skeleton().joints()[usize::from(dominant)].name;
    assert!(name == "foot.L" || name == "shin.L", "dominant {name}");
}

#[test]
fn png_input_runs_through_the_whole_pipeline() {
    let bytes = figure(false).encode_png().unwrap();
    let image = RgbaImage::decode_png(&bytes).unwrap();
    let c = character_from_image(&image, &CharacterOptions::default()).unwrap();
    assert!(c.texture.width() <= 1024);
    assert!(!c.to_glb("from_png").unwrap().is_empty());
}

#[test]
fn fitted_bind_pose_respects_every_joint_limit() {
    for raised in [true, false] {
        let c = character_from_image(&figure(raised), &CharacterOptions::default()).unwrap();
        let mut pose = c.rig.rig.bind_pose();
        assert!(c.rig.rig.admits(&pose, 1e-4).unwrap());
        assert_eq!(c.rig.rig.constrain(&mut pose).unwrap(), 0);
    }
}

#[test]
fn bent_elbows_are_found_and_bent_within_the_hinge() {
    let c = character_from_image(&figure_with(Arms::Bent), &CharacterOptions::default()).unwrap();
    let h = 1.75;
    let elbow = c.measurements.left.elbow;
    let frame = c.measurements.frame;
    let expected = Vec3::new(
        frame.world_x(CX + BENT_ELBOW.0 * H),
        frame.world_y(f(BENT_ELBOW.1)),
        0.0,
    );
    assert!(
        (elbow - expected).length() < 0.06 * h,
        "elbow {elbow:?} vs {expected:?}"
    );
    let rig_elbow = c.rig.position("forearm.L").unwrap();
    let rig_wrist = c.rig.position("hand.L").unwrap();
    let rig_shoulder = c.rig.position("upper_arm.L").unwrap();
    let upper = (rig_elbow - rig_shoulder).normalized();
    let lower = (rig_wrist - rig_elbow).normalized();
    assert!(upper.dot(lower) < 0.7, "the rig arm is not bent");
    let mut pose = c.rig.rig.bind_pose();
    assert!(c.rig.rig.admits(&pose, 1e-3).unwrap());
    assert_eq!(c.rig.rig.constrain(&mut pose).unwrap(), 0);
}

#[test]
fn keypoints_override_the_silhouette() {
    use extrem_character::{Keypoints, LimbKeypoints};
    let image = figure(false);
    let mut options = CharacterOptions::default();
    // Bend the left knee forward in the picture plane: knee pushed outward.
    let knee_px = [CX + 0.11 * H, f(0.72)];
    options.keypoints = Some(Keypoints {
        left: LimbKeypoints {
            knee: Some(knee_px),
            ..LimbKeypoints::default()
        },
        right: LimbKeypoints::default(),
    });
    let c = character_from_image(&image, &options).unwrap();
    let knee = c.rig.position("shin.L").unwrap();
    let frame = c.measurements.frame;
    assert!((knee.x - frame.world_x(knee_px[0])).abs() < 1e-3);
    assert!((knee.y - frame.world_y(knee_px[1])).abs() < 1e-3);
    let mut pose = c.rig.rig.bind_pose();
    assert_eq!(c.rig.rig.constrain(&mut pose).unwrap(), 0);

    options.keypoints = Some(Keypoints {
        left: LimbKeypoints {
            elbow: Some([-5.0, 10.0]),
            ..LimbKeypoints::default()
        },
        right: LimbKeypoints::default(),
    });
    assert!(character_from_image(&image, &options).is_err());
}

#[test]
fn welded_body_is_one_closed_oriented_surface() {
    use extrem_character::MeshStyle;
    use std::collections::HashMap;
    let welded = character_from_image(&figure(false), &CharacterOptions::default()).unwrap();
    let tubes = character_from_image(
        &figure(false),
        &CharacterOptions {
            mesh_style: MeshStyle::Tubes,
            ..CharacterOptions::default()
        },
    )
    .unwrap();
    let mesh = &welded.mesh;
    // Every directed edge is matched by as many reversed ones: the surfaces
    // are closed and consistently wound. Thin places (between fingers) may
    // share an edge between two sheets, but only on very few edges.
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    for t in mesh.indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry((a, b)).or_default() += 1;
        }
    }
    let open = directed
        .iter()
        .filter(|((a, b), n)| directed.get(&(*b, *a)) != Some(*n))
        .count();
    assert_eq!(open, 0, "{open} open or inconsistently wound edges");
    let shared = directed.values().filter(|n| **n > 1).count();
    assert!(
        shared * 1000 < directed.len(),
        "{shared} edges shared by several sheets"
    );
    // Same body, within a few percent of the volume of the overlapping tubes
    // (which count overlaps twice, so they are larger).
    let (vw, vt) = (mesh.signed_volume(), tubes.mesh.signed_volume());
    assert!(
        vw > 0.0 && vw < vt * 1.05 && vw > vt * 0.6,
        "welded {vw} tubes {vt}"
    );
    for (w, n) in mesh.weights.iter().zip(&mesh.normals) {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-3);
    }
    assert!(
        character_from_image(
            &figure(false),
            &CharacterOptions {
                mesh_style: MeshStyle::Welded {
                    cell: 0.0,
                    blend: 0.01
                },
                ..CharacterOptions::default()
            }
        )
        .is_err()
    );
}

/// Side view facing right: torso deeper at the belly than at the chest.
fn side_figure() -> RgbaImage {
    let mut image = RgbaImage::filled(W, 640, [245, 245, 240, 255]).unwrap();
    let skin = [205, 150, 120, 255];
    let cloth = [40, 90, 170, 255];
    let zc = CX;
    capsule(
        &mut image,
        (zc + 0.01 * H, f(0.06)),
        (zc + 0.01 * H, f(0.075)),
        0.055 * H,
        skin,
    );
    capsule(&mut image, (zc, f(0.12)), (zc, f(0.17)), 0.03 * H, skin);
    for y in f(0.17) as u32..=f(0.52) as u32 {
        let fy = (y as f32 + 0.5 - TOP) / H;
        let belly = 0.035 * (1.0 - ((fy - 0.40) / 0.07).powi(2)).max(0.0);
        let front = 0.065 + belly;
        let back = 0.06;
        for x in (zc - back * H) as u32..=(zc + front * H) as u32 {
            image.set_pixel(x, y, cloth);
        }
    }
    capsule(&mut image, (zc, f(0.5)), (zc, f(0.965)), 0.05 * H, cloth);
    capsule(
        &mut image,
        (zc - 0.02 * H, f(0.98)),
        (zc + 0.1 * H, f(0.98)),
        0.02 * H,
        [20, 20, 20, 255],
    );
    image
}

#[test]
fn side_view_gives_the_body_its_depth() {
    use extrem_character::{SideView, Views, character_from_views};
    let front = figure(false);
    let side = side_figure();
    let options = CharacterOptions::default();
    let flat = character_from_image(&front, &options).unwrap();
    let deep = character_from_views(
        &Views {
            front: &front,
            side: Some(SideView {
                image: &side,
                faces_right: true,
            }),
            back: None,
        },
        &options,
    )
    .unwrap();
    let profile = deep.measurements.depth.as_ref().unwrap();
    let m = &deep.measurements;
    let belly_y = m.frame.world_y(f(0.40));
    let chest_y = m.frame.world_y(f(0.25));
    let (bf, bb) = profile.at(belly_y).unwrap();
    let (cf, cb) = profile.at(chest_y).unwrap();
    assert!(
        bf - bb > cf - cb + 0.03,
        "belly {} chest {}",
        bf - bb,
        cf - cb
    );
    let front_at = |c: &extrem_character::Character, y: f32| {
        c.mesh
            .positions
            .iter()
            .filter(|p| p[0].abs() < 0.04 && (p[1] - y).abs() < 0.015)
            .map(|p| p[2])
            .fold(f32::MIN, f32::max)
    };
    let belly_front = front_at(&deep, belly_y);
    assert!(
        (belly_front - bf).abs() < 0.025,
        "mesh {belly_front} profile {bf}"
    );
    assert!(belly_front > front_at(&flat, belly_y) + 0.02);
    // Mirrored picture with the opposite facing gives the same profile.
    let mut mirrored = side.clone();
    for y in 0..side.height() {
        for x in 0..side.width() {
            mirrored.set_pixel(side.width() - 1 - x, y, side.pixel(x, y));
        }
    }
    let other = character_from_views(
        &Views {
            front: &front,
            side: Some(SideView {
                image: &mirrored,
                faces_right: false,
            }),
            back: None,
        },
        &options,
    )
    .unwrap();
    let (of, ob) = other
        .measurements
        .depth
        .as_ref()
        .unwrap()
        .at(belly_y)
        .unwrap();
    assert!((of - bf).abs() < 0.01 && (ob - bb).abs() < 0.01);
}

#[test]
fn back_view_colours_the_back() {
    use extrem_character::{Views, character_from_views};
    let front = figure(false);
    let mut back = figure(false);
    for y in 0..back.height() {
        for x in 0..back.width() {
            if back.pixel(x, y) == [40, 90, 170, 255] {
                back.set_pixel(x, y, [30, 160, 60, 255]);
            }
        }
    }
    let c = character_from_views(
        &Views {
            front: &front,
            side: None,
            back: Some(&back),
        },
        &CharacterOptions::default(),
    )
    .unwrap();
    assert_eq!(
        c.texture.width(),
        2 * c.texture.height() * front.width() / front.height()
    );
    let chest_y = c.measurements.frame.world_y(f(0.3));
    let sample = |i: usize| {
        let [u, v] = c.mesh.uvs[i];
        let x = ((u * c.texture.width() as f32) as u32).min(c.texture.width() - 1);
        let y = ((v * c.texture.height() as f32) as u32).min(c.texture.height() - 1);
        c.texture.pixel(x, y)
    };
    let (mut front_hits, mut back_hits) = (0, 0);
    for (i, p) in c.mesh.positions.iter().enumerate() {
        if p[0].abs() > 0.05 || (p[1] - chest_y).abs() > 0.03 {
            continue;
        }
        let n = c.mesh.normals[i];
        let colour = sample(i);
        if n[2] > 0.8 {
            assert_eq!(colour, [40, 90, 170, 255]);
            front_hits += 1;
        } else if n[2] < -0.8 {
            assert_eq!(colour, [30, 160, 60, 255]);
            back_hits += 1;
        }
    }
    assert!(front_hits > 5 && back_hits > 5, "{front_hits} {back_hits}");
    // Duplicated seam vertices keep the skin and the surface intact.
    for w in &c.mesh.weights {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    }
    assert!(c.mesh.signed_volume() > 0.0);
}

#[test]
fn face_has_a_nose_ears_and_a_jaw_that_opens() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let m = &c.measurements;
    let head_mid = (m.neck_y + m.head_top_y) * 0.5;
    let near_head = |p: &[f32; 3]| p[1] > m.neck_y && p[1] < m.head_top_y + 0.01;
    // The nose stands out in front of the face's centre line.
    let nose_front = c
        .mesh
        .positions
        .iter()
        .filter(|p| near_head(p) && p[0].abs() < 0.01)
        .map(|p| p[2])
        .fold(f32::MIN, f32::max);
    let cheek_front = c
        .mesh
        .positions
        .iter()
        .filter(|p| near_head(p) && (p[0].abs() - 0.5 * m.head_half_width).abs() < 0.01)
        .map(|p| p[2])
        .fold(f32::MIN, f32::max);
    assert!(
        nose_front > cheek_front + 0.01,
        "nose {nose_front} cheek {cheek_front}"
    );
    // Ears widen the head at eye height.
    let widest = c
        .mesh
        .positions
        .iter()
        .filter(|p| (p[1] - head_mid).abs() < 0.03)
        .map(|p| p[0].abs())
        .fold(0.0f32, f32::max);
    assert!(
        widest > m.head_half_width * 1.02,
        "{widest} vs {}",
        m.head_half_width
    );

    // Opening the jaw moves the chin and leaves the top of the head alone.
    let jaw = c.rig.joint("jaw").unwrap();
    let Some(JointLimit::Hinge { axis, max, .. }) = c.rig.limit("jaw") else {
        panic!("jaw must be a hinge");
    };
    let open = Quat::from_axis_angle(*axis, *max * 0.8);
    let vertices = skin_vertices(&c);
    let posed = deform(&vertices, &palette(&c, &[(jaw, open)])).unwrap();
    let (mut chin_moved, mut crown_moved) = (0, 0);
    for (v, d) in vertices.iter().zip(&posed) {
        let delta = (v.position - d.position).length();
        if v.position.y > m.head_top_y - 0.04 && delta > 1e-4 {
            crown_moved += 1;
        }
        if v.position.y < m.neck_y + 0.03 && v.position.z > 0.05 && delta > 0.005 {
            chin_moved += 1;
        }
    }
    assert_eq!(crown_moved, 0);
    assert!(chin_moved > 10, "chin moved {chin_moved}");
}

#[test]
fn default_characters_fit_the_runtime_animation_budget() {
    // The Studio animates in-game characters up to 24 576 vertices and
    // 147 456 indices; the default settings must stay well inside.
    for arms in [Arms::Raised, Arms::Lowered, Arms::Bent] {
        let c = character_from_image(&figure_with(arms), &CharacterOptions::default()).unwrap();
        assert!(
            c.mesh.vertex_count() < 22_000,
            "{} vertices",
            c.mesh.vertex_count()
        );
        assert!(
            c.mesh.indices.len() < 132_000,
            "{} indices",
            c.mesh.indices.len()
        );
    }
}

#[test]
fn facial_expressions_are_morph_targets_driven_by_the_face_joints() {
    use extrem_animation::LocalPose;
    use extrem_animation::morph::BoundMorphDrivers;
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let m = &c.measurements;
    let morphs = &c.face.morphs;
    let names: Vec<&str> = morphs.targets().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, extrem_character::face::TARGETS);
    assert_eq!(morphs.vertex_count(), c.mesh.vertex_count());
    for t in morphs.targets() {
        assert!(!t.vertices.is_empty(), "{} moves nothing", t.name);
        let largest = t
            .positions
            .iter()
            .map(|d| d.length())
            .fold(0.0f32, f32::max);
        assert!(
            largest > 0.002 && largest < 0.3 * m.head_half_width,
            "{}: {largest}",
            t.name
        );
        // Only the face moves: nothing below the chin, which hangs a little
        // under the neck line.
        let chin = m.neck_y - 0.2 * (m.head_top_y - m.neck_y);
        for (&v, d) in t.vertices.iter().zip(&t.positions) {
            let y = c.mesh.positions[v as usize][1];
            assert!(d.length() == 0.0 || y > chin, "{} at {y} < {chin}", t.name);
        }
    }
    // A left smile lifts the left side of the mouth, not the right.
    let smile = &morphs.targets()[morphs.index_of("mouth_smile.L").unwrap()];
    let lift = |left: bool| -> f32 {
        smile
            .vertices
            .iter()
            .zip(&smile.positions)
            .filter(|(v, _)| (c.mesh.positions[**v as usize][0] > 0.0) == left)
            .map(|(_, d)| d.y)
            .sum()
    };
    assert!(
        lift(true) > 0.0 && lift(false).abs() < 1e-6,
        "{} {}",
        lift(true),
        lift(false)
    );

    // Every preset resolves, and deforming keeps the vertex count.
    assert!(c.face.expressions.len() >= 16);
    // One expression per viseme, named like the joint-driven ones.
    for v in [
        extrem_animation::face::Viseme::OpenA,
        extrem_animation::face::Viseme::Bilabial,
        extrem_animation::face::Viseme::RoundU,
    ] {
        let name = format!("viseme:{}", extrem_animation::face::viseme_name(v));
        assert!(c.face.expressions.iter().any(|e| e.name == name), "{name}");
    }
    let base: Vec<Vec3> = c
        .mesh
        .positions
        .iter()
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();
    let normals: Vec<Vec3> = c
        .mesh
        .normals
        .iter()
        .map(|n| Vec3::new(n[0], n[1], n[2]))
        .collect();
    for e in &c.face.expressions {
        let w = morphs.expression_weights(e).unwrap();
        let (mut p, mut n) = (Vec::new(), Vec::new());
        morphs.apply(&w, &base, &normals, &mut p, &mut n).unwrap();
        assert_eq!(p.len(), base.len());
        assert!(n.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
    }

    // Opening the jaw half-way plays half of `mouth_open`.
    let drivers = BoundMorphDrivers::new(&c.face.drivers, c.rig.skeleton(), morphs).unwrap();
    let mut pose = LocalPose::from_bind_pose(c.rig.skeleton());
    assert!(drivers.evaluate(&pose).unwrap().iter().all(|w| *w == 0.0));
    let jaw = c.rig.joint("jaw").unwrap();
    pose.transforms[jaw.0].rotation =
        pose.transforms[jaw.0].rotation * Quat::from_axis_angle(Vec3::X, 0.25);
    let w = drivers.evaluate(&pose).unwrap();
    let open = morphs.index_of("mouth_open").unwrap();
    assert!((w[open] - 0.5).abs() < 1e-4, "{}", w[open]);
    assert_eq!(w.iter().filter(|w| **w > 0.0).count(), 1);

    // The GLB carries them as sparse targets with names and presets.
    let glb = c.to_glb("hero").unwrap();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let mesh = &doc["meshes"][0];
    let targets = mesh["primitives"][0]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), names.len());
    assert_eq!(mesh["weights"].as_array().unwrap().len(), names.len());
    assert_eq!(mesh["extras"]["targetNames"][1], "mouth_smile.L");
    let position = &doc["accessors"][targets[1]["POSITION"].as_u64().unwrap() as usize];
    assert_eq!(
        position["count"].as_u64().unwrap() as usize,
        c.mesh.vertex_count()
    );
    assert_eq!(
        position["sparse"]["count"].as_u64().unwrap() as usize,
        smile.vertices.len()
    );
    assert!(position.get("bufferView").is_none() && position["max"].is_array());
    let face = &doc["scenes"][0]["extras"]["extrem.face"];
    assert_eq!(
        face["expressions"].as_array().unwrap().len(),
        c.face.expressions.len()
    );
    assert!(!face["drivers"].as_array().unwrap().is_empty());

    // They can be turned off.
    let plain = character_from_image(
        &figure(true),
        &CharacterOptions {
            expressions: false,
            ..CharacterOptions::default()
        },
    )
    .unwrap();
    assert!(plain.face.morphs.is_empty());
    let glb = plain.to_glb("plain").unwrap();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    assert!(doc["meshes"][0]["primitives"][0].get("targets").is_none());
}

#[test]
fn exported_glb_imports_back_for_animation() {
    let c = character_from_image(&figure(true), &CharacterOptions::default()).unwrap();
    let asset = extrem_animation::gltf::import_skinned_glb(&c.to_glb("hero").unwrap()).unwrap();
    assert_eq!(asset.name, "hero");
    let names: Vec<&str> = asset
        .skeleton
        .joints()
        .iter()
        .map(|j| j.name.as_str())
        .collect();
    let expected: Vec<&str> = c
        .rig
        .skeleton()
        .joints()
        .iter()
        .map(|j| j.name.as_str())
        .collect();
    assert_eq!(names, expected);
    let rig = Rig::from_definition(asset.rig.clone().expect("embedded rig")).unwrap();
    assert_eq!(rig.len(), asset.skeleton.len());
    assert_eq!(asset.vertices.len(), c.mesh.vertex_count());
    assert_eq!(asset.uvs.len(), c.mesh.vertex_count());
    assert_eq!(asset.indices, c.mesh.indices);
    assert_eq!(asset.morphs.len(), c.face.morphs.len());
    let material = asset.material.as_ref().expect("material");
    let image = material.base_color_image.as_ref().expect("texture");
    assert_eq!(image.mime_type, "image/png");
    assert_eq!(RgbaImage::decode_png(&image.bytes).unwrap(), c.texture);
    let original = skin_vertices(&c);
    for (a, b) in asset.vertices.iter().zip(&original) {
        assert!((a.position - b.position).length() < 1e-6);
        assert!((a.normal - b.normal).length() < 1e-4);
    }
    // Bending the elbow through the imported data matches the original.
    let elbow = c.rig.joint("forearm.L").unwrap();
    let q = Quat::from_axis_angle(Vec3::Z, 0.6);
    let posed = palette(&c, &[(elbow, q)]);
    let mine = deform(&asset.vertices, &posed).unwrap();
    let theirs = deform(&original, &posed).unwrap();
    for (a, b) in mine.iter().zip(&theirs) {
        assert!((a.position - b.position).length() < 1e-4);
    }
}
