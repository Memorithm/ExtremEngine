//! Static mesh library. Scene references are matched against this catalog,
//! never interpreted as filesystem paths.
use super::*;
use extrem_engine::ImportedMeshProxy;
use extrem_engine::animated_object::{ObjectError, ObjectModel};
use extrem_gpu::{
    ImportedDraw, ImportedGeometry, ImportedStaticMesh, TexturedGeometry, import_static_glb,
    import_static_gltf,
};
use extrem_math::Mat4;
use std::io::Read;
use std::path::Path;

pub const FILE_LIMIT: usize = 2 * 1024 * 1024;
pub const MAX_FILES: usize = 12;
pub const PAGE: usize = 3;
pub const SIDE: usize = 40;
const EXAMPLES: [(&str, &[u8]); 3] = [
    ("Pin.gltf", include_bytes!("Pin.gltf")),
    ("Cristal.gltf", include_bytes!("Cristal.gltf")),
    ("Vase.gltf", include_bytes!("Vase.gltf")),
];

pub struct Asset {
    pub key: String,
    pub geometry: Arc<MeshData>,
    pub dimensions: Vec3,
    pub preview: Vec<u32>,
    pbr: Option<NativeMaterials>,
    object: Option<Articulated>,
}

/// The moving parts of a model, with the change of frame from the file's own
/// units to the unit box that Studio places.
#[derive(Clone)]
pub(super) struct Articulated {
    pub model: ObjectModel,
    pub normalize: Mat4,
}
pub struct Catalog {
    pub items: Vec<Asset>,
    pub skipped: usize,
}

pub fn label(key: &str) -> &str {
    key.strip_prefix('@')
        .and_then(|s| s.split_once(':'))
        .map(|(_, name)| name.trim_start_matches("demo/"))
        .unwrap_or(key)
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    if !path.symlink_metadata()?.is_file() {
        return Err("fichier non standard".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > FILE_LIMIT {
        return Err("fichier trop grand".into());
    }
    Ok(bytes)
}

fn is_model(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gltf") || lower.ends_with(".glb")
}

/// Number of model files in a folder, readable or not.
pub fn file_count(dir: &Path) -> Result<usize> {
    Ok(std::fs::read_dir(dir)?
        .take(1024)
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_model))
        .count())
}

/// Whether the catalogue would accept these GLB bytes.
pub fn check(glb: &[u8]) -> Result<()> {
    Asset::decode("Objet.glb", glb, None).map(|_| ())
}

// Stable change detector, not an authentication mechanism.
pub(super) fn fingerprint(mut hash: u64, data: &[u8]) -> u64 {
    for b in data {
        hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    }
    hash
}

impl Catalog {
    pub fn examples() -> Result<Self> {
        let mut items = Vec::new();
        for (name, data) in EXAMPLES {
            items.push(Asset::decode(&format!("demo/{name}"), data, None)?);
        }
        Ok(Self { items, skipped: 0 })
    }
    pub fn scan(dir: &Path) -> Result<Self> {
        let mut catalog = Self::examples()?;
        if !dir.try_exists()? {
            return Ok(catalog);
        }
        if !dir.symlink_metadata()?.is_dir() {
            return Err("dossier Assets invalide".into());
        }
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir)?.take(1024) {
            let Ok(name) = entry?.file_name().into_string() else {
                continue;
            };
            if !is_model(&name) {
                continue;
            }
            if name.len() > 56
                || name.starts_with('.')
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" -_.".contains(&b))
            {
                catalog.skipped += 1;
                continue;
            }
            names.push(name);
        }
        names.sort();
        catalog.skipped += names.len().saturating_sub(MAX_FILES);
        for name in names.into_iter().take(MAX_FILES) {
            match read_file(&dir.join(&name))
                .and_then(|data| Asset::decode(&name, &data, Some(dir)))
            {
                Ok(asset) => catalog.items.push(asset),
                Err(e) => {
                    eprintln!("Assets/{name}: {e}");
                    catalog.skipped += 1
                }
            }
        }
        Ok(catalog)
    }
    pub fn find(&self, key: &str) -> Result<&Asset> {
        self.items
            .iter()
            .find(|item| item.key == key)
            .ok_or_else(|| "modèle absent ou modifié".into())
    }
    pub fn verify(&self, w: &World) -> Result<()> {
        let mut primitive_count = 0;
        for (_, name) in w.iter::<Name>() {
            if name.0.starts_with('@') {
                primitive_count += self.find(&name.0)?.native_count();
                if primitive_count > extrem_gpu::MAX_IMPORTED_DRAWS {
                    return Err("GLB : limite des primitives de scène atteinte".into());
                }
            }
        }
        Ok(())
    }
}

