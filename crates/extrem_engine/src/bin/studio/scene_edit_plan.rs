//! A local assistant can propose a bounded edit; only Studio can apply it,
//! after the person confirms the exact preview. No operations or paths are
//! inferred from free text.
use super::*;
use std::io::Read;

const CAP: u64 = 8192;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    version: u8,
    project: String,
    object: String,
    translation_delta: [f32; 3],
}

pub(super) struct Draft {
    entity: Entity,
    entry: projects::catalog::Entry,
    dir: std::path::PathBuf,
    before: Transform,
    after: Transform,
    pub object: String,
}

impl Draft {
    pub fn from_project(studio: &Studio, world: &World) -> Result<Self> {
        studio.check_access(Action::Load)?;
        let assets = studio.dir.with_file_name("Assets");
        let project_file = assets.join("Modification-IA.json");
        let info = project_file.symlink_metadata().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                std::io::Error::new(
                    error.kind(),
                    "Ajoutez Assets/Modification-IA.json dans le projet",
                )
            } else {
                error
            }
        })?;
        if !info.is_file() || !projects::plain_project_entry(&info) || info.len() > CAP {
            return Err("Modification-IA.json doit être un fichier normal de 8 Kio maximum".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(project_file)?
            .take(CAP + 1)
            .read_to_end(&mut bytes)?;
        Self::validate(studio, world, &bytes)
    }

    fn validate(studio: &Studio, world: &World, bytes: &[u8]) -> Result<Self> {
        if bytes.len() as u64 > CAP {
            return Err("Proposition IA trop grande".into());
        }
        let proposal: Proposal = serde_json::from_slice(bytes)?;
        let entry = studio.project.as_ref().ok_or("Ouvrez un projet nommé")?;
        if proposal.version != 1
            || proposal.project != entry.name
            || proposal.object.is_empty()
            || proposal.object.chars().count() > 128
            || proposal.object.chars().any(char::is_control)
            || proposal
                .translation_delta
                .iter()
                .any(|d| !d.is_finite() || d.abs() > 10.)
            || proposal.translation_delta == [0.; 3]
        {
            return Err("Proposition hors limites ou destinée à un autre projet".into());
        }
        let mut targets = studio.scene.roots.iter().copied().filter(|&entity| {
            world
                .get::<Name>(entity)
                .is_some_and(|name| name.0 == proposal.object)
        });
        let entity = targets.next().ok_or("Objet absent de la scène")?;
        if targets.next().is_some() {
            return Err("Plusieurs objets portent ce nom".into());
        }
        let before = *world
            .get::<Transform>(entity)
            .ok_or("Transformation absente")?;
        let [x, y, z] = proposal.translation_delta;
        let after = Transform {
            translation: before.translation + Vec3::new(x, y, z),
            ..before
        };
        if !model::valid(after) {
            return Err("La destination sort de la scène".into());
        }
        Ok(Self {
            entity,
            entry: entry.clone(),
            dir: studio.dir.clone(),
            before,
            after,
            object: proposal.object,
        })
    }

    pub fn details(&self) -> String {
        let p = self.after.translation;
        format!("Destination : X {:.2}   Y {:.2}   Z {:.2}", p.x, p.y, p.z)
    }

    pub fn apply(&self, studio: &mut Studio, world: &mut World) -> Result<()> {
        studio.check_access(Action::Load)?;
        let named = world
            .get::<Name>(self.entity)
            .is_some_and(|name| name.0 == self.object);
        if studio.project.as_ref() != Some(&self.entry)
            || studio.dir != self.dir
            || !studio.scene.roots.contains(&self.entity)
            || !named
            || world.get::<Transform>(self.entity) != Some(&self.before)
        {
            return Err("La scène a changé ; créez un nouvel aperçu".into());
        }
        studio.set(world, self.entity, self.after)?;
        studio.editor.selection = Some(self.entity);
        Ok(())
    }
}
