//! Binary glTF 2.0 (GLB) export of a skinned, textured character.

use crate::rig::{CharacterRig, JointConstraint};
use crate::{CharacterError, RgbaImage, SkinnedMesh};
use serde_json::{Value, json};

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;

#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let mut view = json!({
            "buffer": 0,
            "byteOffset": self.data.len(),
            "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.data.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, component: u32, count: usize, kind: &str) -> usize {
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }
}

fn f32_bytes<const N: usize>(items: &[[f32; N]]) -> Vec<u8> {
    items
        .iter()
        .flat_map(|v| v.iter().flat_map(|x| x.to_le_bytes()))
        .collect()
}

fn constraint_json(c: &JointConstraint) -> Value {
    match *c {
        JointConstraint::Ball {
            max_swing,
            max_twist,
        } => json!({"kind": "ball", "maxSwing": max_swing, "maxTwist": max_twist}),
        JointConstraint::Hinge { axis, min, max } => {
            json!({"kind": "hinge", "axis": [axis.x, axis.y, axis.z], "min": min, "max": max})
        }
    }
}

/// Serialise `mesh`, bound to `rig`, with `texture` as its base colour.
pub fn export_glb(
    rig: &CharacterRig,
    mesh: &SkinnedMesh,
    texture: &RgbaImage,
    name: &str,
) -> Result<Vec<u8>, CharacterError> {
    let vertices = mesh.vertex_count();
    if vertices == 0
        || mesh.normals.len() != vertices
        || mesh.uvs.len() != vertices
        || mesh.joints.len() != vertices
        || mesh.weights.len() != vertices
        || !mesh.indices.len().is_multiple_of(3)
        || mesh.indices.iter().any(|i| *i as usize >= vertices)
    {
        return Err(CharacterError::InvalidMesh);
    }
    let joint_count = rig.skeleton.len();
    if mesh
        .joints
        .iter()
        .flatten()
        .any(|j| usize::from(*j) >= joint_count)
    {
        return Err(CharacterError::InvalidMesh);
    }

    let mut bin = Bin::default();
    let (min, max) = mesh.bounds();
    let v = bin.view(&f32_bytes(&mesh.positions), Some(ARRAY_BUFFER));
    let position = bin.accessor(v, FLOAT, vertices, "VEC3");
    bin.accessors[position]["min"] = json!(min);
    bin.accessors[position]["max"] = json!(max);
    let v = bin.view(&f32_bytes(&mesh.normals), Some(ARRAY_BUFFER));
    let normal = bin.accessor(v, FLOAT, vertices, "VEC3");
    let v = bin.view(&f32_bytes(&mesh.uvs), Some(ARRAY_BUFFER));
    let uv = bin.accessor(v, FLOAT, vertices, "VEC2");
    let joint_bytes: Vec<u8> = mesh
        .joints
        .iter()
        .flat_map(|j| j.iter().flat_map(|x| x.to_le_bytes()))
        .collect();
    let v = bin.view(&joint_bytes, Some(ARRAY_BUFFER));
    let joints = bin.accessor(v, UNSIGNED_SHORT, vertices, "VEC4");
    let v = bin.view(&f32_bytes(&mesh.weights), Some(ARRAY_BUFFER));
    let weights = bin.accessor(v, FLOAT, vertices, "VEC4");
    let index_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let v = bin.view(&index_bytes, Some(ELEMENT_ARRAY_BUFFER));
    let indices = bin.accessor(v, UNSIGNED_INT, mesh.indices.len(), "SCALAR");
    let ibm: Vec<[f32; 16]> = rig
        .skeleton
        .joints()
        .iter()
        .map(|j| j.inverse_bind_matrix.data)
        .collect();
    let v = bin.view(&f32_bytes(&ibm), None);
    let inverse_bind = bin.accessor(v, FLOAT, joint_count, "MAT4");
    let png = texture.encode_png()?;
    let image_view = bin.view(&png, None);

    let mut nodes: Vec<Value> = rig
        .skeleton
        .joints()
        .iter()
        .zip(&rig.constraints)
        .map(|(joint, constraint)| {
            let t = joint.bind_pose.translation;
            let r = joint.bind_pose.rotation;
            json!({
                "name": joint.name,
                "translation": [t.x, t.y, t.z],
                "rotation": [r.x, r.y, r.z, r.w],
                "extras": {"constraint": constraint_json(constraint)},
            })
        })
        .collect();
    let mut roots = Vec::new();
    for (index, joint) in rig.skeleton.joints().iter().enumerate() {
        match joint.parent {
            Some(parent) => {
                let children = nodes[parent.0]
                    .as_object_mut()
                    .ok_or(CharacterError::InvalidMesh)?
                    .entry("children")
                    .or_insert_with(|| json!([]));
                if let Some(list) = children.as_array_mut() {
                    list.push(json!(index));
                }
            }
            None => roots.push(index),
        }
    }
    let mesh_node = nodes.len();
    nodes.push(json!({"name": name, "mesh": 0, "skin": 0}));
    roots.push(mesh_node);

    let document = json!({
        "asset": {"version": "2.0", "generator": "ExtremEngine extrem_character"},
        "scene": 0,
        "scenes": [{"name": name, "nodes": roots}],
        "nodes": nodes,
        "meshes": [{
            "name": name,
            "primitives": [{
                "attributes": {
                    "POSITION": position,
                    "NORMAL": normal,
                    "TEXCOORD_0": uv,
                    "JOINTS_0": joints,
                    "WEIGHTS_0": weights,
                },
                "indices": indices,
                "material": 0,
            }],
        }],
        "skins": [{
            "joints": (0..joint_count).collect::<Vec<_>>(),
            "inverseBindMatrices": inverse_bind,
            "skeleton": roots[0],
        }],
        "materials": [{
            "name": format!("{name}_skin"),
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "metallicFactor": 0.0,
                "roughnessFactor": 0.85,
            },
        }],
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071}],
        "textures": [{"sampler": 0, "source": 0}],
        "images": [{"bufferView": image_view, "mimeType": "image/png"}],
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });

    let mut json_bytes =
        serde_json::to_vec(&document).map_err(|e| CharacterError::Export(e.to_string()))?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut data = bin.data;
    while !data.len().is_multiple_of(4) {
        data.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + data.len();
    let total =
        u32::try_from(total).map_err(|_| CharacterError::Export("file too large".into()))?;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&data);
    Ok(out)
}
