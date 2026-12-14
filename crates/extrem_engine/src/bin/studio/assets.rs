//! Static mesh library. Scene references are matched against this catalog,
//! never interpreted as filesystem paths.
use super::*;
use extrem_gpu::{ImportedStaticMesh, import_static_glb, import_static_gltf};
use std::io::Read;
use std::path::Path;

const FILE_LIMIT: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 12;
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
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".gltf") && !lower.ends_with(".glb") {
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
        for (_, name) in w.iter::<Name>() {
            if name.0.starts_with('@') {
                self.find(&name.0)?;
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
        let (geometry, dimensions) = combine(parts)?;
        let preview = thumbnail(&geometry, dimensions);
        Ok(Self {
            key,
            geometry,
            dimensions,
            preview,
        })
    }
}

// Rebase each primitive into the same unit bounds used by Studio's handles.
// The object scale restores the original aspect ratio. Compensate normals
// for this non-uniform change of coordinates before upload.
fn combine(parts: Vec<ImportedStaticMesh>) -> Result<(Arc<MeshData>, Vec3)> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bytes = 0;
    for part in &parts {
        let mesh = part.geometry.mesh();
        bytes += mesh.payload_bytes();
        if bytes > FILE_LIMIT {
            return Err("maillage trop lourd".into());
        }
        let bounds = mesh.local_aabb();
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
    let factor = 2.5 / largest;
    let dims = extent * factor;
    let dimensions = Vec3::new(dims.x.max(0.01), dims.y.max(0.01), dims.z.max(0.01));
    let inv = Vec3::new(1.0 / dimensions.x, 1.0 / dimensions.y, 1.0 / dimensions.z);
    let (mut vertices, mut indices, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        let mesh = part.geometry.mesh();
        let base = vertices.len() as u32;
        indices.extend(mesh.indices().iter().map(|i| i + base));
        for (mut v, n) in mesh.vertices().iter().copied().zip(mesh.normals()) {
            let p = ((vector(v.position) - vector(lo) - extent * 0.5) * factor).component_mul(inv);
            v.position = [p.x, p.y, p.z];
            vertices.push(v);
            let normal = vector(*n).component_mul(dimensions);
            normals.push([normal.x, normal.y, normal.z]);
        }
    }
    Ok((
        MeshData::new_with_normals(vertices, normals, indices)?,
        dimensions,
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
