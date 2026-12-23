//! Import of skinned binary glTF 2.0 (GLB): skeleton, skinned vertices,
//! morph targets, joint animations and morph weight animations.
//!
//! The result feeds the CPU references of this crate ([`SkinVertex`],
//! [`sample_clip`](crate::sample_clip), [`MorphSet`]) and the GPU skinning
//! pass, which takes the same vertices and palettes.
//!
//! Parsing is fail-closed: anything outside the supported subset is refused
//! with a typed error rather than approximated. Supported:
//!
//! - exactly one node carrying both `mesh` and `skin`; its primitives
//!   (triangles) are merged into one vertex list;
//! - `POSITION`, optional `NORMAL` (computed when absent), optional
//!   `TEXCOORD_0`, `JOINTS_0` and `WEIGHTS_0` (four influences);
//! - morph targets on `POSITION` and `NORMAL`, sparse or dense;
//! - `STEP` and `LINEAR` animation samplers on joint translation, rotation
//!   and scale, and on the mesh's morph weights;
//! - node transforms given as TRS or as a matrix without shear.
//!
//! Joint nodes keep their glTF order when it is already parent-first and are
//! otherwise reordered depth-first. Static nodes between two joints, or above
//! the root joints, are folded into the joint's bind transform and into its
//! animation keys. Only the embedded binary chunk is read: external files are
//! refused.
pub mod object;

use crate::morph::{MorphClip, MorphError, MorphSet, MorphTarget, MorphTrack};
use crate::rig::RigDefinition;
use crate::skin::SkinVertex;
use crate::{
    AnimationClip, AnimationError, InterpolationMode, Joint, JointId, Keyframe, Skeleton, Track,
};
use extrem_math::{Mat4, Quat, Transform, Vec3};
use serde_json::Value;
use std::collections::HashMap;

/// Largest GLB accepted.
pub const MAX_GLB_BYTES: usize = 256 << 20;
/// Largest number of skin joints.
pub const MAX_JOINTS: usize = 1024;
/// Largest merged vertex count.
pub const MAX_VERTICES: usize = 1 << 20;
/// Largest total of decoded accessor values (floats).
const MAX_DECODED_VALUES: usize = 64 << 20;

const GLB_MAGIC: &[u8; 4] = b"glTF";
const CHUNK_JSON: &[u8; 4] = b"JSON";
const CHUNK_BIN: &[u8; 4] = b"BIN\0";

/// Reason a file is refused.
#[derive(Clone, Debug, PartialEq)]
pub enum GltfError {
    /// The binary container is malformed.
    Container(&'static str),
    /// The JSON chunk does not parse or has the wrong shape.
    Json(String),
    /// A required element is absent.
    Missing(&'static str),
    /// A value is out of range or inconsistent.
    Invalid(&'static str),
    /// A valid feature outside the supported subset.
    Unsupported(&'static str),
    /// A size limit is exceeded.
    TooLarge(&'static str),
    Animation(AnimationError),
    Morph(MorphError),
}

impl From<AnimationError> for GltfError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl From<MorphError> for GltfError {
    fn from(e: MorphError) -> Self {
        Self::Morph(e)
    }
}

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for GltfError {}

/// Image bytes embedded in the binary chunk, left encoded.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedImage {
    /// Declared media type, such as `image/png`.
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// Base colour of the skinned mesh's first primitive.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinMaterial {
    /// Linear RGBA factor (white when the file gives none).
    pub base_color: [f32; 4],
    /// Base colour texture, sampled with [`SkinnedAsset::uvs`]. Images kept
    /// in external files are not read and leave this empty.
    pub base_color_image: Option<EmbeddedImage>,
}

/// A skinned character read from a GLB.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinnedAsset {
    /// Name of the skinned mesh node, or of its mesh.
    pub name: String,
    /// Joints in parent-first order with bind transforms and inverse bind
    /// matrices from the file.
    pub skeleton: Skeleton,
    /// Rest vertices in mesh space; influences index [`Self::skeleton`] and
    /// their weights sum to one.
    pub vertices: Vec<SkinVertex>,
    /// One texture coordinate per vertex, or empty when the file has none.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// Morph targets of the merged mesh (possibly empty).
    pub morphs: MorphSet,
    /// Default morph weights of the mesh, one per target.
    pub morph_weights: Vec<f32>,
    /// Joint animations; animations that move only morph weights are absent.
    pub clips: Vec<AnimationClip>,
    /// Morph weight animations, named like the animation they come from.
    pub morph_clips: Vec<MorphClip>,
    /// Base colour of the mesh, when its first primitive has a material.
    pub material: Option<SkinMaterial>,
    /// The articulated rig embedded by this engine's exporter, when present.
    /// Its joints match [`Self::skeleton`] by name and order.
    pub rig: Option<RigDefinition>,
}

impl SkinnedAsset {
    /// Palette index of a joint name.
    pub fn joint(&self, name: &str) -> Option<JointId> {
        self.skeleton
            .joints()
            .iter()
            .position(|j| j.name == name)
            .map(JointId)
    }
}

/// Reads a skinned character from GLB bytes.
pub fn import_skinned_glb(bytes: &[u8]) -> Result<SkinnedAsset, GltfError> {
    let (json, bin) = split_glb(bytes)?;
    let root: Value = serde_json::from_slice(json).map_err(|e| GltfError::Json(e.to_string()))?;
    Document::new(&root, bin)?.import()
}

fn split_glb(bytes: &[u8]) -> Result<(&[u8], &[u8]), GltfError> {
    if bytes.len() > MAX_GLB_BYTES {
        return Err(GltfError::TooLarge("file"));
    }
    if bytes.len() < 20 || &bytes[0..4] != GLB_MAGIC {
        return Err(GltfError::Container("not a binary glTF file"));
    }
    let word = |at: usize| -> Result<usize, GltfError> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or(GltfError::Container("truncated header"))
    };
    if word(4)? != 2 {
        return Err(GltfError::Unsupported("container version other than 2"));
    }
    let total = word(8)?;
    if total > bytes.len() || total < 20 {
        return Err(GltfError::Container("declared length exceeds the file"));
    }
    let mut at = 12;
    let mut json = None;
    let mut bin: &[u8] = &[];
    while at < total {
        let length = word(at)?;
        let kind = bytes
            .get(at + 4..at + 8)
            .ok_or(GltfError::Container("truncated chunk header"))?;
        let start = at + 8;
        let end = start
            .checked_add(length)
            .filter(|&e| e <= total)
            .ok_or(GltfError::Container("chunk exceeds the file"))?;
        let data = &bytes[start..end];
        if json.is_none() {
            if kind != CHUNK_JSON {
                return Err(GltfError::Container("first chunk is not JSON"));
            }
            json = Some(data);
        } else if kind == CHUNK_BIN && bin.is_empty() {
            bin = data;
        }
        // Unknown chunks are skipped, as the container format requires.
        at = end.next_multiple_of(4);
    }
    Ok((json.ok_or(GltfError::Container("no JSON chunk"))?, bin))
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|v| !v.is_null())
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], GltfError> {
    match get(value, key) {
        None => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => Err(GltfError::Json(format!("`{key}` is not an array"))),
    }
}

fn index(value: &Value, key: &str) -> Result<Option<usize>, GltfError> {
    match get(value, key) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .map(Some)
            .ok_or_else(|| GltfError::Json(format!("`{key}` is not an index"))),
    }
}

