use super::*;
use extrem_gpu::{PbrMaterial, SurfacePattern, TextureColorSpace, TextureData};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

pub const NAMES: [&str; 6] = ["Uni", "Bois", "Dalles", "Pierre", "Eau", "BMP"];
const PATTERNS: [SurfacePattern; 6] = [
    SurfacePattern::Plain,
    SurfacePattern::Wood,
    SurfacePattern::Tile,
    SurfacePattern::Stone,
    SurfacePattern::Water,
    SurfacePattern::Image,
];

pub fn preset(m: usize) -> Finish {
    let [_, r, g, b] = MATERIALS[m].1.to_be_bytes();
    let (roughness, metallic, pattern, repeat) = match m {
        0 => (78, 0, 2, 10),
        1 => (32, 75, 0, 10),
        2 => (14, 26, 0, 10),
        3 => (56, 0, 1, 7),
        4 => (17, 12, 4, 9),
        olive::INDEX => (82, 0, 0, 10),
        _ => (88, 0, 3, 10),
    };
    Finish {
        rgb: if m == olive::INDEX {
            [255; 3]
        } else {
            [r, g, b]
        },
        roughness,
        metallic,
        pattern,
        repeat,
    }
}
pub fn surface(w: &World, id: Entity) -> Finish {
    match w.get::<Appearance>(id) {
        Some(Appearance::Surface(f)) => *f,
        _ => unreachable!("authoring surface required"),
    }
}

pub struct Image {
    pub texture: Arc<TextureData>,
    pub fingerprint: u64,
    pub detail: Option<Arc<TextureData>>,
    detail_hash: Option<u64>,
}

