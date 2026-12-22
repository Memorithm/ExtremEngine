//! Strict reader for the geometry subset written by extrem_character::to_glb.
use crate::Result;
use extrem_animation::face::Expression;
use extrem_animation::morph::{MorphDriver, MorphSet, MorphTarget};
use extrem_animation::{Skeleton, rig::RigDefinition};
use extrem_math::{Mat4, Vec3};
use serde_json::Value;

pub(super) const MAX_GLB: u64 = 16 * 1024 * 1024;
const MAX_VERTICES: usize = 100_000;
const MAX_INDICES: usize = 600_000;
const PREVIEW_TRIANGLES: usize = 512;
const INVALID: &str = "GLB de personnage ExtremEngine invalide ou non compatible";

const MAX_TARGETS: usize = 256;
const MAX_EXPRESSIONS: usize = 64;
const MAX_DRIVERS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Vertex {
    pub(super) position: Vec3,
    joints: [u16; 4],
    weights: [f32; 4],
}

/// Expression shapes carried by the GLB, already validated.
pub(super) struct FaceData {
    pub(super) morphs: MorphSet,
    pub(super) expressions: Vec<Expression>,
    pub(super) drivers: Vec<MorphDriver>,
}

pub(super) struct Source {
    pub(super) vertices: Vec<Vertex>,
    pub(super) indices: Vec<u32>,
    pub(super) face: Option<FaceData>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceExtras {
    expressions: Vec<Expression>,
    drivers: Vec<MorphDriver>,
}

fn view_slice<'a>(json: &Value, bin: &'a [u8], index: &Value, len: usize) -> Result<&'a [u8]> {
    let v = &json["bufferViews"][number(index)?];
    let offset = number(&v["byteOffset"])?;
    if number(&v["buffer"])? != 0
        || v.get("byteStride").is_some()
        || !offset.is_multiple_of(4)
        || number(&v["byteLength"])? != len
    {
        return Err(INVALID.into());
    }
    let end = offset.checked_add(len).ok_or(INVALID)?;
    Ok(bin.get(offset..end).ok_or(INVALID)?)
}

/// A morph-target accessor: all zeros, or zeros with sparse offsets.
fn sparse_vec3(json: &Value, bin: &[u8], index: &Value, n: usize) -> Result<(Vec<u32>, Vec<Vec3>)> {
    let a = &json["accessors"][number(index)?];
    if a["componentType"].as_u64() != Some(5126)
        || a["type"].as_str() != Some("VEC3")
        || number(&a["count"])? != n
        || ["bufferView", "byteOffset", "normalized"]
            .iter()
            .any(|key| a.get(key).is_some())
    {
        return Err(INVALID.into());
    }
    let Some(sparse) = a.get("sparse") else {
        return Ok((Vec::new(), Vec::new()));
    };
    let k = number(&sparse["count"])?;
    if !(1..=n).contains(&k)
        || sparse["indices"]["componentType"].as_u64() != Some(5125)
        || sparse["indices"].get("byteOffset").is_some()
        || sparse["values"].get("byteOffset").is_some()
    {
        return Err(INVALID.into());
    }
    let indices = view_slice(json, bin, &sparse["indices"]["bufferView"], k * 4)?;
    let values = view_slice(json, bin, &sparse["values"]["bufferView"], k * 12)?;
    Ok((
        indices.chunks_exact(4).map(le_u32).collect(),
        values
            .chunks_exact(12)
            .map(|b| {
                let [x, y, z] = floats::<3>(b);
                Vec3::new(x, y, z)
            })
            .collect(),
    ))
}

