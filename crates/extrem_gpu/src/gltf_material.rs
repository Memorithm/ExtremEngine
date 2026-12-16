//! glTF material, texture, sampler and image tables resolved into `GltfMaterial` values.
//!
//! Images are decoded once per colour space and shared between materials. Every reference is
//! bounds-checked and the decoded pixel total is capped per import, so a hostile document
//! cannot amplify a small file into an unbounded allocation.
use crate::gltf_static::GltfImportError;
use crate::{
    AlphaMode, Clearcoat, FilterMode, GltfMaterial, MaterialTexture, SamplerDesc, Sheen,
    TextureColorSpace, TextureData, TextureRole, TextureTransform, Transmission, WrapMode,
    decode_image,
};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Distinct images accepted in one document.
pub const MAX_IMAGES: usize = 64;
/// Decoded RGBA8 bytes accepted across every image of one document.
pub const MAX_DECODED_IMAGE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug)]
struct ImageDesc {
    buffer_view: Option<usize>,
    uri: Option<String>,
}

#[derive(Debug)]
struct TextureDesc {
    source: usize,
    sampler: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
enum Slot {
    BaseColor,
    MetallicRoughness,
    Normal,
    Occlusion,
    Emissive,
    Clearcoat,
    ClearcoatRoughness,
    ClearcoatNormal,
    SheenColor,
    SheenRoughness,
    Transmission,
}

impl Slot {
    fn role(self) -> TextureRole {
        match self {
            Self::BaseColor | Self::Emissive | Self::SheenColor => TextureRole::Color,
            Self::Normal | Self::ClearcoatNormal => TextureRole::Normal,
            _ => TextureRole::Data,
        }
    }
}

#[derive(Debug)]
struct TexRef {
    slot: Slot,
    texture: usize,
    texcoord: u32,
    transform: TextureTransform,
}

#[derive(Debug)]
struct PendingMaterial {
    material: GltfMaterial,
    refs: Vec<TexRef>,
}

/// Parsed material tables, before any image is decoded.
#[derive(Debug, Default)]
pub(crate) struct MaterialTables {
    images: Vec<ImageDesc>,
    textures: Vec<TextureDesc>,
    samplers: Vec<SamplerDesc>,
    materials: Vec<PendingMaterial>,
}

/// Where image bytes come from: the binary buffer for buffer views, the caller for file names.
pub(crate) struct ImageSource<'a> {
    pub views: &'a dyn Fn(usize) -> Result<&'a [u8], GltfImportError>,
    pub resolve: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
}

fn json(message: &str) -> GltfImportError {
    GltfImportError::Json(message.into())
}

fn array<'a>(root: &'a Value, key: &str) -> Result<&'a [Value], GltfImportError> {
    match root.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(json("top-level table must be an array")),
    }
}

fn index(value: &Value, label: &str) -> Result<usize, GltfImportError> {
    value
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| GltfImportError::Json(format!("{label} must be an index")))
}

fn number(object: &Map<String, Value>, key: &str, default: f32) -> Result<f32, GltfImportError> {
    match object.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| GltfImportError::Json(format!("{key} must be a finite number"))),
    }
}

fn vector<const N: usize>(
    object: &Map<String, Value>,
    key: &str,
    default: [f32; N],
) -> Result<[f32; N], GltfImportError> {
    let Some(value) = object.get(key) else {
        return Ok(default);
    };
    let items = value
        .as_array()
        .filter(|items| items.len() == N)
        .ok_or_else(|| GltfImportError::Json(format!("{key} must have {N} components")))?;
    let mut out = [0.0; N];
    for (dst, src) in out.iter_mut().zip(items) {
        *dst = src
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| GltfImportError::Json(format!("{key} must be finite")))?;
    }
    Ok(out)
}

fn object<'a>(value: &'a Value, label: &str) -> Result<&'a Map<String, Value>, GltfImportError> {
    value
        .as_object()
        .ok_or_else(|| GltfImportError::Json(format!("{label} must be an object")))
}

fn wrap(value: Option<&Value>) -> Result<WrapMode, GltfImportError> {
    match value.map(|v| v.as_u64()) {
        None | Some(Some(10497)) => Ok(WrapMode::Repeat),
        Some(Some(33071)) => Ok(WrapMode::ClampToEdge),
        Some(Some(33648)) => Ok(WrapMode::MirroredRepeat),
        _ => Err(json("invalid sampler wrap mode")),
    }
}

