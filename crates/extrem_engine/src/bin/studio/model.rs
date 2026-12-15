use super::*;
use std::io::{Read, Write};
use std::path::Path;

pub const MATERIALS: [(&str, u32); 8] = [
    ("Béton", 0xe7e1d5),
    ("Acier", 0x344358),
    ("Verre", 0x39798b),
    ("Bois", 0xc07b49),
    ("Eau", 0x32c7d4),
    ("Végétation", 0x68a886),
    ("Terre", 0x9ca9a1),
    ("Olivier", 0xb3ce75),
];

pub fn material(name: &str) -> usize {
    MATERIALS
        .iter()
        .position(|(prefix, _)| name.starts_with(prefix))
        .unwrap_or(0)
}

pub fn mesh(world: &mut World, id: Entity, cube: &Arc<MeshData>, color: u32) -> Result<()> {
    let [_, r, g, b] = color.to_be_bytes();
    if world.get::<Name>(id).is_some() && world.get::<BodyRole>(id).is_none() {
        world.insert(id, BodyRole::Fixed)?;
    }
    if let Some(name) = world.get::<Name>(id) {
        if world.get::<Appearance>(id).is_none() {
            let finish = if name.0.starts_with('@') {
                Finish {
                    rgb: [255; 3],
                    roughness: 60,
                    metallic: 0,
                    pattern: 0,
                    repeat: 10,
                }
            } else {
                lighting::preset(material(&name.0))
            };
            world.insert(id, Appearance::Surface(finish))?;
        }
    }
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
    add(0, [0.0, 0.16, -1.3125], [11.3, 0.32, 5.875])?;
    add(1, [-0.4, 0.37, -1.3], [9.4, 0.3, 4.7])?;
    add(2, [-0.4, 1.67, -1.5], [8.6, 2.3, 3.8])?;
    add(0, [-0.4, 2.98, -1.3], [9.8, 0.32, 5.1])?;
    add(3, [2.82, 1.69, 0.54], [2.0, 2.33, 0.33])?;
    add(3, [-3.92, 1.69, 0.54], [1.5, 2.33, 0.33])?;
    add(1, [-0.4, 2.77, -1.3], [9.58, 0.12, 4.96])?;
    add(4, [-1.2, 0.25, 2.8], [7.9, 0.07, 2.35])?;
    add(3, [4.1, 0.36, 2.8], [2.4, 0.08, 2.35])?;
    for i in 0..5 {
        add(1, [-3.0 + i as f32 * 1.14, 1.65, 0.44], [0.06, 2.33, 0.08])?;
    }
    for i in 0..8 {
        add(3, [1.95 + i as f32 * 0.25, 1.65, 0.77], [0.09, 2.33, 0.16])?;
    }
    for i in 0..4 {
        add(1, [3.96, 1.65, -3.3 + i as f32 * 1.2], [0.09, 2.33, 0.06])?;
    }
    // Each tree is one instanced mesh. Vary scale and orientation without
    // adding mesh allocations or changing the rest of the root ordering.
    for (x, z, h) in [
        (-5.85, -3.15, 4.7),
        (-5.71, 0.68, 3.8),
        (5.68, -3.1, 4.6),
        (5.74, 0.65, 4.05),
        (-3.82, -4.55, 4.9),
        (-0.74, -4.6, 4.3),
        (2.97, -4.54, 5.2),
        (5.95, 3.6, 2.95),
    ] {
        add(olive::INDEX, [x, h * 0.5, z], [h * 0.82, h, h * 0.82])?;
    }
    // Leave the original root order intact. Four slabs surround the pool
    // instead of one large collider intersecting the entire water volume.
    // All four edges must stand above the mean level to seal grazing views.
    add(0, [0., 0.16, 4.1125], [11.3, 0.32, 0.275])?;
    add(0, [-5.4, 0.16, 2.8], [0.5, 0.32, 2.35])?;
    add(0, [4.2, 0.16, 2.8], [2.9, 0.32, 2.35])?;
    // The bottom and the three treads are ordinary editable tiled solids.
    add(0, [-1.2, 0.005, 2.8], [7.9, 0.03, 2.35])?;
    for (x, top) in [(1.25, 0.09), (1.85, 0.15), (2.45, 0.21)] {
        add(0, [x, (top + 0.02) * 0.5, 2.8], [0.6, top - 0.02, 2.35])?;
    }
    for (i, &id) in scene.roots[27..35].iter().enumerate() {
        world.get_mut::<Transform>(id).unwrap().rotation =
            Quat::from_axis_angle(Vec3::Y, i as f32 * 1.93);
    }
    for (i, &id) in scene.roots[38..].iter().enumerate() {
        let finish = Finish {
            rgb: if i == 0 {
                [141, 213, 218]
            } else {
                [198, 233, 228]
            },
            repeat: 32,
            roughness: 67,
            ..lighting::preset(0)
        };
        world.insert(id, Appearance::Surface(finish))?;
    }
    Ok(scene)
}

