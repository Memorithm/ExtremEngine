//! Objects modelled on demand. A plan proposed by a model is checked, built by
//! the modelling application of the person, checked again as an ordinary GLB,
//! and published in a project. No code from the plan is ever executed.
use super::projects::{self, Placement};
use super::world_mcp::Reply;
use super::{Result, assets};
use extrem_engine::animated_object::ObjectModel;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

mod host;
mod plan;
use host::{Host, Workspace};
use plan::Plan;

/// Definitions of the object tools, as listed to the client.
pub(super) const TOOLS: &str = include_str!("forge/tools.json");
pub(super) const MAX_PER_SESSION: usize = 64;
const DOOR: &str = include_str!("../../../forge/exemples/porte.json");
const MILL: &str = include_str!("../../../forge/exemples/moulin.json");
const PICTURE_LIMIT: u64 = 2 * 1024 * 1024;
const SOURCE_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewRequest {
    object: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateRequest {
    project: String,
    object: Value,
    place: Option<Placement>,
    #[serde(default = "yes")]
    picture: bool,
}

fn yes() -> bool {
    true
}

/// What a model needs to know before its first plan.
pub(super) fn guide(projects: &[String]) -> Value {
    let (ready, detail) = match Host::find() {
        Ok(host) => (true, host.label),
        Err(e) => (false, e.to_string()),
    };
    let example = |text| serde_json::from_str::<Value>(text).unwrap_or_default();
    json!({
        "modeler": {"ready": ready, "detail": detail},
        "projects": projects,
        "axes": "Mètres, degrés, Y vers le haut. La façade d’un objet regarde +Z et sa base est à y = 0.",
        "parts": "position et rotation placent l’origine de la pièce dans son parent. L’origine est le \
                  pivot des rotations : offset décale la forme par rapport à lui (une porte a son \
                  origine sur les gonds). Le parent se déclare avant ses enfants, qui le suivent.",
        "motion": "Une clé de rotation est un angle en degrés autour de axis, une clé de position un \
                   déplacement et une clé de scale un facteur, tous relatifs au repos. La clé t = 0 \
                   est normalement le repos.",
        "behavior": "proximity ouvre quand quelqu’un approche et referme ensuite, loop joue en boucle, \
                     manual laisse l’objet au repos.",
        "examples": [example(DOOR), example(MILL)]
    })
}

pub(super) fn preview(args: Value) -> Result<Value> {
    let request: PreviewRequest = serde_json::from_value(args)?;
    let mut summary = Plan::read(request.object)?.summary();
    summary["valid"] = json!(true);
    Ok(summary)
}

pub(super) fn create(root: &Path, args: Value) -> Result<Reply> {
    let request: CreateRequest = serde_json::from_value(args)?;
    let plan = Plan::read(request.object)?;
    if let Some(place) = &request.place {
        place.check()?;
    }
    // Every refusal that needs no modelling comes before the slow part.
    let (entry, folder) = projects::project_folder(root, &request.project)?;
    let folder_assets = folder.join("Assets");
    if assets::file_count(&folder_assets)? >= assets::MAX_FILES {
        return Err(format!(
            "Le projet contient déjà {} modèles, le maximum. Retirez-en un du dossier Assets.",
            assets::MAX_FILES
        )
        .into());
    }
    let host = Host::find()?;
    let space = Workspace::new()?;
    let built = build(&host, &space, &plan, request.picture)?;
    let model = inspect(&plan, &built.glb)?;

    let file = publish(&folder_assets, &plan.name, "glb", &built.glb)?;
    let source = keep_source(&folder, &file, &space);
    let placed = match request.place {
        Some(place) => match projects::place_model(root, &entry, &file, place) {
            Ok(value) => value,
            // The model is already in the project: say so rather than fail.
            Err(e) => json!({"error": e.to_string()}),
        },
        None => Value::Null,
    };
    let b = model.bounds();
    let triangles: usize = model
        .parts()
        .iter()
        .map(|p| p.geometry.mesh().indices().len() / 3)
        .sum();
    let mut value = plan.summary();
    value["file"] = json!(file);
    value["project"] = json!(entry.name);
    value["modeler"] = json!(host.label);
    value["size"] = json!([0, 1, 2].map(|i| b.max[i] - b.min[i]));
    value["triangles"] = json!(triangles);
    value["source"] = json!(source);
    value["next"] = json!(if placed.is_null() {
        "Dans Studio : Actualiser les ressources, choisir le modèle, cliquer au sol, puis F5"
    } else {
        "Dans Studio : ouvrir ou recharger le projet, puis F5 pour voir l’objet en action"
    });
    value["placed"] = placed;
    Ok(Reply {
        value,
        pictures: built.pictures,
    })
}

struct Built {
    glb: Vec<u8>,
    pictures: Vec<Vec<u8>>,
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    if !path.symlink_metadata()?.is_file() {
        return Err("fichier non standard".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("fichier trop grand".into());
    }
    Ok(bytes)
}

fn build(host: &Host, space: &Workspace, plan: &Plan, picture: bool) -> Result<Built> {
    let input = space.file("plan.json");
    let output = space.file("objet.glb");
    std::fs::write(&input, serde_json::to_vec(plan)?)?;
    let mut arguments: Vec<OsString> = vec![
        input.into(),
        output.clone().into(),
        "--source".into(),
        space.file("objet.blend").into(),
    ];
    if picture {
        arguments.extend(["--preview".into(), space.file("vue").into()]);
    }
    host.model(space, &arguments)?;
    let glb = read_limited(&output, assets::FILE_LIMIT as u64).map_err(|e| {
        format!("Objet modélisé inutilisable : {e}. Utilisez moins de segments ou de matières.")
    })?;
    let pictures = (0..2)
        .filter_map(|i| read_limited(&space.file(&format!("vue-{i}.png")), PICTURE_LIMIT).ok())
        .collect();
    Ok(Built { glb, pictures })
}

/// Reads the export back with the engine's importers and compares it with the
/// plan, so that a silent loss in the export is an error here.
fn inspect(plan: &Plan, glb: &[u8]) -> Result<ObjectModel> {
    let model = ObjectModel::from_glb(glb)?;
    assets::check(glb)?;
    if !model.is_described() {
        return Err("L’objet exporté a perdu son comportement".into());
    }
    let clips = &model.asset().clips;
    let same = plan.clips().count() == clips.len()
        && plan.clips().all(|(name, duration)| {
            clips
                .iter()
                .any(|c| c.name == name && (c.duration - duration).abs() < 0.05)
        });
    if !same {
        return Err("L’objet exporté a perdu une animation".into());
    }
    Ok(model)
}

/// Writes a new file under a free name, visible only once complete.
fn publish(folder: &Path, name: &str, extension: &str, bytes: &[u8]) -> Result<String> {
    use std::io::Write;
    let stem = plan::file_stem(name);
    let temp = folder.join(format!(".objet-{}.partial", std::process::id()));
    let mut file = std::fs::File::create(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.map_err(Into::into).and_then(|()| {
        for i in 1..=99 {
            // The prefix keeps clear of names reserved by the system.
            let name = if i == 1 {
                format!("Objet-{stem}.{extension}")
            } else {
                format!("Objet-{stem}-{i}.{extension}")
            };
            match std::fs::hard_link(&temp, folder.join(&name)) {
                Ok(()) => return Ok(name),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        }
        Err("Trop d’objets portent ce nom".into())
    });
    let _ = std::fs::remove_file(temp);
    result
}

/// Keeps the editable file next to the project's assets. Losing it does not
/// spoil the object, so a failure only leaves the field empty.
fn keep_source(folder: &Path, file: &str, space: &Workspace) -> Option<String> {
    let bytes = read_limited(&space.file("objet.blend"), SOURCE_LIMIT).ok()?;
    let sources: PathBuf = folder.join("Sources");
    if !sources.try_exists().ok()? {
        std::fs::create_dir(&sources).ok()?;
    }
    let meta = sources.symlink_metadata().ok()?;
    if !meta.is_dir() || !projects::plain(&meta) {
        return None;
    }
    let name = format!("{}.blend", file.strip_suffix(".glb")?);
    let mut out = std::fs::File::create_new(sources.join(&name)).ok()?;
    std::io::Write::write_all(&mut out, &bytes).ok()?;
    Some(format!("Sources/{name}"))
}

#[cfg(test)]
mod tests;
