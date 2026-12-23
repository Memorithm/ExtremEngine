//! Named editing sessions. Nothing here owns the play world.
use super::*;
use model::versions::{self, Revision};
use std::path::Path;
pub(super) mod catalog;
pub(super) use catalog::TEMPLATES;
pub(super) use catalog::{Entry, plain};

pub(super) const ROWS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    Browse,
    Refresh,
    Back,
    Page(i32),
    Pick(usize),
    TerrainSeed(i32),
    TerrainRelief,
    UndergroundWidth,
    Scenario,
    Create,
    Open(usize),
    Versions(usize),
    Restore(usize),
    Commit(bool),
}

pub(super) struct History {
    pub entry: Entry,
    pub items: Vec<Revision>,
    pub page: usize,
}

pub(super) enum Source {
    Template(starter::Options),
    Latest,
    Recovery {
        revision: Revision,
        bytes: String,
        number: usize,
    },
}

pub(super) struct Request {
    pub entry: Entry,
    pub source: Source,
}

#[derive(Default)]
pub(super) struct Browser {
    pub entries: Vec<Entry>,
    pub page: usize,
    pub name: String,
    pub template: usize,
    pub terrain: terrain::Settings,
    pub underground: underground::Width,
    pub scenario: starter::Scenario,
    pub request: Option<Request>,
    pub history: Option<History>,
    pub error: String,
}

pub(super) struct Manager {
    root: Option<PathBuf>,
    pub browser: Option<Browser>,
}

impl Default for Manager {
    fn default() -> Self {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Self {
            root: home
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join("ExtremStudio").join("Projets")),
            browser: None,
        }
    }
}

impl Manager {
    pub fn edit(&mut self, text: &str) {
        let Some(b) = self.browser.as_mut() else {
            return;
        };
        if b.request.is_some() || b.history.is_some() || text.is_empty() {
            return;
        }
        b.error.clear();
        for c in text.chars() {
            if c == '\u{8}' {
                b.name.pop();
            } else if b.name.chars().count() >= 24 {
                b.error = "Le nom est limité à 24 caractères".into();
            } else if !c.is_control() {
                b.name.push(c);
            }
        }
    }

    pub fn handle(
        &mut self,
        cmd: Command,
        studio: &mut Studio,
        world: &mut World,
        demo: &mut Demo,
    ) {
        use Command::*;
        if cmd == Browse && self.browser.is_none() {
            self.browser = Some(Browser {
                template: 4,
                ..Browser::default()
            });
        }
        let Some(b) = self.browser.as_mut() else {
            return;
        };
        b.error.clear();
        if cmd == Back {
            if b.request.take().is_none() && b.history.take().is_none() {
                self.browser = None;
            }
            return;
        }
        match b.apply(cmd, self.root.as_deref(), studio, world) {
            Ok(Some((next, staged, mode))) => {
                (*studio, *world, *demo) = (next, staged, mode);
                self.browser = None;
            }
            Ok(None) => (),
            Err(e) => {
                b.error = e.to_string().chars().take(78).collect();
            }
        }
    }
}

impl Browser {
    fn apply(
        &mut self,
        cmd: Command,
        root: Option<&Path>,
        studio: &Studio,
        world: &World,
    ) -> Result<Option<(Studio, World, Demo)>> {
        use Command::*;
        let root = root.ok_or("Dossier personnel indisponible")?;
        if let Some(request) = &self.request {
            let Commit(save) = cmd else {
                return Ok(None);
            };
            let entry = &request.entry;
            if let Source::Recovery {
                revision,
                bytes,
                number,
            } = &request.source
            {
                let dir = entry.checked_dir(root)?;
                let verified = model::read_revision(&dir, revision)?;
                if verified != *bytes {
                    return Err(
                        "La version choisie a changé, revenez à la liste et actualisez".into(),
                    );
                }
                let (staged, scene) = model::decode_revision(&dir, &verified)?;
                let (mut next, staged, mode) = prepare(entry, dir, staged, scene)?;
                if save {
                    studio.write_version(world)?;
                }
                next.write_version(&staged)?;
                next.status = format!("Version {number} restaurée dans une nouvelle copie");
                return Ok(Some((next, staged, mode)));
            }
            if save {
                studio.write_version(world)?;
            }
            if let Source::Template(settings) = request.source {
                entry.create(root, |dir| {
                    create_scene_with(dir, entry.template, &[], settings)
                })?;
            }
            return Ok(Some(load(root, entry)?));
        }
        if let Some(history) = &mut self.history {
            let dir = history.entry.checked_dir(root)?;
            match cmd {
                Refresh => {
                    history.items = versions::list(&dir)?;
                    history.page = 0;
                }
                Page(d) => {
                    history.page = history
                        .page
                        .saturating_add_signed(d as isize)
                        .min(history.items.len().saturating_sub(1) / ROWS);
                }
                Restore(i) => {
                    let revision = history.items.get(i).ok_or("Version introuvable")?.clone();
                    let bytes = model::read_revision(&dir, &revision)?;
                    model::decode_revision(&dir,&bytes)
                        .map_err(|_|"Version illisible ou ressources incompatibles, essayez une autre version")?;
                    let number = history.items.len() - i;
                    self.request = Some(Request {
                        entry: history.entry.clone(),
                        source: Source::Recovery {
                            revision,
                            bytes,
                            number,
                        },
                    });
                }
                _ => (),
            }
            return Ok(None);
        }
        match cmd {
            Browse | Refresh => {
                self.entries = catalog::scan(root)?;
                self.page = 0;
            }
            Page(d) => {
                self.page = self
                    .page
                    .saturating_add_signed(d as isize)
                    .min(self.entries.len().saturating_sub(1) / ROWS);
            }
            Pick(i) if i < TEMPLATES.len() => self.template = i,
            TerrainSeed(step)
                if starter::landscape(self.template) || underground::preset(self.template) =>
            {
                self.terrain.step(step)
            }
            TerrainRelief if starter::landscape(self.template) => self.terrain.toggle_relief(),
            UndergroundWidth if underground::preset(self.template) => {
                self.underground = self.underground.next()
            }
            Scenario if self.template >= 4 => self.scenario = self.scenario.next(),
            Create => {
                let entry = Entry::new(&self.name, self.template)?;
                if root.join(&entry.name).try_exists()? {
                    return Err("Ce nom est déjà utilisé".into());
                }
                self.request = Some(Request {
                    entry,
                    source: Source::Template(starter::Options {
                        terrain: starter::landscape(self.template).then_some(self.terrain),
                        souterrain: underground::preset(self.template).then_some(
                            underground::Settings {
                                seed: self.terrain.seed,
                                largeur: self.underground,
                            },
                        ),
                        scenario: self.scenario,
                    }),
                });
            }
            Versions(i) => {
                let entry = self.entries.get(i).ok_or("Actualisez les projets")?.clone();
                let items = versions::list(&entry.checked_dir(root)?)?;
                self.history = Some(History {
                    entry,
                    items,
                    page: 0,
                });
            }
            Open(i) => {
                let entry = self.entries.get(i).ok_or("Actualisez les projets")?.clone();
                if studio.project.as_ref() == Some(&entry) {
                    return Err("Projet déjà ouvert".into());
                }
                self.request = Some(Request {
                    entry,
                    source: Source::Latest,
                });
            }
            _ => (),
        }
        Ok(None)
    }
}