fn floats<const N: usize>(value: &Value, key: &str) -> Result<Option<[f32; N]>, GltfError> {
    let Some(v) = get(value, key) else {
        return Ok(None);
    };
    let list = v
        .as_array()
        .filter(|a| a.len() == N)
        .ok_or_else(|| GltfError::Json(format!("`{key}` must hold {N} numbers")))?;
    let mut out = [0f32; N];
    for (o, x) in out.iter_mut().zip(list) {
        *o = x
            .as_f64()
            .map(|f| f as f32)
            .filter(|f| f.is_finite())
            .ok_or(GltfError::Invalid("non-finite number"))?;
    }
    Ok(Some(out))
}

struct Accessor {
    count: usize,
    width: usize,
    component: usize,
    normalized: bool,
    values: Vec<f32>,
}

impl Accessor {
    /// Refuses floating-point or signed components where the format
    /// requires unsigned integers.
    fn unsigned(self, allowed: &[usize], what: &'static str) -> Result<Self, GltfError> {
        if allowed.contains(&self.component) && !self.normalized {
            Ok(self)
        } else {
            Err(GltfError::Invalid(what))
        }
    }
}

impl Accessor {
    fn element(&self, i: usize) -> &[f32] {
        &self.values[i * self.width..(i + 1) * self.width]
    }
}

struct Document<'a> {
    root: &'a Value,
    bin: &'a [u8],
    nodes: &'a [Value],
    decoded: std::cell::Cell<usize>,
}

impl<'a> Document<'a> {
    fn new(root: &'a Value, bin: &'a [u8]) -> Result<Self, GltfError> {
        if !root.is_object() {
            return Err(GltfError::Json("document is not an object".into()));
        }
        if !array(root, "extensionsRequired")?.is_empty() {
            return Err(GltfError::Unsupported("required extensions"));
        }
        let version = get(root, "asset")
            .and_then(|a| get(a, "version"))
            .and_then(Value::as_str)
            .ok_or(GltfError::Missing("asset.version"))?;
        if !version.starts_with("2.") {
            return Err(GltfError::Unsupported("format version other than 2.x"));
        }
        for (i, buffer) in array(root, "buffers")?.iter().enumerate() {
            if i > 0 || get(buffer, "uri").is_some() {
                return Err(GltfError::Unsupported("external buffers"));
            }
            let length = index(buffer, "byteLength")?.ok_or(GltfError::Missing("byteLength"))?;
            if length > bin.len() {
                return Err(GltfError::Container("buffer longer than the binary chunk"));
            }
        }
        Ok(Self {
            root,
            bin,
            nodes: array(root, "nodes")?,
            decoded: std::cell::Cell::new(0),
        })
    }