/// Editable deep-water variant. The basin bottom stays at Y=0.02 and
/// the four walls grow upwards. All objects are ordinary Studio roots.
pub fn lagoon(world: &mut World) -> Result<Scene> {
    let scene = pavilion(world)?;
    let rise = 2.4;
    for (i, &id) in scene.roots.iter().enumerate() {
        let t = world.get_mut::<Transform>(id).unwrap();
        match i {
            0 | 38 => {}
            1 | 35..=37 => {
                t.scale.y += rise;
                t.translation.y += rise * 0.5;
            }
            39..=41 => {
                let lift = rise * (i - 38) as f32 / 4.;
                t.scale.y += lift;
                t.translation.y += 0.5 * lift;
            }
            _ => t.translation.y += rise,
        }
    }
    Ok(scene)
}

/// Rain courtyard. The terrace shares the pool's mean elevation for
/// planar reflections. The canopy and bench are editable ordinary solids.
pub fn courtyard(world: &mut World) -> Result<Scene> {
    let mut scene = pavilion(world)?;
    let mut add = |m: usize, [x, y, z]: [f32; 3], [w, h, d]: [f32; 3]| -> Result<Entity> {
        let name = format!("{} {:02}", MATERIALS[m].0, scene.roots.len() + 1);
        let id = scene.spawn_entity(
            world,
            name,
            Transform {
                translation: Vec3::new(x, y, z),
                scale: Vec3::new(w, h, d),
                ..Transform::IDENTITY
            },
        )?;
        if m == 0 {
            world.insert(
                id,
                Appearance::Surface(Finish {
                    rgb: [111, 126, 139],
                    roughness: 67,
                    repeat: 12,
                    ..lighting::preset(0)
                }),
            )?;
        }
        Ok(id)
    };
    add(0, [0., 0.135, 8.25], [13., 0.3, 8.])?;
    add(1, [-4.12, 3.23, 7.15], [4.14, 0.17, 4.7])?;
    add(3, [-4.12, 3.11, 7.15], [3.99, 0.07, 4.55])?;
    for x in [-5.87, -2.36] {
        for z in [5.12, 9.18] {
            add(1, [x, 1.715, z], [0.12, 2.86, 0.12])?;
        }
    }
    for i in 0..15 {
        add(3, [-5.87, 1.68, 5.3 + i as f32 * 0.26], [0.19, 2.79, 0.08])?;
    }
    for z in [6.18, 8.12] {
        add(1, [-5.18, 0.4875, z], [0.48, 0.405, 0.09])?;
    }
    for x in [-5.41, -5.24, -5.07, -4.9] {
        add(3, [x, 0.73, 7.15], [0.15, 0.08, 2.54])?;
    }
    for (x, z, h) in [(4.66, 6.45, 4.65), (5.5, 9.28, 3.65), (-5.3, 10.96, 3.2)] {
        add(0, [x, 0.55, z], [1.3, 0.53, 1.3])?;
        add(6, [x, 0.82, z], [1.14, 0.04, 1.14])?;
        add(
            olive::INDEX,
            [x, 0.84 + 0.5 * h, z],
            [0.82 * h, h, 0.82 * h],
        )?;
    }
    let start = add(1, [-0.13, 0.29, 7.55], [0.3, 0.04, 0.3])?;
    world.insert(start, BodyRole::Start)?;
    Ok(scene)
}

pub fn save(app: &Studio, world: &World) -> Result<String> {
    let dir = &app.dir;
    let data = lighting::encode(app, world)?;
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
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !projects::plain(&meta) {
        return Err("Fichier de scène invalide".into());
    }
    let mut data = String::new();
    std::fs::File::open(path)?
        .take(1_048_577)
        .read_to_string(&mut data)?;
    if data.len() > 1_048_576 {
        return Err("fichier trop grand".into());
    }
    let mut world = World::new();
    let limits = extrem_engine::SceneLoadLimits::new(1_048_576, 88, MAX, 0)?;
    let scene = lighting::decode(&mut world, &data, limits, dir)?;
    if !matches!(
        scene.name.as_str(),
        "Studio 1" | "Studio 3" | "Atelier" | "Baie"
    ) || scene.roots.len() > MAX
        || world.entity_count() != scene.roots.len()
        || scene.roots.iter().any(|id| {
            !world.get::<Transform>(*id).is_some_and(|t| valid(*t))
                || world.get::<Name>(*id).is_none_or(|n| {
                    if n.0.starts_with('@') {
                        scene.name != "Studio 3" || n.0.len() > 88
                    } else {
                        n.0.chars().count() > 22
                    }
                })
        })
    {
        return Err("scène incompatible".into());
    }
    Ok((world, scene))
}