#[cfg(test)]
fn create_scene(dir: &Path, template: usize) -> Result<String> {
    create_scene_with(dir, template, &[], starter::Options::default())
}

fn create_scene_with(
    dir: &Path,
    template: usize,
    objects: &[starter::Object],
    settings: starter::Options,
) -> Result<String> {
    let mut world = World::new();
    let scene = match template {
        0 => model::pavilion(&mut world)?,
        1 => Scene::new("Studio 1"),
        2 => model::workshop(&mut world)?,
        3 => model::lagoon(&mut world)?,
        _ => starter::build(&mut world, template, objects, settings)?,
    };
    let studio = Studio::install(&mut world, scene, dir.to_owned())?;
    studio.write_version(&world)
}

fn load(root: &Path, entry: &Entry) -> Result<(Studio, World, Demo)> {
    let dir = entry.checked_dir(root)?;
    let (world, scene) = model::latest(&dir)?;
    prepare(entry, dir, world, scene)
}

fn prepare(
    entry: &Entry,
    dir: PathBuf,
    mut world: World,
    scene: Scene,
) -> Result<(Studio, World, Demo)> {
    let mut studio = Studio::install(&mut world, scene, dir)?;
    let demo = match entry.template {
        2 => Demo::Workshop,
        3 => Demo::Lagoon,
        _ => Demo::Pavilion,
    };
    studio.configure_view(demo);
    studio.project = Some(entry.clone());
    studio.status = if entry.template >= 4 {
        studio.orbit.center = Vec3::new(0., 0.7, 0.);
        studio.orbit.zoom = 0.52;
        format!("{}   /   F5 jouer   /   Ctrl+S enregistrer", entry.name)
    } else {
        format!("Projet ouvert   /   {}", entry.name)
    };
    studio.sync_lighting(&mut world)?;
    Ok((studio, world, demo))
}

impl Studio {
    fn check_project(&self) -> Result<()> {
        if let Some(e) = &self.project {
            let root = self
                .dir
                .parent()
                .and_then(Path::parent)
                .ok_or("Dossier absent")?;
            if self.dir != e.checked_dir(root)? {
                return Err("Projet déplacé".into());
            }
        }
        Ok(())
    }

    pub(super) fn write_version(&self, world: &World) -> Result<String> {
        self.check_project()?;
        if self.scene.name == "Studio 3" {
            assets::Catalog::scan(&self.dir.with_file_name("Assets"))?.verify(world)?;
        }
        model::save(self, world)
    }

    pub(super) fn check_access(&self, a: Action) -> Result<()> {
        if matches!(
            a,
            Action::Load
                | Action::Refresh
                | Action::Tune(..)
                | Action::ExportHeightmap
                | Action::ImportHeightmap
        ) {
            self.check_project()?;
        }
        Ok(())
    }
}

struct Scratch(PathBuf);
pub(super) use catalog::plain as plain_project_entry;

