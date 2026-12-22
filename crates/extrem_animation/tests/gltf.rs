use extrem_animation::gltf::{GltfError, import_skinned_glb};
use extrem_animation::{InterpolationMode, ModelPose, sample_clip};
use extrem_math::{Mat4, Quat, Transform, Vec3};
use serde_json::{Value, json};

#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn push(&mut self, bytes: &[u8], component: u32, count: usize, kind: &str) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        self.views.push(json!({
            "buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()
        }));
        self.data.extend_from_slice(bytes);
        self.accessors.push(json!({
            "bufferView": self.views.len() - 1,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }

    fn floats(&mut self, values: &[f32], width: usize, kind: &str) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.push(&bytes, 5126, values.len() / width, kind)
    }
}

fn glb(mut document: Value, bin: Bin) -> Vec<u8> {
    document["accessors"] = json!(bin.accessors);
    document["bufferViews"] = json!(bin.views);
    document["buffers"] = json!([{"byteLength": bin.data.len()}]);
    document["asset"] = json!({"version": "2.0"});
    let mut json = serde_json::to_vec(&document).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut data = bin.data;
    while !data.len().is_multiple_of(4) {
        data.push(0);
    }
    let total = 12 + 8 + json.len() + 8 + data.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&data);
    out
}

fn inverse(t: Transform) -> Mat4 {
    // Rigid transforms only.
    let r = t.rotation.conjugate();
    let translation = r.rotate_vec3(t.translation) * -1.;
    Transform {
        translation,
        rotation: r,
        scale: Vec3::ONE,
    }
    .to_mat4()
}

const ARMATURE: Vec3 = Vec3::new(0., 0., 2.);

/// A bar of four vertices over two joints. Node order: 0 mesh, 1 forearm
/// (child), 2 upper arm (root joint), 3 armature (static parent of 2).
fn sample(extra: impl FnOnce(&mut Value, &mut Bin)) -> Vec<u8> {
    let mut bin = Bin::default();
    let positions = bin.floats(&[0., 0., 0., 0., 1., 1., 0., 2., 0., 0., 3., 1.], 3, "VEC3");
    let joints = bin.push(
        &[1, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0],
        5121,
        4,
        "VEC4",
    );
    bin.accessors[joints]["type"] = json!("VEC4");
    let weights = bin.push(
        &[255, 0, 0, 0, 128, 127, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0],
        5121,
        4,
        "VEC4",
    );
    bin.accessors[weights]["normalized"] = json!(true);
    let indices_bytes: Vec<u8> = [0u16, 1, 2, 1, 3, 2]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let indices = bin.push(&indices_bytes, 5123, 6, "SCALAR");
    // Sparse morph target moving vertex 3 along +Z.
    let iv = {
        let at = bin.data.len();
        bin.data.extend_from_slice(&3u32.to_le_bytes());
        bin.views
            .push(json!({"buffer": 0, "byteOffset": at, "byteLength": 4}));
        bin.views.len() - 1
    };
    let vv = {
        let at = bin.data.len();
        for f in [0f32, 0., 0.5] {
            bin.data.extend_from_slice(&f.to_le_bytes());
        }
        bin.views
            .push(json!({"buffer": 0, "byteOffset": at, "byteLength": 12}));
        bin.views.len() - 1
    };
    bin.accessors.push(json!({
        "componentType": 5126, "count": 4, "type": "VEC3",
        "sparse": {"count": 1, "indices": {"bufferView": iv, "componentType": 5125},
                   "values": {"bufferView": vv}}
    }));
    let morph = bin.accessors.len() - 1;

    // World bind transforms: armature → upper arm (identity) → forearm (+1 Y).
    let upper = Transform::from_translation(ARMATURE);
    let fore = Transform::combine(upper, Transform::from_translation(Vec3::Y));
    let ibm: Vec<f32> = [inverse(fore), inverse(upper)]
        .iter()
        .flat_map(|m| m.data)
        .collect();
    let ibm = bin.floats(&ibm, 16, "MAT4");

    let times = bin.floats(&[0., 1.], 1, "SCALAR");
    let steps = bin.floats(&[0., 1., 0., 0., 3., 0.], 3, "VEC3");
    let half_turn = Quat::from_axis_angle(Vec3::X, 1.);
    let rots = bin.floats(
        &[
            0.,
            0.,
            0.,
            1.,
            half_turn.x,
            half_turn.y,
            half_turn.z,
            half_turn.w,
        ],
        4,
        "VEC4",
    );
    let morph_weights = bin.floats(&[0., 1.], 1, "SCALAR");

    let mut document = json!({
        "scene": 0,
        "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"name": "bar", "mesh": 0, "skin": 0},
            {"name": "forearm", "translation": [0., 1., 0.]},
            {"name": "upper", "children": [1]},
            {"name": "armature", "translation": [ARMATURE.x, ARMATURE.y, ARMATURE.z], "children": [2]},
        ],
        "meshes": [{
            "primitives": [{
                "attributes": {"POSITION": positions, "JOINTS_0": joints, "WEIGHTS_0": weights},
                "indices": indices,
                "targets": [{"POSITION": morph}],
            }],
            "weights": [0.25],
            "extras": {"targetNames": ["stretch"]},
        }],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": ibm}],
        "animations": [{
            "name": "wave",
            "samplers": [
                {"input": times, "output": steps, "interpolation": "STEP"},
                {"input": times, "output": rots},
                {"input": times, "output": morph_weights},
            ],
            "channels": [
                {"sampler": 0, "target": {"node": 1, "path": "translation"}},
                {"sampler": 1, "target": {"node": 2, "path": "rotation"}},
                {"sampler": 2, "target": {"node": 0, "path": "weights"}},
            ],
        }],
    });
    extra(&mut document, &mut bin);
    glb(document, bin)
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

