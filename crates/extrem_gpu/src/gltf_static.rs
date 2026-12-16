//! Fail-closed static GLB (glTF 2.0 binary) import into `MeshData` / `TexturedGeometry`.
//!
//! Supported subset (honest, not a full glTF loader):
//! - Binary `.glb` containers with a JSON chunk and an optional BIN chunk
//! - `TRIANGLES` primitives (mode 4 or omitted default)
//! - `POSITION` (required), optional `NORMAL`, `TEXCOORD_0`, `TEXCOORD_1`, `TANGENT`, `COLOR_0`
//! - Indexed or non-indexed primitives
//! - Full metal/roughness materials with PNG/JPEG textures, samplers and texture transforms,
//!   plus the clear-coat, sheen, transmission, index-of-refraction and emissive-strength
//!   material extensions (see `GltfMaterial`). Tangents are generated for normal-mapped
//!   primitives that do not provide them.
//! - `pbrMetallicRoughness.baseColorFactor` is also multiplied into linear RGB vertex color for
//!   the untextured vertex-colour path.
//!
//! JSON glTF accepts one embedded buffer or a caller-resolved adjacent .bin file, and embedded or
//! caller-resolved adjacent .png/.jpg images. Explicitly rejected: skins/`JOINTS_0`/`WEIGHTS_0`,
//! morph targets, sparse accessors, required unknown extensions, Draco/Meshopt, non-triangle
//! modes. Unknown optional material extensions are ignored.
//! Scene transforms, cameras and animation channels are ignored. Mesh coordinates are local.
use crate::gltf_material::{ImageSource, MaterialTables};
use crate::{
    GltfMaterial, MAX_MESH_INDICES, MAX_MESH_VERTICES, MeshData, MeshError, MeshVertex,
    TextureError, TexturedGeometry, generate_tangents, validate_tangents,
};
use serde_json::Value;
use std::fmt;
use std::sync::Arc;

const GLB_MAGIC: u32 = 0x4654_6C67;
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;
const MODE_TRIANGLES: u32 = 4;
const COMPONENT_BYTE: u32 = 5120;
const COMPONENT_UNSIGNED_BYTE: u32 = 5121;
const COMPONENT_SHORT: u32 = 5122;
const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
const COMPONENT_UNSIGNED_INT: u32 = 5125;
const COMPONENT_FLOAT: u32 = 5126;
const MAX_GLB_BYTES: usize = 64 * 1024 * 1024;
// Counts requested by accessors and importer-owned derived vectors. This is an
// admission budget, not an RSS guarantee; MeshData/GPU allocations have their
// own limits. It is shared by every primitive in one GLB import.
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const MAX_PRIMITIVES: usize = 256;

/// Errors produced while validating or decoding a static GLB payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GltfImportError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion,
    ChunkLayout,
    Json(String),
    Unsupported(&'static str),
    MissingAttribute(&'static str),
    Accessor(String),
    Capacity,
    Mesh(String),
    Texture(String),
}

impl fmt::Display for GltfImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "GLB payload is truncated"),
            Self::InvalidMagic => write!(f, "GLB magic is not glTF"),
            Self::UnsupportedVersion => write!(f, "only glTF binary version 2 is accepted"),
            Self::ChunkLayout => write!(f, "GLB chunk layout is invalid"),
            Self::Json(message) => write!(f, "GLB JSON rejected: {message}"),
            Self::Unsupported(feature) => write!(f, "GLB feature not supported: {feature}"),
            Self::MissingAttribute(name) => {
                write!(f, "primitive is missing required attribute {name}")
            }
            Self::Accessor(message) => write!(f, "accessor rejected: {message}"),
            Self::Capacity => write!(f, "imported geometry exceeds engine capacity"),
            Self::Mesh(message) => write!(f, "mesh construction failed: {message}"),
            Self::Texture(message) => write!(f, "UV coupling failed: {message}"),
        }
    }
}

impl std::error::Error for GltfImportError {}

impl From<MeshError> for GltfImportError {
    fn from(error: MeshError) -> Self {
        Self::Mesh(error.to_string())
    }
}

impl From<TextureError> for GltfImportError {
    fn from(error: TextureError) -> Self {
        Self::Texture(error.to_string())
    }
}

/// One imported triangle-list primitive in mesh-local space.
#[derive(Debug)]
pub struct ImportedStaticMesh {
    pub mesh_index: usize,
    pub primitive_index: usize,
    pub name: Option<String>,
    pub geometry: ImportedGeometry,
    /// Resolved material; primitives without one receive the glTF default material.
    pub material: Arc<GltfMaterial>,
}

/// Geometry produced by the static importer.
#[derive(Debug)]
pub enum ImportedGeometry {
    Untextured(Arc<MeshData>),
    Textured(Arc<TexturedGeometry>),
}

impl ImportedGeometry {
    pub fn mesh(&self) -> &Arc<MeshData> {
        match self {
            Self::Untextured(mesh) => mesh,
            Self::Textured(textured) => textured.mesh(),
        }
    }
}

/// Imports every supported `TRIANGLES` primitive from a GLB byte slice.
pub fn import_static_glb(bytes: &[u8]) -> Result<Vec<ImportedStaticMesh>, GltfImportError> {
    if bytes.len() > MAX_GLB_BYTES {
        return Err(GltfImportError::Capacity);
    }
    let (json_bytes, bin) = split_glb(bytes)?;
    let root: Value = serde_json::from_slice(&json_bytes)
        .map_err(|error| GltfImportError::Json(error.to_string()))?;
    validate_root(&root)?;
    let document = Document::parse(&root)?;
    document.import_all(bin.as_deref(), &mut |_| None)
}