fn parse_sampler(value: &Value) -> Result<SamplerDesc, GltfImportError> {
    let o = object(value, "sampler")?;
    let mag_filter = match o.get("magFilter").map(Value::as_u64) {
        None | Some(Some(9729)) => FilterMode::Linear,
        Some(Some(9728)) => FilterMode::Nearest,
        _ => return Err(json("invalid magFilter")),
    };
    let (min_filter, mipmap_filter) = match o.get("minFilter").map(Value::as_u64) {
        None | Some(Some(9987)) => (FilterMode::Linear, Some(FilterMode::Linear)),
        Some(Some(9728)) => (FilterMode::Nearest, None),
        Some(Some(9729)) => (FilterMode::Linear, None),
        Some(Some(9984)) => (FilterMode::Nearest, Some(FilterMode::Nearest)),
        Some(Some(9985)) => (FilterMode::Linear, Some(FilterMode::Nearest)),
        Some(Some(9986)) => (FilterMode::Nearest, Some(FilterMode::Linear)),
        _ => return Err(json("invalid minFilter")),
    };
    Ok(SamplerDesc {
        wrap_s: wrap(o.get("wrapS"))?,
        wrap_t: wrap(o.get("wrapT"))?,
        mag_filter,
        min_filter,
        mipmap_filter,
    })
}

fn parse_texture_info(
    value: &Value,
    slot: Slot,
    refs: &mut Vec<TexRef>,
) -> Result<f32, GltfImportError> {
    let o = object(value, "textureInfo")?;
    let texture = index(
        o.get("index")
            .ok_or_else(|| json("textureInfo.index missing"))?,
        "textureInfo.index",
    )?;
    let mut texcoord = o
        .get("texCoord")
        .map(|v| index(v, "texCoord"))
        .transpose()?
        .unwrap_or(0);
    let mut transform = TextureTransform::default();
    if let Some(t) = o
        .get("extensions")
        .and_then(|e| e.get("KHR_texture_transform"))
    {
        let t = object(t, "KHR_texture_transform")?;
        transform = TextureTransform {
            offset: vector(t, "offset", [0.0; 2])?,
            rotation: number(t, "rotation", 0.0)?,
            scale: vector(t, "scale", [1.0; 2])?,
        };
        if let Some(set) = t.get("texCoord") {
            texcoord = index(set, "texCoord")?;
        }
    }
    if texcoord > 1 {
        return Err(GltfImportError::Unsupported(
            "texture coordinate set above 1",
        ));
    }
    // The value is only meaningful for normal (scale) and occlusion (strength) infos.
    let scalar = number(o, "scale", number(o, "strength", 1.0)?)?;
    refs.push(TexRef {
        slot,
        texture,
        texcoord: texcoord as u32,
        transform,
    });
    Ok(scalar)
}