impl Scratch {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "extrem-projects-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
    fn root(&self) -> PathBuf {
        self.0.join("Studio").join("Projets")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run the same buttons as the interactive path against a private, disposable root.
pub(super) fn verify(app: &mut App, path: &str) -> Result<()> {
    use Command::*;
    let temp = Scratch::new()?;
    app.projects.root = Some(temp.root());
    let click = |app: &mut App, action: Action| -> Result<()> {
        let (x, y) = app
            .ui
            .target(action)
            .ok_or_else(|| format!("Missing {action:?}"))?;
        assert_eq!(app.ui.hit(Vec3::new(x, y, 0.)), Some(action));
        let mut input = Input::default();
        input.mouse.move_to(x, y);
        input.mouse_buttons.press(MouseButton::Left);
        app.advance(WIDTH, HEIGHT, &input, 0.)
    };
    let pick = |app: &mut App, c| click(app, Action::Projects(c));
    pick(app, Browse)?;
    let mut shortcut = Input::default();
    shortcut.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &shortcut, 0.)?;
    assert!(app.session.is_none());
    app.projects.edit("Alléa\u{8}e");
    pick(app, Pick(0))?;
    pick(app, Create)?;
    pick(app, Back)?;
    assert!(!temp.root().exists());
    pick(app, Create)?;
    pick(app, Commit(false))?;
    assert_eq!(app.studio.dir, temp.root().join("Allée/Scenes"));
    let view =
        |app: &App| -> Result<Vec<u8>> { Ok(viewport(&app.engine.renderer().gpu().read_rgba()?)) };
    let original = view(app)?;
    click(app, Action::Step(0, 0, 1))?;
    let edited = view(app)?;
    assert!(edited != original);
    pick(app, Browse)?;
    app.projects.edit("Cour");
    pick(app, Pick(1))?;
    pick(app, Create)?;
    pick(app, Commit(true))?;
    assert!(app.studio.scene.roots.is_empty());
    assert_eq!(app.studio.dir, temp.root().join("Cour/Scenes"));
    app.projects = Manager {
        root: Some(temp.root()),
        browser: None,
    };
    pick(app, Browse)?;
    let capture = |app: &App, extension: &str| -> Result<()> {
        let pixels = app.engine.renderer().gpu().read_rgba()?;
        let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
        for pixel in pixels.chunks_exact(4) {
            ppm.extend_from_slice(&pixel[..3]);
        }
        std::fs::write(Path::new(path).with_extension(extension), ppm)?;
        Ok(())
    };
    capture(app, "projects.ppm")?;
    pick(app, Open(0))?;
    pick(app, Commit(false))?;
    assert_eq!(app.studio.dir, temp.root().join("Allée/Scenes"));
    assert!(view(app)? == edited);
    println!(
        "Projects: cancel, two creations, save on switch, reload and identical viewport verified"
    );
    let dir = app.studio.dir.clone();
    let corrupt = dir.join(versions::next_name(&dir, 0)?);
    std::fs::write(&corrupt, b"incomplete")?;
    pick(app, Browse)?;
    pick(app, Versions(0))?;
    capture(app, "versions.ppm")?;
    pick(app, Restore(0))?;
    assert!(!app.projects.browser.as_ref().unwrap().error.is_empty());
    assert_eq!(versions::list(&dir)?.len(), 3);
    pick(app, Restore(2))?;
    pick(app, Commit(true))?;
    assert!(app.projects.browser.is_none());
    assert_eq!(versions::list(&dir)?.len(), 5);
    assert_eq!(std::fs::read(corrupt)?, b"incomplete");
    assert!(view(app)? == original);
    click(app, Action::Load)?;
    click(app, Action::Load)?;
    assert!(view(app)? == original);
    println!(
        "Versions: corrupt V3 refused, live scene saved as V4, V1 restored as V5 with identical pixels after reload"
    );
    Ok(())
}

const MAX_AI_PLAN: u64 = 65_536;

pub(super) struct AiDraft {
    plan: starter::Plan,
    pub name: String,
    pub template: &'static str,
    pub scenario: &'static str,
    pub entities: usize,
}

impl AiDraft {
    pub(super) fn validate(raw: serde_json::Value) -> Result<Self> {
        if !world_mcp::valid_args("world_preview", &raw) {
            return Err("Plan IA hors format ou hors limites".into());
        }
        let plan: starter::Plan = serde_json::from_value(raw)?;
        let template_index = plan.template()?;
        let entry = Entry::new(&plan.name, template_index)?;
        let mut world = World::new();
        let scene = starter::build(&mut world, template_index, &plan.objects, plan.options())?;
        let template = starter::PRESETS
            .iter()
            .find(|(_, _, i)| *i == template_index)
            .map(|(_, label, _)| *label)
            .ok_or("Modèle absent")?;
        Ok(Self {
            name: entry.name,
            template,
            scenario: plan.scenario.label(),
            entities: scene.roots.len(),
            plan,
        })
    }

    fn from_file(path: &Path) -> Result<Self> {
        use std::io::Read;
        let info = path.symlink_metadata().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                std::io::Error::new(error.kind(), "Ajoutez Plan-IA.json dans ExtremStudio")
            } else {
                error
            }
        })?;
        if !info.is_file() || !catalog::plain(&info) || info.len() > MAX_AI_PLAN {
            return Err("Plan-IA.json doit être un fichier normal de 64 Kio maximum".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_AI_PLAN + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_AI_PLAN {
            return Err("Plan IA trop grand".into());
        }
        Self::validate(serde_json::from_slice(&bytes)?)
    }

    fn receipt(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name, "template": self.template,
            "scenario": self.scenario, "entities": self.entities,
            "published": false
        })
    }
}

impl Manager {
    pub(super) fn preview_ai_plan(&self) -> Result<AiDraft> {
        let home = self
            .root
            .as_deref()
            .and_then(Path::parent)
            .ok_or("Dossier Studio absent")?;
        let meta = home.symlink_metadata().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                std::io::Error::new(
                    error.kind(),
                    "Créez le dossier ExtremStudio dans votre dossier personnel",
                )
            } else {
                error
            }
        })?;
        if !meta.is_dir() || !catalog::plain(&meta) {
            return Err("Dossier Studio invalide".into());
        }
        AiDraft::from_file(&home.join("Plan-IA.json"))
    }

    pub(super) fn publish_ai_plan(&self, draft: &AiDraft) -> Result<String> {
        let root = self.root.as_deref().ok_or("Dossier Studio absent")?;
        Ok(publish_starter(root, &draft.plan)?.name)
    }
}

pub(super) fn serve_worlds() -> std::io::Result<()> {
    let manager = Manager::default();
    let mut created = 0;
    let mut modelled = 0;
    world_mcp::run(|name, args| {
        match name {
        "object_guide" => Ok(forge::guide(&project_names(manager.root.as_deref())).into()),
        "object_preview" => forge::preview(args)
            .map(Into::into)
            .map_err(|e| e.to_string()),
        "object_create" if modelled < forge::MAX_PER_SESSION => {
            let root = manager
                .root
                .as_deref()
                .ok_or("Dossier Studio indisponible")?;
            let reply = forge::create(root, args).map_err(|e| e.to_string())?;
            modelled += 1;
            Ok(reply)
        }
        "object_create" => Err("Limite d’objets atteinte pour cette session".into()),
        "world_templates" if args.as_object().is_some_and(|v| v.is_empty()) => {
            Ok(serde_json::json!({
                "templates": starter::PRESETS.map(|(id, label, _)| serde_json::json!({"id": id, "label": label}))
            })
            .into())
        }
        "world_preview" => AiDraft::validate(args)
            .map(|draft| draft.receipt().into())
            .map_err(|e| e.to_string()),
        "world_create" if created < 8 => {
            let plan: starter::Plan = serde_json::from_value(args)
                .map_err(|_| "Paramètres de création invalides".to_string())?;
            let root = manager
                .root
                .as_deref()
                .ok_or("Dossier Studio indisponible")?;
            let result = publish_starter(root, &plan);
            let entry = result.map_err(|e| e.to_string())?;
            created += 1;
            Ok(serde_json::json!({
                "name": entry.name,
                "destination": "Extrem Studio / Projets",
                "next": "Actualiser, ouvrir le projet, puis F5 pour jouer"
            })
            .into())
        }
        "world_create" => Err("Limite de créations atteinte pour cette session".into()),
        _ => Err("Outil ou paramètres inconnus".into()),
    }
    })
}

fn project_names(root: Option<&Path>) -> Vec<String> {
    root.and_then(|root| catalog::scan(root).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.name)
        .collect()
}