fn face_data(json: &Value, bin: &[u8], prim: &Value, n: usize) -> Result<Option<FaceData>> {
    let Some(targets) = prim.get("targets") else {
        if json["scenes"][0]["extras"].get("extrem.face").is_some() {
            return Err(INVALID.into());
        }
        return Ok(None);
    };
    let targets = targets.as_array().ok_or(INVALID)?;
    let names = json["meshes"][0]["extras"]["targetNames"]
        .as_array()
        .ok_or(INVALID)?;
    if targets.is_empty() || targets.len() > MAX_TARGETS || names.len() != targets.len() {
        return Err(INVALID.into());
    }
    let mut list = Vec::with_capacity(targets.len());
    for (target, name) in targets.iter().zip(names) {
        let (vertices, positions) = sparse_vec3(json, bin, &target["POSITION"], n)?;
        let (normal_vertices, normals) = sparse_vec3(json, bin, &target["NORMAL"], n)?;
        if normal_vertices != vertices
            || positions
                .iter()
                .chain(&normals)
                .any(|v| !v.is_finite() || v.length() > 10.)
        {
            return Err(INVALID.into());
        }
        list.push(MorphTarget {
            name: name.as_str().ok_or(INVALID)?.to_owned(),
            vertices,
            positions,
            normals,
        });
    }
    let morphs = MorphSet::new(n, list).map_err(|_| INVALID)?;
    let extras: FaceExtras = serde_json::from_value(
        json["scenes"][0]["extras"]
            .get("extrem.face")
            .cloned()
            .ok_or(INVALID)?,
    )?;
    if extras.expressions.len() > MAX_EXPRESSIONS
        || extras.drivers.len() > MAX_DRIVERS
        || extras
            .expressions
            .iter()
            .any(|e| !e.joints.is_empty() || morphs.expression_weights(e).is_err())
    {
        return Err(INVALID.into());
    }
    Ok(Some(FaceData {
        morphs,
        expressions: extras.expressions,
        drivers: extras.drivers,
    }))
}

pub(super) struct Mesh {
    triangles: Vec<[Vertex; 3]>,
    pub(super) total: usize,
}

fn number(value: &Value) -> Result<usize> {
    Ok(value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(INVALID)?)
}

fn le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("fixed four-byte field"))
}

fn floats<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_bits(le_u32(&bytes[i * 4..i * 4 + 4])))
}

fn chunk<'a>(input: &mut &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8]> {
    let header = input.get(..8).ok_or(INVALID)?;
    let len = le_u32(&header[..4]) as usize;
    if &header[4..] != kind || !len.is_multiple_of(4) {
        return Err(INVALID.into());
    }
    let (data, rest) = input[8..].split_at_checked(len).ok_or(INVALID)?;
    *input = rest;
    Ok(data)
}

fn accessor<'a>(
    json: &Value,
    bin: &'a [u8],
    index: &Value,
    component: u64,
    kind: &str,
    element_bytes: usize,
    max: usize,
) -> Result<(&'a [u8], usize)> {
    let a = &json["accessors"][number(index)?];
    let count = number(&a["count"])?;
    if a["componentType"].as_u64() != Some(component)
        || a["type"].as_str() != Some(kind)
        || a.get("sparse").is_some()
        || a.get("normalized").is_some()
        || a.get("byteOffset").is_some()
        || !(1..=max).contains(&count)
    {
        return Err(INVALID.into());
    }
    let v = &json["bufferViews"][number(&a["bufferView"])?];
    let offset = number(&v["byteOffset"])?;
    let len = number(&v["byteLength"])?;
    if number(&v["buffer"])? != 0
        || v.get("byteStride").is_some()
        || !offset.is_multiple_of(4)
        || len != count * element_bytes
    {
        return Err(INVALID.into());
    }
    let end = offset.checked_add(len).ok_or(INVALID)?;
    Ok((bin.get(offset..end).ok_or(INVALID)?, count))
}