    fn item(&self, key: &'static str, i: usize) -> Result<&'a Value, GltfError> {
        array(self.root, key)?.get(i).ok_or(GltfError::Invalid(key))
    }

    fn view(&self, i: usize) -> Result<(&'a [u8], Option<usize>), GltfError> {
        let view = self.item("bufferViews", i)?;
        if index(view, "buffer")? != Some(0) {
            return Err(GltfError::Invalid("buffer view outside the binary chunk"));
        }
        let offset = index(view, "byteOffset")?.unwrap_or(0);
        let length = index(view, "byteLength")?.ok_or(GltfError::Missing("byteLength"))?;
        let end = offset
            .checked_add(length)
            .filter(|&e| e <= self.bin.len())
            .ok_or(GltfError::Invalid("buffer view exceeds the buffer"))?;
        let stride = index(view, "byteStride")?;
        if stride.is_some_and(|s| !(4..=252).contains(&s) || s % 4 != 0) {
            return Err(GltfError::Invalid("byte stride"));
        }
        Ok((&self.bin[offset..end], stride))
    }

    /// Decodes an accessor to floats. Normalised integers map to [0, 1] or
    /// [-1, 1]; other integers keep their value.
    fn accessor(&self, i: usize, types: &[&str]) -> Result<Accessor, GltfError> {
        let a = self.item("accessors", i)?;
        let kind = get(a, "type")
            .and_then(Value::as_str)
            .ok_or(GltfError::Missing("accessor type"))?;
        if !types.contains(&kind) {
            return Err(GltfError::Invalid("accessor type"));
        }
        let width = match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return Err(GltfError::Unsupported("accessor type")),
        };
        let component = index(a, "componentType")?.ok_or(GltfError::Missing("componentType"))?;
        let normalized = get(a, "normalized")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let count = index(a, "count")?.ok_or(GltfError::Missing("accessor count"))?;
        if count == 0 {
            return Err(GltfError::Invalid("empty accessor"));
        }
        let total = count
            .checked_mul(width)
            .filter(|&t| t <= MAX_DECODED_VALUES - self.decoded.get())
            .ok_or(GltfError::TooLarge("decoded accessors"))?;
        self.decoded.set(self.decoded.get() + total);
        let mut values = vec![0f32; total];
        if let Some(view) = index(a, "bufferView")? {
            let (bytes, stride) = self.view(view)?;
            let offset = index(a, "byteOffset")?.unwrap_or(0);
            decode(
                bytes,
                offset,
                stride,
                component,
                normalized,
                width,
                &mut values,
            )?;
        }
        if let Some(sparse) = get(a, "sparse") {
            let n = index(sparse, "count")?.ok_or(GltfError::Missing("sparse count"))?;
            if n == 0 || n > count {
                return Err(GltfError::Invalid("sparse count"));
            }
            let read = |key: &'static str| get(sparse, key).ok_or(GltfError::Missing(key));
            let ind = read("indices")?;
            let val = read("values")?;
            let (ib, _) =
                self.view(index(ind, "bufferView")?.ok_or(GltfError::Missing("bufferView"))?)?;
            let ic = index(ind, "componentType")?.ok_or(GltfError::Missing("componentType"))?;
            if !matches!(ic, 5121 | 5123 | 5125) {
                return Err(GltfError::Invalid("sparse index type"));
            }
            let mut targets = vec![0f32; n];
            decode(
                ib,
                index(ind, "byteOffset")?.unwrap_or(0),
                None,
                ic,
                false,
                1,
                &mut targets,
            )?;
            let (vb, _) =
                self.view(index(val, "bufferView")?.ok_or(GltfError::Missing("bufferView"))?)?;
            let mut replaced = vec![0f32; n * width];
            decode(
                vb,
                index(val, "byteOffset")?.unwrap_or(0),
                None,
                component,
                normalized,
                width,
                &mut replaced,
            )?;
            let mut previous = None;
            for (k, &t) in targets.iter().enumerate() {
                let t = t as usize;
                if t >= count || previous.is_some_and(|p| p >= t) {
                    return Err(GltfError::Invalid("sparse indices"));
                }
                previous = Some(t);
                values[t * width..(t + 1) * width]
                    .copy_from_slice(&replaced[k * width..(k + 1) * width]);
            }
        }
        if values.iter().any(|v| !v.is_finite()) {
            return Err(GltfError::Invalid("non-finite accessor value"));
        }
        Ok(Accessor {
            count,
            width,
            component,
            normalized,
            values,
        })
    }

    fn node_transform(&self, node: usize) -> Result<Transform, GltfError> {
        let n = &self.nodes[node];
        if let Some(m) = floats::<16>(n, "matrix")? {
            return decompose(m);
        }
        let t = floats::<3>(n, "translation")?.unwrap_or([0.; 3]);
        let r = floats::<4>(n, "rotation")?.unwrap_or([0., 0., 0., 1.]);
        let s = floats::<3>(n, "scale")?.unwrap_or([1.; 3]);
        let rotation = Quat::new(r[0], r[1], r[2], r[3]);
        if rotation.length_squared() < 1e-12 {
            return Err(GltfError::Invalid("zero rotation"));
        }
        Ok(Transform {
            translation: Vec3::new(t[0], t[1], t[2]),
            rotation: rotation.normalized(),
            scale: Vec3::new(s[0], s[1], s[2]),
        })
    }

    /// Parent of each node, refusing shared children and cycles.
    fn parents(&self) -> Result<Vec<Option<usize>>, GltfError> {
        let mut parent = vec![None; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            for child in array(node, "children")? {
                let c = child
                    .as_u64()
                    .map(|c| c as usize)
                    .filter(|&c| c < self.nodes.len() && c != i)
                    .ok_or(GltfError::Invalid("child index"))?;
                if parent[c].replace(i).is_some() {
                    return Err(GltfError::Invalid("node with two parents"));
                }
            }
        }
        for start in 0..self.nodes.len() {
            let (mut at, mut steps) = (start, 0);
            while let Some(p) = parent[at] {
                at = p;
                steps += 1;
                if steps > self.nodes.len() {
                    return Err(GltfError::Invalid("node cycle"));
                }
            }
        }
        Ok(parent)
    }