/// Imports static glTF JSON with one embedded or adjacent binary buffer.
/// The caller controls I/O. Only simple ASCII .bin, .png, .jpg or .jpeg filenames reach resolve.
pub fn import_static_gltf(
    json: &[u8],
    mut resolve: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<ImportedStaticMesh>, GltfImportError> {
    if json.len() > MAX_GLB_BYTES {
        return Err(GltfImportError::Capacity);
    }
    let mut root: Value =
        serde_json::from_slice(json).map_err(|e| GltfImportError::Json(e.to_string()))?;
    validate_root(&root)?;
    let Some([buffer]) = root
        .get_mut("buffers")
        .and_then(Value::as_array_mut)
        .map(Vec::as_mut_slice)
    else {
        return Err(GltfImportError::Unsupported("one buffer required"));
    };
    let Some(Value::String(uri)) = buffer.as_object_mut().and_then(|b| b.remove("uri")) else {
        return Err(GltfImportError::Unsupported("missing buffer URI"));
    };
    let doc = Document::parse(&root)?;
    let expected = doc.buffers[0].byte_length;
    if expected == 0 || expected > MAX_GLB_BYTES {
        return Err(GltfImportError::Capacity);
    }
    let bytes = if let Some(data) = uri
        .strip_prefix("data:application/octet-stream;base64,")
        .or_else(|| uri.strip_prefix("data:application/gltf-buffer;base64,"))
    {
        embedded(data, expected)?
    } else {
        if !is_adjacent_file(&uri, &[".bin"]) {
            return Err(GltfImportError::Unsupported("expected adjacent .bin"));
        }
        resolve(&uri).ok_or(GltfImportError::Truncated)?
    };
    if bytes.len() != expected {
        return Err(GltfImportError::Accessor("buffer length mismatch".into()));
    }
    doc.import_all(Some(&bytes), &mut resolve)
}

/// A simple ASCII file name in the same directory with one of the given lowercase extensions.
pub(crate) fn is_adjacent_file(uri: &str, extensions: &[&str]) -> bool {
    let lower = uri.to_ascii_lowercase();
    uri.len() <= 128
        && uri
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && uri
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && extensions.iter().any(|ext| lower.ends_with(ext))
}

// Decode canonical padded base64 only. Check the declared length before reserving.
pub(crate) fn embedded(data: &str, expected: usize) -> Result<Vec<u8>, GltfImportError> {
    let error = GltfImportError::Unsupported("invalid base64 buffer");
    let digits = data.trim_end_matches('=');
    if data.len() != expected.div_ceil(3) * 4 || digits.len() != (expected * 8).div_ceil(6) {
        return Err(error);
    }
    let mut out = Vec::with_capacity(expected);
    let (mut value, mut bits) = (0u16, 0u32);
    for c in digits.bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(error),
        };
        value = (value << 6) | u16::from(d);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((value >> bits) as u8);
            value &= (1 << bits) - 1;
        }
    }
    if value != 0 {
        return Err(error);
    }
    Ok(out)
}

fn split_glb(bytes: &[u8]) -> Result<(Vec<u8>, Option<Vec<u8>>), GltfImportError> {
    if bytes.len() < 12 {
        return Err(GltfImportError::Truncated);
    }
    let magic = read_u32(bytes, 0)?;
    let version = read_u32(bytes, 4)?;
    let length = read_u32(bytes, 8)? as usize;
    if magic != GLB_MAGIC {
        return Err(GltfImportError::InvalidMagic);
    }
    if version != GLB_VERSION {
        return Err(GltfImportError::UnsupportedVersion);
    }
    if length != bytes.len() {
        return Err(GltfImportError::ChunkLayout);
    }

    let mut offset = 12usize;
    let mut json = None;
    let mut bin = None;
    while offset + 8 <= bytes.len() {
        let chunk_length = read_u32(bytes, offset)? as usize;
        let chunk_type = read_u32(bytes, offset + 4)?;
        offset += 8;
        let end = offset
            .checked_add(chunk_length)
            .ok_or(GltfImportError::ChunkLayout)?;
        if end > bytes.len() {
            return Err(GltfImportError::Truncated);
        }
        let data = bytes[offset..end].to_vec();
        offset = end;
        match chunk_type {
            CHUNK_JSON if json.is_none() => json = Some(data),
            CHUNK_BIN if bin.is_none() => bin = Some(data),
            CHUNK_JSON | CHUNK_BIN => return Err(GltfImportError::ChunkLayout),
            _ => return Err(GltfImportError::Unsupported("unknown GLB chunk type")),
        }
    }
    if offset != bytes.len() {
        return Err(GltfImportError::ChunkLayout);
    }
    let json = json.ok_or(GltfImportError::ChunkLayout)?;
    Ok((json, bin))
}

fn validate_root(root: &Value) -> Result<(), GltfImportError> {
    let asset = root
        .get("asset")
        .and_then(Value::as_object)
        .ok_or_else(|| GltfImportError::Json("missing asset".into()))?;
    let version = asset
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| GltfImportError::Json("missing asset.version".into()))?;
    if !version.starts_with("2.") && version != "2" {
        return Err(GltfImportError::UnsupportedVersion);
    }
    if let Some(required) = root.get("extensionsRequired").and_then(Value::as_array) {
        if !required.is_empty() {
            return Err(GltfImportError::Unsupported(
                "extensionsRequired is non-empty",
            ));
        }
    }
    if root
        .get("skins")
        .and_then(Value::as_array)
        .is_some_and(|s| !s.is_empty())
    {
        return Err(GltfImportError::Unsupported("skins"));
    }
    Ok(())
}

#[derive(Debug)]
struct Document {
    meshes: Vec<MeshNode>,
    accessors: Vec<Accessor>,
    buffer_views: Vec<BufferView>,
    buffers: Vec<BufferDesc>,
    tables: MaterialTables,
}

#[derive(Debug)]
struct MeshNode {
    name: Option<String>,
    primitives: Vec<Primitive>,
}

#[derive(Debug)]
struct Primitive {
    attributes: Attributes,
    indices: Option<usize>,
    material: Option<usize>,
    mode: u32,
}

#[derive(Debug, Default)]
struct Attributes {
    position: Option<usize>,
    normal: Option<usize>,
    texcoord_0: Option<usize>,
    texcoord_1: Option<usize>,
    tangent: Option<usize>,
    color_0: Option<usize>,
    joints_0: Option<usize>,
    weights_0: Option<usize>,
}

#[derive(Debug)]
struct Accessor {
    buffer_view: Option<usize>,
    byte_offset: usize,
    component_type: u32,
    count: usize,
    type_name: String,
    normalized: bool,
}

#[derive(Debug)]
struct BufferView {
    buffer: usize,
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Debug)]
struct BufferDesc {
    byte_length: usize,
    uri: Option<String>,
}

struct DecodeBudget {
    remaining: usize,
}

impl DecodeBudget {
    fn new() -> Self {
        Self {
            remaining: MAX_DECODED_BYTES,
        }
    }