impl Source {
    pub(super) fn decode(bytes: &[u8], spec: &RigDefinition, skeleton: &Skeleton) -> Result<Self> {
        if bytes.len() as u64 > MAX_GLB
            || bytes.get(..8) != Some(b"glTF\x02\0\0\0")
            || bytes.get(8..12).map(le_u32) != Some(bytes.len() as u32)
        {
            return Err(INVALID.into());
        }
        let mut rest = &bytes[12..];
        let json_bytes = chunk(&mut rest, b"JSON")?;
        if json_bytes.len() > 512 * 1024 {
            return Err(INVALID.into());
        }
        let json: Value = serde_json::from_slice(json_bytes)?;
        let bin = chunk(&mut rest, b"BIN\0")?;
        if !rest.is_empty()
            || json["asset"]["generator"] != "ExtremEngine extrem_character"
            || json["asset"]["version"] != "2.0"
            || json["scene"] != 0
            || json.get("extensionsRequired").is_some()
            || json.get("animations").is_some()
            || json["buffers"].as_array().map(Vec::len) != Some(1)
            || json["buffers"][0].get("uri").is_some()
            || json["meshes"].as_array().map(Vec::len) != Some(1)
            || json["meshes"][0]["primitives"].as_array().map(Vec::len) != Some(1)
            || json["skins"].as_array().map(Vec::len) != Some(1)
        {
            return Err(INVALID.into());
        }
        let used = number(&json["buffers"][0]["byteLength"])?;
        if used > bin.len() || bin.len() - used > 3 {
            return Err(INVALID.into());
        }
        let bin = &bin[..used];
        let scene = &json["scenes"][0];
        let embedded: RigDefinition =
            serde_json::from_value(scene["extras"]["extrem.rig"].clone())?;
        let skin = &json["skins"][0];
        let joints = skin["joints"].as_array().ok_or(INVALID)?;
        let nodes = json["nodes"].as_array().ok_or(INVALID)?;
        let mesh_node = nodes.last().ok_or(INVALID)?;
        if &embedded != spec
            || joints.len() != skeleton.len()
            || nodes.len() != skeleton.len() + 1
            || mesh_node.get("skin").and_then(Value::as_u64) != Some(0)
            || mesh_node.get("mesh").and_then(Value::as_u64) != Some(0)
            || ["rotation", "translation", "scale", "matrix", "children"]
                .iter()
                .any(|key| mesh_node.get(key).is_some())
        {
            return Err(INVALID.into());
        }
        if joints
            .iter()
            .enumerate()
            .any(|(i, j)| j.as_u64() != Some(i as u64))
        {
            return Err(INVALID.into());
        }
        let mut children = vec![Vec::new(); skeleton.len()];
        let mut roots = Vec::new();
        for (i, joint) in skeleton.joints().iter().enumerate() {
            if let Some(parent) = joint.parent {
                children[parent.0].push(i);
            } else {
                roots.push(i);
            }
        }
        let root = *roots.first().ok_or(INVALID)?;
        roots.push(skeleton.len());
        if scene["nodes"] != serde_json::to_value(roots)?
            || skin["skeleton"].as_u64() != Some(root as u64)
        {
            return Err(INVALID.into());
        }
        for (i, joint) in skeleton.joints().iter().enumerate() {
            let node = &nodes[i];
            let t = joint.bind_pose.translation;
            let r = joint.bind_pose.rotation;
            if node["name"].as_str() != Some(joint.name.as_str())
                || serde_json::from_value::<[f32; 3]>(node["translation"].clone())?
                    != [t.x, t.y, t.z]
                || serde_json::from_value::<[f32; 4]>(node["rotation"].clone())?
                    != [r.x, r.y, r.z, r.w]
                || node.get("scale").is_some()
                || node.get("matrix").is_some()
                || node.get("skin").is_some()
                || node.get("mesh").is_some()
                || if children[i].is_empty() {
                    node.get("children").is_some()
                } else {
                    node["children"] != serde_json::to_value(&children[i])?
                }
            {
                return Err(INVALID.into());
            }
        }
        let (bind, nbind) = accessor(
            &json,
            bin,
            &skin["inverseBindMatrices"],
            5126,
            "MAT4",
            64,
            skeleton.len(),
        )?;
        if nbind != skeleton.len()
            || bind
                .chunks_exact(64)
                .zip(skeleton.joints())
                .any(|(bytes, joint)| floats::<16>(bytes) != joint.inverse_bind_matrix.data)
        {
            return Err(INVALID.into());
        }
        let prim = &json["meshes"][0]["primitives"][0];
        // Expression morph targets are allowed; the skinning preview shows
        // the neutral shape and ignores them.
        let targets_ok = match prim.get("targets") {
            None => true,
            Some(targets) => targets.as_array().is_some_and(|list| {
                list.iter().all(|t| {
                    t.as_object()
                        .is_some_and(|o| o.keys().all(|k| k == "POSITION" || k == "NORMAL"))
                })
            }),
        };
        if prim.get("mode").is_some() || !targets_ok || prim.get("extensions").is_some() {
            return Err(INVALID.into());
        }
        let attrs = &prim["attributes"];
        let (pos, n) = accessor(
            &json,
            bin,
            &attrs["POSITION"],
            5126,
            "VEC3",
            12,
            MAX_VERTICES,
        )?;
        let (ids, nj) = accessor(
            &json,
            bin,
            &attrs["JOINTS_0"],
            5123,
            "VEC4",
            8,
            MAX_VERTICES,
        )?;
        let (ws, nw) = accessor(
            &json,
            bin,
            &attrs["WEIGHTS_0"],
            5126,
            "VEC4",
            16,
            MAX_VERTICES,
        )?;
        let (indices, ni) = accessor(&json, bin, &prim["indices"], 5125, "SCALAR", 4, MAX_INDICES)?;
        if n != nj || n != nw || !ni.is_multiple_of(3) {
            return Err(INVALID.into());
        }
        let mut vertices = Vec::with_capacity(n);
        for i in 0..n {
            let [x, y, z] = floats::<3>(&pos[i * 12..i * 12 + 12]);
            let weights = floats::<4>(&ws[i * 16..i * 16 + 16]);
            let joints = std::array::from_fn(|j| {
                u16::from_le_bytes([ids[i * 8 + j * 2], ids[i * 8 + j * 2 + 1]])
            });
            if [x, y, z]
                .iter()
                .any(|c| !c.is_finite() || c.abs() > 10_000.)
                || joints.iter().any(|&j| usize::from(j) >= skeleton.len())
                || weights.iter().any(|&w| !(0.0..=1.0).contains(&w))
                || (weights.iter().sum::<f32>() - 1.).abs() > 0.001
            {
                return Err(INVALID.into());
            }
            vertices.push(Vertex {
                position: Vec3::new(x, y, z),
                joints,
                weights,
            });
        }
        let indices: Vec<u32> = indices.chunks_exact(4).map(le_u32).collect();
        if indices.iter().any(|&i| i as usize >= n) {
            return Err(INVALID.into());
        }
        let face = face_data(&json, bin, prim, n)?;
        Ok(Self {
            vertices,
            indices,
            face,
        })
    }