    fn import(&self) -> Result<SkinnedAsset, GltfError> {
        let parent = self.parents()?;
        let skinned: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| {
                get(&self.nodes[i], "mesh").is_some() && get(&self.nodes[i], "skin").is_some()
            })
            .collect();
        let mesh_node = match skinned.as_slice() {
            [] => return Err(GltfError::Missing("skinned mesh node")),
            [one] => *one,
            _ => return Err(GltfError::Unsupported("several skinned meshes")),
        };
        let skin = self.item("skins", index(&self.nodes[mesh_node], "skin")?.unwrap_or(0))?;
        let mesh_index = index(&self.nodes[mesh_node], "mesh")?.unwrap_or(0);
        let mesh = self.item("meshes", mesh_index)?;

        // Skin joints.
        let joint_nodes: Vec<usize> = array(skin, "joints")?
            .iter()
            .map(|j| {
                j.as_u64()
                    .map(|j| j as usize)
                    .filter(|&j| j < self.nodes.len())
                    .ok_or(GltfError::Invalid("joint index"))
            })
            .collect::<Result<_, _>>()?;
        if joint_nodes.is_empty() {
            return Err(GltfError::Missing("skin joints"));
        }
        if joint_nodes.len() > MAX_JOINTS {
            return Err(GltfError::TooLarge("joints"));
        }
        let mut slot_of_node = HashMap::new();
        for (slot, &node) in joint_nodes.iter().enumerate() {
            if slot_of_node.insert(node, slot).is_some() {
                return Err(GltfError::Invalid("joint listed twice"));
            }
        }
        let inverse_binds: Vec<Mat4> = match index(skin, "inverseBindMatrices")? {
            Some(i) => {
                let a = self.accessor(i, &["MAT4"])?;
                if a.count != joint_nodes.len() {
                    return Err(GltfError::Invalid("inverse bind matrix count"));
                }
                (0..a.count)
                    .map(|k| {
                        let mut data = [0f32; 16];
                        data.copy_from_slice(a.element(k));
                        Mat4 { data }
                    })
                    .collect()
            }
            None => vec![Mat4::IDENTITY; joint_nodes.len()],
        };

        // Nearest joint ancestor of each joint and the static nodes folded
        // into it (outermost first).
        let mut joint_parent = vec![None; joint_nodes.len()];
        let mut folded: Vec<Vec<usize>> = vec![Vec::new(); joint_nodes.len()];
        for (slot, &node) in joint_nodes.iter().enumerate() {
            let mut at = parent[node];
            while let Some(p) = at {
                if let Some(&ps) = slot_of_node.get(&p) {
                    joint_parent[slot] = Some(ps);
                    break;
                }
                folded[slot].push(p);
                at = parent[p];
            }
            folded[slot].reverse();
        }
        let folded_nodes: std::collections::HashSet<usize> =
            folded.iter().flatten().copied().collect();

        let (order, new_of_slot) = parent_first(&joint_parent);

        let mut prefixes = vec![Transform::IDENTITY; joint_nodes.len()];
        let mut joints = Vec::with_capacity(joint_nodes.len());
        for &slot in &order {
            let node = joint_nodes[slot];
            let mut prefix = Transform::IDENTITY;
            for &f in &folded[slot] {
                prefix = Transform::combine(prefix, self.node_transform(f)?);
            }
            // A non-uniform scale above a joint would shear its rotated
            // children, which a joint transform cannot hold.
            let s = prefix.scale;
            let largest = s.x.abs().max(s.y.abs()).max(s.z.abs());
            if (s.x - s.y).abs() > 1e-5 * largest || (s.x - s.z).abs() > 1e-5 * largest {
                return Err(GltfError::Unsupported("non-uniform scale above a joint"));
            }
            prefixes[slot] = prefix;
            let name = get(&self.nodes[node], "name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("joint{slot}"), str::to_owned);
            joints.push(Joint {
                name,
                parent: joint_parent[slot].map(|p| JointId(new_of_slot[p])),
                bind_pose: Transform::combine(prefix, self.node_transform(node)?),
                inverse_bind_matrix: inverse_binds[slot],
            });
        }
        let skeleton = Skeleton::new(joints)?;

        let geometry = self.geometry(mesh, &new_of_slot)?;
        let target_names = morph_names(mesh, geometry.target_count)?;
        // Weights on the node override the mesh's defaults.
        let weights_owner = if get(&self.nodes[mesh_node], "weights").is_some() {
            &self.nodes[mesh_node]
        } else {
            mesh
        };
        let morph_weights = match get(weights_owner, "weights") {
            None => vec![0.; geometry.target_count],
            Some(_) => {
                let list = array(weights_owner, "weights")?;
                if list.len() != geometry.target_count {
                    return Err(GltfError::Invalid("default morph weight count"));
                }
                list.iter()
                    .map(|w| {
                        w.as_f64()
                            .map(|w| w as f32)
                            .filter(|w| w.is_finite())
                            .ok_or(GltfError::Invalid("morph weight"))
                    })
                    .collect::<Result<_, _>>()?
            }
        };
        let morphs = MorphSet::new(
            geometry.vertices.len(),
            geometry
                .targets
                .into_iter()
                .zip(&target_names)
                .map(|((vertices, positions, normals), name)| MorphTarget {
                    name: name.clone(),
                    vertices,
                    positions,
                    normals,
                })
                .collect(),
        )?;

        let context = AnimationContext {
            slot_of_node: &slot_of_node,
            new_of_slot: &new_of_slot,
            prefixes: &prefixes,
            folded_nodes: &folded_nodes,
            mesh_node,
            target_names: &target_names,
        };
        let mut clips = Vec::new();
        let mut morph_clips = Vec::new();
        for (i, animation) in array(self.root, "animations")?.iter().enumerate() {
            let (clip, morph_clip) = self.animation(i, animation, &context)?;
            if let Some(clip) = clip {
                clip.validate_for_skeleton(&skeleton)?;
                clips.push(clip);
            }
            morph_clips.extend(morph_clip);
        }

        let rig = self.rig(&skeleton)?;
        let material = self.material(mesh)?;
        let name = get(&self.nodes[mesh_node], "name")
            .or_else(|| get(mesh, "name"))
            .and_then(Value::as_str)
            .unwrap_or("character")
            .to_owned();
        Ok(SkinnedAsset {
            name,
            skeleton,
            vertices: geometry.vertices,
            uvs: geometry.uvs,
            indices: geometry.indices,
            morphs,
            morph_weights,
            clips,
            morph_clips,
            material,
            rig,
        })
    }

