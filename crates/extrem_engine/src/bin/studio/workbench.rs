use super::{
    Action, BodyRole,
    lighting::{LampKind, ShadowQuality},
};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const VERSION: u8 = 1;
const MAX_BYTES: u64 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preferences {
    version: u8,
    pub grid: bool,
    pub snap: bool,
    pub shelf: bool,
    #[serde(default)]
    pub shadow_quality: ShadowQuality,
    #[serde(default)]
    pub hide_scene: bool,
    #[serde(default)]
    pub hide_inspector: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self::new(true, true, true)
    }
}

impl Preferences {
    pub fn new(grid: bool, snap: bool, shelf: bool) -> Self {
        Self {
            version: VERSION,
            grid,
            snap,
            shelf,
            shadow_quality: ShadowQuality::default(),
            hide_scene: false,
            hide_inspector: false,
        }
    }

    fn set(&mut self, field: Field) {
        if field == Field::Shadows {
            self.shadow_quality = self.shadow_quality.next();
            return;
        }
        let value = match field {
            Field::Grid => &mut self.grid,
            Field::Snap => &mut self.snap,
            Field::Shelf => &mut self.shelf,
            Field::Scene => &mut self.hide_scene,
            Field::Inspector => &mut self.hide_inspector,
            Field::Shadows => unreachable!(),
        };
        *value = !*value;
    }
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn config_path() -> io::Result<PathBuf> {
    let dir = if cfg!(windows) {
        absolute_env("LOCALAPPDATA")
    } else {
        absolute_env("XDG_CONFIG_HOME").or_else(|| absolute_env("HOME").map(|p| p.join(".config")))
    };
    Ok(dir
        .ok_or_else(|| io::Error::other("dossier de configuration indisponible"))?
        .join("ExtremStudio")
        .join("preferences.ron"))
}

fn read(path: &Path) -> io::Result<Preferences> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Preferences::default()),
        Err(err) => return Err(err),
    };
    let mut text = String::new();
    file.take(MAX_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("fichier de préférences trop grand"));
    }
    let settings: Preferences = ron::from_str(&text).map_err(io::Error::other)?;
    if settings.version != VERSION {
        return Err(io::Error::other("version de préférences non reconnue"));
    }
    Ok(settings)
}

