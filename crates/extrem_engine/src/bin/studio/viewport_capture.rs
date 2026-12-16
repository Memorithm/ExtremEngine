//! Single-frame captures saved next to the named project, outside scene revisions.
use super::{Result, projects::plain_project_entry};
use extrem_character::RgbaImage;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn save(project: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<String> {
    let png = RgbaImage::new(width, height, pixels)?.encode_png()?;
    write_new(project, "Vue", "png", &png)
}

pub(super) fn write_new(
    project: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<String> {
    let metadata = project.symlink_metadata()?;
    if !metadata.is_dir() || !plain_project_entry(&metadata) {
        return Err("Dossier du projet invalide".into());
    }
    let folder = project.join("Captures");
    match fs::create_dir(&folder) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    let metadata = folder.symlink_metadata()?;
    if !metadata.is_dir() || !plain_project_entry(&metadata) {
        return Err("Dossier Captures invalide".into());
    }
    let millis = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    for suffix in 0..64 {
        let name = format!("{stem}-{millis}-{suffix:02}.{extension}");
        let path = folder.join(&name);
        let mut file = match File::create_new(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
        return Ok(name);
    }
    Err("Impossible de réserver un nom de capture".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_preserves_pixels_and_never_replaces_previous_png() -> Result<()> {
        let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!("studio-capture-{}-{id}", std::process::id()));
        fs::create_dir(&dir)?;
        let result = (|| {
            let rgba = [255, 0, 0, 255, 0, 0, 255, 255];
            let first = save(&dir, 1, 2, rgba.to_vec())?;
            let second = save(&dir, 1, 2, vec![127; 8])?;
            assert_ne!(first, second);
            let decoded = RgbaImage::decode_png(&fs::read(dir.join("Captures").join(first))?)?;
            assert_eq!(decoded.pixels(), rgba);
            assert!(save(&dir, 1, 2, vec![]).is_err());
            assert_eq!(fs::read_dir(dir.join("Captures"))?.count(), 2);
            Ok(())
        })();
        fs::remove_dir_all(&dir)?;
        result
    }
}