    fn geometry(&self, mesh: &Value, new_of_slot: &[usize]) -> Result<Geometry, GltfError> {
        let primitives = array(mesh, "primitives")?;
        if primitives.is_empty() {
            return Err(GltfError::Missing("mesh primitives"));
        }
        let mut out = Geometry::default();
        let mut has_uvs = false;
        let mut uvs = Vec::new();
        let mut target_count = None;
        for primitive in primitives {
            if index(primitive, "mode")?.unwrap_or(4) != 4 {
                return Err(GltfError::Unsupported("non-triangle primitive"));
            }
            let attributes =
                get(primitive, "attributes").ok_or(GltfError::Missing("attributes"))?;
            if get(attributes, "JOINTS_1").is_some() || get(attributes, "WEIGHTS_1").is_some() {
                return Err(GltfError::Unsupported("more than four influences"));
            }
            let attr = |key: &'static str| index(attributes, key);
            let positions = self.accessor(
                attr("POSITION")?.ok_or(GltfError::Missing("POSITION"))?,
                &["VEC3"],
            )?;
            let count = positions.count;
            let base = out.vertices.len();
            if base + count > MAX_VERTICES {
                return Err(GltfError::TooLarge("vertices"));
            }
            let same = |a: &Accessor| {
                if a.count == count {
                    Ok(())
                } else {
                    Err(GltfError::Invalid("attribute count differs from POSITION"))
                }
            };
            let joints = self
                .accessor(
                    attr("JOINTS_0")?.ok_or(GltfError::Missing("JOINTS_0"))?,
                    &["VEC4"],
                )?
                .unsigned(&[5121, 5123], "joint component type")?;
            let weights = self.accessor(
                attr("WEIGHTS_0")?.ok_or(GltfError::Missing("WEIGHTS_0"))?,
                &["VEC4"],
            )?;
            same(&joints)?;
            same(&weights)?;
            let normals = match attr("NORMAL")? {
                Some(i) => {
                    let a = self.accessor(i, &["VEC3"])?;
                    same(&a)?;
                    Some(a)
                }
                None => None,
            };
            let indices: Vec<u32> = match index(primitive, "indices")? {
                Some(i) => {
                    let a = self
                        .accessor(i, &["SCALAR"])?
                        .unsigned(&[5121, 5123, 5125], "index component type")?;
                    a.values
                        .iter()
                        .map(|&v| {
                            let v = v as usize;
                            if v < count {
                                Ok((base + v) as u32)
                            } else {
                                Err(GltfError::Invalid("vertex index"))
                            }
                        })
                        .collect::<Result<_, _>>()?
                }
                None => (base as u32..(base + count) as u32).collect(),
            };
            if !indices.len().is_multiple_of(3) {
                return Err(GltfError::Invalid("index count is not a multiple of three"));
            }
            for v in 0..count {
                let p = positions.element(v);
                let mut influences = [(JointId(0), 0f32); 4];
                let w = weights.element(v);
                let sum: f32 = w.iter().sum();
                if w.iter().any(|&x| x < 0.) || sum <= 1e-6 {
                    return Err(GltfError::Invalid("vertex weights"));
                }
                for (k, slot) in influences.iter_mut().enumerate() {
                    let weight = w[k] / sum;
                    let joint = joints.element(v)[k];
                    if weight > 0. {
                        let j = joint as usize;
                        if j as f32 != joint || j >= new_of_slot.len() {
                            return Err(GltfError::Invalid("joint index of a vertex"));
                        }
                        *slot = (JointId(new_of_slot[j]), weight);
                    }
                }
                let normal = normals.as_ref().map_or(Vec3::ZERO, |n| {
                    let n = n.element(v);
                    Vec3::new(n[0], n[1], n[2])
                });
                out.vertices.push(SkinVertex {
                    position: Vec3::new(p[0], p[1], p[2]),
                    normal,
                    influences,
                });
            }
            if normals.is_none() {
                smooth_normals(&mut out.vertices, &indices, base);
            }
            for v in &mut out.vertices[base..] {
                let n = v.normal.normalized();
                v.normal = if n == Vec3::ZERO { Vec3::Y } else { n };
            }
            match attr("TEXCOORD_0")? {
                Some(i) => {
                    let a = self.accessor(i, &["VEC2"])?;
                    same(&a)?;
                    uvs.resize(base, [0.; 2]);
                    uvs.extend((0..count).map(|v| [a.element(v)[0], a.element(v)[1]]));
                    has_uvs = true;
                }
                None => uvs.resize(base + count, [0.; 2]),
            }
            out.indices.extend(indices);

            let targets = array(primitive, "targets")?;
            if *target_count.get_or_insert(targets.len()) != targets.len() {
                return Err(GltfError::Invalid(
                    "primitives with different morph target counts",
                ));
            }
            out.targets.resize_with(targets.len(), Default::default);
            for (target, merged) in targets.iter().zip(&mut out.targets) {
                let read = |key: &'static str| -> Result<Option<Accessor>, GltfError> {
                    match index(target, key)? {
                        Some(i) => {
                            let a = self.accessor(i, &["VEC3"])?;
                            same(&a)?;
                            Ok(Some(a))
                        }
                        None => Ok(None),
                    }
                };
                let dp = read("POSITION")?;
                let dn = read("NORMAL")?;
                for v in 0..count {
                    let p = dp.as_ref().map_or(Vec3::ZERO, |a| {
                        let e = a.element(v);
                        Vec3::new(e[0], e[1], e[2])
                    });
                    let n = dn.as_ref().map_or(Vec3::ZERO, |a| {
                        let e = a.element(v);
                        Vec3::new(e[0], e[1], e[2])
                    });
                    if p != Vec3::ZERO || n != Vec3::ZERO {
                        merged.0.push((base + v) as u32);
                        merged.1.push(p);
                        merged.2.push(n);
                    }
                }
            }
        }
        out.uvs = if has_uvs { uvs } else { Vec::new() };
        out.target_count = target_count.unwrap_or(0);
        Ok(out)
    }

    fn animation(
        &self,
        i: usize,
        animation: &Value,
        cx: &AnimationContext<'_>,
    ) -> Result<(Option<AnimationClip>, Option<MorphClip>), GltfError> {
        let name = get(animation, "name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("animation{i}"), str::to_owned);
        let samplers = array(animation, "samplers")?;
        let mut translations = Vec::new();
        let mut rotations = Vec::new();
        let mut scales = Vec::new();
        let mut morph_tracks = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut duration = 0f32;
        for channel in array(animation, "channels")? {
            let target = get(channel, "target").ok_or(GltfError::Missing("channel target"))?;
            let path = get(target, "path")
                .and_then(Value::as_str)
                .ok_or(GltfError::Missing("channel path"))?;
            let Some(node) = index(target, "node")? else {
                continue;
            };
            if node >= self.nodes.len() {
                return Err(GltfError::Invalid("channel node"));
            }
            let joint = cx.slot_of_node.get(&node).copied();
            let morph = node == cx.mesh_node && path == "weights";
            if joint.is_none() && !morph {
                if cx.folded_nodes.contains(&node) {
                    return Err(GltfError::Unsupported("animated node between joints"));
                }
                continue;
            }
            if !matches!(path, "translation" | "rotation" | "scale" | "weights")
                || (joint.is_some() && path == "weights")
            {
                return Err(GltfError::Unsupported("animation path"));
            }
            if !seen.insert((node, path)) {
                return Err(GltfError::Invalid("two channels drive the same property"));
            }
            let sampler = samplers
                .get(index(channel, "sampler")?.ok_or(GltfError::Missing("sampler"))?)
                .ok_or(GltfError::Invalid("sampler index"))?;
            let interpolation = match get(sampler, "interpolation").and_then(Value::as_str) {
                None | Some("LINEAR") => InterpolationMode::Linear,
                Some("STEP") => InterpolationMode::Step,
                Some("CUBICSPLINE") => return Err(GltfError::Unsupported("cubic spline sampler")),
                Some(_) => return Err(GltfError::Invalid("sampler interpolation")),
            };
            let input = self.accessor(
                index(sampler, "input")?.ok_or(GltfError::Missing("input"))?,
                &["SCALAR"],
            )?;
            let times = input.values;
            if let Some(&last) = times.last() {
                duration = duration.max(last);
            }
            let output_index = index(sampler, "output")?.ok_or(GltfError::Missing("output"))?;
            if let Some(slot) = joint {
                let joint = JointId(cx.new_of_slot[slot]);
                let prefix = cx.prefixes[slot];
                let width = if path == "rotation" { 4 } else { 3 };
                let output =
                    self.accessor(output_index, &[if width == 4 { "VEC4" } else { "VEC3" }])?;
                if output.count != times.len() {
                    return Err(GltfError::Invalid("sampler output count"));
                }
                match path {
                    "translation" => translations.push(Track {
                        joint,
                        interpolation,
                        keyframes: keys(&times, &output, |e| {
                            let local = Vec3::new(e[0], e[1], e[2]);
                            Ok(prefix.translation
                                + prefix
                                    .rotation
                                    .rotate_vec3(local.component_mul(prefix.scale)))
                        })?,
                    }),
                    "rotation" => rotations.push(Track {
                        joint,
                        interpolation: if interpolation == InterpolationMode::Linear {
                            InterpolationMode::Slerp
                        } else {
                            interpolation
                        },
                        keyframes: keys(&times, &output, |e| {
                            let q = Quat::new(e[0], e[1], e[2], e[3]);
                            if q.length_squared() < 1e-12 {
                                return Err(GltfError::Invalid("zero rotation key"));
                            }
                            Ok((prefix.rotation * q.normalized()).normalized())
                        })?,
                    }),
                    _ => scales.push(Track {
                        joint,
                        interpolation,
                        keyframes: keys(&times, &output, |e| {
                            Ok(prefix.scale.component_mul(Vec3::new(e[0], e[1], e[2])))
                        })?,
                    }),
                }
            } else {
                let n = cx.target_names.len();
                if n == 0 {
                    return Err(GltfError::Invalid("morph weights without targets"));
                }
                let output = self.accessor(output_index, &["SCALAR"])?;
                if output.count != times.len() * n {
                    return Err(GltfError::Invalid("morph weight output count"));
                }
                for (t, name) in cx.target_names.iter().enumerate() {
                    morph_tracks.push(MorphTrack {
                        target: name.clone(),
                        interpolation,
                        keyframes: times
                            .iter()
                            .enumerate()
                            .map(|(k, &time)| Keyframe {
                                time,
                                value: output.values[k * n + t],
                            })
                            .collect(),
                    });
                }
            }
        }
        let clip = if translations.is_empty() && rotations.is_empty() && scales.is_empty() {
            None
        } else {
            Some(AnimationClip::new(
                name.clone(),
                duration,
                translations,
                rotations,
                scales,
            )?)
        };
        let morph_clip = if morph_tracks.is_empty() {
            None
        } else {
            Some(MorphClip::new(name, duration, morph_tracks)?)
        };
        Ok((clip, morph_clip))
    }

    fn material(&self, mesh: &Value) -> Result<Option<SkinMaterial>, GltfError> {
        let Some(primitive) = array(mesh, "primitives")?.first() else {
            return Ok(None);
        };
        let Some(i) = index(primitive, "material")? else {
            return Ok(None);
        };
        let material = self.item("materials", i)?;
        let pbr = get(material, "pbrMetallicRoughness");
        let base_color = match pbr {
            Some(p) => floats::<4>(p, "baseColorFactor")?.unwrap_or([1.; 4]),
            None => [1.; 4],
        };
        if base_color.iter().any(|c| !(0.0..=1.0).contains(c)) {
            return Err(GltfError::Invalid("base colour factor"));
        }
        let texture = match pbr.and_then(|p| get(p, "baseColorTexture")) {
            Some(t) => index(t, "index")?,
            None => None,
        };
        let mut base_color_image = None;
        if let Some(t) = texture {
            let source = index(self.item("textures", t)?, "source")?;
            if let Some(source) = source {
                let image = self.item("images", source)?;
                if let Some(view) = index(image, "bufferView")? {
                    let (bytes, _) = self.view(view)?;
                    let mime_type = get(image, "mimeType")
                        .and_then(Value::as_str)
                        .ok_or(GltfError::Missing("image mimeType"))?
                        .to_owned();
                    base_color_image = Some(EmbeddedImage {
                        mime_type,
                        bytes: bytes.to_vec(),
                    });
                }
            }
        }
        Ok(Some(SkinMaterial {
            base_color,
            base_color_image,
        }))
    }

    fn rig(&self, skeleton: &Skeleton) -> Result<Option<RigDefinition>, GltfError> {
        for scene in array(self.root, "scenes")? {
            let Some(value) = get(scene, "extras").and_then(|e| get(e, "extrem.rig")) else {
                continue;
            };
            let rig: RigDefinition = serde_json::from_value(value.clone())
                .map_err(|e| GltfError::Json(e.to_string()))?;
            let matches = rig.joints.len() == skeleton.len()
                && rig
                    .joints
                    .iter()
                    .zip(skeleton.joints())
                    .all(|(a, b)| a.name == b.name);
            if !matches {
                return Err(GltfError::Invalid("embedded rig does not match the skin"));
            }
            return Ok(Some(rig));
        }
        Ok(None)
    }
}