/// Folder of an existing project, or the names a model can choose from.
pub(super) fn project_folder(root: &Path, name: &str) -> Result<(Entry, PathBuf)> {
    let entry = Entry::find(root, name).map_err(|_| {
        let names = project_names(Some(root));
        if names.is_empty() {
            "Aucun projet dans Studio, créez-en un avec world_create".to_owned()
        } else {
            format!(
                "Projet « {name} » absent. Projets disponibles : {}",
                names.join(", ")
            )
        }
    })?;
    let scenes = entry.checked_dir(root)?;
    let folder = scenes.parent().ok_or("Dossier absent")?.to_owned();
    Ok((entry, folder))
}

/// Where an object goes in a scene. `y` is the height its base rests on.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Placement {
    pub x: f32,
    pub z: f32,
    pub y: Option<f32>,
    #[serde(default)]
    pub rotation: f32,
}

impl Placement {
    pub fn check(&self) -> Result<()> {
        if [self.x, self.z, self.y.unwrap_or(0.)]
            .iter()
            .any(|v| !(-60. ..=60.).contains(v))
            || !(-360. ..=360.).contains(&self.rotation)
        {
            return Err("place : x, y et z vont de -60 à 60, rotation de -360 à 360".into());
        }
        Ok(())
    }
}

/// Adds a model of the project's folder to the latest scene and saves the
/// result as a new version. Earlier versions stay as they were.
pub(super) fn place_model(
    root: &Path,
    entry: &Entry,
    file: &str,
    at: Placement,
) -> Result<serde_json::Value> {
    at.check()?;
    let (mut studio, mut world, _) = load(root, entry)?;
    let index = studio
        .catalog
        .items
        .iter()
        .position(|item| assets::label(&item.key) == file)
        .ok_or("Le modèle n’est pas lisible par Studio")?;
    let y = match at.y {
        Some(y) => y,
        None => studio
            .scene
            .roots
            .iter()
            .filter(|&&id| {
                world.get::<BodyRole>(id) == Some(&BodyRole::Fixed)
                    && world.get::<lighting::Lamp>(id).is_none()
                    && world.get::<Name>(id).is_some_and(|n| {
                        !n.0.starts_with('@')
                            && !matches!(MATERIALS[material(&n.0)].0, "Eau" | "Olivier")
                    })
            })
            .filter_map(|&id| play::footing(*world.get::<Transform>(id)?, at.x, at.z))
            .reduce(f32::max)
            .unwrap_or(0.),
    };
    let scale = studio.catalog.items[index].dimensions;
    let transform = Transform {
        translation: Vec3::new(at.x, y + scale.y * 0.5, at.z),
        rotation: Quat::from_axis_angle(Vec3::Y, at.rotation.to_radians()),
        scale,
    };
    studio.place(&mut world, index, transform)?;
    let version = studio.write_version(&world)?;
    Ok(serde_json::json!({
        "x": at.x, "y": y, "z": at.z, "rotation": at.rotation, "scene": version
    }))
}