impl Image {
    pub(super) fn load(dir: &Path, use_detail: bool) -> Result<Self> {
        let mut img = Self::read(dir, "Albedo.bmp")?;
        if use_detail {
            let path = dir.with_file_name("Assets").join("Relief.bmp");
            match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
                Ok(_) => {
                    let map = Self::read(dir, "Relief.bmp")?;
                    let tex = map.texture;
                    if tex.width() != img.texture.width() || tex.height() != img.texture.height() {
                        return Err(
                            "Relief.bmp et Albedo.bmp doivent avoir les mêmes dimensions".into(),
                        );
                    }
                    img.detail = Some(TextureData::new_rgba8(
                        tex.width(),
                        tex.height(),
                        tex.rgba8().to_vec(),
                        TextureColorSpace::Linear,
                    )?);
                    img.detail_hash = Some(map.fingerprint);
                }
            }
        }
        Ok(img)
    }
    fn read(dir: &Path, name: &str) -> Result<Self> {
        let folder = dir.with_file_name("Assets");
        let path = folder.join(name);
        if !folder.symlink_metadata()?.is_dir() || !path.symlink_metadata()?.is_file() {
            return Err(format!("Assets/{name} absent ou invalide").into());
        }
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(4_194_305)
            .read_to_end(&mut data)?;
        Self::decode(&data)
    }

    fn decode(b: &[u8]) -> Result<Self> {
        if b.len() < 54 || b.len() > 4_194_304 || &b[..2] != b"BM" {
            return Err("BMP invalide".into());
        }
        let field = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let offset = field(10) as usize;
        let width = field(18);
        let height = field(22);
        if field(14) != 40
            || offset < 54
            || field(26) != 0x00180001
            || field(30) != 0
            || !(1..=1024).contains(&width)
            || !(1..=1024).contains(&height)
        {
            return Err("BMP 24 bits non compressé requis".into());
        }
        let stride = (width as usize * 3).next_multiple_of(4);
        let length = stride * height as usize;
        let pixels = b
            .get(offset..)
            .and_then(|b| b.get(..length))
            .ok_or("BMP tronqué")?;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in pixels.chunks_exact(stride).rev() {
            for c in row[..width as usize * 3].chunks_exact(3) {
                rgba.extend_from_slice(&[c[2], c[1], c[0], 255]);
            }
        }
        Ok(Self {
            texture: TextureData::new_rgba8(width, height, rgba, TextureColorSpace::Srgb)?,
            detail: None,
            detail_hash: None,
            fingerprint: assets::fingerprint(0xcbf29ce484222325, b),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    scene_ron: String,
    surfaces: Vec<Finish>,
    #[serde(default)]
    roles: Vec<BodyRole>,
    sun: Sun,
    image: Option<u64>,
    #[serde(default)]
    detail: Option<u64>,
}
const HEADER: &str = "// Extrem Studio 8\n";
const V5: &str = "// Extrem Studio 5\n";
const V4: &str = "// Extrem Studio 4\n";
pub fn encode(app: &Studio, w: &World) -> Result<String> {
    let surfaces: Vec<_> = app.scene.roots.iter().map(|&id| surface(w, id)).collect();
    let image = if surfaces.iter().any(|f| f.pattern == 5) {
        let current = app.image.as_ref().ok_or("texture absente")?;
        let disk = Image::load(&app.dir, current.detail.is_some())?;
        if current.fingerprint != disk.fingerprint || current.detail_hash != disk.detail_hash {
            return Err("Albedo.bmp ou Relief.bmp modifié".into());
        }
        Some(current.fingerprint)
    } else {
        None
    };
    let doc = Document {
        scene_ron: app.scene.to_ron(w)?,
        surfaces,
        roles: app
            .scene
            .roots
            .iter()
            .map(|&id| *w.get::<BodyRole>(id).unwrap())
            .collect(),
        sun: app.sun_settings(w),
        image,
        detail: image.and_then(|_| app.image.as_ref()?.detail_hash),
    };
    let text = format!(
        "{HEADER}{}",
        ron::ser::to_string_pretty(&doc, ron::ser::PrettyConfig::default())?
    );
    if text.len() > 1_048_576 {
        return Err("document trop grand".into());
    }
    Ok(text)
}

pub fn decode(
    w: &mut World,
    data: &str,
    limits: extrem_engine::SceneLoadLimits,
    dir: &Path,
) -> Result<Scene> {
    let Some(body) = data
        .strip_prefix(HEADER)
        .or_else(|| data.strip_prefix(V5))
        .or_else(|| data.strip_prefix(V4))
    else {
        return Ok(Scene::from_ron_with_limits(data, w, limits)?);
    };
    let doc: Document = ron::from_str(body)?;
    let scene = Scene::from_ron_with_limits(&doc.scene_ron, w, limits)?;
    if doc.surfaces.len() != scene.roots.len()
        || (!data.starts_with(V4) && doc.roles.len() != scene.roots.len())
        || (doc.detail.is_some() && (!data.starts_with(HEADER) || doc.image.is_none()))
        || (data.starts_with(V4) && !doc.roles.is_empty())
        || !Appearance::Light(doc.sun).valid()
        || doc.image.is_some() != doc.surfaces.iter().any(|s| s.pattern == 5)
    {
        return Err("paramètres incohérents".into());
    }
    if let Some(expected) = doc.image {
        let img = Image::load(dir, doc.detail.is_some())?;
        if img.fingerprint != expected || img.detail_hash != doc.detail {
            return Err("Albedo.bmp ou Relief.bmp modifié".into());
        }
        w.insert_resource(img);
    }
    for (&id, role) in scene.roots.iter().zip(doc.roles) {
        w.insert(id, role)?;
    }
    for (&id, finish) in scene.roots.iter().zip(doc.surfaces) {
        let a = Appearance::Surface(finish);
        if !a.valid() {
            return Err("matériau invalide".into());
        }
        w.insert(id, a)?;
    }
    w.insert_resource(doc.sun);
    Ok(scene)
}

fn step(n: u8, delta: i32, lo: u8, hi: u8) -> u8 {
    (i32::from(n) + delta).clamp(i32::from(lo), i32::from(hi)) as u8
}
impl Studio {
    pub fn sun_settings(&self, w: &World) -> Sun {
        match w.get::<Appearance>(self.sun) {
            Some(Appearance::Light(s)) => *s,
            _ => unreachable!("directional light required"),
        }
    }
    pub(super) fn apply_material_graph(
        &mut self,
        w: &mut World,
        graph: &super::material_lab::Graph,
    ) -> Result<()> {
        if self.project.is_none() {
            return Err("Ouvrez d’abord un projet nommé".into());
        }
        self.check_access(Action::Tune(5, 0))?;
        let entity = self.editor.selection.ok_or("Sélectionnez un objet")?;
        if !self.scene.roots.contains(&entity) || w.get::<MeshInstance>(entity).is_none() {
            return Err("Sélectionnez un objet de la scène".into());
        }
        let mut f = surface(w, entity);
        f.pattern = 5;
        let dir = self.dir.clone();
        let image = super::material_bake::with_scene_maps(graph, &dir, || {
            let image = Image::load(&dir, true)?;
            self.editor.apply(
                w,
                EditorCommand::SetAppearance {
                    entity,
                    value: Appearance::Surface(f),
                },
            )?;
            Ok(image)
        })?;
        self.image = Some(image);
        Ok(())
    }

    pub fn tune(&mut self, w: &mut World, field: usize, d: i32) -> Result<()> {
        let (entity, value) = if field >= 7 {
            let mut s = self.sun_settings(w);
            match field {
                7 => {
                    s.azimuth = ((i32::from(s.azimuth) + 15 * d + 180).rem_euclid(360) - 180) as i16
                }
                8 => s.elevation = step(s.elevation, d * 5, 5, 90),
                9 => s.intensity = step(s.intensity, d * 2, 0, 100),
                10 => s.ambient = step(s.ambient, d * 4, 0, 100),
                11 => s.shadows = !s.shadows,
                _ => return Err("commande inconnue".into()),
            }
            (self.sun, Appearance::Light(s))
        } else {
            let id = self.editor.selection.ok_or("sélectionnez un objet")?;
            let mut f = surface(w, id);
            match field {
                0..=2 => f.rgb[field] = step(f.rgb[field], d * 10, 0, 255),
                3 => f.roughness = step(f.roughness, d * 5, 8, 100),
                4 => f.metallic = step(f.metallic, d * 5, 0, 100),
                5 => {
                    f.pattern = (i32::from(f.pattern) + d).rem_euclid(6) as u8;
                    if f.pattern == 5 && self.image.is_none() {
                        match Image::load(&self.dir, true) {
                            Ok(img) => self.image = Some(img),
                            Err(_) => {
                                f.pattern = if d > 0 { 0 } else { 4 };
                                self.status =
                                    "Vérifiez Albedo.bmp et Relief.bmp dans Assets".into();
                            }
                        }
                    }
                }
                6 => f.repeat = step(f.repeat, d, 1, 120),
                _ => unreachable!(),
            }
            (id, Appearance::Surface(f))
        };
        if w.get::<Appearance>(entity) != Some(&value) {
            self.editor
                .apply(w, EditorCommand::SetAppearance { entity, value })?;
        }
        Ok(())
    }

    pub fn sync_lighting(&self, w: &mut World) -> Result<()> {
        for &id in &self.scene.roots {
            let f = surface(w, id);
            let mat = PbrMaterial {
                roughness: f32::from(f.roughness) / 100.,
                metallic: f32::from(f.metallic) / 100.,
                repeat: f32::from(f.repeat) / 10.,
                pattern: if f.pattern == 0
                    && Arc::ptr_eq(&w.get::<MeshInstance>(id).unwrap().geometry, &self.olive)
                {
                    SurfacePattern::Foliage
                } else {
                    PATTERNS[f.pattern as usize]
                },
            };
            if w.get::<PbrMaterial>(id) != Some(&mat) {
                w.insert(id, mat)?;
            }
            let [r, g, b] = f.rgb.map(|n| (f32::from(n) / 255.).powf(2.2));
            w.get_mut::<MeshInstance>(id).unwrap().color = [r, g, b, 1.];
        }
        let sun = self.sun_settings(w);
        let (sa, ca) = f32::from(sun.azimuth).to_radians().sin_cos();
        let (se, ce) = f32::from(sun.elevation).to_radians().sin_cos();
        let light = w.get_mut::<DirectionalLight>(self.sun).unwrap();
        light.direction_to_light = Vec3::new(sa * ce, se, ca * ce);
        light.intensity = f32::from(sun.intensity) / 10.;
        light.ambient = f32::from(sun.ambient) / 100.;
        light.color = [1., 0.95, 0.87];
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bitmap_rows_channels_and_bounds() {
        let mut b = [0u8; 62];
        b[0..2].copy_from_slice(b"BM");
        b[10] = 54;
        b[14] = 40;
        b[18] = 1;
        b[22] = 2;
        b[26] = 1;
        b[28] = 24;
        b[54..].copy_from_slice(&[1, 2, 3, 0, 10, 20, 30, 0]);
        assert_eq!(
            Image::decode(&b).unwrap().texture.rgba8(),
            &[30, 20, 10, 255, 3, 2, 1, 255]
        );
        assert!(Image::decode(&b[..61]).is_err());
        b[21] = 1;
        assert!(Image::decode(&b).is_err());
    }
}
