//! Versioned authoring document and no-overwrite export for native material maps.
use super::{Result, material_lab::*};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

const MAX_DOCUMENT: u64 = 65_536;
const FILES: [&str; 7] = [
    "Albedo.bmp",
    "Rugosite.bmp",
    "Metallic.bmp",
    "Hauteur.bmp",
    "Normale.bmp",
    "Relief.bmp",
    "Graphe.json",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    pub version: u8,
    pub size: [usize; 2],
    pub graph: Graph,
}

pub(super) fn example() -> Document {
    Document {
        version: 1,
        size: [128, 128],
        graph: Graph {
            nodes: vec![
                Node::Noise {
                    seed: 73,
                    cells: [9, 6],
                },
                Node::Checker { cells: [6, 6] },
                Node::Scalar(0.23),
                Node::Mix {
                    a: 0,
                    b: 1,
                    factor: 2,
                },
                Node::Ramp {
                    source: 3,
                    low: [0.12, 0.095, 0.07],
                    high: [0.55, 0.47, 0.31],
                },
                Node::Scalar(0.08),
                Node::Scalar(0.8),
                Node::Mix {
                    a: 6,
                    b: 3,
                    factor: 2,
                },
                Node::Normal {
                    height: 3,
                    strength: 2.1,
                },
            ],
            outputs: Outputs {
                albedo: 4,
                roughness: 7,
                metallic: 5,
                height: 3,
                normal: 8,
            },
        },
    }
}

pub(super) fn example_json() -> Result<String> {
    Ok(serde_json::to_string_pretty(&example())?)
}

pub(super) fn read(path: &Path) -> Result<Document> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_DOCUMENT {
        return Err("Graphe non standard ou plus grand que 64 Kio".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_DOCUMENT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_DOCUMENT {
        return Err("Graphe plus grand que 64 Kio".into());
    }
    let doc: Document = serde_json::from_slice(&bytes)?;
    if doc.version != 1 {
        return Err("Version de graphe non reconnue".into());
    }
    Ok(doc)
}

fn bmp(size: [usize; 2], pixels: &[[u8; 4]]) -> Vec<u8> {
    let [width, height] = size;
    debug_assert!((1..=MAX_EDGE).contains(&width) && (1..=MAX_EDGE).contains(&height));
    debug_assert_eq!(pixels.len(), width * height);
    let stride = (width * 3 + 3) & !3;
    let size = 54 + stride * height;
    let mut bytes = Vec::with_capacity(size);
    bytes.extend(b"BM");
    bytes.extend((size as u32).to_le_bytes());
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(54_u32.to_le_bytes());
    bytes.extend(40_u32.to_le_bytes());
    bytes.extend((width as u32).to_le_bytes());
    bytes.extend((height as u32).to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(24_u16.to_le_bytes());
    bytes.extend([0; 24]);
    for row in pixels.chunks_exact(width).rev() {
        for &[r, g, b, _] in row {
            bytes.extend([b, g, r]);
        }
        bytes.resize(bytes.len() + stride - width * 3, 0);
    }
    bytes
}

// The shader reads tangent XY from R,G and multiplies authored roughness
// by B. Keep the conventional normal and roughness maps as separate exports.
fn pack_detail(material: &Material) -> Vec<[u8; 4]> {
    material
        .normal
        .iter()
        .zip(&material.roughness)
        .map(|(n, rough)| [n[0], n[1], rough[0], 255])
        .collect()
}

pub(super) fn export(input: &Path, output: &Path) -> Result<()> {
    write(&read(input)?, output)
}

pub(super) fn write(doc: &Document, output: &Path) -> Result<()> {
    if doc.version != 1 {
        return Err("Version de graphe non reconnue".into());
    }
    let material = doc.graph.bake(doc.size)?;
    let packed = pack_detail(&material);
    let sources = [
        bmp(material.size, &material.albedo),
        bmp(material.size, &material.roughness),
        bmp(material.size, &material.metallic),
        bmp(material.size, &material.height),
        bmp(material.size, &material.normal),
        bmp(material.size, &packed),
        serde_json::to_vec_pretty(doc)?,
    ];
    // Claim a new directory only. On failure remove only files we created.
    fs::create_dir(output)?;
    let mut written = 0;
    let result = (|| -> Result<()> {
        for (name, bytes) in FILES.into_iter().zip(&sources) {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(output.join(name))?;
            written += 1;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        for name in FILES.into_iter().take(written) {
            let _ = fs::remove_file(output.join(name));
        }
        let _ = fs::remove_dir(output);
    }
    result
}

/// Install the first scene texture pair without replacing assets referenced by
/// existing revisions. Remove only files created by this operation on failure.
pub(super) fn with_scene_maps<T>(
    graph: &Graph,
    scene_dir: &Path,
    finish: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let folder = scene_dir.with_file_name("Assets");
    if !super::projects::catalog::plain(&folder.symlink_metadata()?) || !folder.is_dir() {
        return Err("Dossier Assets invalide".into());
    }
    let material = graph.bake([128; 2])?;
    let paths = [folder.join("Albedo.bmp"), folder.join("Relief.bmp")];
    let maps = [
        bmp(material.size, &material.albedo),
        bmp(material.size, &pack_detail(&material)),
    ];
    let mut created = 0;
    let result = (|| {
        for (path, bytes) in paths.iter().zip(&maps) {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        "Une texture de scène existe déjà ; elle n’a pas été remplacée".into()
                    } else {
                        Box::<dyn std::error::Error>::from(error)
                    }
                })?;
            created += 1;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        finish()
    })();
    if result.is_err() {
        for path in paths.iter().take(created) {
            let _ = fs::remove_file(path);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighting;
    use std::path::PathBuf;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exact_graph_exports_all_maps_and_native_reader_preserves_channels() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "extrem-preview-mat-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&path)?;
        let scratch = Scratch(path);
        let source = scratch.0.join("source.json");
        let assets = scratch.0.join("Assets");
        let mut doc = example();
        doc.size = [7, 5]; // Not a multiple of four: verify row padding and order.
        fs::write(&source, serde_json::to_vec(&doc)?)?;
        let expected = doc.graph.bake(doc.size)?;
        export(&source, &assets)?;
        assert_eq!(fs::read_dir(&assets)?.count(), FILES.len());
        let installed = lighting::Image::load(&scratch.0.join("Scenes"), true)?;
        assert_eq!(installed.texture.rgba8(), expected.albedo.as_flattened());
        assert_eq!(
            installed.detail.unwrap().rgba8(),
            pack_detail(&expected).as_flattened()
        );
        let before = fs::read(assets.join("Albedo.bmp"))?;
        assert!(export(&source, &assets).is_err());
        assert_eq!(fs::read(assets.join("Albedo.bmp"))?, before);
        doc.version = 2;
        fs::write(&source, serde_json::to_vec(&doc)?)?;
        let rejected = scratch.0.join("Rejected");
        assert!(export(&source, &rejected).is_err());
        assert!(!rejected.try_exists()?);
        Ok(())
    }
}