fn write(path: &Path, settings: Preferences) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let data = ron::to_string(&settings).map_err(io::Error::other)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("dossier absent"))?;
    fs::create_dir_all(parent)?;
    let (temp, mut file) = (0..32)
        .find_map(|_| {
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let temp = parent.join(format!(
                ".preferences.{}.{serial}.partial",
                std::process::id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => Some(Ok((temp, file))),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => None,
                Err(err) => Some(Err(err)),
            }
        })
        .ok_or_else(|| io::Error::other("préférences temporaires indisponibles"))??;
    let result = file
        .write_all(data.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    File,
    Edit,
    View,
    Play,
    Help,
    World,
    Characters,
    Capture,
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Projects,
    Materials,
    Save,
    Reload,
    Undo,
    Redo,
    Grid,
    Snap,
    Shelf,
    Home,
    Frame,
    Copy,
    View,
    Flight,
    Scene,
    Inspector,
    Focus,
    Standard,
    Play,
    Assets,
    Paint,
    Lighting,
    PlacePoint,
    PlaceSpot,
    PlaceRectangle,
    CharacterRole,
    CharacterGoal,
    CharacterPatrol,
    CharacterLink,
    CharacterUnlink,
    CharacterExport,
    RigPreview,
    CaptureViewport,
    AiPreview,
    LocalModelPreview,
    AiEditPreview,
    CaptureClip,
    Vehicle,
    Ragdoll,
    Crate,
    RaiseTerrain,
    LowerTerrain,
    SeedVoxel,
    AddVoxel,
    CarveVoxel,
    ExportHeightmap,
    ImportHeightmap,
}

impl Item {
    fn action(self) -> Action {
        match self {
            Self::Projects => Action::Projects(super::projects::Command::Browse),
            Self::Materials => Action::Material(super::material_editor::Command::Open),
            Self::Save => Action::Save,
            Self::Reload => Action::Load,
            Self::Undo => Action::Undo,
            Self::Redo => Action::Redo,
            Self::Grid => Action::Grid,
            Self::Snap => Action::Snap,
            Self::Shelf => Action::Shelf,
            Self::Home => Action::Home,
            Self::Frame => Action::Frame,
            Self::Copy => Action::Copy,
            Self::View => Action::View,
            Self::Flight => Action::Flight,
            Self::Scene => Action::ScenePanel,
            Self::Inspector => Action::InspectorPanel,
            Self::Focus => Action::Panels(false),
            Self::Standard => Action::Panels(true),
            Self::Play => Action::Play,
            Self::Assets => Action::Refresh,
            Self::Paint => Action::PaintPointer,
            Self::Lighting => Action::Inspector(true),
            Self::PlacePoint => Action::PlaceLight(LampKind::Point),
            Self::PlaceSpot => Action::PlaceLight(LampKind::Spot),
            Self::PlaceRectangle => Action::PlaceLight(LampKind::Rectangle),
            Self::CharacterRole => Action::MarkNpc(false),
            Self::CharacterGoal => Action::MarkNpc(true),
            Self::CharacterPatrol => Action::MarkNpcPatrol,
            Self::CharacterLink => Action::LinkNpcCharacter(true),
            Self::CharacterUnlink => Action::LinkNpcCharacter(false),
            Self::CharacterExport => Action::CharacterExport,
            Self::RigPreview => Action::RigPreviewOpen,
            Self::CaptureViewport => Action::CaptureViewport,
            Self::AiPreview => Action::AiPreview,
            Self::LocalModelPreview => Action::LocalModelPreview,
            Self::AiEditPreview => Action::AiEditPreview,
            Self::CaptureClip => Action::CaptureClip,
            Self::Vehicle => Action::PlacePhysical(BodyRole::Vehicle),
            Self::RaiseTerrain => Action::TerrainBrush(super::terrain::Brush::Raise),
            Self::LowerTerrain => Action::TerrainBrush(super::terrain::Brush::Lower),
            Self::SeedVoxel => Action::VoxelBrush(super::voxel_volume::Brush::Seed),
            Self::AddVoxel => Action::VoxelBrush(super::voxel_volume::Brush::Add),
            Self::CarveVoxel => Action::VoxelBrush(super::voxel_volume::Brush::Carve),
            Self::ExportHeightmap => Action::ExportHeightmap,
            Self::ImportHeightmap => Action::ImportHeightmap,
            Self::Ragdoll => Action::PlacePhysical(BodyRole::Ragdoll),
            Self::Crate => Action::PlacePhysical(BodyRole::Crate),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Shadows,
    Grid,
    Snap,
    Shelf,
    Scene,
    Inspector,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Menu(Menu),
    Invoke(Item),
    Preferences,
    Help,
    CharacterHelp,
    Close,
    Hold,
    Toggle(Field),
    Reset,
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Panel {
    #[default]
    Closed,
    Menu(Menu),
    Preferences(Preferences),
    Help,
    CharacterHelp,
}

#[derive(Default)]
pub(super) struct Workbench {
    pub panel: Panel,
    pub defaults: Preferences,
    path: Option<PathBuf>,
}

pub(super) struct Routed {
    pub captured: bool,
    pub action: Option<Action>,
    pub settings: Option<Preferences>,
    pub error: Option<io::Error>,
}

impl Workbench {
    pub fn connect_preferences(&mut self) -> io::Result<Preferences> {
        let path = config_path()?;
        let defaults = read(&path)?;
        self.path = Some(path);
        self.defaults = defaults;
        Ok(defaults)
    }

    pub fn route(&mut self, click: Option<Action>, escape: bool, live: Preferences) -> Routed {
        let open = self.panel != Panel::Closed;
        let mut out = Routed {
            captured: open,
            action: None,
            settings: None,
            error: None,
        };
        if escape && open {
            self.panel = Panel::Closed;
            return out;
        }
        let Some(Action::Workbench(command)) = click else {
            if open {
                if click.is_some() {
                    self.panel = Panel::Closed;
                }
            } else {
                out.action = click;
            }
            return out;
        };
        out.captured = true;
        match (self.panel, command) {
            (Panel::Closed | Panel::Menu(_), Command::Menu(menu)) => {
                self.panel = if self.panel == Panel::Menu(menu) {
                    Panel::Closed
                } else {
                    Panel::Menu(menu)
                };
            }
            (Panel::CharacterHelp, Command::Invoke(Item::CharacterExport))
            | (Panel::Menu(_), Command::Invoke(_)) => {
                let Command::Invoke(item) = command else {
                    unreachable!()
                };
                self.panel = Panel::Closed;
                out.action = Some(item.action());
            }
            (Panel::Menu(_), Command::Preferences) => self.panel = Panel::Preferences(live),
            (Panel::Menu(_), Command::Help) => self.panel = Panel::Help,
            (Panel::Menu(Menu::Characters), Command::CharacterHelp) => {
                self.panel = Panel::CharacterHelp
            }
            (Panel::Preferences(mut draft), Command::Toggle(field)) => {
                draft.set(field);
                self.panel = Panel::Preferences(draft);
            }
            (Panel::Preferences(_), Command::Reset) => {
                self.panel = Panel::Preferences(Preferences::default());
            }
            (Panel::Preferences(draft), Command::Apply) => {
                match self
                    .path
                    .as_deref()
                    .ok_or_else(|| io::Error::other("stockage indisponible"))
                    .and_then(|path| write(path, draft))
                {
                    Ok(()) => {
                        self.defaults = draft;
                        self.panel = Panel::Closed;
                        out.settings = Some(draft);
                    }
                    Err(err) => out.error = Some(err),
                }
            }
            (_, Command::Close) => self.panel = Panel::Closed,
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn scratch() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!(
            "extrem-workbench-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn old_preferences_keep_both_panels_visible() -> io::Result<()> {
        let dir = scratch();
        fs::create_dir_all(&dir)?;
        let path = dir.join("preferences.ron");
        fs::write(&path, "(version:1,grid:false,snap:true,shelf:false)")?;
        assert_eq!(read(&path)?, Preferences::new(false, true, false));
        let mut next = read(&path)?;
        next.set(Field::Scene);
        next.set(Field::Inspector);
        next.set(Field::Shadows);
        next.set(Field::Shadows);
        assert_eq!(next.shadow_quality, ShadowQuality::Contact);
        write(&path, next)?;
        assert_eq!(read(&path)?, next);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn versioned_preferences_replace_only_their_own_file() -> io::Result<()> {
        let dir = scratch();
        let path = dir.join("preferences.ron");
        assert_eq!(read(&path)?, Preferences::default());
        let next = Preferences::new(false, true, false);
        write(&path, next)?;
        fs::write(dir.join("scene.ron"), "unrelated")?;
        assert_eq!(read(&path)?, next);
        write(&path, Preferences::default())?;
        assert_eq!(read(&path)?, Preferences::default());
        assert_eq!(fs::read_to_string(dir.join("scene.ron"))?, "unrelated");
        assert_eq!(fs::read_dir(&dir)?.count(), 2);
        fs::write(&path, "(version:2,grid:true,snap:true,shelf:true)")?;
        assert!(read(&path).is_err());
        fs::write(&path, vec![b' '; MAX_BYTES as usize + 1])?;
        assert!(read(&path).is_err());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn open_menu_blocks_scene_click_and_explicit_command_is_forwarded() {
        let mut ui = Workbench::default();
        let prefs = Preferences::default();
        let opening = ui.route(
            Some(Action::Workbench(Command::Menu(Menu::File))),
            false,
            prefs,
        );
        assert!(opening.captured && opening.action.is_none());
        let outside = ui.route(Some(Action::Grid), false, prefs);
        assert!(outside.captured && outside.action.is_none());
        assert_eq!(ui.panel, Panel::Closed);
        ui.route(
            Some(Action::Workbench(Command::Menu(Menu::Edit))),
            false,
            prefs,
        );
        let invoked = ui.route(
            Some(Action::Workbench(Command::Invoke(Item::Undo))),
            false,
            prefs,
        );
        assert_eq!(invoked.action, Some(Action::Undo));
        assert_eq!(ui.panel, Panel::Closed);
    }

    #[test]
    fn preference_cancel_and_failed_write_never_change_defaults() {
        let mut ui = Workbench::default();
        let prefs = Preferences::default();
        ui.route(
            Some(Action::Workbench(Command::Menu(Menu::Edit))),
            false,
            prefs,
        );
        ui.route(Some(Action::Workbench(Command::Preferences)), false, prefs);
        ui.route(
            Some(Action::Workbench(Command::Toggle(Field::Grid))),
            false,
            prefs,
        );
        let rejected = ui.route(Some(Action::Workbench(Command::Apply)), false, prefs);
        assert!(rejected.error.is_some() && rejected.settings.is_none());
        assert_eq!(
            ui.panel,
            Panel::Preferences(Preferences::new(false, true, true))
        );
        assert!(ui.route(None, true, prefs).captured);
        assert_eq!(ui.panel, Panel::Closed);
        assert_eq!(ui.defaults, prefs);
    }

    #[test]
    fn applying_preferences_publishes_only_after_save() -> io::Result<()> {
        let dir = scratch();
        let path = dir.join("preferences.ron");
        let draft = Preferences::new(false, false, false);
        let mut ui = Workbench {
            panel: Panel::Preferences(draft),
            path: Some(path.clone()),
            ..Workbench::default()
        };
        let outcome = ui.route(
            Some(Action::Workbench(Command::Apply)),
            false,
            Preferences::default(),
        );
        assert!(outcome.error.is_none());
        assert_eq!(outcome.settings, Some(draft));
        assert_eq!(ui.defaults, read(&path)?);
        assert_eq!(ui.panel, Panel::Closed);
        fs::remove_dir_all(dir)
    }
}
