//! A project is visible only after its initial scene and marker have been written.
use super::Result;
use std::{
    fs::{self, File, Metadata},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const MARKER: &str = "project.extrem";
const MAX_ENTRIES: usize = 4096;
pub(crate) const TEMPLATES: [&str; 13] = [
    "Pavillon",
    "Vide",
    "Atelier",
    "Lagon",
    "Prairie",
    "Cour",
    "Île",
    "Vallons",
    "Labyrinthe",
    "Grotte",
    "Conduites",
    "Montagne",
    "Rivière",
];
pub(super) const LETTERS: &str = "éèêëàùôîçÉÀÈÎ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub template: usize,
}

fn validate(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.chars().count() > 24
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " _-".contains(c) || LETTERS.contains(c))
    {
        return Err("Nom invalide, 1 à 24 lettres, chiffres, espaces, - ou _".into());
    }
    let key = name.to_ascii_uppercase();
    if matches!(key.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (key.len() == 4
            && (key.starts_with("COM") || key.starts_with("LPT"))
            && key.as_bytes()[3].is_ascii_digit())
    {
        return Err("Nom réservé".into());
    }
    Ok(())
}

pub(crate) fn plain(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}

fn directory(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    if m.is_dir() && plain(&m) {
        Ok(())
    } else {
        Err("Dossier de projet non valide".into())
    }
}

fn root_dirs(root: &Path, create: bool) -> Result<bool> {
    if !root.is_absolute() {
        return Err("Dossier personnel indisponible".into());
    }
    for p in [root.parent().ok_or("Dossier absent")?, root] {
        if create {
            match fs::create_dir(p) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        } else if !p.try_exists()? {
            return Ok(false);
        }
        directory(p)?;
    }
    Ok(true)
}

impl Entry {
    pub(super) fn new(name: &str, template: usize) -> Result<Self> {
        validate(name)?;
        TEMPLATES.get(template).ok_or("Modèle absent")?;
        Ok(Self {
            name: name.into(),
            template,
        })
    }

    fn marker(&self) -> String {
        format!("Extrem 1\n{}\n", TEMPLATES[self.template])
    }

    fn read(root: &Path, name: &str) -> Result<Self> {
        validate(name)?;
        let folder = root.join(name);
        directory(&folder)?;
        let marker = folder.join(MARKER);
        let m = marker.symlink_metadata()?;
        if !plain(&m) || !m.is_file() || m.len() > 64 {
            return Err("Fiche de projet invalide".into());
        }
        let mut data = String::new();
        File::open(marker)?.take(65).read_to_string(&mut data)?;
        let template = TEMPLATES
            .iter()
            .position(|v| data == format!("Extrem 1\n{v}\n"))
            .ok_or("Version de projet inconnue")?;
        Self::new(name, template)
    }

    /// Reads an existing project by name.
    pub(super) fn find(root: &Path, name: &str) -> Result<Self> {
        if !root_dirs(root, false)? {
            return Err("Aucun projet".into());
        }
        Self::read(root, name)
    }

    pub(crate) fn checked_dir(&self, root: &Path) -> Result<PathBuf> {
        if !root_dirs(root, false)? || Self::read(root, &self.name)? != *self {
            return Err("Le projet a changé, actualisez la liste".into());
        }
        let folder = root.join(&self.name);
        directory(&folder.join("Assets"))?;
        let scenes = folder.join("Scenes");
        directory(&scenes)?;
        Ok(scenes)
    }

    pub(super) fn create(
        &self,
        root: &Path,
        save: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<()> {
        validate(&self.name)?;
        TEMPLATES.get(self.template).ok_or("Modèle absent")?;
        root_dirs(root, true)?;
        let folder = root.join(&self.name);
        match fs::create_dir(&folder) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                return Err("Ce nom est déjà utilisé".into());
            }
            Err(e) => return Err(e.into()),
        }
        let scenes = folder.join("Scenes");
        let assets = folder.join("Assets");
        let marker = folder.join(MARKER);
        let mut initial = None;
        let mut created_marker = false;
        let result = (|| -> Result<()> {
            fs::create_dir(&scenes)?;
            fs::create_dir(&assets)?;
            initial = Some(scenes.join(save(&scenes)?));
            let mut file = File::create_new(&marker)?;
            created_marker = true;
            file.write_all(self.marker().as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            if created_marker {
                let _ = fs::remove_file(marker);
            }
            if let Some(path) = initial {
                let _ = fs::remove_file(path);
            }
            // Never recurse into an unexpected directory or remove its contents.
            for path in [assets, scenes, folder] {
                let _ = fs::remove_dir(path);
            }
        }
        result
    }
}

pub(super) fn scan(root: &Path) -> Result<Vec<Entry>> {
    let mut list = Vec::new();
    if !root_dirs(root, false)? {
        return Ok(list);
    }
    for (i, d) in fs::read_dir(root)?.enumerate() {
        if i >= MAX_ENTRIES {
            return Err("Dossier trop rempli".into());
        }
        let name = d?.file_name();
        if let Some(item) = name.to_str().and_then(|n| Entry::read(root, n).ok()) {
            list.push(item);
        }
    }
    list.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> Result<PathBuf> {
        let dir = std::env::temp_dir().join(format!(
            "extrem-catalog-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        Ok(dir)
    }
    fn save(dir: &Path) -> Result<String> {
        fs::write(dir.join("first"), b"unchanged")?;
        Ok("first".into())
    }
    #[test]
    fn rejects_paths_reserved_names_and_unknown_templates() {
        for n in [
            "",
            " ",
            "Nom ",
            " x",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:test",
            "con",
            "aUx",
            "LPT3",
            "Com9",
            "prn",
            "nul",
            "x.y",
            "a\n",
            "abcdefghijklmnopqrstuvwxy",
        ] {
            assert!(Entry::new(n, 0).is_err(), "{n}");
        }
        assert!(Entry::new("Étang du Pré-2", 0).is_ok());
        assert!(Entry::new("test", TEMPLATES.len()).is_err());
    }
    #[test]
    fn no_overwrite_no_publication_on_failure_and_bounded_marker() -> Result<()> {
        let dir = temp()?;
        let root = dir.join("Studio/Projets");
        assert!(scan(&root)?.is_empty() && !root.exists());
        let a = Entry::new("Cour", 1)?;
        assert!(a.create(&root, |_| Err("interrompu".into())).is_err());
        assert!(!root.join("Cour").exists());
        a.create(&root, save)?;
        assert!(a.create(&root, |_| panic!("duplicate write")).is_err());
        assert_eq!(fs::read(a.checked_dir(&root)?.join("first"))?, b"unchanged");
        let b = Entry::new("Atelier", 0)?;
        b.create(&root, save)?;
        assert_eq!(scan(&root)?, [b.clone(), a.clone()]);
        fs::write(root.join("Cour").join(MARKER), [b'x'; 65])?;
        assert_eq!(scan(&root)?, [b]);
        assert!(a.checked_dir(&root).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn redirected_folders_are_not_projects() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = temp()?;
        let root = dir.join("Studio/Projets");
        let a = Entry::new("A", 0)?;
        a.create(&root, save)?;
        symlink(root.join("A"), root.join("Alias"))?;
        assert_eq!(scan(&root)?, std::slice::from_ref(&a));
        fs::remove_dir(root.join("A/Assets"))?;
        symlink(&dir, root.join("A/Assets"))?;
        assert!(a.checked_dir(&root).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