    pub(super) fn sample(&self) -> Mesh {
        let total = self.indices.len() / 3;
        let mut triangles = Vec::with_capacity(total.min(PREVIEW_TRIANGLES));
        for (i, triangle) in self.indices.chunks_exact(3).enumerate() {
            if total <= PREVIEW_TRIANGLES
                || i * PREVIEW_TRIANGLES / total != (i + 1) * PREVIEW_TRIANGLES / total
            {
                triangles.push(std::array::from_fn(|j| self.vertices[triangle[j] as usize]));
            }
        }
        Mesh { triangles, total }
    }

    pub(super) fn normalizer(&self) -> Result<(Vec3, f32)> {
        if self.vertices.len() > 24_576 || self.indices.len() > 147_456 {
            return Err(format!(
                "Personnage trop dense pour l’animation en jeu : {} sommets / {} indices",
                self.vertices.len(),
                self.indices.len()
            )
            .into());
        }
        let mut lo = Vec3::ONE * f32::INFINITY;
        let mut hi = Vec3::ONE * f32::NEG_INFINITY;
        for v in &self.vertices {
            let p = v.position;
            lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        let height = hi.y - lo.y;
        if !(0.15..=5.).contains(&height) || (hi - lo).length() > 10. {
            return Err("Dimensions du personnage hors limites".into());
        }
        Ok(((hi + lo) * 0.5, 1. / height))
    }

    pub(super) fn runtime_mesh(
        &self,
        palette: &[Mat4],
        center: Vec3,
        scale: f32,
    ) -> Result<std::sync::Arc<extrem_engine::MeshData>> {
        let vertices = self
            .vertices
            .iter()
            .map(|vertex| {
                let p = (vertex.posed(palette)? - center) * scale;
                Ok(extrem_engine::MeshVertex {
                    position: [p.x, p.y, p.z],
                    color: [0.83, 0.83, 0.83],
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(extrem_engine::MeshData::new(
            vertices,
            self.indices.clone(),
        )?)
    }
}

impl Vertex {
    fn posed(&self, palette: &[Mat4]) -> Result<Vec3> {
        self.skin(self.position, palette)
    }

    /// Skins `position` (this vertex moved by morph targets).
    pub(super) fn skin(&self, position: Vec3, palette: &[Mat4]) -> Result<Vec3> {
        let mut p = Vec3::ZERO;
        for (idx, w) in self.joints.iter().zip(self.weights) {
            let matrix = palette.get(usize::from(*idx)).ok_or(INVALID)?;
            p += matrix.transform_point3(position) * w;
        }
        if [p.x, p.y, p.z]
            .iter()
            .any(|c| !c.is_finite() || c.abs() > 10_000.)
        {
            return Err(INVALID.into());
        }
        Ok(p)
    }
}

impl Mesh {
    pub(super) fn posed(&self, palette: &[Mat4]) -> Result<Vec<[Vec3; 3]>> {
        let mut triangles = Vec::with_capacity(self.triangles.len());
        for tri in &self.triangles {
            let mut points = [Vec3::ZERO; 3];
            for (p, vertex) in points.iter_mut().zip(tri) {
                *p = vertex.posed(palette)?;
            }
            triangles.push(points);
        }
        Ok(triangles)
    }
}