fn parse_material(value: &Value) -> Result<PendingMaterial, GltfImportError> {
    let o = object(value, "material")?;
    let mut refs = Vec::new();
    let mut m = GltfMaterial {
        name: o.get("name").and_then(Value::as_str).map(str::to_owned),
        ..GltfMaterial::default()
    };
    if let Some(pbr) = o.get("pbrMetallicRoughness") {
        let pbr = object(pbr, "pbrMetallicRoughness")?;
        m.base_color_factor = vector(pbr, "baseColorFactor", [1.0; 4])?;
        m.metallic_factor = number(pbr, "metallicFactor", 1.0)?;
        m.roughness_factor = number(pbr, "roughnessFactor", 1.0)?;
        if let Some(info) = pbr.get("baseColorTexture") {
            parse_texture_info(info, Slot::BaseColor, &mut refs)?;
        }
        if let Some(info) = pbr.get("metallicRoughnessTexture") {
            parse_texture_info(info, Slot::MetallicRoughness, &mut refs)?;
        }
    }
    if let Some(info) = o.get("normalTexture") {
        m.normal_scale = parse_texture_info(info, Slot::Normal, &mut refs)?;
    }
    if let Some(info) = o.get("occlusionTexture") {
        m.occlusion_strength = parse_texture_info(info, Slot::Occlusion, &mut refs)?;
    }
    if let Some(info) = o.get("emissiveTexture") {
        parse_texture_info(info, Slot::Emissive, &mut refs)?;
    }
    m.emissive_factor = vector(o, "emissiveFactor", [0.0; 3])?;
    m.alpha_mode = match o.get("alphaMode").map(Value::as_str) {
        None | Some(Some("OPAQUE")) => AlphaMode::Opaque,
        Some(Some("MASK")) => AlphaMode::Mask {
            cutoff: number(o, "alphaCutoff", 0.5)?,
        },
        Some(Some("BLEND")) => AlphaMode::Blend,
        _ => return Err(json("invalid alphaMode")),
    };
    m.double_sided = o
        .get("doubleSided")
        .map(|v| v.as_bool().ok_or_else(|| json("doubleSided must be bool")))
        .transpose()?
        .unwrap_or(false);
    let extensions = match o.get("extensions") {
        Some(e) => Some(object(e, "material.extensions")?),
        None => None,
    };
    // Extensions that are not listed here are optional by construction (a required one is
    // rejected at the document root), so ignoring them keeps the core material intact.
    if let Some(ext) = extensions {
        if let Some(e) = ext.get("KHR_materials_emissive_strength") {
            m.emissive_strength = number(object(e, "emissive_strength")?, "emissiveStrength", 1.0)?;
        }
        if let Some(e) = ext.get("KHR_materials_ior") {
            m.ior = number(object(e, "ior")?, "ior", 1.5)?;
        }
        if let Some(e) = ext.get("KHR_materials_clearcoat") {
            let e = object(e, "clearcoat")?;
            let mut coat = Clearcoat {
                factor: number(e, "clearcoatFactor", 0.0)?,
                roughness_factor: number(e, "clearcoatRoughnessFactor", 0.0)?,
                normal_scale: 1.0,
                ..Clearcoat::default()
            };
            if let Some(info) = e.get("clearcoatTexture") {
                parse_texture_info(info, Slot::Clearcoat, &mut refs)?;
            }
            if let Some(info) = e.get("clearcoatRoughnessTexture") {
                parse_texture_info(info, Slot::ClearcoatRoughness, &mut refs)?;
            }
            if let Some(info) = e.get("clearcoatNormalTexture") {
                coat.normal_scale = parse_texture_info(info, Slot::ClearcoatNormal, &mut refs)?;
            }
            m.clearcoat = Some(coat);
        }
        if let Some(e) = ext.get("KHR_materials_sheen") {
            let e = object(e, "sheen")?;
            m.sheen = Some(Sheen {
                color_factor: vector(e, "sheenColorFactor", [0.0; 3])?,
                roughness_factor: number(e, "sheenRoughnessFactor", 0.0)?,
                ..Sheen::default()
            });
            if let Some(info) = e.get("sheenColorTexture") {
                parse_texture_info(info, Slot::SheenColor, &mut refs)?;
            }
            if let Some(info) = e.get("sheenRoughnessTexture") {
                parse_texture_info(info, Slot::SheenRoughness, &mut refs)?;
            }
        }
        if let Some(e) = ext.get("KHR_materials_transmission") {
            let e = object(e, "transmission")?;
            m.transmission = Some(Transmission {
                factor: number(e, "transmissionFactor", 0.0)?,
                texture: None,
            });
            if let Some(info) = e.get("transmissionTexture") {
                parse_texture_info(info, Slot::Transmission, &mut refs)?;
            }
        }
    }
    // Validate factor ranges now; texture colour spaces are fixed by construction later.
    m.validate()
        .map_err(|_| json("material factor out of range"))?;
    Ok(PendingMaterial { material: m, refs })
}

