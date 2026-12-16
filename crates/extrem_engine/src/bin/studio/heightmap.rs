//! Binary height images for the actual editable Studio terrace grid.
use super::{BodyRole, Entity, Name, Result, Studio, Transform, World, terrain};
use extrem_terrain::height_image::{HeightExport, HeightImage};
use std::io::{Read, Write};
use std::path::PathBuf;

pub(super) const FILE: &str = "Terrain.pgm";
const CELLS: usize = terrain::SIDE * terrain::SIDE;
const MIN: f32 = 0.25;
const MAX: f32 = 16.;
const LIMIT: u64 = 4096;

type Tiles = [(Entity, Transform); CELLS];

fn tiles(studio: &Studio, world: &World) -> Result<Tiles> {
    let mut result = [None; CELLS];
    for &id in &studio.scene.roots {
        let Some(name) = world.get::<Name>(id).map(|name| &name.0) else {
            continue;
        };
        if !name.contains(" Tuile ") {
            continue;
        }
        let role = *world.get::<BodyRole>(id).ok_or("Tuile sans rôle")?;
        let pose = *world.get::<Transform>(id).ok_or("Tuile sans position")?;
        let (col, row) = terrain::tile(name, role, pose).ok_or("Grille de tuiles déplacée")?;
        if result[row * terrain::SIDE + col]
            .replace((id, pose))
            .is_some()
        {
            return Err("Doublon dans la grille de tuiles".into());
        }
    }
    result
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| "Grille complète de 9 × 9 tuiles requise".into())
}

fn path(studio: &Studio) -> Result<PathBuf> {
    if studio.project.is_none() {
        return Err("Ouvrez un projet avant de gérer le relief".into());
    }
    let dir = studio.dir.with_file_name("Assets");
    let metadata = dir.symlink_metadata()?;
    if !metadata.is_dir() || !super::projects::plain_project_entry(&metadata) {
        return Err("Dossier Assets non valide".into());
    }
    Ok(dir.join(FILE))
}

pub(super) fn export(studio: &Studio, world: &World) -> Result<()> {
    let path = path(studio)?;
    let samples = tiles(studio, world)?
        .into_iter()
        .map(|(_, pose)| {
            let height = pose.scale.y;
            if !(MIN..=MAX).contains(&height) || (height * 4.).fract() != 0. {
                return Err("Hauteurs hors grille de 25 cm".into());
            }
            // 63 intervals, exactly representable at evenly spaced levels.
            Ok(((height - MIN) * 4. * 65535. / 63.).round() as u16)
        })
        .collect::<Result<Vec<_>>>()?;
    let image = HeightExport {
        width: terrain::SIDE as u32,
        height: terrain::SIDE as u32,
        min_height: MIN - 1.,
        max_height: MAX - 1.,
        samples,
    };
    let bytes = image.to_pgm();
    let mut out = std::fs::File::create_new(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            "Assets/Terrain.pgm existe déjà : aucun écrasement".to_owned()
        } else {
            format!("Écriture PGM refusée : {error}")
        }
    })?;
    out.write_all(&bytes)?;
    out.sync_all()?;
    Ok(())
}

pub(super) fn import(studio: &mut Studio, world: &mut World) -> Result<bool> {
    let path = path(studio)?;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file()
        || !super::projects::plain_project_entry(&metadata)
        || metadata.len() > LIMIT
    {
        return Err("Terrain.pgm : fichier ordinaire de 4 Kio max requis".into());
    }
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err("Terrain.pgm : fichier ordinaire requis".into());
    }
    let mut contents = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut contents)?;
    if contents.len() as u64 > LIMIT {
        return Err("Terrain.pgm : fichier de 4 Kio max requis".into());
    }
    let image = HeightImage::from_pgm(&contents)?;
    if image.width != terrain::SIDE as u32 || image.height != terrain::SIDE as u32 {
        return Err("Terrain.pgm : dimensions 9 × 9 requises".into());
    }
    let current = tiles(studio, world)?;
    let modified = current
        .into_iter()
        .zip(image.samples)
        .filter_map(|((id, pose), gray)| {
            let height = MIN + (gray * 63.).round() * 0.25;
            (pose.scale.y != height).then_some((
                id,
                Transform {
                    translation: extrem_math::Vec3::new(
                        pose.translation.x,
                        height * 0.5 - 1.,
                        pose.translation.z,
                    ),
                    scale: extrem_math::Vec3::new(pose.scale.x, height, pose.scale.z),
                    ..pose
                },
            ))
        })
        .collect::<Vec<_>>();
    if modified.is_empty() {
        return Ok(false);
    }
    // No mutation until the complete scene and sample input have passed
    // validation. No entity is added or removed during this in-memory update.
    for (id, pose) in modified {
        *world
            .get_mut::<Transform>(id)
            .expect("validated tile transform") = pose;
    }
    studio.editor.clear_history();
    Ok(true)
}