fn vector([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}
impl Asset {
    fn decode(name: &str, data: &[u8], dir: Option<&Path>) -> Result<Self> {
        let mut hash = fingerprint(0xcbf29ce484222325, data);
        let parts = if name.to_ascii_lowercase().ends_with(".glb") {
            import_static_glb(data)?
        } else {
            import_static_gltf(data, |file| {
                let bin = read_file(&dir?.join(file)).ok()?;
                hash = fingerprint(hash, &bin);
                Some(bin)
            })?
        };
        let key = format!("@{hash:016x}:{name}");
        let glb = name.to_ascii_lowercase().ends_with(".glb");
        let object = if glb { articulated(data)? } else { None };
        let pieces: Vec<(&MeshData, Transform)> = match &object {
            Some(model) => model
                .parts()
                .iter()
                .map(|p| (&**p.geometry.mesh(), model.rest()[p.joint.0]))
                .collect(),
            None => parts
                .iter()
                .map(|p| (&**p.geometry.mesh(), Transform::IDENTITY))
                .collect(),
        };
        let metric = object.as_ref().is_some_and(ObjectModel::is_described);
        let (geometry, dimensions, normalize) = combine(&pieces, metric)?;
        let pbr = if glb {
            if parts.len() > 64 || pieces.len() > 64 {
                return Err("GLB : maximum 64 primitives".into());
            }
            check_texture_budget(&parts)?;
            let mut draws = Vec::with_capacity(pieces.len());
            if let Some(model) = &object {
                draws.extend(model.draws(model.rest(), normalize));
            } else {
                for part in parts {
                    let mesh = match part.geometry {
                        ImportedGeometry::Textured(mesh) => mesh,
                        ImportedGeometry::Untextured(mesh) => {
                            let count = mesh.vertices().len();
                            TexturedGeometry::new(mesh, vec![[0.; 2]; count])?
                        }
                    };
                    draws.push(ImportedDraw {
                        geometry: mesh,
                        material: part.material,
                        model: normalize.data,
                    });
                }
            }
            Some(NativeMaterials(draws.into()))
        } else {
            None
        };
        let largest = dimensions.x.max(dimensions.y).max(dimensions.z);
        let preview = thumbnail(&geometry, dimensions * (2.5 / largest));
        Ok(Self {
            key,
            geometry,
            dimensions,
            preview,
            pbr,
            object: object.map(|model| Articulated { model, normalize }),
        })
    }
}

// A file made of several nodes, with clips or with an embedded behaviour is
// assembled from its node hierarchy. A single static node keeps the mesh-local
// frame that existing scenes were saved with.
fn articulated(data: &[u8]) -> Result<Option<ObjectModel>> {
    match ObjectModel::from_glb(data) {
        Ok(model)
            if model.is_described()
                || !model.asset().clips.is_empty()
                || model.asset().meshes.len() > 1 =>
        {
            Ok(Some(model))
        }
        Err(error @ ObjectError::Behavior(_)) => Err(error.into()),
        _ => Ok(None),
    }
}

// Keep decoded resident textures bounded independently of compressed file size.
fn check_texture_budget(parts: &[ImportedStaticMesh]) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0usize;
    for part in parts {
        let m = &part.material;
        for slot in [
            m.base_color_texture.as_ref(),
            m.metallic_roughness_texture.as_ref(),
            m.normal_texture.as_ref(),
            m.occlusion_texture.as_ref(),
            m.emissive_texture.as_ref(),
            m.clearcoat
                .as_ref()
                .and_then(|layer| layer.texture.as_ref()),
            m.clearcoat
                .as_ref()
                .and_then(|layer| layer.roughness_texture.as_ref()),
            m.clearcoat
                .as_ref()
                .and_then(|layer| layer.normal_texture.as_ref()),
            m.sheen
                .as_ref()
                .and_then(|layer| layer.color_texture.as_ref()),
            m.sheen
                .as_ref()
                .and_then(|layer| layer.roughness_texture.as_ref()),
            m.transmission
                .as_ref()
                .and_then(|layer| layer.texture.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            if seen.insert(Arc::as_ptr(&slot.texture)) {
                total += slot.texture.payload_bytes();
                if total > 16 * 1024 * 1024 {
                    return Err("GLB : maximum 16 Mio de textures décodées par modèle".into());
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct NativeMaterials(Arc<[ImportedDraw]>);

impl NativeMaterials {
    /// Surfaces of an articulated model in a pose of its joints.
    pub(super) fn posed(object: &Articulated, pose: &[Transform]) -> Self {
        Self(object.model.draws(pose, object.normalize).collect())
    }
}

impl Asset {
    fn native_count(&self) -> usize {
        self.pbr.as_ref().map_or(0, |materials| materials.0.len())
    }

    pub(super) fn object(&self) -> Option<&Articulated> {
        self.object.as_ref()
    }

    pub(super) fn check_material_capacity(&self, world: &World) -> Result<()> {
        let active = world
            .iter::<NativeMaterials>()
            .map(|(_, m)| m.0.len())
            .sum::<usize>();
        if active + self.native_count() > extrem_gpu::MAX_IMPORTED_DRAWS {
            return Err("GLB : limite des primitives de scène atteinte".into());
        }
        Ok(())
    }

    pub(super) fn bind_materials(&self, world: &mut World, id: Entity) -> Result<()> {
        if let Some(materials) = &self.pbr {
            world.insert(id, materials.clone())?;
            world.insert(id, ImportedMeshProxy)?;
        }
        Ok(())
    }
}

pub(super) fn copy_materials(
    source: &World,
    id: Entity,
    world: &mut World,
    dest: Entity,
) -> Result<()> {
    if let Some(materials) = source.get::<NativeMaterials>(id) {
        world.insert(dest, materials.clone())?;
        world.insert(dest, ImportedMeshProxy)?;
    }
    Ok(())
}

pub(super) fn draws(world: &World) -> Result<Vec<ImportedDraw>> {
    let mut draws = Vec::new();
    for (id, materials) in world.iter::<NativeMaterials>() {
        if !visible(world, id) {
            continue;
        }
        let transform = world
            .get::<Transform>(id)
            .ok_or("GLB : transformation absente")?;
        if draws.len() + materials.0.len() > extrem_gpu::MAX_IMPORTED_DRAWS {
            return Err("GLB : limite des primitives visibles atteinte".into());
        }
        for draw in materials.0.iter() {
            let mut draw = draw.clone();
            draw.model = transform.to_mat4().multiply(Mat4 { data: draw.model }).data;
            draws.push(draw);
        }
    }
    Ok(draws)
}

// Rebase each primitive into the same unit bounds used by Studio's handles.
// The object scale restores the original aspect ratio. Compensate normals
// for this non-uniform change of coordinates before upload.
// Models described in metres keep their real size; others fill 2.5 units.
fn combine(parts: &[(&MeshData, Transform)], metric: bool) -> Result<(Arc<MeshData>, Vec3, Mat4)> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bytes = 0;
    for (mesh, place) in parts {
        bytes += mesh.payload_bytes();
        if bytes > FILE_LIMIT {
            return Err("maillage trop lourd".into());
        }
        let bounds = extrem_gpu::transform_aabb(&place.to_mat4().data, mesh.local_aabb())?;
        for i in 0..3 {
            lo[i] = lo[i].min(bounds.min[i]);
            hi[i] = hi[i].max(bounds.max[i]);
        }
    }
    let extent = vector(hi) - vector(lo);
    let largest = extent.x.max(extent.y).max(extent.z);
    if !extent.is_finite() || largest < 1e-6 {
        return Err("dimensions invalides".into());
    }
    let factor = if metric { 1. } else { 2.5 / largest };
    let dims = extent * factor;
    let dimensions = Vec3::new(dims.x.max(0.01), dims.y.max(0.01), dims.z.max(0.01));
    let inv = Vec3::new(1.0 / dimensions.x, 1.0 / dimensions.y, 1.0 / dimensions.z);
    let (mut vertices, mut indices, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    for (mesh, place) in parts {
        let base = vertices.len() as u32;
        indices.extend(mesh.indices().iter().map(|i| i + base));
        for (mut v, n) in mesh.vertices().iter().copied().zip(mesh.normals()) {
            let point = place.transform_point(vector(v.position));
            let p = ((point - vector(lo) - extent * 0.5) * factor).component_mul(inv);
            v.position = [p.x, p.y, p.z];
            vertices.push(v);
            let s = place.scale;
            let n = place
                .rotation
                .rotate_vec3(Vec3::new(n[0] / s.x, n[1] / s.y, n[2] / s.z));
            let normal = n.component_mul(dimensions);
            normals.push([normal.x, normal.y, normal.z]);
        }
    }
    let scale = inv * factor;
    let normalized = Transform {
        translation: (vector(lo) + extent * 0.5).component_mul(scale) * -1.0,
        scale,
        ..Transform::IDENTITY
    };
    Ok((
        MeshData::new_with_normals(vertices, normals, indices)?,
        dimensions,
        normalized.to_mat4(),
    ))
}

// Small, cached orthographic thumbnails. Limit preview work independently
// of the full-resolution mesh by sampling at most 1024 triangles.
fn thumbnail(mesh: &MeshData, scale: Vec3) -> Vec<u32> {
    let mut pixels = vec![0; SIDE * SIDE];
    let mut depth = [f32::NEG_INFINITY; SIDE * SIDE];
    let rotation = Quat::from_euler(0.30, -0.5, 0.0);
    let point = |i: u32| {
        let p =
            rotation.rotate_vec3(vector(mesh.vertices()[i as usize].position).component_mul(scale));
        Vec3::new(20.0 + 12.0 * p.x, 20.0 - 12.0 * p.y, p.z)
    };
    let step = mesh.indices().len().div_ceil(3072);
    for ids in mesh.indices().chunks_exact(3).step_by(step) {
        let a = point(ids[0]);
        let b = point(ids[1]);
        let c = point(ids[2]);
        let ab = b - a;
        let ac = c - a;
        let normal = ab.cross(ac);
        if normal.z.abs() < 1e-5 {
            continue;
        }
        let shade = 0.56 + 0.44 * normal.normalized().dot(Vec3::new(0.5, 0.6, -0.6)).abs();
        let [r, g, blue] = mesh.vertices()[ids[0] as usize]
            .color
            .map(|v| (v * shade * 255.0).clamp(1.0, 255.0) as u8);
        let color = u32::from_be_bytes([0, r, g, blue]);
        let span = |a: f32, b: f32, c: f32| {
            (a.min(b).min(c) as usize)..(a.max(b).max(c).ceil() as usize).min(SIDE)
        };
        for y in span(a.y, b.y, c.y) {
            for x in span(a.x, b.x, c.x) {
                let ap = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, 0.0) - a;
                let u = ap.cross(ac).z / normal.z;
                let v = ab.cross(ap).z / normal.z;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let z = a.z + u * ab.z + v * ac.z;
                let i = y * SIDE + x;
                if z > depth[i] {
                    pixels[i] = color;
                    depth[i] = z
                }
            }
        }
    }
    pixels
}

// The oriented box is only a broad phase for assets with holes or sloped sides.
pub fn triangle_hit(mesh: &MeshData, t: Transform, eye: Vec3, ray: Vec3) -> Option<f32> {
    let inv = t.rotation.inverse();
    let scale = Vec3::new(t.scale.x.recip(), t.scale.y.recip(), t.scale.z.recip());
    let origin = inv.rotate_vec3(eye - t.translation).component_mul(scale);
    let direction = inv.rotate_vec3(ray).component_mul(scale);
    let point = |i: u32| vector(mesh.vertices()[i as usize].position);
    mesh.indices()
        .chunks_exact(3)
        .filter_map(|ids| {
            let a = point(ids[0]);
            let ab = point(ids[1]) - a;
            let ac = point(ids[2]) - a;
            let h = direction.cross(ac);
            let det = ab.dot(h);
            if det.abs() < 1e-10 {
                return None;
            }
            let delta = origin - a;
            let u = delta.dot(h) / det;
            let q = delta.cross(ab);
            let v = direction.dot(q) / det;
            let z = ac.dot(q) / det;
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.1..=1000.0).contains(&z)).then_some(z)
        })
        .min_by(f32::total_cmp)
}

#[cfg(test)]
mod native_material_tests {
    use super::*;
    use serde_json::json;

    fn two_material_glb() -> Vec<u8> {
        let doc = json!({
            "asset":{"version":"2.0"},
            "meshes":[{"primitives":[
                {"attributes":{"POSITION":0},"material":0},
                {"attributes":{"POSITION":0},"material":1}
            ]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
            "bufferViews":[{"buffer":0,"byteLength":36}],
            "buffers":[{"byteLength":36}],
            "materials":[
                {"pbrMetallicRoughness":{"metallicFactor":0.2,"roughnessFactor":0.7}},
                {"pbrMetallicRoughness":{"metallicFactor":0.9,"roughnessFactor":0.1}}
            ]
        });
        let mut bytes = serde_json::to_vec(&doc).unwrap();
        bytes.resize(bytes.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        for integer in [2, (28 + bytes.len() + 36) as u32, bytes.len() as u32] {
            glb.extend_from_slice(&integer.to_le_bytes());
        }
        glb.extend_from_slice(b"JSON");
        glb.extend(bytes);
        glb.extend_from_slice(&36u32.to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        for scalar in [2f32, 1., 0., 4., 1., 0., 2., 3., 0.] {
            glb.extend_from_slice(&scalar.to_le_bytes());
        }
        glb
    }

    #[test]
    fn native_materials_preserve_primitives_and_hide_the_picking_proxy_from_base_pass() -> Result<()>
    {
        let blob = two_material_glb();
        let asset = Asset::decode("Two.glb", &blob, None)?;
        assert_eq!(asset.key, Asset::decode("Two.glb", &blob, None)?.key);
        let mut editor = World::new();
        let transform = Transform {
            translation: Vec3::new(1., 2., 3.),
            scale: asset.dimensions,
            ..Transform::IDENTITY
        };
        let id = editor.try_spawn(transform)?;
        model::mesh(&mut editor, id, &asset.geometry, 0xffffff)?;
        asset.bind_materials(&mut editor, id)?;
        let materials = draws(&editor)?;
        assert_eq!(materials.len(), 2);
        assert_eq!(materials[0].material.metallic_factor, 0.2);
        assert_eq!(materials[1].material.roughness_factor, 0.1);
        let source = Vec3::new(2., 1., 0.);
        let render_position = Mat4 {
            data: materials[0].model,
        }
        .transform_point3(source);
        let proxy_position = transform
            .to_mat4()
            .transform_point3(vector(asset.geometry.vertices()[0].position));
        assert!((render_position - proxy_position).length() < 1e-5);
        assert_eq!(materials[0].model, materials[1].model);
        assert!(editor.get::<MeshInstance>(id).is_some());
        let mut extractor = extrem_engine::MeshExtractor::default();
        assert_eq!(extractor.extract(&editor)?.hidden, 1);
        let mut preview = World::new();
        let dest = preview.try_spawn(transform)?;
        copy_materials(&editor, id, &mut preview, dest)?;
        assert_eq!(draws(&preview)?[1].material.metallic_factor, 0.9);
        preview.insert(dest, Visibility(false))?;
        assert!(draws(&preview)?.is_empty());
        Ok(())
    }
}
