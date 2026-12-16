//! Project-local entry point for the native character generator.
use super::{Result, projects::plain_project_entry};
use extrem_character::{CharacterOptions, RgbaImage, SideView, Views, character_from_views};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Outcome = std::result::Result<String, String>;
const MAX_PNG: u64 = 8 * 1024 * 1024;
const MAX_SIDE: u32 = 768;

pub(super) struct Job(Receiver<Outcome>);

impl Job {
    pub fn start(assets: std::path::PathBuf) -> Result<Self> {
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio-personnage".into())
            .spawn(move || {
                let _ = send.send(export(&assets).map_err(|error| error.to_string()));
            })?;
        Ok(Self(receive))
    }

    pub fn poll(&self) -> Option<Outcome> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("Export interrompu".into())),
        }
    }
}

fn directory(path: &Path) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || !plain_project_entry(&meta) {
        return Err("Dossier d’export invalide".into());
    }
    Ok(())
}

fn png(assets: &Path, name: &str, required: bool) -> Result<Option<RgbaImage>> {
    let path = assets.join(name);
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound && !required => return Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(format!("Ajoutez Assets/{name}").into());
        }
        Err(error) => return Err(error.into()),
    };
    if !meta.is_file() || !plain_project_entry(&meta) || meta.len() > MAX_PNG {
        return Err(format!("PNG invalide : {name}").into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PNG + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PNG
        || bytes.len() < 24
        || &bytes[..8] != b"\x89PNG\r\n\x1a\n"
        || &bytes[8..16] != b"\x00\x00\x00\x0dIHDR"
    {
        return Err(format!("PNG invalide : {name}").into());
    }
    for axis in [16, 20] {
        let side = u32::from_be_bytes(bytes[axis..axis + 4].try_into()?);
        if !(1..=MAX_SIDE).contains(&side) {
            return Err(format!("{name} : maximum {MAX_SIDE} pixels par axe").into());
        }
    }
    Ok(Some(RgbaImage::decode_png(&bytes)?))
}

fn export(assets: &Path) -> Result<String> {
    directory(assets)?;
    let front = png(assets, "Personnage-face.png", true)?.ok_or("Image de face requise")?;
    let side = png(assets, "Personnage-profil.png", false)?;
    let back = png(assets, "Personnage-dos.png", false)?;
    let views = Views {
        front: &front,
        side: side.as_ref().map(|image| SideView {
            image,
            faces_right: true,
        }),
        back: back.as_ref(),
    };
    let character = character_from_views(&views, &CharacterOptions::default())?;
    let glb = character.to_glb("Personnage")?;
    let rig = character.rig_json()?;
    directory(assets)?;
    let root = assets.join("Personnages");
    match fs::create_dir(&root) {
        Ok(()) => (),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error.into()),
    }
    directory(&root)?;
    for index in 1..=128 {
        let name = format!("Export-{index:03}");
        let dir = root.join(&name);
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
        let files = [
            ("Personnage.glb", glb.as_slice()),
            ("Personnage.rig.json", rig.as_bytes()),
        ];
        let mut written = 0;
        let result = (|| -> Result<()> {
            for (file, bytes) in files {
                let mut out = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dir.join(file))?;
                written += 1;
                out.write_all(bytes)?;
                out.sync_all()?;
            }
            Ok(())
        })();
        if result.is_err() {
            for (file, _) in files.into_iter().take(written) {
                let _ = fs::remove_file(dir.join(file));
            }
            let _ = fs::remove_dir(&dir);
        }
        result?;
        return Ok(name);
    }
    Err("Limite de 128 exports dans ce projet".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Result<Self> {
            let path = std::env::temp_dir().join(format!(
                "extrem-character-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn figure() -> Result<Vec<u8>> {
        let mut image = RgbaImage::filled(192, 224, [248, 248, 248, 255])?;
        for (x0, x1, y0, y1) in [
            (83, 109, 16, 44),
            (90, 102, 43, 61),
            (72, 120, 55, 121),
            (20, 72, 61, 76),
            (120, 172, 61, 76),
            (72, 91, 119, 197),
            (101, 120, 119, 197),
        ] {
            for y in y0..y1 {
                for x in x0..x1 {
                    image.set_pixel(x, y, [43, 76, 130, 255]);
                }
            }
        }
        Ok(image.encode_png()?)
    }

    #[test]
    fn character_export_validates_input_and_preserves_existing_files() -> Result<()> {
        let scratch = Scratch::new()?;
        let root = scratch.0.join("Personnages");
        assert!(export(&scratch.0).is_err());
        assert!(!root.exists());
        fs::write(scratch.0.join("Personnage-face.png"), b"broken")?;
        assert!(export(&scratch.0).is_err());
        assert!(!root.exists());
        let image = figure()?;
        for view in ["face", "profil", "dos"] {
            fs::write(scratch.0.join(format!("Personnage-{view}.png")), &image)?;
        }
        fs::create_dir(&root)?;
        fs::create_dir(root.join("Export-001"))?;
        let untouched = root.join("Export-001/Personnage.glb");
        fs::write(&untouched, b"keep")?;
        let job = Job::start(scratch.0.clone())?;
        let start = Instant::now();
        let name = loop {
            if let Some(result) = job.poll() {
                break result?;
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(name, "Export-002");
        assert_eq!(fs::read(untouched)?, b"keep");
        let binary = fs::read(root.join(&name).join("Personnage.glb"))?;
        assert_eq!(&binary[..4], b"glTF");
        let json_len = u32::from_le_bytes(binary[12..16].try_into()?) as usize;
        let gltf: serde_json::Value = serde_json::from_slice(&binary[20..20 + json_len])?;
        assert_eq!(gltf["skins"][0]["joints"].as_array().unwrap().len(), 72);
        let rig: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(&name).join("Personnage.rig.json"))?)?;
        assert!(rig.is_object());
        Ok(())
    }
}