/// Parent-first order of a forest given each slot's parent, and the position
/// of each slot in it. An order that is already parent-first is kept.
fn parent_first(parents: &[Option<usize>]) -> (Vec<usize>, Vec<usize>) {
    let order: Vec<usize> = if parents
        .iter()
        .enumerate()
        .all(|(s, p)| p.is_none_or(|p| p < s))
    {
        (0..parents.len()).collect()
    } else {
        let mut children = vec![Vec::new(); parents.len()];
        let mut stack = Vec::new();
        for (s, p) in parents.iter().enumerate() {
            match p {
                Some(p) => children[*p].push(s),
                None => stack.push(s),
            }
        }
        stack.reverse();
        let mut order = Vec::with_capacity(parents.len());
        while let Some(s) = stack.pop() {
            order.push(s);
            stack.extend(children[s].iter().rev());
        }
        order
    };
    let mut position = vec![0usize; parents.len()];
    for (new, &slot) in order.iter().enumerate() {
        position[slot] = new;
    }
    (order, position)
}

struct AnimationContext<'a> {
    slot_of_node: &'a HashMap<usize, usize>,
    new_of_slot: &'a [usize],
    prefixes: &'a [Transform],
    folded_nodes: &'a std::collections::HashSet<usize>,
    mesh_node: usize,
    target_names: &'a [String],
}

