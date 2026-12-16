use super::*;
use extrem_gpu::{PbrMaterial, SurfacePattern, TextureColorSpace, TextureData};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

const NAMES: [&str; 6] = ["Uni", "Bois", "Dalles", "Pierre", "Eau", "BMP"];
const PATTERNS: [SurfacePattern; 6] = [
    SurfacePattern::Plain,
    SurfacePattern::Wood,
    SurfacePattern::Tile,
    SurfacePattern::Stone,
    SurfacePattern::Water,
    SurfacePattern::Image,
];

pub fn label(finish: Finish) -> &'static str {
    const GRAPHS: [&str; extrem_scene::PROCEDURAL_SLOTS] = [
        "Graphe 1", "Graphe 2", "Graphe 3", "Graphe 4", "Graphe 5", "Graphe 6", "Graphe 7",
        "Graphe 8",
    ];
    finish
        .procedural_slot()
        .map_or_else(|| NAMES[finish.pattern as usize], |i| GRAPHS[i])
}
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lamp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<Rectangle>,
    pub spot: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
    pub lumens: u16,
    pub range: u8,
    pub cone: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LampKind {
    Point,
    Spot,
    Rectangle,
}

/// Width and height in quarter metres. Independent from marker gizmo scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rectangle {
    pub width: u8,
    pub height: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum ShadowQuality {
    #[default]
    Standard,
    Cascades,
    Contact,
}

impl ShadowQuality {
    pub fn next(self) -> Self {
        match self {
            Self::Standard => Self::Cascades,
            Self::Cascades => Self::Contact,
            Self::Contact => Self::Standard,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Cascades => "Cascades",
            Self::Contact => "Cascades + contact",
        }
    }

    fn settings(self, sun_enabled: bool) -> Option<extrem_gpu::ShadowCascades> {
        if !sun_enabled || self == Self::Standard {
            return None;
        }
        Some(extrem_gpu::ShadowCascades {
            count: 3,
            resolution: 1024,
            contact: (self == Self::Contact).then(extrem_gpu::ContactShadows::default),
            ..Default::default()
        })
    }

    pub fn upload(self, gpu: &mut extrem_gpu::MeshRenderer, sun_enabled: bool) -> Result<()> {
        let cascades = self.settings(sun_enabled);
        gpu.set_geometry_buffers(cascades.is_some_and(|s| s.contact.is_some()))?;
        gpu.set_shadow_cascades(cascades)?;
        Ok(())
    }
}

impl Lamp {
    pub(super) fn kind(self) -> LampKind {
        if self.rect.is_some() {
            LampKind::Rectangle
        } else if self.spot {
            LampKind::Spot
        } else {
            LampKind::Point
        }
    }

    fn valid(self) -> bool {
        (!self.shadow || self.spot)
            && (100..=20_000).contains(&self.lumens)
            && (1..=64).contains(&self.range)
            && (10..=80).contains(&self.cone)
            && self.rect.is_none_or(|r| {
                let w = u32::from(r.width);
                let h = u32::from(r.height);
                !self.spot
                    && (1..=64).contains(&w)
                    && (1..=64).contains(&h)
                    && w * w + h * h < (8 * u32::from(self.range)).pow(2)
            })
    }

    fn gpu(self, t: Transform) -> extrem_gpu::LocalLight {
        let p = t.translation;
        let mut light =
            extrem_gpu::LocalLight::point([p.x, p.y, p.z], self.lumens.into(), self.range.into());
        if let Some(r) = self.rect {
            let right = t.rotation.rotate_vec3(Vec3::X);
            let up = t.rotation.rotate_vec3(Vec3::Y);
            light.kind = extrem_gpu::LocalLightKind::Rect {
                right: [right.x, right.y, right.z],
                up: [up.x, up.y, up.z],
                width: f32::from(r.width) / 4.,
                height: f32::from(r.height) / 4.,
            };
        } else if self.spot {
            let axis = t.rotation.rotate_vec3(Vec3::Z);
            let outer = f32::from(self.cone).to_radians();
            light.kind = extrem_gpu::LocalLightKind::Spot {
                axis: [axis.x, axis.y, axis.z],
                inner: outer * 0.65,
                outer,
            };
        }
        light.shadow = self.shadow.then_some(0);
        light
    }
}