    fn reserve_vec<T>(&mut self, count: usize) -> Result<Vec<T>, GltfImportError> {
        let bytes = count
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(GltfImportError::Capacity)?;
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or(GltfImportError::Capacity)?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| GltfImportError::Capacity)?;
        Ok(values)
    }

    fn charge<T>(&mut self, count: usize) -> Result<(), GltfImportError> {
        let bytes = count
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(GltfImportError::Capacity)?;
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or(GltfImportError::Capacity)?;
        Ok(())
    }
}

impl Document {
    fn parse(root: &Value) -> Result<Self, GltfImportError> {
        let meshes = root
            .get("meshes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(parse_mesh)
            .collect::<Result<Vec<_>, _>>()?;
        if meshes.is_empty() {
            return Err(GltfImportError::Json("no meshes".into()));
        }
        let accessors = root
            .get("accessors")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(parse_accessor)
            .collect::<Result<Vec<_>, _>>()?;
        let buffer_views = root
            .get("bufferViews")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(parse_buffer_view)
            .collect::<Result<Vec<_>, _>>()?;
        let buffers = root
            .get("buffers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(parse_buffer)
            .collect::<Result<Vec<_>, _>>()?;
        if buffers.is_empty() {
            return Err(GltfImportError::Json("no buffers".into()));
        }
        for buffer in &buffers {
            if buffer.uri.as_ref().is_some_and(|uri| !uri.is_empty()) {
                return Err(GltfImportError::Unsupported("external buffer URI"));
            }
        }
        let tables = MaterialTables::parse(root)?;
        Ok(Self {
            meshes,
            accessors,
            buffer_views,
            buffers,
            tables,
        })
    }

    fn import_all(
        &self,
        bin: Option<&[u8]>,
        resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<Vec<ImportedStaticMesh>, GltfImportError> {
        let bin = match (bin, self.buffers.first()) {
            (Some(bytes), Some(desc)) => {
                if bytes.len() < desc.byte_length {
                    return Err(GltfImportError::Truncated);
                }
                &bytes[..desc.byte_length]
            }
            (None, Some(desc)) if desc.byte_length == 0 => &[][..],
            (None, _) => return Err(GltfImportError::Unsupported("missing BIN chunk")),
            _ => return Err(GltfImportError::Json("buffer[0] missing".into())),
        };
        if self.buffers.len() != 1 {
            return Err(GltfImportError::Unsupported(
                "only a single GLB BIN buffer is accepted",
            ));
        }

        let primitive_count = self.meshes.iter().try_fold(0usize, |total, mesh| {
            total
                .checked_add(mesh.primitives.len())
                .ok_or(GltfImportError::Capacity)
        })?;
        if primitive_count == 0 || primitive_count > MAX_PRIMITIVES {
            return Err(GltfImportError::Capacity);
        }
        let views = |index: usize| self.image_view(bin, index);
        let materials = self.tables.resolve(ImageSource {
            views: &views,
            resolve,
        })?;
        let default_material = Arc::new(GltfMaterial::default());
        let mut budget = DecodeBudget::new();
        let mut out = budget.reserve_vec(primitive_count)?;
        for (mesh_index, mesh) in self.meshes.iter().enumerate() {
            for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                let material = match primitive.material {
                    None => Arc::clone(&default_material),
                    Some(index) => Arc::clone(materials.get(index).ok_or_else(|| {
                        GltfImportError::Accessor("material index out of bounds".into())
                    })?),
                };
                out.push(self.import_primitive(
                    bin,
                    (mesh_index, primitive_index),
                    mesh,
                    primitive,
                    material,
                    &mut budget,
                )?);
            }
        }
        Ok(out)
    }

    /// Bytes of a buffer view that holds an encoded image (tightly packed, buffer 0).
    fn image_view<'a>(&self, bin: &'a [u8], index: usize) -> Result<&'a [u8], GltfImportError> {
        let view = self
            .buffer_views
            .get(index)
            .ok_or_else(|| GltfImportError::Accessor("image bufferView missing".into()))?;
        if view.buffer != 0 || view.byte_stride.is_some() {
            return Err(GltfImportError::Unsupported("image bufferView layout"));
        }
        let end = view
            .byte_offset
            .checked_add(view.byte_length)
            .ok_or(GltfImportError::Truncated)?;
        bin.get(view.byte_offset..end)
            .ok_or(GltfImportError::Truncated)
    }