/// A long open sightline across water, with a timber jetty and two banks.
pub fn bay(world: &mut World) -> Result<Scene> {
    let mut scene = Scene::new("Baie");
    let mut add = |m: usize, [x, y, z]: [f32; 3], [w, h, d]: [f32; 3]| -> Result<Entity> {
        let name = format!("{} {:02}", MATERIALS[m].0, scene.roots.len() + 1);
        Ok(scene.spawn_entity(
            world,
            name,
            Transform {
                translation: Vec3::new(x, y, z),
                scale: Vec3::new(w, h, d),
                ..Transform::IDENTITY
            },
        )?)
    };
    add(6, [0., -0.18, -8.], [44., 0.36, 34.])?;
    add(4, [0., 1.24, -9.], [36., 0.12, 24.])?;
    add(6, [0., 0.65, 6.], [40., 1.3, 6.])?;
    for side in [-1., 1.] {
        add(6, [side * 19., 0.66, -9.], [2., 1.32, 24.])?;
        for i in 0..5 {
            let z = 1. - i as f32 * 4.8;
            let h = 3.1 + (i as f32 * 2.7 + side).sin();
            add(7, [side * 19., 1.32 + h * 0.5, z], [h, h, h])?;
        }
        for z in [2., 5., 8.] {
            add(3, [side * 1.95, 1.3, z], [0.2, 1.48, 0.2])?;
            add(1, [side * 1.95, 1.94, z], [0.22, 0.09, 0.22])?;
        }
        let x = side * 5.;
        add(7, [x, 3.8, 3.95], [4.4, 5., 4.4])?;
    }
    for i in 0..18 {
        add(3, [0., 1.36, 1.89 + 0.38 * i as f32], [3.75, 0.12, 0.37])?;
    }
    add(6, [0., 0.66, -22.], [40., 1.32, 2.])?;
    for i in 0..9 {
        let x = i as f32 * 1.5 - 15.;
        let h = 2.1 + (i as f32 * 2.4).cos();
        add(7, [x, 1.32 + h * 0.5, -22.], [h, h, h])?;
    }
    let fire = add(1, [-1.38, 1.59, 2.45], [0.68, 0.34, 0.68])?;
    let start = add(1, [0., 1.42, 3.27], [0.3, 0.04, 0.3])?;
    world.insert(fire, BodyRole::Hearth)?;
    world.insert(start, BodyRole::Start)?;
    Ok(scene)
}