pub(super) fn local_lights(w: &World, scene: &Scene) -> Option<extrem_gpu::LocalLights> {
    let lights = scene
        .roots
        .iter()
        .filter_map(|&id| {
            let lamp = w.get::<Lamp>(id)?;
            let t = w.get::<Transform>(id)?;
            visible(w, id).then(|| lamp.gpu(*t))
        })
        .collect::<Vec<_>>();
    (!lights.is_empty()).then_some(extrem_gpu::LocalLights {
        lights,
        ..Default::default()
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    scene_ron: String,
    surfaces: Vec<Finish>,
    #[serde(default)]
    roles: Vec<BodyRole>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lamps: Vec<(usize, Lamp)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    character_links: Vec<(usize, extrem_scene::CharacterLink)>,
    sun: Sun,
    image: Option<u64>,
    #[serde(default)]
    detail: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    graph_slots: Vec<(u8, u64)>,
}
const HEADER: &str = "// Extrem Studio 9\n";
const V8: &str = "// Extrem Studio 8\n";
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
    let graph_slots = app.procedural.references(&app.dir, &surfaces)?;
    let character_links: Vec<_> = app
        .scene
        .roots
        .iter()
        .enumerate()
        .filter_map(|(i, &id)| {
            w.get::<extrem_scene::CharacterLink>(id)
                .copied()
                .map(|link| (i, link))
        })
        .collect();
    let header = if graph_slots.is_empty() && character_links.is_empty() {
        V8
    } else {
        HEADER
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
        lamps: app
            .scene
            .roots
            .iter()
            .enumerate()
            .filter_map(|(i, &id)| w.get::<Lamp>(id).copied().map(|lamp| (i, lamp)))
            .collect(),
        character_links,
        sun: app.sun_settings(w),
        image,
        detail: image.and_then(|_| app.image.as_ref()?.detail_hash),
        graph_slots,
    };
    let text = format!(
        "{header}{}",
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
        .or_else(|| data.strip_prefix(V8))
        .or_else(|| data.strip_prefix(V5))
        .or_else(|| data.strip_prefix(V4))
    else {
        return Ok(Scene::from_ron_with_limits(data, w, limits)?);
    };
    let doc: Document = ron::from_str(body)?;
    let scene = Scene::from_ron_with_limits(&doc.scene_ron, w, limits)?;
    if doc.surfaces.len() != scene.roots.len()
        || (!data.starts_with(V4) && doc.roles.len() != scene.roots.len())
        || (doc.detail.is_some()
            && (!(data.starts_with(HEADER) || data.starts_with(V8)) || doc.image.is_none()))
        || (!data.starts_with(HEADER)
            && (!doc.graph_slots.is_empty() || doc.surfaces.iter().any(|f| f.pattern > 5)))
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
    let procedural = super::procedural_slots::Slots::load(dir, &doc.graph_slots, &doc.surfaces)?;
    w.insert_resource(procedural);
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
    if doc.lamps.iter().filter(|(_, l)| l.shadow).count() > 1
        || doc.lamps.len() > 64
        || !doc.lamps.windows(2).all(|p| p[0].0 < p[1].0)
    {
        return Err("Index des lumières locales invalide".into());
    }
    for (index, lamp) in doc.lamps {
        let id = *scene.roots.get(index).ok_or("Lumière hors de la scène")?;
        if !lamp.valid() || w.get::<BodyRole>(id) != Some(&BodyRole::Decoration) {
            return Err("Lumière locale invalide".into());
        }
        w.insert(id, lamp)?;
    }
    if (!data.starts_with(HEADER) && !doc.character_links.is_empty())
        || doc.character_links.len() > scene.roots.len()
        || !doc.character_links.windows(2).all(|p| p[0].0 < p[1].0)
    {
        return Err("Index des personnages liés invalide".into());
    }
    for (index, link) in doc.character_links {
        let id = *scene
            .roots
            .get(index)
            .ok_or("Personnage hors de la scène")?;
        w.insert(id, link)?;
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
        if w.get::<extrem_engine::ImportedMeshProxy>(entity).is_some() {
            return Err("Cet objet utilise les matériaux associés à son maillage importé".into());
        }
        let mut f = surface(w, entity);
        // Keep texture colours unchanged until the author adjusts the tint.
        f.rgb = [255; 3];
        f.roughness = 100;
        f.metallic = 100;
        let editor = &mut self.editor;
        self.procedural.apply(&self.dir, graph, |slot| {
            f.pattern = extrem_scene::PROCEDURAL_PATTERN_BASE + slot;
            let value = Appearance::Surface(f);
            if w.get::<Appearance>(entity) != Some(&value) {
                editor.apply(w, EditorCommand::SetAppearance { entity, value })?;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn add_lamp(&mut self, w: &mut World, kind: LampKind, t: Transform) -> Result<()> {
        self.insert_lamp(
            w,
            Lamp {
                spot: kind == LampKind::Spot,
                shadow: false,
                rect: (kind == LampKind::Rectangle).then_some(Rectangle {
                    width: 8,
                    height: 4,
                }),
                lumens: 1500,
                range: 12,
                cone: 35,
            },
            t,
        )
    }
    pub(super) fn insert_lamp(&mut self, w: &mut World, lamp: Lamp, t: Transform) -> Result<()> {
        if self.scene.roots.len() >= MAX || w.iter::<Lamp>().count() >= 64 || !model::valid(t) {
            return Err("Limite des lumières locales".into());
        }
        let name = match lamp.kind() {
            LampKind::Point => "Lumière ponctuelle",
            LampKind::Spot => "Spot",
            LampKind::Rectangle => "Panneau lumineux",
        };
        let id = self.scene.spawn_entity(w, name, t)?;
        model::mesh(w, id, &self.cube, 0xffcb70)?;
        w.insert(id, BodyRole::Decoration)?;
        w.insert(id, lamp)?;
        self.clear_history(w);
        self.editor.selection = Some(id);
        self.shading = true;
        self.hide_inspector = false;
        self.scroll = self.scene.roots.len() - 1;
        self.status = "Lumière placée / Inspecteur : flux et portée".into();
        Ok(())
    }

    pub fn tune(&mut self, w: &mut World, field: usize, d: i32) -> Result<()> {
        if field == 17 {
            let id = self.editor.selection.ok_or("Sélectionnez un spot")?;
            let lamp = w.get::<Lamp>(id).copied().ok_or("Sélectionnez un spot")?;
            if !lamp.spot {
                return Err("Seuls les spots projettent une ombre locale".into());
            }
            if !lamp.shadow && w.iter::<Lamp>().any(|(_, l)| l.shadow) {
                return Err("Un seul spot avec ombres par scène".into());
            }
            w.get_mut::<Lamp>(id).unwrap().shadow = !lamp.shadow;
            return Ok(());
        }
        if (12..=16).contains(&field) {
            let id = self.editor.selection.ok_or("Sélectionnez une lumière")?;
            let lamp = w.get_mut::<Lamp>(id).ok_or("Sélectionnez une lumière")?;
            let mut candidate = *lamp;
            match field {
                12 => {
                    candidate.lumens = (i32::from(lamp.lumens) + 100 * d).clamp(100, 20_000) as u16
                }
                13 => candidate.range = step(lamp.range, d, 1, 64),
                14 => candidate.cone = step(lamp.cone, 5 * d, 10, 80),
                15 | 16 => {
                    let rect = candidate
                        .rect
                        .as_mut()
                        .ok_or("Sélectionnez un panneau lumineux")?;
                    let dim = if field == 15 {
                        &mut rect.width
                    } else {
                        &mut rect.height
                    };
                    *dim = step(*dim, d, 1, 64);
                }
                _ => unreachable!(),
            }
            if !candidate.valid() {
                return Err("La portée doit dépasser la demi-diagonale du panneau".into());
            }
            *lamp = candidate;
            return Ok(());
        }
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
                    let choices: Vec<u8> = (0..extrem_scene::PROCEDURAL_PATTERN_BASE)
                        .chain(
                            self.procedural
                                .choices()
                                .map(|i| extrem_scene::PROCEDURAL_PATTERN_BASE + i as u8),
                        )
                        .collect();
                    let index = choices
                        .iter()
                        .position(|&p| p == f.pattern)
                        .unwrap_or_default();
                    f.pattern =
                        choices[(index as i32 + d).rem_euclid(choices.len() as i32) as usize];
                    if f.procedural_slot().is_some() {
                        if w.get::<extrem_engine::ImportedMeshProxy>(id).is_some() {
                            return Err(
                                "Cet objet utilise les matériaux associés à son maillage importé"
                                    .into(),
                            );
                        }
                        f.rgb = [255; 3];
                        f.roughness = 100;
                        f.metallic = 100;
                    }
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
            self.apply_edit(w, EditorCommand::SetAppearance { entity, value })?;
        }
        Ok(())
    }

    pub fn sync_lighting(&self, w: &mut World) -> Result<()> {
        for &id in &self.scene.roots {
            if w.get::<Lamp>(id).is_some() {
                // The editor marker is not a physical occluder, especially
                // for its own light, and is omitted entirely in F5.
                w.remove::<PbrMaterial>(id)?;
                continue;
            }
            let f = surface(w, id);
            let mat = PbrMaterial {
                roughness: f32::from(f.roughness) / 100.,
                metallic: f32::from(f.metallic) / 100.,
                repeat: f32::from(f.repeat) / 10.,
                pattern: if let Some(slot) = f.procedural_slot() {
                    SurfacePattern::Procedural(slot as u8)
                } else if f.pattern == 0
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

#[cfg(test)]
mod local_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn solar_profiles_use_the_native_cascades_and_contact_only_when_enabled() -> Result<()> {
        use ShadowQuality::{Cascades, Contact, Standard};
        assert_eq!(ShadowQuality::default(), Standard);
        assert!(Standard.settings(true).is_none());
        assert_eq!(Standard.next(), Cascades);
        assert_eq!(Cascades.next(), Contact);
        assert_eq!(Contact.next(), Standard);
        let cascades = Cascades.settings(true).ok_or("cascades")?;
        let contact = Contact.settings(true).ok_or("contact")?;
        cascades.validate()?;
        contact.validate()?;
        assert_eq!(cascades.count, 3);
        assert_eq!(cascades.resolution, 1024);
        assert!(cascades.contact.is_none());
        assert!(contact.contact.is_some());
        assert!(Contact.settings(false).is_none());
        assert!(Cascades.settings(false).is_none());
        Ok(())
    }

    #[test]
    fn spot_shadow_from_inspector_persists_and_respects_the_budget() -> Result<()> {
        let path = PathBuf::new();
        let mut world = World::new();
        let mut studio = Studio::install(&mut world, Scene::new("Studio 1"), path.clone())?;
        let size = Vec3::new(1440., 900., 48.);
        let mouse = studio
            .orbit
            .project(Vec3::new(0., 0., 1.), size)
            .ok_or("projection")?;
        for _ in 0..2 {
            studio.action(&mut world, Action::PlaceLight(LampKind::Spot))?;
            studio.pointer_click(
                &mut world,
                pointer::Mode::Light(LampKind::Spot),
                mouse,
                size,
                true,
            )?;
        }
        let second = studio.editor.selection.ok_or("sélection")?;
        let first = studio.scene.roots[studio.scene.roots.len() - 2];
        studio.editor.selection = Some(first);
        let mut ui = ui::Ui::new();
        let click = Vec3::new(1300., 305., 0.);
        ui.paint(&studio, &world, size, click);
        let action = ui.hit(click).ok_or("bouton ombre")?;
        assert_eq!(action, Action::Tune(17, 1));
        studio.action(&mut world, action)?;
        assert!(!world.get::<Lamp>(second).unwrap().shadow);
        studio.editor.selection = Some(second);
        assert!(studio.action(&mut world, action).is_err());
        let lights = local_lights(&world, &studio.scene).ok_or("lampes")?;
        assert_eq!(lights.lights[0].shadow, Some(0));
        assert_eq!(lights.lights[1].shadow, None);
        lights.validate()?;
        studio.sync_lighting(&mut world)?;
        assert!(world.get::<PbrMaterial>(first).is_none());
        let data = encode(&studio, &world)?;
        let mut reloaded = World::new();
        let scene = decode(&mut reloaded, &data, Default::default(), &path)?;
        let reopened = Studio::install(&mut reloaded, scene, path)?;
        assert_eq!(local_lights(&reloaded, &reopened.scene), Some(lights));
        Ok(())
    }

    #[test]
    fn editor_light_placement_roundtrip_preserves_native_settings() -> Result<()> {
        let path = PathBuf::new();
        let mut world = World::new();
        let scene = Scene::new("Studio 1");
        let mut studio = Studio::install(&mut world, scene, path.clone())?;
        let size = Vec3::new(1440., 900., 48.);
        let mouse = studio
            .orbit
            .project(Vec3::new(0., 0., 1.), size)
            .ok_or("projection")?;
        for kind in [LampKind::Point, LampKind::Spot, LampKind::Rectangle] {
            studio.action(&mut world, Action::PlaceLight(kind))?;
            studio.pointer_click(&mut world, pointer::Mode::Light(kind), mouse, size, true)?;
            studio.tune(&mut world, 12, 1)?;
            studio.tune(&mut world, 13, 1)?;
        }
        let lights = local_lights(&world, &studio.scene).ok_or("lumières")?;
        lights.validate()?;
        assert_eq!(lights.lights.len(), 3);
        studio.tune(&mut world, 15, 1)?;
        studio.tune(&mut world, 16, -1)?;
        let lights = local_lights(&world, &studio.scene).ok_or("lumières")?;
        assert!(matches!(
            lights.lights[2].kind,
            extrem_gpu::LocalLightKind::Rect {
                width: 2.25,
                height: 0.75,
                ..
            }
        ));
        let packed = lights.lights[2].packed();
        assert!(packed[9] < -0.999);
        for _ in 0..11 {
            studio.tune(&mut world, 13, -1)?;
        }
        let before = local_lights(&world, &studio.scene).ok_or("lumières")?;
        assert!(studio.tune(&mut world, 13, -1).is_err());
        assert_eq!(local_lights(&world, &studio.scene), Some(before.clone()));
        let lights = before;
        assert!(matches!(
            lights.lights[1].kind,
            extrem_gpu::LocalLightKind::Spot { .. }
        ));
        assert_eq!(lights.lights[0].range, 13.);
        let bytes = encode(&studio, &world)?;
        let mut copy = World::new();
        let scene = decode(&mut copy, &bytes, Default::default(), &path)?;
        let reopened = Studio::install(&mut copy, scene, path.clone())?;
        assert_eq!(local_lights(&copy, &reopened.scene), Some(lights));
        assert_eq!(encode(&reopened, &copy)?, bytes);
        reopened.sync_lighting(&mut copy)?;
        let (_, playing) = play::Session::start(&reopened, &copy)?;
        assert_eq!(playing.iter::<Lamp>().count(), 0);
        let invalid_panel = bytes.replace("width: 9", "width: 0");
        assert_ne!(invalid_panel, bytes);
        assert!(decode(&mut World::new(), &invalid_panel, Default::default(), &path).is_err());
        let invalid = bytes.replace("lumens: 1600", "lumens: 0");
        assert_ne!(invalid, bytes);
        assert!(decode(&mut World::new(), &invalid, Default::default(), &path).is_err());
        Ok(())
    }
}