impl MaterialTables {
    pub fn parse(root: &Value) -> Result<Self, GltfImportError> {
        let images = array(root, "images")?
            .iter()
            .map(|value| {
                let o = object(value, "image")?;
                Ok(ImageDesc {
                    buffer_view: o
                        .get("bufferView")
                        .map(|v| index(v, "image.bufferView"))
                        .transpose()?,
                    uri: o.get("uri").and_then(Value::as_str).map(str::to_owned),
                })
            })
            .collect::<Result<Vec<_>, GltfImportError>>()?;
        if images.len() > MAX_IMAGES {
            return Err(GltfImportError::Capacity);
        }
        let textures = array(root, "textures")?
            .iter()
            .map(|value| {
                let o = object(value, "texture")?;
                Ok(TextureDesc {
                    source: o
                        .get("source")
                        .map(|v| index(v, "texture.source"))
                        .transpose()?
                        .ok_or(GltfImportError::Unsupported(
                            "texture without core image source",
                        ))?,
                    sampler: o
                        .get("sampler")
                        .map(|v| index(v, "texture.sampler"))
                        .transpose()?,
                })
            })
            .collect::<Result<Vec<_>, GltfImportError>>()?;
        let samplers = array(root, "samplers")?
            .iter()
            .map(parse_sampler)
            .collect::<Result<Vec<_>, _>>()?;
        let materials = array(root, "materials")?
            .iter()
            .map(parse_material)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            images,
            textures,
            samplers,
            materials,
        })
    }

    /// Texture-coordinate sets that material `index` samples, as a bit mask (bit 0 = UV0).
    pub fn texcoord_mask(&self, index: usize) -> u32 {
        self.materials.get(index).map_or(0, |m| {
            m.refs.iter().fold(0, |mask, r| mask | (1 << r.texcoord))
        })
    }

    /// Texture-coordinate set used by the material's normal map, if any.
    pub fn normal_texcoord(&self, index: usize) -> Option<u32> {
        self.materials.get(index).and_then(|m| {
            m.refs
                .iter()
                .find(|r| matches!(r.slot, Slot::Normal | Slot::ClearcoatNormal))
                .map(|r| r.texcoord)
        })
    }

    /// Decodes every referenced image and builds the final materials.
    pub fn resolve(
        &self,
        source: ImageSource<'_>,
    ) -> Result<Vec<Arc<GltfMaterial>>, GltfImportError> {
        let ImageSource { views, resolve } = source;
        let mut cache: HashMap<(usize, bool), Arc<TextureData>> = HashMap::new();
        let mut decoded = 0usize;
        let mut out = Vec::with_capacity(self.materials.len());
        for pending in &self.materials {
            let mut material = pending.material.clone();
            for r in &pending.refs {
                let desc = self.textures.get(r.texture).ok_or_else(|| {
                    GltfImportError::Accessor("texture index out of bounds".into())
                })?;
                let sampler = match desc.sampler {
                    Some(i) => *self.samplers.get(i).ok_or_else(|| {
                        GltfImportError::Accessor("sampler index out of bounds".into())
                    })?,
                    None => SamplerDesc::default(),
                };
                let space = r.slot.role().color_space();
                let key = (desc.source, space == TextureColorSpace::Srgb);
                let texture = match cache.get(&key) {
                    Some(t) => Arc::clone(t),
                    None => {
                        let image = self.images.get(desc.source).ok_or_else(|| {
                            GltfImportError::Accessor("image index out of bounds".into())
                        })?;
                        let bytes = image_bytes(image, views, resolve)?;
                        let texture = decode_image(&bytes, space)
                            .map_err(|e| GltfImportError::Texture(e.to_string()))?;
                        decoded = decoded
                            .checked_add(texture.payload_bytes())
                            .filter(|total| *total <= MAX_DECODED_IMAGE_BYTES)
                            .ok_or(GltfImportError::Capacity)?;
                        cache.insert(key, Arc::clone(&texture));
                        texture
                    }
                };
                let bound = Some(MaterialTexture {
                    texture,
                    texcoord: r.texcoord,
                    sampler,
                    transform: r.transform,
                });
                match r.slot {
                    Slot::BaseColor => material.base_color_texture = bound,
                    Slot::MetallicRoughness => material.metallic_roughness_texture = bound,
                    Slot::Normal => material.normal_texture = bound,
                    Slot::Occlusion => material.occlusion_texture = bound,
                    Slot::Emissive => material.emissive_texture = bound,
                    Slot::Clearcoat => {
                        material
                            .clearcoat
                            .get_or_insert_with(Clearcoat::default)
                            .texture = bound
                    }
                    Slot::ClearcoatRoughness => {
                        material
                            .clearcoat
                            .get_or_insert_with(Clearcoat::default)
                            .roughness_texture = bound
                    }
                    Slot::ClearcoatNormal => {
                        material
                            .clearcoat
                            .get_or_insert_with(Clearcoat::default)
                            .normal_texture = bound
                    }
                    Slot::SheenColor => {
                        material
                            .sheen
                            .get_or_insert_with(Sheen::default)
                            .color_texture = bound
                    }
                    Slot::SheenRoughness => {
                        material
                            .sheen
                            .get_or_insert_with(Sheen::default)
                            .roughness_texture = bound
                    }
                    Slot::Transmission => {
                        material
                            .transmission
                            .get_or_insert_with(Transmission::default)
                            .texture = bound
                    }
                }
            }
            material
                .validate()
                .map_err(|e| GltfImportError::Texture(e.to_string()))?;
            out.push(Arc::new(material));
        }
        Ok(out)
    }
}

