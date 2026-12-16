//! Interactive draft controls for the same graph as the offline material baker.
use super::{Result, material_bake, material_lab::*};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const PREVIEW: usize = 24;
const ROWS: usize = 8;
const HISTORY: usize = 16;
const LAST_VERSION: u16 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Scalar,
    Color,
    Checker,
    Noise,
    Mix,
    Ramp,
    Normal,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scalar => "Valeur",
            Self::Color => "Couleur",
            Self::Checker => "Damier",
            Self::Noise => "Bruit",
            Self::Mix => "Mélange",
            Self::Ramp => "Dégradé",
            Self::Normal => "Normale",
        }
    }

    pub fn of(node: &Node) -> Self {
        match node {
            Node::Scalar(_) => Self::Scalar,
            Node::Color(_) => Self::Color,
            Node::Checker { .. } => Self::Checker,
            Node::Noise { .. } => Self::Noise,
            Node::Mix { .. } => Self::Mix,
            Node::Ramp { .. } => Self::Ramp,
            Node::Normal { .. } => Self::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Value,
    Seed,
    CellsX,
    CellsY,
    Strength,
    Color(u8),
    Low(u8),
    High(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open,
    Close,
    Hold,
    Select(usize),
    Page(i32),
    Add(Kind),
    Arm(usize),
    Adjust(Field, i8),
    Channel(Channel),
    Output,
    Undo,
    Save,
    Apply,
    Restore,
}

pub(super) struct Editor {
    pub graph: Graph,
    pub selected: usize,
    pub page: usize,
    pub channel: Channel,
    pub armed: Option<usize>,
    pub status: String,
    cache: Material,
    undo: VecDeque<Graph>,
}

impl Editor {
    pub fn new() -> Result<Self> {
        let graph = material_bake::example().graph;
        Ok(Self {
            cache: graph.bake([PREVIEW; 2])?,
            graph,
            selected: 0,
            page: 0,
            channel: Channel::Albedo,
            armed: None,
            status: "Choisissez un nœud ou une carte pour commencer".into(),
            undo: VecDeque::new(),
        })
    }

    pub fn pixels(&self) -> &[[u8; 4]] {
        match self.channel {
            Channel::Albedo => &self.cache.albedo,
            Channel::Roughness => &self.cache.roughness,
            Channel::Metallic => &self.cache.metallic,
            Channel::Height => &self.cache.height,
            Channel::Normal => &self.cache.normal,
        }
    }

    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.page * ROWS;
        start..(start + ROWS).min(self.graph.nodes.len())
    }

    pub fn pages(&self) -> usize {
        self.graph.nodes.len().div_ceil(ROWS)
    }

    pub fn output(&self) -> usize {
        match self.channel {
            Channel::Albedo => self.graph.outputs.albedo,
            Channel::Roughness => self.graph.outputs.roughness,
            Channel::Metallic => self.graph.outputs.metallic,
            Channel::Height => self.graph.outputs.height,
            Channel::Normal => self.graph.outputs.normal,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn inputs(&self) -> Vec<(&'static str, usize)> {
        match self.graph.nodes[self.selected] {
            Node::Mix { a, b, factor } => vec![("A", a), ("B", b), ("Facteur", factor)],
            Node::Ramp { source, .. } => vec![("Source", source)],
            Node::Normal { height, .. } => vec![("Hauteur", height)],
            _ => Vec::new(),
        }
    }

    pub fn fields(&self) -> Vec<(&'static str, Field, String)> {
        let rgb = |value: [f32; 3], keys: [(&'static str, Field); 3]| {
            keys.into_iter()
                .zip(value)
                .map(|((l, f), v)| (l, f, format!("{v:.2}")))
                .collect::<Vec<_>>()
        };
        use Field::*;
        match self.graph.nodes[self.selected] {
            Node::Scalar(v) => vec![("Valeur", Value, format!("{v:.2}"))],
            Node::Color(c) => rgb(
                c,
                [("Rouge", Color(0)), ("Vert", Color(1)), ("Bleu", Color(2))],
            ),
            Node::Checker { cells } | Node::Noise { cells, .. } => {
                let mut fields = vec![
                    ("Motifs X", CellsX, cells[0].to_string()),
                    ("Motifs Y", CellsY, cells[1].to_string()),
                ];
                if let Node::Noise { seed, .. } = self.graph.nodes[self.selected] {
                    fields.push(("Graine", Seed, seed.to_string()));
                }
                fields
            }
            Node::Ramp { low, high, .. } => {
                let mut low_rgb = rgb(
                    low,
                    [("Bas R", Low(0)), ("Bas V", Low(1)), ("Bas B", Low(2))],
                );
                low_rgb.extend(rgb(
                    high,
                    [
                        ("Haut R", High(0)),
                        ("Haut V", High(1)),
                        ("Haut B", High(2)),
                    ],
                ));
                low_rgb
            }
            Node::Normal { strength, .. } => {
                vec![("Intensité", Strength, format!("{strength:.2}"))]
            }
            Node::Mix { .. } => Vec::new(),
        }
    }

    fn set(&mut self, draft: Graph) -> Result<()> {
        if self.graph == draft {
            return Ok(());
        }
        let cache = draft.bake([PREVIEW; 2])?;
        if self.undo.len() == HISTORY {
            self.undo.pop_front();
        }
        self.undo
            .push_back(std::mem::replace(&mut self.graph, draft));
        self.cache = cache;
        self.status = "Aperçu recalculé".into();
        Ok(())
    }

    pub fn handle(&mut self, command: Command, scene_dir: &Path) -> Result<()> {
        match command {
            Command::Open | Command::Close | Command::Hold => (),
            Command::Apply => return Err("Appliquez le matériau depuis la scène".into()),
            Command::Select(index) => {
                if index >= self.graph.nodes.len() {
                    return Err("Nœud absent".into());
                }
                if let Some(slot) = self.armed.take() {
                    let mut draft = self.graph.clone();
                    match (&mut draft.nodes[self.selected], slot) {
                        (Node::Mix { a, .. }, 0) => *a = index,
                        (Node::Mix { b, .. }, 1) => *b = index,
                        (Node::Mix { factor, .. }, 2) => *factor = index,
                        (Node::Ramp { source, .. }, 0) => *source = index,
                        (Node::Normal { height, .. }, 0) => *height = index,
                        _ => return Err("Entrée absente".into()),
                    }
                    self.set(draft)?;
                } else {
                    self.selected = index;
                }
            }
            Command::Arm(slot) => {
                if slot >= self.inputs().len() {
                    return Err("Entrée absente".into());
                }
                self.armed = (self.armed != Some(slot)).then_some(slot);
                self.status = if self.armed.is_some() {
                    "Choisissez un nœud source dans la colonne de gauche".into()
                } else {
                    "Connexion annulée".into()
                };
            }
            Command::Page(step) => {
                self.page = self
                    .page
                    .saturating_add_signed(step as isize)
                    .min(self.pages() - 1);
            }
            Command::Channel(c) => self.channel = c,
            Command::Output => {
                let mut draft = self.graph.clone();
                *match self.channel {
                    Channel::Albedo => &mut draft.outputs.albedo,
                    Channel::Roughness => &mut draft.outputs.roughness,
                    Channel::Metallic => &mut draft.outputs.metallic,
                    Channel::Height => &mut draft.outputs.height,
                    Channel::Normal => &mut draft.outputs.normal,
                } = self.selected;
                self.set(draft)?;
            }
            Command::Add(kind) => {
                let mut draft = self.graph.clone();
                let height = draft.outputs.height;
                let scalar = draft.outputs.roughness;
                let node = match kind {
                    Kind::Scalar => Node::Scalar(0.5),
                    Kind::Color => Node::Color([0.24, 0.13, 0.08]),
                    Kind::Checker => Node::Checker { cells: [4, 4] },
                    Kind::Noise => Node::Noise {
                        seed: 42,
                        cells: [7, 7],
                    },
                    Kind::Mix => Node::Mix {
                        a: scalar,
                        b: height,
                        factor: scalar,
                    },
                    Kind::Ramp => Node::Ramp {
                        source: height,
                        low: [0.07, 0.11, 0.10],
                        high: [0.52, 0.64, 0.31],
                    },
                    Kind::Normal => Node::Normal {
                        height,
                        strength: 1.5,
                    },
                };
                draft.nodes.push(node);
                self.set(draft)?;
                self.selected = self.graph.nodes.len() - 1;
                self.page = self.selected / ROWS;
                self.armed = None;
            }
            Command::Adjust(field, delta) => {
                let mut draft = self.graph.clone();
                use Field::*;
                let delta = i32::from(delta.signum());
                let scalar = |v: &mut f32, scale: f32, cap| {
                    *v = (*v + delta as f32 * scale).clamp(0., cap);
                };
                let density = |n: &mut u8| *n = (i32::from(*n) + delta).clamp(1, 64) as u8;
                match (&mut draft.nodes[self.selected], field) {
                    (Node::Scalar(v), Value) => scalar(v, 0.05, 1.),
                    (Node::Color(c), Color(i @ 0..=2)) => scalar(&mut c[usize::from(i)], 0.05, 1.),
                    (Node::Ramp { low, .. }, Low(i @ 0..=2)) => {
                        scalar(&mut low[usize::from(i)], 0.05, 1.)
                    }
                    (Node::Ramp { high, .. }, High(i @ 0..=2)) => {
                        scalar(&mut high[usize::from(i)], 0.05, 1.)
                    }
                    (Node::Checker { cells } | Node::Noise { cells, .. }, CellsX) => {
                        density(&mut cells[0])
                    }
                    (Node::Checker { cells } | Node::Noise { cells, .. }, CellsY) => {
                        density(&mut cells[1])
                    }
                    (Node::Noise { seed, .. }, Seed) => *seed = seed.wrapping_add_signed(delta),
                    (Node::Normal { strength, .. }, Strength) => scalar(strength, 0.15, 8.),
                    _ => return Err("Paramètre absent".into()),
                }
                self.set(draft)?;
            }
            Command::Undo => {
                if let Some(graph) = self.undo.back() {
                    let preview = graph.bake([PREVIEW; 2])?;
                    self.graph = self.undo.pop_back().expect("historique validé");
                    self.cache = preview;
                    self.selected = self.selected.min(self.graph.nodes.len() - 1);
                    self.page = self.selected / ROWS;
                    self.armed = None;
                    self.status = "Dernière modification annulée".into();
                }
            }
            Command::Save => {
                let root = root(scene_dir, true)?;
                let (index, _) = latest(&root)?;
                if index >= LAST_VERSION {
                    return Err("Limite des 128 versions atteinte".into());
                }
                let dest = root.join(format!("Version-{:03}", index + 1));
                material_bake::write(
                    &material_bake::Document {
                        version: 1,
                        size: [128; 2],
                        graph: self.graph.clone(),
                    },
                    &dest,
                )?;
                self.status = format!("Assets/Materiaux/Version-{:03} enregistrée", index + 1);
            }
            Command::Restore => {
                let root = root(scene_dir, false)?;
                let (index, path) = latest(&root)?;
                let path = path.ok_or("Aucune version de matériau")?;
                let doc = material_bake::read(&path.join("Graphe.json"))?;
                self.set(doc.graph)?;
                self.selected = 0;
                self.page = 0;
                self.armed = None;
                self.status = format!("Version {index:03} restaurée dans l’atelier");
            }
        }
        Ok(())
    }
}

fn root(scene_dir: &Path, create: bool) -> Result<PathBuf> {
    let assets = scene_dir.with_file_name("Assets");
    if !assets.symlink_metadata()?.is_dir() {
        return Err("Ouvrez un projet avec un dossier Assets normal".into());
    }
    let materials = assets.join("Materiaux");
    if create {
        match fs::create_dir(&materials) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
    }
    if !materials.symlink_metadata()?.is_dir() {
        return Err("Dossier Materiaux non standard".into());
    }
    Ok(materials)
}

fn latest(root: &Path) -> Result<(u16, Option<PathBuf>)> {
    for number in (1..=LAST_VERSION).rev() {
        let folder = root.join(format!("Version-{number:03}"));
        match folder.symlink_metadata() {
            Ok(m) if m.is_dir() => return Ok((number, Some(folder))),
            Ok(_) => return Err("Dossier de version non standard".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok((0, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Vec3, ui::Ui};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> Result<Scratch> {
        let path = std::env::temp_dir().join(format!(
            "extrem-mat-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&path)?;
        fs::create_dir(path.join("Assets"))?;
        Ok(Scratch(path))
    }

    #[test]
    fn click_to_edit_bakes_new_pixels_and_restores_the_original() -> Result<()> {
        let mut editor = Editor::new()?;
        let original = editor.pixels().to_vec();
        let size = Vec3::new(1180., 730., 1.);
        let mut ui = Ui::new();
        let click = |ui: &mut Ui, editor: &mut Editor, command| -> Result<()> {
            let action = Action::Material(command);
            ui.material_editor(editor, size, Vec3::ZERO);
            let (x, y) = ui.target(action).ok_or("contrôle absent")?;
            assert_eq!(ui.hit(Vec3::new(x, y, 0.)), Some(action));
            editor.handle(command, Path::new("Inutilisé"))
        };
        click(&mut ui, &mut editor, Command::Adjust(Field::Seed, 1))?;
        assert_ne!(editor.pixels(), original);
        click(&mut ui, &mut editor, Command::Undo)?;
        assert_eq!(editor.pixels(), original);
        click(&mut ui, &mut editor, Command::Channel(Channel::Normal))?;
        assert_ne!(editor.pixels(), original);
        Ok(())
    }

    #[test]
    fn invalid_connection_keeps_preview_and_valid_connection_changes_it() -> Result<()> {
        let mut editor = Editor::new()?;
        let dir = Path::new("Inutilisé");
        editor.handle(Command::Select(4), dir)?;
        let before = editor.graph.clone();
        let pixels = editor.pixels().to_vec();
        editor.handle(Command::Arm(0), dir)?;
        assert!(editor.handle(Command::Select(8), dir).is_err());
        assert_eq!(editor.graph, before);
        assert_eq!(editor.pixels(), pixels);
        editor.handle(Command::Arm(0), dir)?;
        editor.handle(Command::Select(1), dir)?;
        assert_eq!(editor.inputs(), vec![("Source", 1)]);
        assert_ne!(editor.pixels(), pixels);
        editor.handle(Command::Add(Kind::Color), dir)?;
        editor.handle(Command::Output, dir)?;
        assert_eq!(editor.output(), editor.selected);
        assert_ne!(editor.pixels(), pixels);
        Ok(())
    }

    #[test]
    fn versioned_save_restore_keeps_both_materials_without_replacing_assets() -> Result<()> {
        let temp = scratch()?;
        let scene = temp.0.join("Scenes");
        let assets = temp.0.join("Assets");
        fs::write(assets.join("Albedo.bmp"), b"existing")?;
        let mut editor = Editor::new()?;
        editor.handle(Command::Save, &scene)?;
        let first = assets.join("Materiaux/Version-001/Albedo.bmp");
        let bytes = fs::read(&first)?;
        editor.handle(Command::Adjust(Field::Seed, 1), &scene)?;
        let edited = editor.graph.clone();
        editor.handle(Command::Save, &scene)?;
        editor.handle(Command::Adjust(Field::Seed, 1), &scene)?;
        assert_ne!(editor.graph, edited);
        editor.handle(Command::Restore, &scene)?;
        assert_eq!(editor.graph, edited);
        assert_eq!(fs::read(first)?, bytes);
        assert_eq!(fs::read(assets.join("Albedo.bmp"))?, b"existing");
        assert_ne!(
            fs::read(assets.join("Materiaux/Version-002/Albedo.bmp"))?,
            bytes
        );
        Ok(())
    }
}
