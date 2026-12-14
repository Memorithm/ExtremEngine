use super::*;
use extrem_math::Quat;
use std::io::{Read, Write};
use std::path::Path;

pub const MATERIALS: [(&str, u32); 7] = [
    ("Béton", 0xe7e1d5),
    ("Acier", 0x344358),
    ("Verre", 0x39798b),
    ("Bois", 0xc07b49),
    ("Eau", 0x32c7d4),
    ("Végétation", 0x68a886),
    ("Terre", 0x9ca9a1),
];

pub fn material(name: &str) -> usize {
    MATERIALS
        .iter()
        .position(|(prefix, _)| name.starts_with(prefix))
        .unwrap_or(0)
}

pub fn mesh(world: &mut World, id: Entity, cube: &Arc<MeshData>, color: u32) -> Result<()> {
    let [_, r, g, b] = color.to_be_bytes();
    world.insert(
        id,
        MeshInstance {
            geometry: cube.clone(),
            color: [r, g, b, 255].map(|v| f32::from(v) / 255.0),
            shininess: 0.0,
        },
    )?;
    Ok(())
}

pub fn valid(t: Transform) -> bool {
    let p = t.translation;
    let s = t.scale;
    t.is_valid()
        && t.rotation.is_normalized(0.001)
        && [p.x, p.y, p.z].iter().all(|v| v.abs() <= 100.0)
        && [s.x, s.y, s.z].iter().all(|v| (0.01..=100.0).contains(v))
}

pub fn pavilion(world: &mut World) -> Result<Scene> {
    let mut scene = Scene::new("Studio 1");
    let mut add = |mat: usize, p: [f32; 3], s: [f32; 3]| -> Result<()> {
        let name = format!("{} {:02}", MATERIALS[mat].0, scene.roots.len() + 1);
        let t = Transform {
            translation: Vec3::new(p[0], p[1], p[2]),
            scale: Vec3::new(s[0], s[1], s[2]),
            ..Transform::IDENTITY
        };
        scene.spawn_entity(world, name, t)?;
        Ok(())
    };
    add(6, [0.0, -0.26, 0.0], [13.0, 0.5, 10.0])?;
    add(0, [0.0, 0.11, 0.0], [11.3, 0.22, 8.5])?;
    add(1, [-0.4, 0.37, -1.3], [9.4, 0.3, 4.7])?;
    add(2, [-0.4, 1.67, -1.5], [8.6, 2.3, 3.8])?;
    add(0, [-0.4, 2.98, -1.3], [9.8, 0.32, 5.1])?;
    add(3, [2.82, 1.69, 0.54], [2.0, 2.33, 0.33])?;
    add(3, [-3.92, 1.69, 0.54], [1.5, 2.33, 0.33])?;
    add(1, [-0.4, 2.77, -1.3], [9.58, 0.12, 4.96])?;
    add(4, [-1.2, 0.25, 2.8], [7.9, 0.07, 2.35])?;
    add(3, [4.1, 0.26, 2.8], [2.4, 0.08, 2.35])?;
    for i in 0..5 {
        add(1, [-3.0 + i as f32 * 1.14, 1.65, 0.44], [0.06, 2.33, 0.08])?;
    }
    for i in 0..8 {
        add(3, [1.95 + i as f32 * 0.25, 1.65, 0.77], [0.09, 2.33, 0.16])?;
    }
    for i in 0..4 {
        add(1, [3.96, 1.65, -3.3 + i as f32 * 1.2], [0.09, 2.33, 0.06])?;
    }
    for (x, z, h) in [
        (-5.6, -2.8, 2.6),
        (-5.6, 1.0, 1.9),
        (5.4, -2.2, 2.9),
        (5.5, -0.8, 1.8),
    ] {
        add(3, [x, 0.85, z], [0.18, 1.4, 0.18])?;
        add(5, [x, h * 0.5 + 1.0, z], [1.12, h, 1.1])?;
    }
    Ok(scene)
}

pub fn save(dir: &Path, scene: &Scene, world: &World) -> Result<String> {
    let data = scene.to_ron(world)?;
    std::fs::create_dir_all(dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let name = format!("studio-{stamp}.ron");
    let path = dir.join(&name);
    let mut file = std::fs::File::create_new(&path)?;
    if let Err(e) = file
        .write_all(data.as_bytes())
        .and_then(|_| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e.into());
    }
    Ok(name)
}

pub fn latest(dir: &Path) -> Result<(World, Scene)> {
    let path = std::fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .map(|e| e.path())
        .filter_map(|path| {
            let time = path
                .file_name()?
                .to_str()?
                .strip_prefix("studio-")?
                .strip_suffix(".ron")?
                .parse::<u128>()
                .ok()?;
            Some((time, path))
        })
        .max()
        .map(|(_, path)| path)
        .ok_or("aucune version")?;
    let mut data = String::new();
    std::fs::File::open(path)?
        .take(1_048_577)
        .read_to_string(&mut data)?;
    if data.len() > 1_048_576 {
        return Err("fichier trop grand".into());
    }
    let mut world = World::new();
    let limits = extrem_engine::SceneLoadLimits::new(1_048_576, 88, MAX, 0)?;
    let scene = Scene::from_ron_with_limits(&data, &mut world, limits)?;
    if scene.name != "Studio 1"
        || scene.roots.len() > MAX
        || world.entity_count() != scene.roots.len()
        || scene.roots.iter().any(|id| {
            !world.get::<Transform>(*id).is_some_and(|t| valid(*t))
                || world
                    .get::<Name>(*id)
                    .is_none_or(|n| n.0.chars().count() > 22)
        })
    {
        return Err("scène incompatible".into());
    }
    Ok((world, scene))
}

pub struct Orbit {
    pub center: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            center: Vec3::new(0.0, 1.0, 0.0),
            yaw: 0.54,
            pitch: 0.54,
            zoom: 1.0,
        }
    }
}

impl Orbit {
    pub fn basis(&self) -> Quat {
        Quat::from_euler(-self.pitch, self.yaw, 0.0)
    }

    pub fn project(&self, v: Vec3, size: Vec3) -> Vec3 {
        let local = self.basis().inverse().rotate_vec3(v - self.center);
        Vec3::new(
            size.x * 0.5 + local.x * size.z,
            size.y * 0.5 - local.y * size.z,
            0.0,
        )
    }

    pub fn pick(&self, cursor: Vec3, size: Vec3, t: Transform) -> Option<f32> {
        let ray = Vec3::new(
            (cursor.x - size.x * 0.5) / size.z,
            (size.y * 0.5 - cursor.y) / size.z,
            500.0,
        );
        let inv = t.rotation.inverse();
        let start = inv.rotate_vec3(self.center + self.basis().rotate_vec3(ray) - t.translation);
        let dir = inv.rotate_vec3(self.basis().rotate_vec3(Vec3::Z * -1.0));
        let (mut lo, mut hi) = (0.1_f32, 1000.0_f32);
        for (p, d, s) in [
            (start.x, dir.x, t.scale.x),
            (start.y, dir.y, t.scale.y),
            (start.z, dir.z, t.scale.z),
        ] {
            if d.abs() < 1e-6 {
                if p.abs() > s * 0.5 {
                    return None;
                }
            } else {
                let a = (-0.5 * s - p) / d;
                let b = (0.5 * s - p) / d;
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
            }
        }
        (lo <= hi).then_some(lo)
    }
}