fn publish_starter(root: &Path, plan: &starter::Plan) -> Result<Entry> {
    let entry = Entry::new(&plan.name, plan.template()?)?;
    entry.create(root, |dir| {
        create_scene_with(dir, entry.template, &plan.objects, plan.options())
    })?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

    #[test]
    fn pinned_revision_rejects_replacement_and_preserves_active_edits() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let entry = Entry::new("Cour", 0)?;
        entry.create(&root, |dir| create_scene(dir, 0))?;
        let (mut s, mut w, mut demo) = load(&root, &entry)?;
        let first = versions::latest(&s.dir)?;
        let original = model::read_revision(&s.dir, &first)?;
        s.action(&mut w, Action::Step(0, 0, 1))?;
        let edited = lighting::encode(&s, &w)?;
        assert_ne!(original, edited);
        let mut m = Manager {
            root: Some(root),
            browser: None,
        };
        for cmd in [Browse, Versions(0), Restore(0)] {
            m.handle(cmd, &mut s, &mut w, &mut demo);
        }
        let source = std::fs::read_dir(&s.dir)?.next().unwrap()?.path();
        std::fs::write(&source, &edited)?;
        m.handle(Commit(true), &mut s, &mut w, &mut demo);
        assert!(m.browser.as_ref().unwrap().error.contains("changé"));
        assert_eq!(versions::list(&s.dir)?.len(), 1);
        assert_eq!(lighting::encode(&s, &w)?, edited);
        std::fs::write(source, original)?;
        for cmd in [Back, Back, Back] {
            m.handle(cmd, &mut s, &mut w, &mut demo);
        }
        assert!(m.browser.is_none());
        s.action(&mut w, Action::Undo)?;
        assert_ne!(lighting::encode(&s, &w)?, edited);
        Ok(())
    }

    #[test]
    fn history_paging_restores_the_selected_file_after_a_newer_save() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let entry = Entry::new("Test", 0)?;
        entry.create(&root, |dir| create_scene(dir, 0))?;
        let (mut s, mut w, mut demo) = load(&root, &entry)?;
        let id = s.editor.selection.unwrap();
        let first = *w.get::<Transform>(id).unwrap();
        for _ in 0..ROWS {
            s.action(&mut w, Action::Step(0, 0, 1))?;
            s.write_version(&w)?;
        }
        let mut m = Manager {
            root: Some(root),
            browser: None,
        };
        for cmd in [Browse, Versions(0), Page(1), Page(1), Restore(ROWS)] {
            m.handle(cmd, &mut s, &mut w, &mut demo);
        }
        assert_eq!(
            m.browser.as_ref().unwrap().history.as_ref().unwrap().page,
            1
        );
        s.write_version(&w)?;
        let originals = versions::list(&s.dir)?
            .iter()
            .map(|v| Ok((v.clone(), model::read_revision(&s.dir, v)?)))
            .collect::<Result<Vec<_>>>()?;
        m.handle(Commit(false), &mut s, &mut w, &mut demo);
        assert!(m.browser.is_none());
        assert_eq!(versions::list(&s.dir)?.len(), ROWS + 3);
        assert_eq!(
            w.get::<Transform>(s.editor.selection.unwrap()),
            Some(&first)
        );
        for (v, bytes) in originals {
            assert_eq!(model::read_revision(&s.dir, &v)?, bytes);
        }
        let (fresh, scene) = model::latest(&s.dir)?;
        assert_eq!(fresh.get::<Transform>(scene.roots[5]), Some(&first));
        Ok(())
    }

    #[test]
    fn all_templates_survive_a_fresh_catalog_and_reload() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        for (index, label) in TEMPLATES.iter().enumerate() {
            let e = Entry::new(label, index)?;
            e.create(&root, |dir| create_scene(dir, index))?;
        }
        let entries = catalog::scan(&root)?;
        assert_eq!(entries.len(), TEMPLATES.len());
        for entry in entries {
            let (mut studio, mut world, mode) = load(&root, &entry)?;
            assert_eq!(studio.scene.roots.is_empty(), entry.template == 1);
            assert_eq!(mode == Demo::Workshop, entry.template == 2);
            assert_eq!(mode == Demo::Lagoon, entry.template == 3);
            studio.action(&mut world, Action::Load)?;
            studio.action(&mut world, Action::Load)?;
            assert_eq!(studio.project.as_ref(), Some(&entry));
        }
        let mut w = World::new();
        let scene = model::bay(&mut w)?;
        let dir = temp.0.join("Scenes");
        let s = Studio::install(&mut w, scene, dir.clone())?;
        s.write_version(&w)?;
        assert_eq!(model::latest(&dir)?.1.roots.len(), s.scene.roots.len());
        Ok(())
    }

    #[test]
    fn failed_save_or_corrupt_destination_keeps_live_edits_and_selection() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let a = Entry::new("A", 0)?;
        a.create(&root, |dir| create_scene(dir, 0))?;
        let (mut s, mut w, mut demo) = load(&root, &a)?;
        s.action(&mut w, Action::Step(0, 0, 1))?;
        let id = s.editor.selection.unwrap();
        let t = *w.get::<Transform>(id).unwrap();
        let mut m = Manager {
            root: Some(root.clone()),
            browser: None,
        };
        m.handle(Browse, &mut s, &mut w, &mut demo);
        m.edit("B");
        m.handle(Create, &mut s, &mut w, &mut demo);
        std::fs::remove_dir(root.join("A/Assets"))?;
        m.handle(Commit(true), &mut s, &mut w, &mut demo);
        assert!(!m.browser.as_ref().unwrap().error.is_empty());
        assert!(!root.join("B").exists());
        assert_eq!(s.editor.selection, Some(id));
        std::fs::create_dir(root.join("A/Assets"))?;
        let b = Entry::new("B", 2)?;
        b.create(&root, |dir| create_scene(dir, 2))?;
        std::fs::write(
            root.join("B/Scenes/studio-340282366920938463463374607431768211455.ron"),
            b"broken",
        )?;
        for c in [Back, Refresh, Open(1), Commit(false)] {
            m.handle(c, &mut s, &mut w, &mut demo);
        }
        assert!(!m.browser.as_ref().unwrap().error.is_empty());
        assert_eq!(s.project.as_ref(), Some(&a));
        assert_eq!(s.editor.selection, Some(id));
        assert_eq!(w.get::<Transform>(id), Some(&t));
        assert!(demo == Demo::Pavilion);
        s.action(&mut w, Action::Undo)?;
        assert_ne!(w.get::<Transform>(id), Some(&t));
        Ok(())
    }
}

#[cfg(test)]
mod starter_roundtrip {
    use super::*;
    use crate::ui::Ui;

    #[test]
    fn heightmap_roundtrip_requires_confirmation_and_preserves_scene() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let plan = serde_json::from_value(serde_json::json!({
            "name": "Relief mesuré", "template": "montagne", "objects": []
        }))?;
        let entry = publish_starter(&root, &plan)?;
        let (mut studio, mut world, _) = load(&root, &entry)?;
        let path = studio
            .dir
            .with_file_name("Assets")
            .join(crate::heightmap::FILE);
        let before = lighting::encode(&studio, &world)?;
        studio.action(&mut world, Action::ExportHeightmap)?;
        let original = std::fs::read(&path)?;
        assert!(studio.action(&mut world, Action::ExportHeightmap).is_err());
        assert_eq!(std::fs::read(&path)?, original);

        let tile = studio
            .scene
            .roots
            .iter()
            .copied()
            .find(|&id| {
                world
                    .get::<Name>(id)
                    .is_some_and(|name| name.0.ends_with("Tuile 05-05"))
            })
            .ok_or("tuile centrale")?;
        let source = *world.get::<Transform>(tile).ok_or("position")?;
        let changed = crate::terrain::Brush::Raise
            .sculpt("Terre Tuile 05-05", crate::BodyRole::Fixed, source)
            .ok_or("sculpture")?;
        studio.set(&mut world, tile, changed)?;
        studio.action(&mut world, Action::ImportHeightmap)?;
        assert_eq!(world.get::<Transform>(tile), Some(&changed));
        studio.action(&mut world, Action::ImportHeightmap)?;
        assert_eq!(lighting::encode(&studio, &world)?, before);
        assert_eq!(studio.editor.undo_len(), 0);

        // A foreign image with wrong dimensions must not touch the scene.
        std::fs::write(&path, b"P5\n1 1\n255\n\0")?;
        studio.action(&mut world, Action::ImportHeightmap)?;
        assert!(studio.action(&mut world, Action::ImportHeightmap).is_err());
        assert_eq!(lighting::encode(&studio, &world)?, before);

        #[cfg(unix)]
        {
            // Neither import nor export follows an existing file alias.
            let outside = temp.0.join("original.pgm");
            std::fs::write(&outside, &original)?;
            std::fs::remove_file(&path)?;
            std::os::unix::fs::symlink(&outside, &path)?;
            studio.action(&mut world, Action::ImportHeightmap)?;
            assert!(studio.action(&mut world, Action::ImportHeightmap).is_err());
            assert!(studio.action(&mut world, Action::ExportHeightmap).is_err());
            assert_eq!(std::fs::read(&outside)?, original);
            assert_eq!(lighting::encode(&studio, &world)?, before);
            std::fs::remove_file(&path)?;
        }

