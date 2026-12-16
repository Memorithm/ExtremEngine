//! Immutable graph assets bound to scene-local material slots.
use super::{Result, assets, material_bake, material_lab, projects};
use extrem_gpu::{PROCEDURAL_EDGE, ProceduralMaps, TextureColorSpace, TextureData};
use extrem_scene::{Finish, PROCEDURAL_SLOTS};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_GRAPH_BYTES: usize = 65_536;
const BASIS: u64 = 0xcbf29ce484222325;

struct Slot {
    hash: u64,
    maps: ProceduralMaps,
}

#[derive(Default)]
pub(super) struct Slots([Option<Slot>; PROCEDURAL_SLOTS]);

fn asset_path(dir: &Path, hash: u64) -> Result<PathBuf> {
    let assets = dir.with_file_name("Assets");
    let info = assets.symlink_metadata()?;
    if !info.is_dir() || !projects::catalog::plain(&info) {
        return Err("Dossier Assets invalide".into());
    }
    Ok(assets.join(format!("Graphe-{hash:016x}.json")))
}

fn read_asset(path: &Path, hash: u64) -> Result<Vec<u8>> {
    let info = path.symlink_metadata()?;
    if !info.is_file() || !projects::catalog::plain(&info) || info.len() > MAX_GRAPH_BYTES as u64 {
        return Err("Fichier de graphe invalide".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_GRAPH_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_GRAPH_BYTES || assets::fingerprint(BASIS, &bytes) != hash {
        return Err("Un graphe utilisé par la scène a été modifié".into());
    }
    Ok(bytes)
}

impl Slot {
    fn build(hash: u64, bytes: &[u8]) -> Result<Self> {
        let doc: material_bake::Document = serde_json::from_slice(bytes)?;
        if doc.version != 1 || doc.size != [PROCEDURAL_EDGE as usize; 2] {
            return Err("Format du graphe actif non reconnu".into());
        }
        let material = doc.graph.bake(doc.size)?;
        let packed = material
            .normal
            .iter()
            .zip(material.roughness)
            .zip(material.metallic)
            .flat_map(|((n, rough), metal)| [n[0], n[1], rough[0], metal[0]])
            .collect();
        let texture =
            |data, space| TextureData::new_rgba8(PROCEDURAL_EDGE, PROCEDURAL_EDGE, data, space);
        Ok(Self {
            hash,
            maps: ProceduralMaps {
                albedo: texture(
                    material.albedo.into_iter().flatten().collect(),
                    TextureColorSpace::Srgb,
                )?,
                detail: texture(packed, TextureColorSpace::Linear)?,
            },
        })
    }
}

impl Slots {
    pub fn choices(&self) -> impl Iterator<Item = usize> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.as_ref().map(|_| i))
    }

    pub fn upload(&self, gpu: &mut extrem_gpu::MeshRenderer) -> Result<()> {
        gpu.set_procedural_materials(&self.maps())?;
        Ok(())
    }

    pub fn maps(&self) -> [Option<ProceduralMaps>; PROCEDURAL_SLOTS] {
        self.0
            .each_ref()
            .map(|s| s.as_ref().map(|s| s.maps.clone()))
    }

    pub fn references(&self, dir: &Path, finishes: &[Finish]) -> Result<Vec<(u8, u64)>> {
        let used = used(finishes);
        let mut out = Vec::new();
        for (index, use_slot) in used.into_iter().enumerate() {
            if use_slot {
                let slot = self.0[index].as_ref().ok_or("Graphe actif absent")?;
                read_asset(&asset_path(dir, slot.hash)?, slot.hash)?;
                out.push((index as u8, slot.hash));
            }
        }
        Ok(out)
    }

    pub fn load(dir: &Path, refs: &[(u8, u64)], finishes: &[Finish]) -> Result<Self> {
        let used = used(finishes);
        if refs.len() != used.iter().filter(|&&s| s).count()
            || !refs.windows(2).all(|pair| pair[0].0 < pair[1].0)
            || refs
                .iter()
                .any(|&(i, _)| !used.get(i as usize).copied().unwrap_or(false))
        {
            return Err("Références de graphes incohérentes".into());
        }
        let mut slots = Self::default();
        for &(i, hash) in refs {
            let bytes = read_asset(&asset_path(dir, hash)?, hash)?;
            slots.0[i as usize] = Some(Slot::build(hash, &bytes)?);
        }
        Ok(slots)
    }

    pub fn apply<T>(
        &mut self,
        dir: &Path,
        graph: &material_lab::Graph,
        apply: impl FnOnce(u8) -> Result<T>,
    ) -> Result<T> {
        let doc = material_bake::Document {
            version: 1,
            size: [PROCEDURAL_EDGE as usize; 2],
            graph: graph.clone(),
        };
        let bytes = serde_json::to_vec(&doc)?;
        if bytes.len() > MAX_GRAPH_BYTES {
            return Err("Graphe actif trop grand".into());
        }
        let hash = assets::fingerprint(BASIS, &bytes);
        let path = asset_path(dir, hash)?;
        if let Some(i) = self
            .0
            .iter()
            .position(|v| v.as_ref().is_some_and(|s| s.hash == hash))
        {
            if read_asset(&path, hash)? != bytes {
                return Err("Empreinte de graphe en conflit".into());
            }
            return apply(i as u8);
        }
        let i = self
            .0
            .iter()
            .position(Option::is_none)
            .ok_or("Huit graphes actifs au maximum")?;
        let slot = Slot::build(hash, &bytes)?;
        let mut created = false;
        let result = (|| {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    created = true;
                    file.write_all(&bytes)?;
                    file.sync_all()?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if read_asset(&path, hash)? != bytes {
                        return Err("Graphe existant incompatible".into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
            apply(i as u8)
        })();
        if result.is_ok() {
            self.0[i] = Some(slot);
        } else if created {
            let _ = std::fs::remove_file(path);
        }
        result
    }
}

fn used(finishes: &[Finish]) -> [bool; PROCEDURAL_SLOTS] {
    let mut used = [false; PROCEDURAL_SLOTS];
    for slot in finishes.iter().filter_map(|f| f.procedural_slot()) {
        used[slot] = true;
    }
    used
}
