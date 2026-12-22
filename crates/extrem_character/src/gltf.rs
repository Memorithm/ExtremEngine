//! Binary glTF 2.0 (GLB) export of a skinned, textured character.

use crate::face::FaceShapes;
use crate::rig::CharacterRig;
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

/// Serialise `mesh`, bound to `rig`, with `texture` as its base colour.
pub fn export_glb(
    rig: &CharacterRig,
    mesh: &SkinnedMesh,
    face: &FaceShapes,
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
    let joint_count = rig.len();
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
        .skeleton()
        .joints()
        .iter()
        .map(|j| j.inverse_bind_matrix.data)
        .collect();
    let v = bin.view(&f32_bytes(&ibm), None);
    let inverse_bind = bin.accessor(v, FLOAT, joint_count, "MAT4");
    if !face.morphs.is_empty() && face.morphs.vertex_count() != vertices {
        return Err(CharacterError::InvalidMesh);
    }
    // Morph targets as sparse accessors: only the moved vertices are stored.
    let mut targets = Vec::new();
    for target in face.morphs.targets() {
        let mut entry = serde_json::Map::new();
        for (attribute, values) in [("POSITION", &target.positions), ("NORMAL", &target.normals)] {
            let index_bytes: Vec<u8> = target
                .vertices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect();
            let value_bytes: Vec<u8> = values
                .iter()
                .flat_map(|v| [v.x, v.y, v.z])
                .flat_map(f32::to_le_bytes)
                .collect();
            let mut accessor = json!({
                "componentType": FLOAT,
                "count": vertices,
                "type": "VEC3",
            });
            if !target.vertices.is_empty() {
                let iv = bin.view(&index_bytes, None);
                let vv = bin.view(&value_bytes, None);
                accessor["sparse"] = json!({
                    "count": target.vertices.len(),
                    "indices": {"bufferView": iv, "componentType": UNSIGNED_INT},
                    "values": {"bufferView": vv},
                });
            }
            if attribute == "POSITION" {
                // Bounds include the vertices that stay at zero.
                let mut lo = [0.0f32; 3];
                let mut hi = [0.0f32; 3];
                for v in values {
                    for (k, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                        lo[k] = lo[k].min(x);
                        hi[k] = hi[k].max(x);
                    }
                }
                accessor["min"] = json!(lo);
                accessor["max"] = json!(hi);
            }
            bin.accessors.push(accessor);
            entry.insert(attribute.into(), json!(bin.accessors.len() - 1));
        }
        targets.push(Value::Object(entry));
    }
    let png = texture.encode_png()?;
    let image_view = bin.view(&png, None);

    let definition = rig.definition();
    let mut nodes: Vec<Value> = rig
        .skeleton()
        .joints()
        .iter()
        .zip(&definition.joints)
        .map(|(joint, def)| {
            let t = joint.bind_pose.translation;
            let r = joint.bind_pose.rotation;
            let limit = serde_json::to_value(def.limit).unwrap_or(Value::Null);
            json!({
                "name": joint.name,
                "translation": [t.x, t.y, t.z],
                "rotation": [r.x, r.y, r.z, r.w],
                "extras": {"limit": limit},
            })
        })
        .collect();
    let mut roots = Vec::new();
    for (index, joint) in rig.skeleton().joints().iter().enumerate() {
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

    let rig_value =
        serde_json::to_value(definition).map_err(|e| CharacterError::Export(e.to_string()))?;
    let mut document = json!({
        "asset": {"version": "2.0", "generator": "ExtremEngine extrem_character"},
        "scene": 0,
        "scenes": [{"name": name, "nodes": roots, "extras": {"extrem.rig": rig_value}}],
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

    if !targets.is_empty() {
        let names: Vec<&str> = face
            .morphs
            .targets()
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        let mesh_json = &mut document["meshes"][0];
        mesh_json["primitives"][0]["targets"] = json!(targets);
        mesh_json["weights"] = json!(vec![0.0f32; names.len()]);
        mesh_json["extras"] = json!({"targetNames": names});
        document["scenes"][0]["extras"]["extrem.face"] = json!({
            "expressions": face.expressions,
            "drivers": face.drivers,
        });
    }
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