#[test]
fn imports_skeleton_vertices_morphs_and_animation() {
    let asset = import_skinned_glb(&sample(|_, _| {})).unwrap();
    assert_eq!(asset.name, "bar");
    // The child was listed first: the skeleton is reordered parent-first.
    let names: Vec<&str> = asset
        .skeleton
        .joints()
        .iter()
        .map(|j| j.name.as_str())
        .collect();
    assert_eq!(names, ["upper", "forearm"]);
    let upper = asset.joint("upper").unwrap();
    let fore = asset.joint("forearm").unwrap();
    assert_eq!(asset.skeleton.joints()[fore.0].parent, Some(upper));
    // The static armature is folded into the root joint.
    assert!(close(
        asset.skeleton.joints()[0].bind_pose.translation,
        ARMATURE
    ));
    // At bind the palette is the identity: folding matches the file's
    // inverse bind matrices.
    let bind = ModelPose::from_local_pose(
        &extrem_animation::LocalPose::from_bind_pose(&asset.skeleton),
        &asset.skeleton,
    )
    .unwrap();
    for m in bind.matrix_palette(&asset.skeleton).unwrap() {
        for (a, b) in m.data.iter().zip(Mat4::IDENTITY.data) {
            assert!((a - b).abs() < 1e-5);
        }
    }
    // Influences are remapped and normalised; normals were computed.
    assert_eq!(asset.vertices.len(), 4);
    assert_eq!(asset.vertices[0].influences[0], (upper, 1.));
    assert_eq!(asset.vertices[2].influences[0], (fore, 1.));
    let [(j0, w0), (j1, w1), ..] = asset.vertices[1].influences;
    assert_eq!((j0, j1), (upper, fore));
    assert!((w0 + w1 - 1.).abs() < 1e-6);
    for v in &asset.vertices {
        assert!(close(v.normal, Vec3::X) || close(v.normal, Vec3::new(-1., 0., 0.)));
    }
    assert_eq!(asset.indices, [0, 1, 2, 1, 3, 2]);
    assert!(asset.uvs.is_empty());
    // Sparse morph target.
    assert_eq!(asset.morphs.len(), 1);
    let target = &asset.morphs.targets()[0];
    assert_eq!(target.name, "stretch");
    assert_eq!(target.vertices, [3]);
    assert_eq!(asset.morph_weights, [0.25]);
    // Joint clip: step translation holds, rotation interpolates spherically.
    assert_eq!(asset.clips.len(), 1);
    let clip = &asset.clips[0];
    assert_eq!(clip.name, "wave");
    assert_eq!(clip.duration, 1.);
    assert_eq!(
        clip.translation_tracks[0].interpolation,
        InterpolationMode::Step
    );
    assert_eq!(
        clip.rotation_tracks[0].interpolation,
        InterpolationMode::Slerp
    );
    let pose = sample_clip(clip, &asset.skeleton, 0.5, false).unwrap();
    assert!(close(pose.transforms[fore.0].translation, Vec3::Y));
    let expected = Quat::from_axis_angle(Vec3::X, 0.5);
    assert!(pose.transforms[upper.0].rotation.dot(expected).abs() > 1. - 1e-5);
    assert!(close(pose.transforms[upper.0].translation, ARMATURE));
    let end = sample_clip(clip, &asset.skeleton, 1., false).unwrap();
    assert!(close(
        end.transforms[fore.0].translation,
        Vec3::new(0., 3., 0.)
    ));
    // Morph clip.
    assert_eq!(asset.morph_clips.len(), 1);
    let bound = asset.morph_clips[0].bind(&asset.morphs).unwrap();
    assert!((bound.sample(0.5, false).unwrap()[0] - 0.5).abs() < 1e-6);
}