fn image_bytes<'a>(
    image: &ImageDesc,
    views: &dyn Fn(usize) -> Result<&'a [u8], GltfImportError>,
    resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<u8>, GltfImportError> {
    match (&image.buffer_view, &image.uri) {
        (Some(view), None) => Ok(views(*view)?.to_vec()),
        (None, Some(uri)) => {
            if let Some((header, data)) = uri.split_once(',') {
                if !matches!(header, "data:image/png;base64" | "data:image/jpeg;base64") {
                    return Err(GltfImportError::Unsupported("image data URI media type"));
                }
                let padding = data.bytes().rev().take_while(|b| *b == b'=').count();
                let expected = (data.len() / 4 * 3)
                    .checked_sub(padding)
                    .ok_or(GltfImportError::Unsupported("invalid base64 image"))?;
                crate::gltf_static::embedded(data, expected)
            } else {
                if !crate::gltf_static::is_adjacent_file(uri, &[".png", ".jpg", ".jpeg"]) {
                    return Err(GltfImportError::Unsupported("expected adjacent image file"));
                }
                resolve(uri).ok_or(GltfImportError::Truncated)
            }
        }
        _ => Err(GltfImportError::Json(
            "image needs exactly one of bufferView or uri".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use crate::image_decode::tests::encode_png;
    use crate::{
        AlphaMode, FilterMode, GltfImportError, ImportedGeometry, TextureColorSpace, WrapMode,
        import_static_glb, import_static_gltf,
    };
    use serde_json::{Value, json};

    fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
        let mut j = json.to_string().into_bytes();
        while !j.len().is_multiple_of(4) {
            j.push(b' ');
        }
        let mut b = bin.to_vec();
        while !b.len().is_multiple_of(4) {
            b.push(0);
        }
        let total = 12 + 8 + j.len() + 8 + b.len();
        let mut out = Vec::new();
        for word in [0x4654_6C67u32, 2, total as u32, j.len() as u32, 0x4E4F_534A] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(&j);
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&b);
        out
    }

    /// Quad with positions, UV0 and indices, plus one PNG in a buffer view.
    fn textured(material: Value, extra_attributes: Value) -> (Value, Vec<u8>) {
        let mut bin = Vec::new();
        for p in [
            [0.0f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ] {
            p.iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for uv in [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]] {
            uv.iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let png = encode_png(
            2,
            2,
            4,
            &[
                255, 128, 0, 255, 0, 64, 255, 255, //
                10, 20, 30, 255, 200, 100, 50, 255,
            ],
        );
        let image_offset = bin.len();
        bin.extend_from_slice(&png);
        let mut attributes = json!({"POSITION":0,"TEXCOORD_0":1});
        if let (Some(a), Some(extra)) = (attributes.as_object_mut(), extra_attributes.as_object()) {
            a.extend(extra.clone());
        }
        let doc = json!({
            "asset":{"version":"2.0"},
            "meshes":[{"primitives":[{"attributes":attributes,"indices":2,"material":0}]}],
            "accessors":[
                {"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"},
                {"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"},
                {"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}
            ],
            "bufferViews":[
                {"buffer":0,"byteOffset":0,"byteLength":48},
                {"buffer":0,"byteOffset":48,"byteLength":32},
                {"buffer":0,"byteOffset":80,"byteLength":12},
                {"buffer":0,"byteOffset":image_offset,"byteLength":png.len()}
            ],
            "buffers":[{"byteLength":bin.len()}],
            "images":[{"bufferView":3,"mimeType":"image/png"}],
            "samplers":[{"magFilter":9728,"minFilter":9985,"wrapS":33071,"wrapT":33648}],
            "textures":[{"source":0,"sampler":0},{"source":0}],
            "materials":[material]
        });
        (doc, bin)
    }

    #[test]
    fn full_material_imports_textures_samplers_and_extensions() {
        let material = json!({
            "name":"lacquer",
            "pbrMetallicRoughness":{
                "baseColorFactor":[1.0,1.0,1.0,0.5],
                "baseColorTexture":{"index":0},
                "metallicFactor":0.25,
                "roughnessFactor":0.75,
                "metallicRoughnessTexture":{"index":1,"extensions":{"KHR_texture_transform":{"offset":[0.5,0.0],"scale":[2.0,2.0]}}}
            },
            "normalTexture":{"index":1,"scale":0.5},
            "occlusionTexture":{"index":1,"strength":0.8},
            "emissiveTexture":{"index":0},
            "emissiveFactor":[1.0,0.5,0.0],
            "alphaMode":"MASK","alphaCutoff":0.3,"doubleSided":true,
            "extensions":{
                "KHR_materials_emissive_strength":{"emissiveStrength":20.0},
                "KHR_materials_ior":{"ior":1.33},
                "KHR_materials_clearcoat":{"clearcoatFactor":1.0,"clearcoatRoughnessFactor":0.05,"clearcoatNormalTexture":{"index":1}},
                "KHR_materials_sheen":{"sheenColorFactor":[0.9,0.8,0.7],"sheenRoughnessFactor":0.4,"sheenColorTexture":{"index":0}},
                "KHR_materials_transmission":{"transmissionFactor":0.6},
                "EXT_unknown_optional":{"ignored":true}
            }
        });
        let (doc, bin) = textured(material, json!({}));
        let imported = import_static_glb(&glb(&doc, &bin)).unwrap();
        let m = &imported[0].material;
        assert_eq!(m.name.as_deref(), Some("lacquer"));
        let base = m.base_color_texture.as_ref().unwrap();
        assert_eq!(base.texture.color_space(), TextureColorSpace::Srgb);
        assert_eq!(base.sampler.mag_filter, FilterMode::Nearest);
        assert_eq!(base.sampler.mipmap_filter, Some(FilterMode::Nearest));
        assert_eq!(base.sampler.wrap_s, WrapMode::ClampToEdge);
        assert_eq!(base.sampler.wrap_t, WrapMode::MirroredRepeat);
        let mr = m.metallic_roughness_texture.as_ref().unwrap();
        assert_eq!(mr.texture.color_space(), TextureColorSpace::Linear);
        assert_eq!(mr.transform.offset, [0.5, 0.0]);
        assert_eq!(mr.sampler.mipmap_filter, Some(FilterMode::Linear));
        // One image, decoded once per colour space and shared between slots.
        assert!(std::sync::Arc::ptr_eq(
            &m.normal_texture.as_ref().unwrap().texture,
            &mr.texture
        ));
        assert_eq!(m.normal_scale, 0.5);
        assert_eq!(m.occlusion_strength, 0.8);
        assert_eq!(m.emissive_strength, 20.0);
        assert_eq!(m.ior, 1.33);
        assert_eq!(m.alpha_mode, AlphaMode::Mask { cutoff: 0.3 });
        assert!(m.double_sided);
        let coat = m.clearcoat.as_ref().unwrap();
        assert!(coat.normal_texture.is_some() && coat.factor == 1.0);
        let sheen = m.sheen.as_ref().unwrap();
        assert!(sheen.color_texture.is_some() && sheen.roughness_factor == 0.4);
        assert_eq!(m.transmission.as_ref().unwrap().factor, 0.6);
        // A normal-mapped primitive without TANGENT receives generated tangents.
        let ImportedGeometry::Textured(geometry) = &imported[0].geometry else {
            panic!("expected textured geometry");
        };
        assert_eq!(geometry.tangents().unwrap()[0], [1.0, 0.0, 0.0, 1.0]);
        // The CPU reference reads the top-left texel through sRGB decoding.
        let sample = m.sample([0.25, 0.25], [0.0; 2]).unwrap();
        assert!((sample.base_color[0] - 1.0).abs() < 1e-6);
        assert!((sample.alpha - 0.5).abs() < 1e-6);
    }

    #[test]
    fn missing_texcoord_bad_references_and_media_types_fail_closed() {
        let uses_uv1 =
            json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0,"texCoord":1}}});
        let (doc, bin) = textured(uses_uv1, json!({}));
        assert!(matches!(
            import_static_glb(&glb(&doc, &bin)),
            Err(GltfImportError::MissingAttribute(_))
        ));
        let (doc, bin) = textured(
            json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":7}}}),
            json!({}),
        );
        assert!(import_static_glb(&glb(&doc, &bin)).is_err());
        let (doc, bin) = textured(
            json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0,"texCoord":2}}}),
            json!({}),
        );
        assert!(matches!(
            import_static_glb(&glb(&doc, &bin)),
            Err(GltfImportError::Unsupported(_))
        ));
        let (doc, bin) = textured(
            json!({"pbrMetallicRoughness":{"roughnessFactor":2.0}}),
            json!({}),
        );
        assert!(import_static_glb(&glb(&doc, &bin)).is_err());
        // An image view that does not hold a PNG/JPEG stream is rejected.
        let (mut doc, bin) = textured(
            json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}),
            json!({}),
        );
        doc["images"][0]["bufferView"] = json!(0);
        assert!(matches!(
            import_static_glb(&glb(&doc, &bin)),
            Err(GltfImportError::Texture(_))
        ));
    }

    #[test]
    fn imported_tangents_and_uv1_are_kept() {
        let (mut doc, mut bin) = textured(
            json!({"occlusionTexture":{"index":0,"texCoord":1},"normalTexture":{"index":1}}),
            json!({"TEXCOORD_1":1,"TANGENT":3}),
        );
        let offset = bin.len();
        for _ in 0..4 {
            [0.0f32, 2.0, 0.0, -1.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        doc["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":64}));
        doc["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":4,"componentType":5126,"count":4,"type":"VEC4"}));
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        let imported = import_static_glb(&glb(&doc, &bin)).unwrap();
        let ImportedGeometry::Textured(geometry) = &imported[0].geometry else {
            panic!("expected textured geometry");
        };
        assert_eq!(geometry.tangents().unwrap()[2], [0.0, 1.0, 0.0, -1.0]);
        assert_eq!(geometry.uv1().unwrap()[1], [1.0, 1.0]);
        assert_eq!(
            imported[0]
                .material
                .occlusion_texture
                .as_ref()
                .unwrap()
                .texcoord,
            1
        );
    }

    #[test]
    fn json_documents_resolve_embedded_and_adjacent_images() {
        let (doc, bin) = textured(
            json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}),
            json!({}),
        );
        let png = encode_png(1, 1, 3, &[1, 2, 3]);
        let mut gltf = doc.clone();
        gltf["buffers"][0]["uri"] = json!("quad.bin");
        gltf["images"][0] = json!({"uri":"albedo.png"});
        let mut requested = Vec::new();
        let imported = import_static_gltf(gltf.to_string().as_bytes(), |name| {
            requested.push(name.to_owned());
            match name {
                "quad.bin" => Some(bin.clone()),
                "albedo.png" => Some(png.clone()),
                _ => None,
            }
        })
        .unwrap();
        assert_eq!(requested, ["quad.bin", "albedo.png"]);
        let texture = &imported[0]
            .material
            .base_color_texture
            .as_ref()
            .unwrap()
            .texture;
        assert_eq!(texture.rgba8(), &[1, 2, 3, 255]);
        for uri in ["../albedo.png", "albedo.gif", "data:image/gif;base64,R0lG"] {
            gltf["images"][0] = json!({"uri":uri});
            assert!(
                import_static_gltf(gltf.to_string().as_bytes(), |name| (name == "quad.bin")
                    .then(|| bin.clone()))
                .is_err(),
                "{uri}"
            );
        }
    }
}