    fn import_primitive(
        &self,
        bin: &[u8],
        (mesh_index, primitive_index): (usize, usize),
        mesh: &MeshNode,
        primitive: &Primitive,
        material: Arc<GltfMaterial>,
        budget: &mut DecodeBudget,
    ) -> Result<ImportedStaticMesh, GltfImportError> {
        if primitive.mode != MODE_TRIANGLES {
            return Err(GltfImportError::Unsupported("non-TRIANGLES primitive mode"));
        }
        if primitive.attributes.joints_0.is_some() || primitive.attributes.weights_0.is_some() {
            return Err(GltfImportError::Unsupported("skinned primitive attributes"));
        }
        let position_index = primitive
            .attributes
            .position
            .ok_or(GltfImportError::MissingAttribute("POSITION"))?;
        let positions = self.read_vec3_f32(bin, position_index, "POSITION", None, budget)?;
        let vertex_count = positions.len();

        let normals = match primitive.attributes.normal {
            Some(index) => {
                Some(self.read_vec3_f32(bin, index, "NORMAL", Some(vertex_count), budget)?)
            }
            None => None,
        };

        let uv0 = match primitive.attributes.texcoord_0 {
            Some(index) => {
                Some(self.read_vec2_f32(bin, index, "TEXCOORD_0", vertex_count, budget)?)
            }
            None => None,
        };

        let uv1 = match primitive.attributes.texcoord_1 {
            Some(index) => {
                Some(self.read_vec2_f32(bin, index, "TEXCOORD_1", vertex_count, budget)?)
            }
            None => None,
        };
        let material_index = primitive.material;
        let mask = material_index.map_or(0, |i| self.tables.texcoord_mask(i));
        if (mask & 1 != 0 && uv0.is_none()) || (mask & 2 != 0 && uv1.is_none()) {
            return Err(GltfImportError::MissingAttribute(
                "TEXCOORD_n sampled by the material",
            ));
        }
        let mut tangents = match primitive.attributes.tangent {
            Some(index) => {
                let mut tangents =
                    self.read_vec4_f32(bin, index, "TANGENT", vertex_count, budget)?;
                validate_tangents(&mut tangents)?;
                Some(tangents)
            }
            None => None,
        };
        // Alpha only drives coverage through the material's alpha mode; vertex colours are RGB.
        let base_color = material.base_color_factor;

        let colors = match primitive.attributes.color_0 {
            Some(index) => {
                let mut colors = self.read_colors_rgb(bin, index, vertex_count, budget)?;
                // glTF 2.0 §3.9.2: COLOR_0 is an additional linear multiplier.
                for color in &mut colors {
                    for (channel, factor) in color.iter_mut().zip(base_color) {
                        *channel *= factor;
                    }
                }
                colors
            }
            None => {
                let mut colors = budget.reserve_vec(vertex_count)?;
                colors.resize(vertex_count, [base_color[0], base_color[1], base_color[2]]);
                colors
            }
        };

        let indices = match primitive.indices {
            Some(index) => self.read_indices(bin, index, budget)?,
            None => {
                if !vertex_count.is_multiple_of(3) {
                    return Err(GltfImportError::Accessor(
                        "non-indexed vertex count is not a multiple of 3".into(),
                    ));
                }
                let mut indices = budget.reserve_vec(vertex_count)?;
                for index in 0..vertex_count {
                    indices.push(u32::try_from(index).map_err(|_| GltfImportError::Capacity)?);
                }
                indices
            }
        };

        let mut vertices = budget.reserve_vec(vertex_count)?;
        for (position, color) in positions.into_iter().zip(colors) {
            vertices.push(MeshVertex { position, color });
        }
        let mesh_data = match normals {
            Some(normals) => {
                // MeshData normalizes explicit normals into a new Vec.
                budget.charge::<[f32; 3]>(vertex_count)?;
                MeshData::new_with_normals(vertices, normals, indices)?
            }
            None => {
                // MeshData derives an f64 accumulator and the final f32 normals.
                budget.charge::<[f64; 3]>(vertex_count)?;
                budget.charge::<[f32; 3]>(vertex_count)?;
                MeshData::new(vertices, indices)?
            }
        };
        if tangents.is_none() {
            if let Some(set) = material_index.and_then(|i| self.tables.normal_texcoord(i)) {
                let uv = if set == 1 { uv1.as_ref() } else { uv0.as_ref() };
                if let Some(uv) = uv {
                    budget.charge::<[f32; 4]>(vertex_count)?;
                    // Generation accumulates two vectors per vertex before writing the result.
                    budget.charge::<[f32; 6]>(vertex_count)?;
                    let positions: Vec<[f32; 3]> =
                        mesh_data.vertices().iter().map(|v| v.position).collect();
                    tangents = Some(generate_tangents(
                        &positions,
                        mesh_data.normals(),
                        uv,
                        mesh_data.indices(),
                    )?);
                }
            }
        }
        let geometry = match uv0 {
            Some(uv0) => ImportedGeometry::Textured(TexturedGeometry::with_channels(
                mesh_data, uv0, uv1, tangents,
            )?),
            None => ImportedGeometry::Untextured(mesh_data),
        };
        Ok(ImportedStaticMesh {
            mesh_index,
            primitive_index,
            name: mesh.name.clone(),
            geometry,
            material,
        })
    }

    fn accessor(&self, index: usize, label: &str) -> Result<&Accessor, GltfImportError> {
        self.accessors.get(index).ok_or_else(|| {
            GltfImportError::Accessor(format!("{label} accessor {index} is missing"))
        })
    }