#[test]
fn rejects_malformed_or_unsupported_files() {
    let refuse = |bytes: &[u8]| import_skinned_glb(bytes).unwrap_err();
    let mut bad = sample(|_, _| {});
    bad[0] = b'x';
    assert!(matches!(refuse(&bad), GltfError::Container(_)));
    let truncated = sample(|_, _| {});
    assert!(matches!(
        refuse(&truncated[..truncated.len() - 8]),
        GltfError::Container(_)
    ));
    assert_eq!(
        refuse(&sample(
            |d, _| d["animations"][0]["samplers"][1]["interpolation"] = json!("CUBICSPLINE")
        )),
        GltfError::Unsupported("cubic spline sampler")
    );
    assert_eq!(
        refuse(&sample(|d, _| d["nodes"][0]["children"] = json!([1]))),
        GltfError::Invalid("node with two parents")
    );
    assert_eq!(
        refuse(&sample(|d, _| d["skins"][0]["joints"] = json!([1]))),
        GltfError::Invalid("inverse bind matrix count")
    );
    assert_eq!(
        refuse(&sample(|d, _| {
            d["skins"][0]["joints"] = json!([1]);
            d["skins"][0]["inverseBindMatrices"] = Value::Null;
        })),
        GltfError::Invalid("joint index of a vertex")
    );
    assert_eq!(
        refuse(&sample(
            |d, _| d["animations"][0]["channels"][1]["target"]["node"] = json!(3)
        )),
        GltfError::Unsupported("animated node between joints")
    );
    assert_eq!(
        refuse(&sample(|d, _| d["extensionsRequired"] = json!(["anything"]))),
        GltfError::Unsupported("required extensions")
    );
    assert_eq!(
        refuse(&sample(|d, b| {
            let _ = b;
            d["nodes"][0]["skin"] = Value::Null;
        })),
        GltfError::Missing("skinned mesh node")
    );
    assert_eq!(
        refuse(&sample(
            |d, _| d["meshes"][0]["primitives"][0]["mode"] = json!(1)
        )),
        GltfError::Unsupported("non-triangle primitive")
    );
    // An accessor reaching past its buffer view.
    assert_eq!(
        refuse(&sample(|_, b| b.accessors[0]["count"] = json!(40))),
        GltfError::Invalid("accessor exceeds its buffer view")
    );
    // A rig embedded with other joint names.
    assert!(matches!(
        refuse(&sample(
            |d, _| d["scenes"][0]["extras"] = json!({"extrem.rig": {
                "format": "extrem.rig", "version": 1, "name": "x",
                "joints": [{"name": "other", "bind": {
                    "translation": {"x": 0., "y": 0., "z": 0.},
                    "rotation": {"x": 0., "y": 0., "z": 0., "w": 1.},
                    "scale": {"x": 1., "y": 1., "z": 1.}}}]
            }})
        )),
        GltfError::Invalid(_) | GltfError::Json(_)
    ));
}

#[test]
fn review_cases_are_handled() {
    // Weights on the node override the mesh's.
    let asset =
        import_skinned_glb(&sample(|d, _| d["nodes"][0]["weights"] = json!([0.75]))).unwrap();
    assert_eq!(asset.morph_weights, [0.75]);
    // Floating-point indices are refused.
    assert_eq!(
        import_skinned_glb(&sample(|_, b| {
            let bytes: Vec<u8> = [0f32, 1., 2., 1., 3., 2.5]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            let i = b.push(&bytes, 5126, 6, "SCALAR");
            b.accessors[3] = b.accessors[i].clone();
        }))
        .unwrap_err(),
        GltfError::Invalid("index component type")
    );
    // A non-uniform scale above a joint cannot be folded without shear.
    assert_eq!(
        import_skinned_glb(&sample(|d, _| d["nodes"][3]["scale"] = json!([1., 2., 1.])))
            .unwrap_err(),
        GltfError::Unsupported("non-uniform scale above a joint")
    );
    // A uniform one can.
    assert!(
        import_skinned_glb(&sample(|d, _| d["nodes"][3]["scale"] = json!([2., 2., 2.]))).is_ok()
    );
}

#[test]
fn node_matrices_are_decomposed() {
    let asset = import_skinned_glb(&sample(|d, _| {
        d["nodes"][3]["translation"] = Value::Null;
        let r = Quat::from_axis_angle(Vec3::Y, 0.0);
        let m = Transform {
            translation: ARMATURE,
            rotation: r,
            scale: Vec3::ONE,
        }
        .to_mat4();
        d["nodes"][3]["matrix"] = json!(m.data);
    }))
    .unwrap();
    assert!(close(
        asset.skeleton.joints()[0].bind_pose.translation,
        ARMATURE
    ));
    assert_eq!(
        import_skinned_glb(&sample(|d, _| {
            d["nodes"][3]["translation"] = Value::Null;
            d["nodes"][3]["matrix"] = json!([
                1., 0., 0., 0., 0.5, 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.
            ]);
        }))
        .unwrap_err(),
        GltfError::Unsupported("sheared node matrix")
    );
}