        // External 8-bit PGM sets the first tile to 15 m, leaving other columns at -0.75 m.
        let mut external = b"P5\n9 9\n255\n".to_vec();
        external.extend([255].into_iter().chain([0; 80]));
        std::fs::write(&path, external)?;
        studio.action(&mut world, Action::ImportHeightmap)?;
        studio.action(&mut world, Action::ImportHeightmap)?;
        let edited = lighting::encode(&studio, &world)?;
        assert_ne!(edited, before);
        studio.action(&mut world, Action::Save)?;
        let (reopened, staged, _) = load(&root, &entry)?;
        assert_eq!(lighting::encode(&reopened, &staged)?, edited);
        let (_, runtime) = play::Session::start(&reopened, &staged)?;
        assert!(
            runtime
                .iter::<extrem_engine::BoxCollider>()
                .any(|(_, c)| c.half_extents.y == 8.)
        );
        Ok(())
    }

    #[test]
    fn published_worlds_reopen_and_win_in_a_separate_session() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        for (template, title, _) in starter::PRESETS
            .into_iter()
            .filter(|(_, _, i)| !underground::preset(*i))
        {
            let plan = serde_json::from_value(serde_json::json!({
                "name": title,
                "template": template,
                "objects": [{"kind":"tree", "x": 3.5, "z": -5.}]
            }))?;
            let entry = publish_starter(&root, &plan)?;
            assert!(publish_starter(&root, &plan).is_err());
            let (studio, authored, _) = load(&root, &entry)?;
            let baseline = lighting::encode(&studio, &authored)?;
            assert!(
                authored
                    .iter::<Name>()
                    .filter(|(_, n)| n.0 == "Olivier")
                    .count()
                    >= 1
            );
            let (mut run, mut simulation) = play::Session::start(&studio, &authored)?;
            if entry.template == terrain::TEMPLATE {
                let mut count = 0;
                for &id in &studio.scene.roots {
                    if !authored
                        .get::<Name>(id)
                        .is_some_and(|n| n.0.contains(" Tuile "))
                    {
                        continue;
                    }
                    let source = authored.get::<Transform>(id).ok_or("tuile sans position")?;
                    let expected = source.scale * 0.5;
                    assert!(simulation.iter::<extrem_engine::BoxCollider>().any(
                        |(copy, collider)| {
                            simulation
                                .get::<Transform>(copy)
                                .is_some_and(|t| t.translation == source.translation)
                                && collider.half_extents == expected
                        }
                    ));
                    count += 1;
                }
                assert_eq!(count, terrain::SIDE * terrain::SIDE);
            }
            assert!(run.has_goal() && !run.goal_reached);
            let mut input = Input::default();
            input.keys.press(KeyCode::ArrowUp);
            for _ in 0..165 {
                run.update(&mut simulation, &input, 1. / 30., false);
                if run.goal_reached {
                    break;
                }
            }
            assert!(
                run.goal_reached,
                "L'arrivée de {title} doit être atteignable"
            );
            assert_eq!(baseline, lighting::encode(&studio, &authored)?);
            let (opened, world, _) = load(&root, &entry)?;
            assert_eq!(baseline, lighting::encode(&opened, &world)?);
        }
        Ok(())
    }

    #[test]
    fn studio_controls_publish_the_same_terraces_as_mcp() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let mut world = World::new();
        let scene = Scene::new("Studio 1");
        let mut studio = Studio::install(&mut world, scene, temp.0.clone())?;
        let mut demo = Demo::Pavilion;
        let mut manager = Manager {
            root: Some(root.clone()),
            browser: None,
        };
        let mut ui = Ui::new();
        let size = Vec3::new(1180., 730., 1.);
        let click = |command,
                     manager: &mut Manager,
                     studio: &mut Studio,
                     world: &mut World,
                     demo: &mut Demo,
                     ui: &mut Ui|
         -> Result<()> {
            let browser = manager.browser.as_ref().ok_or("projets")?;
            ui.projects(browser, None, size, Vec3::ZERO);
            let action = Action::Projects(command);
            let (x, y) = ui.target(action).ok_or("contrôle absent")?;
            assert_eq!(ui.hit(Vec3::new(x, y, 0.)), Some(action));
            manager.handle(command, studio, world, demo);
            Ok(())
        };
        use Command::*;
        manager.handle(Browse, &mut studio, &mut world, &mut demo);
        manager.edit("Mon Vallon");
        for command in [
            Pick(terrain::TEMPLATE),
            TerrainSeed(1),
            TerrainRelief,
            Create,
            Commit(false),
        ] {
            click(
                command,
                &mut manager,
                &mut studio,
                &mut world,
                &mut demo,
                &mut ui,
            )?;
        }
        assert!(manager.browser.is_none());
        let plan = serde_json::from_value(serde_json::json!({
            "name": "Vallon MCP", "template": "vallons", "terrain": {"seed": 43, "relief": "marque"}
        }))?;
        let other = publish_starter(&root, &plan)?;
        let (other, other_world, _) = load(&root, &other)?;
        assert_eq!(studio.scene.roots.len(), terrain::SIDE * terrain::SIDE + 2);
        assert_eq!(
            lighting::encode(&studio, &world)?,
            lighting::encode(&other, &other_world)?
        );
        Ok(())
    }

    #[test]
    fn traversable_underground_routes_and_open_scenario() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        for (template, index, width, largeur) in [
            (
                "labyrinthe",
                underground::MAZE,
                underground::Width::Moyen,
                "moyen",
            ),
            (
                "grotte",
                underground::CAVE,
                underground::Width::Large,
                "large",
            ),
            (
                "conduites",
                underground::PIPE,
                underground::Width::Etroit,
                "etroit",
            ),
        ] {
            let plan = serde_json::from_value(serde_json::json!({
                "name": template, "template": template, "souterrain": {"seed":42, "largeur":largeur}
            }))?;
            let entry = publish_starter(&root, &plan)?;
            let (studio, original, _) = load(&root, &entry)?;
            let (mut run, mut world) = play::Session::start(&studio, &original)?;
            assert!(run.has_goal() && !run.goal_reached);
            let path = underground::waypoints(index, 42, width);
            for edge in path.windows(2) {
                let [ax, az] = edge[0];
                let [bx, bz] = edge[1];
                let axis = Vec3::new(bx - ax, 0., bz - az).normalized();
                let key = if bx > ax {
                    KeyCode::ArrowRight
                } else if bx < ax {
                    KeyCode::ArrowLeft
                } else if bz > az {
                    KeyCode::ArrowDown
                } else {
                    KeyCode::ArrowUp
                };
                let target = Vec3::new(bx, 0., bz);
                let mut input = Input::default();
                input.keys.press(key);
                for _ in 0..340 {
                    let p = run.test_position(&world);
                    if (target - p).dot(axis) < 0.14 {
                        break;
                    }
                    run.update(&mut world, &input, 1. / 30., false);
                }
                let p = run.test_position(&world);
                assert!(
                    (target - p).dot(axis) < 0.14,
                    "{template} blocked at {p:?} toward {target:?}"
                );
                assert!(
                    run.height < 0.01,
                    "{template} spawned or rose onto its roof"
                );
            }
            assert!(run.goal_reached, "{template} goal must be reachable");
        }
        let plan = serde_json::from_value(serde_json::json!({
            "name":"Promenade","template":"riviere","scenario":"exploration",
            "objects":[{"kind":"feuillu","x":10,"z":2}]
        }))?;
        let entry = publish_starter(&root, &plan)?;
        let (studio, original, _) = load(&root, &entry)?;
        assert!(
            original
                .iter::<BodyRole>()
                .any(|(_, role)| *role == BodyRole::Decoration)
        );
        let (run, world) = play::Session::start(&studio, &original)?;
        assert!(!run.has_goal() && !run.goal_reached);
        for (id, name) in original
            .iter::<Name>()
            .filter(|(_, name)| name.0 == "Eau Courant")
        {
            let source = original.get::<Transform>(id).ok_or("eau sans position")?;
            assert!(
                world.iter::<Transform>().any(|(copy, t)| t == source
                    && world.get::<extrem_engine::BoxCollider>(copy).is_none()),
                "{name:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn material_lab_selection_roundtrips_into_the_scene_without_replacing_assets() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        let entry = Entry::new("Materiau", 0)?;
        entry.create(&root, |dir| create_scene(dir, 0))?;
        let (mut studio, mut world, _) = load(&root, &entry)?;
        let first = studio.scene.roots[0];
        let second = studio.scene.roots[1];
        let draft = crate::material_editor::Editor::new()?;
        let baseline = lighting::encode(&studio, &world)?;
        let assets = studio.dir.with_file_name("Assets");
        let albedo = assets.join("Albedo.bmp");
        let relief = assets.join("Relief.bmp");
        std::fs::write(&albedo, b"existing albedo")?;
        std::fs::write(&relief, b"existing texture")?;
        let expect_first = draft.graph.bake([128; 2])?;
        let mut another = draft.graph.clone();
        another.nodes[another.outputs.albedo] = crate::material_lab::Node::Color([0.1, 0.6, 0.8]);
        let expect_second = another.bake([128; 2])?;
        studio.editor.selection = Some(first);
        studio.apply_material_graph(&mut world, &draft.graph)?;
        assert_eq!(lighting::surface(&world, first).procedural_slot(), Some(0));
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(lighting::encode(&studio, &world)?, baseline);
        studio.action(&mut world, Action::Redo)?;
        studio.editor.selection = Some(second);
        studio.apply_material_graph(&mut world, &another)?;
        studio.apply_material_graph(&mut world, &another)?;
        assert_eq!(lighting::surface(&world, second).procedural_slot(), Some(1));
        assert_eq!(studio.procedural.choices().collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(std::fs::read(&albedo)?, b"existing albedo");
        assert_eq!(std::fs::read(&relief)?, b"existing texture");
        let maps = studio.procedural.maps();
        assert_ne!(
            maps[0].as_ref().unwrap().albedo.rgba8(),
            maps[1].as_ref().unwrap().albedo.rgba8()
        );
        for (index, expected) in [(0, expect_first), (1, expect_second)] {
            let map = maps[index].as_ref().unwrap();
            assert_eq!(map.albedo.rgba8(), expected.albedo.as_flattened());
            let pixel = |i: usize| {
                [
                    expected.normal[i][0],
                    expected.normal[i][1],
                    expected.roughness[i][0],
                    expected.metallic[i][0],
                ]
            };
            assert_eq!(&map.detail.rgba8()[..4], &pixel(0));
        }

        let revised = lighting::encode(&studio, &world)?;
        assert!(revised.starts_with("// Extrem Studio 9\n"));
        assert_ne!(baseline, revised);
        studio.write_version(&world)?;
        let (opened, scene, _) = load(&root, &entry)?;
        assert_eq!(
            lighting::surface(&scene, opened.scene.roots[0]).procedural_slot(),
            Some(0)
        );
        assert_eq!(
            lighting::surface(&scene, opened.scene.roots[1]).procedural_slot(),
            Some(1)
        );
        assert_eq!(lighting::encode(&opened, &scene)?, revised);
        let reopened = opened.procedural.maps();
        for i in 0..2 {
            assert_eq!(
                reopened[i].as_ref().unwrap().albedo.rgba8(),
                maps[i].as_ref().unwrap().albedo.rgba8()
            );
        }
        let (_, runtime) = play::Session::start(&opened, &scene)?;
        for i in 0..2 {
            assert!(
                runtime
                    .iter::<extrem_gpu::PbrMaterial>()
                    .any(|(_, mat)| { mat.pattern == extrem_gpu::SurfacePattern::Procedural(i) })
            );
        }
        let graph_file = std::fs::read_dir(assets)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("Graphe-")
            })
            .unwrap();
        std::fs::write(graph_file, b"changed")?;
        assert!(load(&root, &entry).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires a native renderer adapter"]
    fn material_lab_gui_two_graphs_through_real_buttons_and_play() -> Result<()> {
        use crate::material_editor::{Command as Mat, Field as MatField};
        use crate::workbench::{Command as Editor, Item, Menu};

        let temp = Scratch::new()?;
        let root = temp.root();
        let entry = Entry::new("Materiaux", 0)?;
        entry.create(&root, |dir| create_scene(dir, 0))?;
        let (studio, world, _) = load(&root, &entry)?;
        let [first, second] = [studio.scene.roots[0], studio.scene.roots[1]];
        let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Pavilion)?;
        app.studio = studio;
        *app.engine.world_mut() = world;
        app.advance(WIDTH, HEIGHT, &Input::default(), 0.)?;
        let click = |app: &mut App, action: Action| -> Result<()> {
            let (x, y) = app
                .ui
                .target(action)
                .ok_or_else(|| format!("{action:?} absent"))?;
            assert_eq!(app.ui.hit(Vec3::new(x, y, 0.)), Some(action));
            let mut input = Input::default();
            input.mouse.move_to(x, y);
            input.mouse_buttons.press(MouseButton::Left);
            app.advance(WIDTH, HEIGHT, &input, 0.)
        };
        let open = |app: &mut App| -> Result<()> {
            click(app, Action::Workbench(Editor::Menu(Menu::File)))?;
            click(app, Action::Workbench(Editor::Invoke(Item::Materials)))
        };
        click(&mut app, Action::Select(first))?;
        open(&mut app)?;
        click(&mut app, Action::Material(Mat::Apply))?;
        click(&mut app, Action::Material(Mat::Close))?;
        click(&mut app, Action::Select(second))?;
        open(&mut app)?;
        click(&mut app, Action::Material(Mat::Adjust(MatField::Seed, 1)))?;
        click(&mut app, Action::Material(Mat::Apply))?;
        click(&mut app, Action::Material(Mat::Close))?;
        for (index, entity) in [first, second].into_iter().enumerate() {
            assert_eq!(
                lighting::surface(app.engine.world(), entity).procedural_slot(),
                Some(index)
            );
        }
        let editor_pixels = app.engine.renderer().gpu().read_rgba()?;
        assert_eq!(editor_pixels.len(), (WIDTH * HEIGHT * 4) as usize);

        let mut start = Input::default();
        start.keys.press(KeyCode::F5);
        app.advance(WIDTH, HEIGHT, &start, 0.)?;
        assert!(app.session.is_some());
        assert_eq!(
            app.engine.renderer().gpu().read_rgba()?.len(),
            editor_pixels.len()
        );
        Ok(())
    }

    #[test]
    fn ai_preview_is_read_only_and_confirmation_uses_the_validated_plan() -> Result<()> {
        let scratch = Scratch::new()?;
        let root = scratch.root();
        let home = root.parent().ok_or("dossier")?;
        std::fs::create_dir(home)?;
        let file = home.join("Plan-IA.json");
        std::fs::write(
            &file,
            r#"{"name":"Cour IA","template":"cour","scenario":"parcours"}"#,
        )?;
        let manager = Manager {
            root: Some(root.clone()),
            browser: None,
        };
        let draft = manager.preview_ai_plan()?;
        assert_eq!(draft.name, "Cour IA");
        assert!(draft.entities > 0);
        assert!(!root.exists());
        drop(manager.preview_ai_plan()?);
        assert!(!root.exists());
        std::fs::write(&file, r#"{"name":"Autre","template":"grotte"}"#)?;
        assert_eq!(manager.publish_ai_plan(&draft)?, "Cour IA");
        assert!(!root.join("Autre").exists());
        assert!(manager.publish_ai_plan(&draft).is_err());
        let entries = catalog::scan(&root)?;
        assert_eq!(entries.len(), 1);
        let (studio, authored, _) = load(&root, &entries[0])?;
        assert_eq!(studio.scene.roots.len(), draft.entities);
        let (run, _) = play::Session::start(&studio, &authored)?;
        assert!(run.has_goal());
        std::fs::write(
            &file,
            r#"{"name":"Refuse","template":"cour","objects":[{"kind":"tree","x":31,"z":0}]}"#,
        )?;
        assert!(manager.preview_ai_plan().is_err());
        assert_eq!(catalog::scan(&root)?.len(), 1);
        Ok(())
    }

    #[test]
    fn ai_scene_edit_requires_confirmation_and_is_undoable() -> Result<()> {
        let scratch = Scratch::new()?;
        let root = scratch.root();
        let entry = Entry::new("Cour", 0)?;
        entry.create(&root, |dir| create_scene(dir, 0))?;
        let (mut studio, mut world, _) = load(&root, &entry)?;
        let id = studio.editor.selection.ok_or("sélection")?;
        let object = &world.get::<Name>(id).ok_or("nom")?.0;
        let actual = *world.get::<Transform>(id).ok_or("position")?;
        let file = studio
            .dir
            .with_file_name("Assets")
            .join("Modification-IA.json");
        std::fs::write(
            &file,
            serde_json::to_vec(&serde_json::json!({
                "version":1,"project":"Cour","object":object,"translation_delta":[1,0,0]
            }))?,
        )?;
        let proposal = crate::scene_edit_plan::Draft::from_project(&studio, &world)?;
        assert_eq!(world.get::<Transform>(id), Some(&actual));
        studio.set(
            &mut world,
            id,
            Transform {
                translation: actual.translation + Vec3::Z,
                ..actual
            },
        )?;
        assert!(proposal.apply(&mut studio, &mut world).is_err());
        studio.action(&mut world, Action::Undo)?;
        let proposal = crate::scene_edit_plan::Draft::from_project(&studio, &world)?;
        std::fs::write(&file, b"broken after preview")?;
        proposal.apply(&mut studio, &mut world)?;
        let moved = world.get::<Transform>(id).unwrap();
        assert_eq!(moved.translation, actual.translation + Vec3::X);
        assert!(proposal.apply(&mut studio, &mut world).is_err());
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(world.get::<Transform>(id), Some(&actual));
        Ok(())
    }

    #[test]
    fn invalid_world_is_not_published() -> Result<()> {
        let temp = Scratch::new()?;
        let root = temp.root();
        for plan in [
            serde_json::json!({"name":"../Avant","template":"prairie"}),
            serde_json::json!({"name":"Avant","template":"prairie","terrain":{"seed":20,"relief":"doux"}}),
            serde_json::json!({"name":"Avant","template":"vallons","terrain":{"seed":10000,"relief":"doux"}}),
            serde_json::json!({"name":"Avant","template":"vallons","objects":[{"kind":"tree","x":18,"z":0}]}),
            serde_json::json!({"name":"Avant","template":"prairie",
                "objects":[{"kind":"tree","x":31,"z":0}]}),
        ] {
            assert!(publish_starter(&root, &serde_json::from_value(plan)?).is_err());
            assert!(catalog::scan(&root)?.is_empty());
        }
        Ok(())
    }
}