    fn view_slice<'a>(
        &self,
        bin: &'a [u8],
        accessor: &Accessor,
        label: &str,
        element_width: usize,
    ) -> Result<(&'a [u8], usize), GltfImportError> {
        let view_index = accessor
            .buffer_view
            .ok_or(GltfImportError::Unsupported("accessor without bufferView"))?;
        let view = self.buffer_views.get(view_index).ok_or_else(|| {
            GltfImportError::Accessor(format!("{label} bufferView {view_index} missing"))
        })?;
        if view.buffer != 0 {
            return Err(GltfImportError::Unsupported("non-zero buffer index"));
        }
        let start =
            view.byte_offset
                .checked_add(accessor.byte_offset)
                .ok_or(GltfImportError::Accessor(format!(
                    "{label} offset overflow"
                )))?;
        let end = view
            .byte_offset
            .checked_add(view.byte_length)
            .ok_or(GltfImportError::Accessor(format!("{label} view overflow")))?;
        if end > bin.len() || start > end {
            return Err(GltfImportError::Truncated);
        }
        let stride = view
            .byte_stride
            .unwrap_or_else(|| accessor.element_stride().unwrap_or(0));
        if stride < element_width {
            return Err(GltfImportError::Accessor(format!(
                "{label} has invalid stride"
            )));
        }
        let slice = &bin[start..end];
        let required = if accessor.count == 0 {
            0
        } else {
            accessor
                .count
                .checked_sub(1)
                .and_then(|count| count.checked_mul(stride))
                .and_then(|offset| offset.checked_add(element_width))
                .ok_or_else(|| GltfImportError::Accessor(format!("{label} span overflow")))?
        };
        if required > slice.len() {
            return Err(GltfImportError::Truncated);
        }
        Ok((slice, stride))
    }

    fn bounded_count(
        accessor: &Accessor,
        label: &str,
        limit: usize,
        expected: Option<usize>,
    ) -> Result<usize, GltfImportError> {
        if accessor.count == 0 || accessor.count > limit {
            return Err(GltfImportError::Capacity);
        }
        if expected.is_some_and(|count| count != accessor.count) {
            return Err(GltfImportError::Accessor(format!(
                "{label} count does not match POSITION"
            )));
        }
        Ok(accessor.count)
    }

    fn read_vec3_f32(
        &self,
        bin: &[u8],
        index: usize,
        label: &'static str,
        expected: Option<usize>,
        budget: &mut DecodeBudget,
    ) -> Result<Vec<[f32; 3]>, GltfImportError> {
        let accessor = self.accessor(index, label)?;
        if accessor.component_type != COMPONENT_FLOAT || accessor.type_name != "VEC3" {
            return Err(GltfImportError::Accessor(format!(
                "{label} must be FLOAT VEC3"
            )));
        }
        if accessor.normalized {
            return Err(GltfImportError::Accessor(format!(
                "{label} must not be normalized"
            )));
        }
        let count = Self::bounded_count(accessor, label, MAX_MESH_VERTICES, expected)?;
        let (slice, stride) = self.view_slice(bin, accessor, label, 12)?;
        let mut out = budget.reserve_vec(count)?;
        for i in 0..count {
            let offset = i
                .checked_mul(stride)
                .ok_or(GltfImportError::Accessor(format!(
                    "{label} stride overflow"
                )))?;
            let end = offset
                .checked_add(12)
                .ok_or(GltfImportError::Accessor(format!(
                    "{label} element overflow"
                )))?;
            if end > slice.len() {
                return Err(GltfImportError::Truncated);
            }
            out.push([
                read_f32(slice, offset)?,
                read_f32(slice, offset + 4)?,
                read_f32(slice, offset + 8)?,
            ]);
        }
        Ok(out)
    }

    fn read_vec2_f32(
        &self,
        bin: &[u8],
        index: usize,
        label: &'static str,
        expected: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Vec<[f32; 2]>, GltfImportError> {
        let accessor = self.accessor(index, label)?;
        if accessor.component_type != COMPONENT_FLOAT || accessor.type_name != "VEC2" {
            return Err(GltfImportError::Accessor(format!(
                "{label} must be FLOAT VEC2"
            )));
        }
        let count = Self::bounded_count(accessor, label, MAX_MESH_VERTICES, Some(expected))?;
        let (slice, stride) = self.view_slice(bin, accessor, label, 8)?;
        let mut out = budget.reserve_vec(count)?;
        for i in 0..count {
            let offset = i
                .checked_mul(stride)
                .ok_or(GltfImportError::Accessor(format!(
                    "{label} stride overflow"
                )))?;
            let end = offset
                .checked_add(8)
                .ok_or(GltfImportError::Accessor(format!(
                    "{label} element overflow"
                )))?;
            if end > slice.len() {
                return Err(GltfImportError::Truncated);
            }
            out.push([read_f32(slice, offset)?, read_f32(slice, offset + 4)?]);
        }
        Ok(out)
    }

    fn read_vec4_f32(
        &self,
        bin: &[u8],
        index: usize,
        label: &'static str,
        expected: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Vec<[f32; 4]>, GltfImportError> {
        let accessor = self.accessor(index, label)?;
        if accessor.component_type != COMPONENT_FLOAT
            || accessor.type_name != "VEC4"
            || accessor.normalized
        {
            return Err(GltfImportError::Accessor(format!(
                "{label} must be FLOAT VEC4"
            )));
        }
        let count = Self::bounded_count(accessor, label, MAX_MESH_VERTICES, Some(expected))?;
        let (slice, stride) = self.view_slice(bin, accessor, label, 16)?;
        let mut out = budget.reserve_vec(count)?;
        for i in 0..count {
            let offset = i
                .checked_mul(stride)
                .ok_or_else(|| GltfImportError::Accessor(format!("{label} stride overflow")))?;
            out.push([
                read_f32(slice, offset)?,
                read_f32(slice, offset + 4)?,
                read_f32(slice, offset + 8)?,
                read_f32(slice, offset + 12)?,
            ]);
        }
        Ok(out)
    }

    fn read_colors_rgb(
        &self,
        bin: &[u8],
        index: usize,
        expected: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Vec<[f32; 3]>, GltfImportError> {
        let accessor = self.accessor(index, "COLOR_0")?;
        let count = Self::bounded_count(accessor, "COLOR_0", MAX_MESH_VERTICES, Some(expected))?;
        let components = match accessor.type_name.as_str() {
            "VEC3" => 3usize,
            "VEC4" => 4usize,
            _ => {
                return Err(GltfImportError::Accessor(
                    "COLOR_0 must be VEC3 or VEC4".into(),
                ));
            }
        };
        let element_width = match accessor.component_type {
            COMPONENT_FLOAT => components.checked_mul(4),
            COMPONENT_UNSIGNED_BYTE if accessor.normalized => Some(components),
            COMPONENT_UNSIGNED_SHORT if accessor.normalized => components.checked_mul(2),
            _ => return Err(GltfImportError::Unsupported("COLOR_0 component type")),
        }
        .ok_or(GltfImportError::Capacity)?;
        let (slice, stride) = self.view_slice(bin, accessor, "COLOR_0", element_width)?;
        let mut out = budget.reserve_vec(count)?;
        for i in 0..count {
            let offset = i
                .checked_mul(stride)
                .ok_or_else(|| GltfImportError::Accessor("COLOR_0 stride overflow".into()))?;
            let rgb = match accessor.component_type {
                COMPONENT_FLOAT => [
                    read_f32(slice, offset)?,
                    read_f32(slice, offset + 4)?,
                    read_f32(slice, offset + 8)?,
                ],
                COMPONENT_UNSIGNED_BYTE if accessor.normalized => [
                    slice[offset] as f32 / 255.0,
                    slice[offset + 1] as f32 / 255.0,
                    slice[offset + 2] as f32 / 255.0,
                ],
                COMPONENT_UNSIGNED_SHORT if accessor.normalized => [
                    read_u16(slice, offset)? as f32 / 65535.0,
                    read_u16(slice, offset + 2)? as f32 / 65535.0,
                    read_u16(slice, offset + 4)? as f32 / 65535.0,
                ],
                _ => return Err(GltfImportError::Unsupported("COLOR_0 component type")),
            };
            if !rgb.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)) {
                return Err(GltfImportError::Accessor(
                    "COLOR_0 values must be finite in [0, 1]".into(),
                ));
            }
            out.push(rgb);
        }
        Ok(out)
    }

    fn read_indices(
        &self,
        bin: &[u8],
        index: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Vec<u32>, GltfImportError> {
        let accessor = self.accessor(index, "indices")?;
        if accessor.type_name != "SCALAR" {
            return Err(GltfImportError::Accessor("indices must be SCALAR".into()));
        }
        if accessor.normalized {
            return Err(GltfImportError::Accessor(
                "indices must not be normalized".into(),
            ));
        }
        let count = Self::bounded_count(accessor, "indices", MAX_MESH_INDICES, None)?;
        if !count.is_multiple_of(3) {
            return Err(GltfImportError::Capacity);
        }
        let element_width = match accessor.component_type {
            COMPONENT_UNSIGNED_BYTE => 1,
            COMPONENT_UNSIGNED_SHORT => 2,
            COMPONENT_UNSIGNED_INT => 4,
            _ => return Err(GltfImportError::Unsupported("index component type")),
        };
        let (slice, stride) = self.view_slice(bin, accessor, "indices", element_width)?;
        let mut out = budget.reserve_vec(count)?;
        for i in 0..count {
            let offset = i
                .checked_mul(stride)
                .ok_or_else(|| GltfImportError::Accessor("indices stride overflow".into()))?;
            let value = match accessor.component_type {
                COMPONENT_UNSIGNED_BYTE => {
                    if offset >= slice.len() {
                        return Err(GltfImportError::Truncated);
                    }
                    u32::from(slice[offset])
                }
                COMPONENT_UNSIGNED_SHORT => {
                    if offset + 2 > slice.len() {
                        return Err(GltfImportError::Truncated);
                    }
                    u32::from(read_u16(slice, offset)?)
                }
                COMPONENT_UNSIGNED_INT => {
                    if offset + 4 > slice.len() {
                        return Err(GltfImportError::Truncated);
                    }
                    read_u32(slice, offset)?
                }
                _ => return Err(GltfImportError::Unsupported("index component type")),
            };
            out.push(value);
        }
        Ok(out)
    }
}

impl Accessor {
    fn element_stride(&self) -> Option<usize> {
        let components = match self.type_name.as_str() {
            "SCALAR" => 1usize,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return None,
        };
        let size = match self.component_type {
            COMPONENT_BYTE | COMPONENT_UNSIGNED_BYTE => 1usize,
            COMPONENT_SHORT | COMPONENT_UNSIGNED_SHORT => 2,
            COMPONENT_UNSIGNED_INT | COMPONENT_FLOAT => 4,
            _ => return None,
        };
        Some(components * size)
    }
}

fn parse_mesh(value: Value) -> Result<MeshNode, GltfImportError> {
    let object = value
        .as_object()
        .ok_or_else(|| GltfImportError::Json("mesh must be an object".into()))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let primitives = object
        .get("primitives")
        .and_then(Value::as_array)
        .ok_or_else(|| GltfImportError::Json("mesh.primitives missing".into()))?
        .iter()
        .cloned()
        .map(parse_primitive)
        .collect::<Result<Vec<_>, _>>()?;
    if primitives.is_empty() {
        return Err(GltfImportError::Json("mesh has no primitives".into()));
    }
    if object.get("weights").is_some() {
        return Err(GltfImportError::Unsupported("morph target weights"));
    }
    Ok(MeshNode { name, primitives })
}

fn parse_primitive(value: Value) -> Result<Primitive, GltfImportError> {
    let object = value
        .as_object()
        .ok_or_else(|| GltfImportError::Json("primitive must be an object".into()))?;
    if object.get("targets").is_some() {
        return Err(GltfImportError::Unsupported("morph targets"));
    }
    let attributes_value = object
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or_else(|| GltfImportError::Json("primitive.attributes missing".into()))?;
    let mut attributes = Attributes::default();
    for (key, value) in attributes_value {
        match key.as_str() {
            "POSITION" => {
                attributes.position = Some(json_usize(value, "POSITION attribute index")?)
            }
            "NORMAL" => attributes.normal = Some(json_usize(value, "NORMAL attribute index")?),
            "TEXCOORD_0" => {
                attributes.texcoord_0 = Some(json_usize(value, "TEXCOORD_0 attribute index")?)
            }
            "COLOR_0" => attributes.color_0 = Some(json_usize(value, "COLOR_0 attribute index")?),
            "JOINTS_0" => {
                attributes.joints_0 = Some(json_usize(value, "JOINTS_0 attribute index")?)
            }
            "WEIGHTS_0" => {
                attributes.weights_0 = Some(json_usize(value, "WEIGHTS_0 attribute index")?)
            }
            "TEXCOORD_1" => {
                attributes.texcoord_1 = Some(json_usize(value, "TEXCOORD_1 attribute index")?)
            }
            "TANGENT" => attributes.tangent = Some(json_usize(value, "TANGENT attribute index")?),
            _ => {
                return Err(GltfImportError::Unsupported("unknown primitive attribute"));
            }
        }
    }
    let indices = object
        .get("indices")
        .map(|value| json_usize(value, "indices"))
        .transpose()?;
    let material = object
        .get("material")
        .map(|value| json_usize(value, "material"))
        .transpose()?;
    let mode = object
        .get("mode")
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| GltfImportError::Json("mode must be u64".into()))
                .and_then(|v| {
                    u32::try_from(v).map_err(|_| GltfImportError::Json("mode exceeds u32".into()))
                })
        })
        .transpose()?
        .unwrap_or(MODE_TRIANGLES);
    Ok(Primitive {
        attributes,
        indices,
        material,
        mode,
    })
}

