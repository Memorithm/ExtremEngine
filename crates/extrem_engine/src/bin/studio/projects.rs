//! Named editing sessions. Nothing here owns the play world.
use super::*;
use std::path::Path;
mod catalog;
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
    Create,
    Open(usize),
    Commit(bool),
}

pub(super) struct Request {
    pub entry: Entry,
    pub create: bool,
}

#[derive(Default)]
pub(super) struct Browser {
    pub entries: Vec<Entry>,
    pub page: usize,
    pub name: String,
    pub template: usize,
    pub request: Option<Request>,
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
        if b.request.is_some() || text.is_empty() {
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
            self.browser = Some(Browser::default());
        }
        let Some(b) = self.browser.as_mut() else {
            return;
        };
        b.error.clear();
        if cmd == Back {
            if b.request.take().is_none() {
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
            if save {
                studio.write_version(world)?;
            }
            let entry = &request.entry;
            if request.create {
                entry.create(root, |dir| create_scene(dir, entry.template))?;
            }
            let staged = load(root, entry)?;
            return Ok(Some(staged));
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
            Create => {
                let entry = Entry::new(&self.name, self.template)?;
                if root.join(&entry.name).try_exists()? {
                    return Err("Ce nom est déjà utilisé".into());
                }
                self.request = Some(Request {
                    entry,
                    create: true,
                });
            }
            Open(i) => {
                let entry = self.entries.get(i).ok_or("Actualisez les projets")?.clone();
                if studio.project.as_ref() == Some(&entry) {
                    return Err("Projet déjà ouvert".into());
                }
                self.request = Some(Request {
                    entry,
                    create: false,
                });
            }
            _ => (),
        }
        Ok(None)
    }
}

fn create_scene(dir: &Path, template: usize) -> Result<String> {
    let mut world = World::new();
    let scene = match template {
        0 => model::pavilion(&mut world)?,
        1 => Scene::new("Studio 1"),
        2 => model::workshop(&mut world)?,
        3 => model::lagoon(&mut world)?,
        _ => return Err("Modèle absent".into()),
    };
    let studio = Studio::install(&mut world, scene, dir.to_owned())?;
    studio.write_version(&world)
}

fn load(root: &Path, entry: &Entry) -> Result<(Studio, World, Demo)> {
    let dir = entry.checked_dir(root)?;
    let (mut world, scene) = model::latest(&dir)?;
    let mut studio = Studio::install(&mut world, scene, dir)?;
    let demo = match entry.template {
        2 => Demo::Workshop,
        3 => Demo::Lagoon,
        _ => Demo::Pavilion,
    };
    studio.configure_view(demo);
    studio.project = Some(entry.clone());
    studio.status = format!("Projet ouvert   /   {}", entry.name);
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
        if matches!(a, Action::Load | Action::Refresh | Action::Tune(..)) {
            self.check_project()?;
        }
        Ok(())
    }
}

struct Scratch(PathBuf);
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
    let pixels = app.engine.renderer().gpu().read_rgba()?;
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in pixels.chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(Path::new(path).with_extension("projects.ppm"), ppm)?;
    pick(app, Open(0))?;
    pick(app, Commit(false))?;
    assert_eq!(app.studio.dir, temp.root().join("Allée/Scenes"));
    assert!(view(app)? == edited);
    println!(
        "Projects: cancel, two creations, save on switch, reload and identical viewport verified"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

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