type SparseTarget = (Vec<u32>, Vec<Vec3>, Vec<Vec3>);

#[derive(Default)]
struct Geometry {
    vertices: Vec<SkinVertex>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    targets: Vec<SparseTarget>,
    target_count: usize,
}

fn keys<T>(
    times: &[f32],
    output: &Accessor,
    mut value: impl FnMut(&[f32]) -> Result<T, GltfError>,
) -> Result<Vec<Keyframe<T>>, GltfError> {
    times
        .iter()
        .enumerate()
        .map(|(k, &time)| {
            Ok(Keyframe {
                time,
                value: value(output.element(k))?,
            })
        })
        .collect()
}

fn morph_names(mesh: &Value, count: usize) -> Result<Vec<String>, GltfError> {
    let names = get(mesh, "extras").map_or(Ok(&[][..]), |e| array(e, "targetNames"))?;
    if names.is_empty() {
        return Ok((0..count).map(|i| format!("target{i}")).collect());
    }
    if names.len() != count {
        return Err(GltfError::Invalid("target name count"));
    }
    names
        .iter()
        .map(|n| {
            n.as_str()
                .map(str::to_owned)
                .ok_or(GltfError::Invalid("target name"))
        })
        .collect()
}

/// Area-weighted vertex normals for the vertices from `base`.
fn smooth_normals(vertices: &mut [SkinVertex], indices: &[u32], base: usize) {
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize);
        let n = (vertices[b].position - vertices[a].position)
            .cross(vertices[c].position - vertices[a].position);
        for i in [a, b, c] {
            if i >= base {
                vertices[i].normal += n;
            }
        }
    }
}