fn parse_accessor(value: Value) -> Result<Accessor, GltfImportError> {
    let object = value
        .as_object()
        .ok_or_else(|| GltfImportError::Json("accessor must be an object".into()))?;
    if object.get("sparse").is_some() {
        return Err(GltfImportError::Unsupported("sparse accessors"));
    }
    Ok(Accessor {
        buffer_view: object
            .get("bufferView")
            .map(|value| json_usize(value, "bufferView"))
            .transpose()?,
        byte_offset: object
            .get("byteOffset")
            .map(|value| json_usize(value, "byteOffset"))
            .transpose()?
            .unwrap_or(0),
        component_type: object
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| GltfImportError::Json("componentType missing".into()))?
            .try_into()
            .map_err(|_| GltfImportError::Json("componentType exceeds u32".into()))?,
        count: json_usize(
            object
                .get("count")
                .ok_or_else(|| GltfImportError::Json("count missing".into()))?,
            "count",
        )?,
        type_name: object
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| GltfImportError::Json("type missing".into()))?
            .to_owned(),
        normalized: object
            .get("normalized")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn parse_buffer_view(value: Value) -> Result<BufferView, GltfImportError> {
    let object = value
        .as_object()
        .ok_or_else(|| GltfImportError::Json("bufferView must be an object".into()))?;
    Ok(BufferView {
        buffer: object
            .get("buffer")
            .map(|value| json_usize(value, "bufferView.buffer"))
            .transpose()?
            .ok_or_else(|| GltfImportError::Json("bufferView.buffer missing".into()))?,
        byte_offset: object
            .get("byteOffset")
            .map(|value| json_usize(value, "bufferView.byteOffset"))
            .transpose()?
            .unwrap_or(0),
        byte_length: object
            .get("byteLength")
            .map(|value| json_usize(value, "bufferView.byteLength"))
            .transpose()?
            .ok_or_else(|| GltfImportError::Json("byteLength missing".into()))?,
        byte_stride: object
            .get("byteStride")
            .map(|value| json_usize(value, "bufferView.byteStride"))
            .transpose()?,
    })
}

fn parse_buffer(value: Value) -> Result<BufferDesc, GltfImportError> {
    let object = value
        .as_object()
        .ok_or_else(|| GltfImportError::Json("buffer must be an object".into()))?;
    Ok(BufferDesc {
        byte_length: object
            .get("byteLength")
            .map(|value| json_usize(value, "buffer.byteLength"))
            .transpose()?
            .ok_or_else(|| GltfImportError::Json("buffer.byteLength missing".into()))?,
        uri: object.get("uri").and_then(Value::as_str).map(str::to_owned),
    })
}

fn json_usize(value: &Value, label: &str) -> Result<usize, GltfImportError> {
    let value = value
        .as_u64()
        .ok_or_else(|| GltfImportError::Json(format!("{label} must be u64")))?;
    usize::try_from(value)
        .map_err(|_| GltfImportError::Json(format!("{label} exceeds platform usize")))
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, GltfImportError> {
    let array: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(GltfImportError::Truncated)?
        .try_into()
        .map_err(|_| GltfImportError::Truncated)?;
    Ok(u16::from_le_bytes(array))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, GltfImportError> {
    let array: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(GltfImportError::Truncated)?
        .try_into()
        .map_err(|_| GltfImportError::Truncated)?;
    Ok(u32::from_le_bytes(array))
}

fn read_f32(bytes: &[u8], offset: usize) -> Result<f32, GltfImportError> {
    let array: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(GltfImportError::Truncated)?
        .try_into()
        .map_err(|_| GltfImportError::Truncated)?;
    Ok(f32::from_le_bytes(array))
}

#[cfg(test)]
mod tests {
    use super::{
        DecodeBudget, GltfImportError, ImportedGeometry, Value, embedded, import_static_glb,
        import_static_gltf, parse_primitive, split_glb,
    };
    use std::io::Write;

    fn pad4(len: usize) -> usize {
        (4 - (len % 4)) % 4
    }

    fn build_glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = json.as_bytes().to_vec();
        json_bytes.extend(std::iter::repeat_n(b' ', pad4(json_bytes.len())));
        let mut bin_bytes = bin.to_vec();
        bin_bytes.extend(std::iter::repeat_n(0u8, pad4(bin_bytes.len())));
        let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bin_bytes);
        out
    }

    fn triangle_glb() -> Vec<u8> {
        // positions (3*vec3) + indices (3*u16)
        let mut bin = Vec::new();
        for position in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for component in position {
                bin.extend_from_slice(&component.to_le_bytes());
            }
        }
        for index in [0u16, 1, 2] {
            bin.extend_from_slice(&index.to_le_bytes());
        }
        let json = r#"{
          "asset":{"version":"2.0"},
          "meshes":[{"name":"tri","primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
          "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","max":[1,1,0],"min":[0,0,0]},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
          ],
          "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":6}
          ],
          "buffers":[{"byteLength":42}],
          "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,0.6,1.0]}}]
        }"#;
        build_glb(json, &bin)
    }

    #[test]
    fn json_sibling_matches_glb_and_rejects_non_local_uris() {
        let (json, bin) = split_glb(&triangle_glb()).unwrap();
        let mut root: Value = serde_json::from_slice(&json).unwrap();
        for uri in [
            "../other.bin",
            "a/b.bin",
            "https://example.org/a.bin",
            "C:disk.bin",
            "a%2fb.bin",
            "file.txt",
        ] {
            root["buffers"][0]["uri"] = Value::from(uri);
            assert!(
                import_static_gltf(root.to_string().as_bytes(), |_| panic!(
                    "unexpected resolution"
                ))
                .is_err()
            );
        }
        root["buffers"][0]["uri"] = Value::from("tri.bin");
        let bytes = root.to_string();
        let gltf = import_static_gltf(bytes.as_bytes(), |name| {
            assert_eq!(name, "tri.bin");
            Some(bin.as_ref().unwrap()[..42].to_vec())
        })
        .unwrap();
        let glb = import_static_glb(&triangle_glb()).unwrap();
        assert_eq!(
            gltf[0].geometry.mesh().vertices(),
            glb[0].geometry.mesh().vertices()
        );
        assert!(import_static_gltf(bytes.as_bytes(), |_| Some(vec![0; 41])).is_err());
    }
    #[test]
    fn embedded_requires_canonical_length_and_padding() {
        assert_eq!(embedded("TQ==", 1).unwrap(), b"M");
        assert_eq!(embedded("TWE=", 2).unwrap(), b"Ma");
        assert_eq!(embedded("TWFu", 3).unwrap(), b"Man");
        for bad in ["TQ", "TR==", "TQ=+", "$Q==", "TWFu"] {
            assert!(embedded(bad, 1).is_err());
        }
    }
    #[test]
    fn imports_indexed_triangle_with_base_color() {
        let imported = import_static_glb(&triangle_glb()).unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name.as_deref(), Some("tri"));
        let mesh = imported[0].geometry.mesh();
        assert_eq!(mesh.indices(), &[0, 1, 2]);
        assert_eq!(mesh.vertices()[0].color, [0.2, 0.4, 0.6]);
        assert!(mesh.normals()[0][2] > 0.99);
        assert!(matches!(
            imported[0].geometry,
            ImportedGeometry::Untextured(_)
        ));
    }

    #[test]
    fn vertex_tint_multiplies_material_and_bad_references_fail() {
        let mut bin = Vec::new();
        for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        for _ in 0..9 {
            bin.extend_from_slice(&0.5_f32.to_le_bytes());
        }
        let json = r#"{
          "asset":{"version":"2.0"},
          "meshes":[{"primitives":[{"attributes":{"POSITION":0,"COLOR_0":1},"material":0}]}],
          "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}
          ],
          "bufferViews":[
            {"buffer":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":36}
          ],
          "buffers":[{"byteLength":72}],
          "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.5,0.25,1.0,1.0]}}]
        }"#;
        let imported = import_static_glb(&build_glb(json, &bin)).unwrap();
        for vertex in imported[0].geometry.mesh().vertices() {
            assert_eq!(vertex.color, [0.25, 0.125, 0.5]);
        }
        let bad = json.replace(r#""material":0"#, r#""material":1"#);
        assert!(import_static_glb(&build_glb(&bad, &bin)).is_err());
    }

    #[test]
    fn imports_uv0_as_textured_geometry() {
        let mut bin = Vec::new();
        for position in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for component in position {
                bin.extend_from_slice(&component.to_le_bytes());
            }
        }
        for uv in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0]] {
            for component in uv {
                bin.extend_from_slice(&component.to_le_bytes());
            }
        }
        for index in [0u16, 1, 2] {
            bin.extend_from_slice(&index.to_le_bytes());
        }
        let json = r#"{
          "asset":{"version":"2.0"},
          "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2}]}],
          "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"},
            {"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}
          ],
          "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":24},
            {"buffer":0,"byteOffset":60,"byteLength":6}
          ],
          "buffers":[{"byteLength":66}]
        }"#;
        let imported = import_static_glb(&build_glb(json, &bin)).unwrap();
        match &imported[0].geometry {
            ImportedGeometry::Textured(textured) => {
                assert_eq!(textured.uv0()[1], [1.0, 0.0]);
            }
            ImportedGeometry::Untextured(_) => panic!("expected textured"),
        }
    }

    #[test]
    fn rejects_skins_and_bad_magic() {
        let json = r#"{
          "asset":{"version":"2.0"},
          "skins":[{"joints":[0]}],
          "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
          "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
          "bufferViews":[{"buffer":0,"byteLength":36}],
          "buffers":[{"byteLength":36}]
        }"#;
        let mut bin = Vec::new();
        let _ = writeln!(&mut bin);
        bin.clear();
        for _ in 0..9 {
            bin.extend_from_slice(&0f32.to_le_bytes());
        }
        assert_eq!(
            import_static_glb(&build_glb(json, &bin)).unwrap_err(),
            GltfImportError::Unsupported("skins")
        );
        assert_eq!(
            import_static_glb(b"nota glb file!!!!").unwrap_err(),
            GltfImportError::InvalidMagic
        );
    }

    #[test]
    fn rejects_required_extensions_and_external_uri() {
        let json = r#"{
          "asset":{"version":"2.0"},
          "extensionsRequired":["KHR_draco_mesh_compression"],
          "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
          "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
          "bufferViews":[{"buffer":0,"byteLength":36}],
          "buffers":[{"byteLength":36}]
        }"#;
        let bin = vec![0u8; 36];
        assert!(matches!(
            import_static_glb(&build_glb(json, &bin)).unwrap_err(),
            GltfImportError::Unsupported("extensionsRequired is non-empty")
        ));

        let json = r#"{
          "asset":{"version":"2.0"},
          "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
          "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
          ],
          "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":6}
          ],
          "buffers":[{"byteLength":42,"uri":"data.bin"}]
        }"#;
        assert!(matches!(
            import_static_glb(&build_glb(json, &bin)).unwrap_err(),
            GltfImportError::Unsupported("external buffer URI")
        ));
    }

    #[test]
    fn rejects_maximum_position_count_before_allocation() {
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
              "accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3"}}],
              "bufferViews":[{{"buffer":0,"byteLength":1}}],
              "buffers":[{{"byteLength":1}}]
            }}"#,
            u64::MAX
        );
        let result = std::panic::catch_unwind(|| import_static_glb(&build_glb(&json, &[0])));
        assert!(matches!(
            result.expect("hostile count must return an error, not panic"),
            Err(GltfImportError::Capacity | GltfImportError::Json(_))
        ));
    }

    #[test]
    fn rejects_impossible_position_span_before_reserving() {
        let json = r#"{
          "asset":{"version":"2.0"},
          "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
          "accessors":[{"bufferView":0,"componentType":5126,"count":1000000,"type":"VEC3"}],
          "bufferViews":[{"buffer":0,"byteLength":1}],
          "buffers":[{"byteLength":1}]
        }"#;
        assert_eq!(
            import_static_glb(&build_glb(json, &[0])).unwrap_err(),
            GltfImportError::Truncated
        );
    }

    #[test]
    fn rejects_maximum_index_count_before_allocation() {
        let mut bin = vec![0u8; 36];
        bin.push(0);
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                {{"bufferView":1,"componentType":5121,"count":{},"type":"SCALAR"}}
              ],
              "bufferViews":[
                {{"buffer":0,"byteLength":36}},
                {{"buffer":0,"byteOffset":36,"byteLength":1}}
              ],
              "buffers":[{{"byteLength":37}}]
            }}"#,
            u64::MAX
        );
        let result = std::panic::catch_unwind(|| import_static_glb(&build_glb(&json, &bin)));
        assert!(matches!(
            result.expect("hostile index count must return an error, not panic"),
            Err(GltfImportError::Capacity | GltfImportError::Json(_))
        ));
    }

    #[test]
    fn rejects_accessor_span_overflow_before_allocation() {
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
              "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
              "bufferViews":[{{"buffer":0,"byteLength":12,"byteStride":{}}}],
              "buffers":[{{"byteLength":12}}]
            }}"#,
            u64::MAX
        );
        let result = import_static_glb(&build_glb(&json, &[0; 12]));
        assert!(matches!(
            result,
            Err(GltfImportError::Accessor(_) | GltfImportError::Json(_))
        ));
    }

    #[test]
    fn cumulative_decode_budget_rejects_before_reserve() {
        let mut budget = DecodeBudget { remaining: 4 };
        assert!(matches!(
            budget.reserve_vec::<u64>(1),
            Err(GltfImportError::Capacity)
        ));
        assert_eq!(budget.remaining, 4);
    }

    #[test]
    fn rejects_unknown_attribute_before_converting_its_value() {
        let value = serde_json::json!({
            "attributes": {"attacker-controlled-attribute": []}
        });
        assert_eq!(
            parse_primitive(value).unwrap_err(),
            GltfImportError::Unsupported("unknown primitive attribute")
        );
    }
}