/// Outdoor materials yard. Every surface and drop is an editable root.
pub fn workshop(world: &mut World) -> Result<Scene> {
    let mut scene = Scene::new("Atelier");
    let mut add =
        |m: usize, [x, y, z]: [f32; 3], [w, h, d]: [f32; 3], role: BodyRole| -> Result<()> {
            let name = format!("{} {:02}", MATERIALS[m].0, scene.roots.len() + 1);
            let id = scene.spawn_entity(
                world,
                name,
                Transform {
                    translation: Vec3::new(x, y, z),
                    scale: Vec3::new(w, h, d),
                    rotation: if m == olive::INDEX {
                        Quat::from_axis_angle(Vec3::Y, x * 2.7 + z * 0.92)
                    } else {
                        Quat::IDENTITY
                    },
                },
            )?;
            if role != BodyRole::Fixed {
                world.insert(id, role)?;
            }
            if matches!(m, 0 | 1 | 3 | 6) {
                let rgb = if m == 3 {
                    [153, 97, 63]
                } else if m == 0 {
                    [224, 211, 183]
                } else if m == 6 {
                    [191, 157, 121]
                } else if role == BodyRole::Heavy {
                    [154, 168, 173]
                } else {
                    [72, 81, 91]
                };
                world.insert(
                    id,
                    Appearance::Surface(Finish {
                        rgb,
                        repeat: if m == 3 {
                            14
                        } else if m == 0 {
                            15
                        } else {
                            10
                        },
                        ..lighting::preset(m)
                    }),
                )?;
            }
            Ok(())
        };
    use BodyRole::*;
    add(0, [0., -0.18, 1.], [20., 0.36, 19.], Fixed)?;
    // Pool inside the stone apron with an open view of the mountains.
    add(4, [2.45, 0.87, 1.], [4.5, 0.12, 5.], Fixed)?;
    add(0, [2.45, 0.48, -2.14], [4.5, 0.96, 1.28], Fixed)?;
    add(0, [5.08, 0.48, 1.], [0.76, 0.96, 5.], Fixed)?;
    add(0, [2.45, 0.48, 4.], [4.5, 0.96, 1.], Fixed)?;
    add(0, [-0.8, 0.48, 0.], [2., 0.96, 3.8], Fixed)?;
    add(3, [-0.8, 0.48, 3.2], [2., 0.96, 2.6], Fixed)?;
    add(3, [0., 0.48, 7.], [10.92, 0.96, 5.], Fixed)?;
    add(0, [5.08, 0.48, 4.], [0.76, 0.96, 1.], Fixed)?;
    add(0, [-0.8, 0.48, -2.34], [2., 0.96, 0.88], Fixed)?;
    add(6, [-7.9, 0.48, -2.34], [12.2, 0.96, 0.88], Fixed)?;
    for x in [-4.94, 4.94] {
        for z in [4.76, 6.56, 8.36] {
            add(1, [x, 1.34, z], [0.14, 0.76, 0.14], Fixed)?;
        }
        add(3, [x, 1.77, 6.56], [0.20, 0.1, 3.8], Fixed)?;
    }
    add(6, [-7.9, 0.48, 1.3], [12.2, 0.96, 6.4], Fixed)?;
    add(6, [0., 0.48, -10.78], [28., 0.96, 16.], Fixed)?;
    add(6, [9.73, 0.48, 0.86], [8.54, 0.96, 7.28], Fixed)?;
    // A sheltered colonnade above the planted edge. Beams cast moving
    // shadows on the sand and participate in the same rainfall test.
    for z in [-3.65, -6.55] {
        for x in [-9.2, -6.25, -3.3] {
            add(0, [x, 1.22, z], [0.48, 0.52, 0.48], Fixed)?;
            add(3, [x, 2.52, z], [0.22, 2.08, 0.22], Fixed)?;
            add(1, [x, 3.49, z], [0.25, 0.14, 0.25], Fixed)?;
        }
        add(3, [-6.25, 3.68, z], [6.88, 0.24, 0.22], Fixed)?;
    }
    for i in 0..18 {
        add(
            3,
            [-9.39 + 0.37 * i as f32, 3.87, -5.1],
            [0.115, 0.14, 3.96],
            Fixed,
        )?;
    }
    for (x, z, len) in [(-6.3, -6.72, 6.6), (5.5, -8.4, 10.8), (-0.88, -13.6, 22.)] {
        add(0, [x, 1.32, z], [len, 0.72, 0.45], Fixed)?;
        add(0, [x, 1.74, z], [len + 0.06, 0.12, 0.54], Fixed)?;
    }
    for (x, z, h) in [
        (7.6, -6.4, 5.4),
        (0.5, -10.6, 4.6),
        (-1.6, -8.2, 3.1),
        (-7.1, -10., 5.8),
        (4.9, -11.2, 5.2),
        (9.7, -9.6, 3.6),
        (-10.2, -2.8, 5.3),
    ] {
        add(7, [x, 0.96 + h * 0.5, z], [h * 0.91, h, h * 0.87], Fixed)?;
    }
    for x in [0.13, 4.77] {
        add(0, [x, 0.969, 1.], [0.14, 0.018, 5.], Fixed)?;
    }
    for (x, z, h) in [
        (-5.3, -1.2, 4.8),
        (-2.2, -3.4, 3.4),
        (-6.3, 3.8, 4.6),
        (5.96, 0.1, 4.2),
        (4.5, -4., 3.7),
        (2.1, -6.2, 3.6),
    ] {
        add(7, [x, 0.96 + h * 0.5, z], [h * 0.87, h, h * 0.87], Fixed)?;
    }
    // A real hearth and low steel rim. The origin of heat is its upper face.
    add(1, [-1.95, 1.1, 4.66], [0.94, 0.28, 0.9], Hearth)?;
    for x in [-2.4, -1.5] {
        add(1, [x, 1.26, 4.66], [0.07, 0.14, 0.9], Fixed)?;
    }
    for z in [4.23, 5.09] {
        add(1, [-1.95, 1.26, z], [0.9, 0.14, 0.07], Fixed)?;
    }
    for i in 0..3 {
        add(
            3,
            [-2.2 + i as f32 * 0.25, 1.28, 4.66],
            [0.16, 0.08, 0.74],
            Fixed,
        )?;
    }
    add(1, [-0.81, 3.15, 0.83], [0.54, 0.54, 0.54], Heavy)?;
    add(0, [-0.87, 4.15, 3.15], [0.56, 0.56, 0.56], Heavy)?;
    add(1, [-2.78, 3.7, 1.1], [0.55, 0.55, 0.55], Heavy)?;
    add(3, [1.05, 3.15, 2.45], [0.86, 0.4, 0.64], Floating)?;
    add(1, [2.75, 4.17, 1.63], [0.58, 0.58, 0.58], Heavy)?;
    add(1, [0., 0.96, 5.52], [0.24, 0.04, 0.24], Start)?;
    Ok(scene)
}