fn decode(
    bytes: &[u8],
    offset: usize,
    stride: Option<usize>,
    component: usize,
    normalized: bool,
    width: usize,
    out: &mut [f32],
) -> Result<(), GltfError> {
    let size = match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(GltfError::Invalid("component type")),
    };
    if normalized && matches!(component, 5125 | 5126) {
        return Err(GltfError::Invalid("normalized flag on a 32-bit component"));
    }
    if !offset.is_multiple_of(size) {
        return Err(GltfError::Invalid("misaligned accessor"));
    }
    let element = size * width;
    let stride = stride.unwrap_or(element);
    if stride < element {
        return Err(GltfError::Invalid("stride smaller than the element"));
    }
    let count = out.len() / width;
    let needed = offset
        .checked_add(
            (count - 1)
                .checked_mul(stride)
                .ok_or(GltfError::Invalid("accessor size"))?,
        )
        .and_then(|v| v.checked_add(element))
        .ok_or(GltfError::Invalid("accessor size"))?;
    if needed > bytes.len() {
        return Err(GltfError::Invalid("accessor exceeds its buffer view"));
    }
    for (e, chunk) in out.chunks_exact_mut(width).enumerate() {
        let start = offset + e * stride;
        for (c, slot) in chunk.iter_mut().enumerate() {
            let at = start + c * size;
            let b = &bytes[at..at + size];
            *slot = match component {
                5120 => {
                    let v = b[0] as i8 as f32;
                    if normalized { (v / 127.).max(-1.) } else { v }
                }
                5121 => {
                    let v = f32::from(b[0]);
                    if normalized { v / 255. } else { v }
                }
                5122 => {
                    let v = f32::from(i16::from_le_bytes([b[0], b[1]]));
                    if normalized { (v / 32767.).max(-1.) } else { v }
                }
                5123 => {
                    let v = f32::from(u16::from_le_bytes([b[0], b[1]]));
                    if normalized { v / 65535. } else { v }
                }
                5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
                _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            };
        }
    }
    Ok(())
}

/// Splits an affine matrix (column-major) into translation, rotation and
/// scale. Shear, projection and degenerate axes are refused; a reflection is
/// carried by a negative X scale.
fn decompose(d: [f32; 16]) -> Result<Transform, GltfError> {
    if [d[3], d[7], d[11]] != [0.; 3] || (d[15] - 1.).abs() > 1e-6 {
        return Err(GltfError::Unsupported("projective node matrix"));
    }
    let mut c0 = Vec3::new(d[0], d[1], d[2]);
    let c1 = Vec3::new(d[4], d[5], d[6]);
    let c2 = Vec3::new(d[8], d[9], d[10]);
    let mut scale = Vec3::new(c0.length(), c1.length(), c2.length());
    if scale.x < 1e-8 || scale.y < 1e-8 || scale.z < 1e-8 {
        return Err(GltfError::Invalid("degenerate node matrix"));
    }
    if c0.cross(c1).dot(c2) < 0. {
        scale.x = -scale.x;
        c0 *= -1.;
    }
    let (u0, u1, u2) = (c0 / scale.x.abs(), c1 / scale.y, c2 / scale.z);
    let tolerance = 1e-3;
    if u0.dot(u1).abs() > tolerance || u0.dot(u2).abs() > tolerance || u1.dot(u2).abs() > tolerance
    {
        return Err(GltfError::Unsupported("sheared node matrix"));
    }
    let trace = u0.x + u1.y + u2.z;
    let q = if trace > 0. {
        let s = (trace + 1.).sqrt() * 2.;
        Quat::new(
            (u1.z - u2.y) / s,
            (u2.x - u0.z) / s,
            (u0.y - u1.x) / s,
            s / 4.,
        )
    } else if u0.x > u1.y && u0.x > u2.z {
        let s = (1. + u0.x - u1.y - u2.z).sqrt() * 2.;
        Quat::new(
            s / 4.,
            (u1.x + u0.y) / s,
            (u2.x + u0.z) / s,
            (u1.z - u2.y) / s,
        )
    } else if u1.y > u2.z {
        let s = (1. + u1.y - u0.x - u2.z).sqrt() * 2.;
        Quat::new(
            (u1.x + u0.y) / s,
            s / 4.,
            (u2.y + u1.z) / s,
            (u2.x - u0.z) / s,
        )
    } else {
        let s = (1. + u2.z - u0.x - u1.y).sqrt() * 2.;
        Quat::new(
            (u2.x + u0.z) / s,
            (u2.y + u1.z) / s,
            s / 4.,
            (u0.y - u1.x) / s,
        )
    };
    Ok(Transform {
        translation: Vec3::new(d[12], d[13], d[14]),
        rotation: q.normalized(),
        scale,
    })
}
