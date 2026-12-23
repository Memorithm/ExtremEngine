//! Native volume editor. Scene roots are the only authored objects.
mod assets;
mod camera;
mod character_export;
mod depth;
mod forecast;
mod forge;
mod heightmap;
mod landforms;
mod lens;
mod lighting;
mod local_model;
mod material_bake;
mod material_editor;
mod material_lab;
mod negative;
mod play;
mod pointer;
mod procedural_slots;
mod projects;
mod rig_preview;
use extrem_scene::{Appearance, BodyRole, CharacterLink, Finish, Sun};
mod model;
mod olive;
mod scene_edit_plan;
mod starter;
mod terrain;
mod ui;
mod underground;
mod vegetation;
mod viewport_capture;
mod viewport_clip;
mod voxel_volume;
mod workbench;
mod world_mcp;
use camera::Orbit;
use extrem_ecs::World;
use extrem_engine::{
    Camera, DirectionalLight, EditorCommand, EditorState, Engine, EngineConfig, Entity, Input,
    KeyCode, MeshData, MeshInstance, MouseButton, Name, Projection, Scene, Visibility,
    WgpuMeshRenderer, WindowConfig, WindowHost,
};
use extrem_gpu::MeshRenderer;
use extrem_math::{Quat, Transform, Vec3};
use model::{MATERIALS, material};
use std::{path::PathBuf, sync::Arc};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX: usize = 256;
const AXIS: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
fn visible(w: &World, id: Entity) -> bool {
    w.get::<Visibility>(id).is_none_or(|v| v.0)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Idle,
    Workbench(workbench::Command),
    Material(material_editor::Command),
    Projects(projects::Command),
    Inspector(bool),
    CycleRole,
    MarkNpc(bool),
    MarkNpcPatrol,
    LinkNpcCharacter(bool),
    CharacterExport,
    RigPreviewOpen,
    RigPreviewClose,
    RigPreview(rig_preview::Command),
    CaptureViewport,
    AiPreview,
    LocalModelPreview,
    AiEditPreview,
    AiEditApply,
    AiPublish,
    AiDiscard,
    CaptureClip,
    PlacePhysical(BodyRole),
    PlaceLight(lighting::LampKind),
    Play,
    Pause,
    Stop,
    NextFrame,
    Skeleton,
    NavigationOverlay,
    SavePoint,
    RestorePoint,
    Again,
    Wear,
    Dust,
    Weather(usize, i32),
    Sky(play::sky::Control),
    Tune(usize, i32),
    Shelf,
    ScenePanel,
    InspectorPanel,
    Panels(bool),
    Refresh,
    Page(i32),
    Place(usize),
    MovePointer,
    PaintPointer,
    TerrainBrush(terrain::Brush),
    VoxelBrush(voxel_volume::Brush),
    ExportHeightmap,
    ImportHeightmap,
    Drag(usize),
    Undo,
    Redo,
    Grid,
    Snap,
    Home,
    Load,
    Save,
    Select(Entity),
    Show(Entity),
    Add(usize),
    Step(usize, usize, i32),
    Turn(usize, i32),
    View,
    Flight,
    Frame,
    Copy,
    Delete,
}
fn editor_shortcut(input: &Input) -> Option<Action> {
    if !input.keys.pressed(KeyCode::Control) || input.keys.pressed(KeyCode::Shift) {
        return None;
    }
    input
        .keys
        .first_just_pressed(&[(KeyCode::S, Action::Save), (KeyCode::D, Action::Copy)])
}

struct Drag {
    id: Entity,
    start: Transform,
    axis: Vec3,
    origin: Vec3,
    dir: Vec3,
    k: f32,
    plane: Option<Vec3>,
}
struct Studio {
    scene: Scene,
    sun: Entity,
    image: Option<lighting::Image>,
    procedural: procedural_slots::Slots,
    shading: bool,
    shadow_quality: lighting::ShadowQuality,
    catalog: assets::Catalog,
    shelf: bool,
    hide_scene: bool,
    hide_inspector: bool,
    page: usize,
    pending: Option<pointer::Mode>,
    editor: EditorState,
    orbit: Orbit,
    camera: Entity,
    lines: Vec<Entity>,
    cube: Arc<MeshData>,
    olive: Arc<MeshData>,
    grid: bool,
    snap: bool,
    scroll: usize,
    confirm: Option<Action>,
    status: String,
    dir: PathBuf,
    project: Option<projects::Entry>,
    drag: Option<Drag>,
    voxel_history: voxel_volume::History,
}
impl Studio {
    fn view_preferences(&self) -> workbench::Preferences {
        let mut preferences = workbench::Preferences::new(self.grid, self.snap, self.shelf);
        preferences.shadow_quality = self.shadow_quality;
        preferences.hide_scene = self.hide_scene;
        preferences.hide_inspector = self.hide_inspector;
        preferences
    }

    fn set_view_preferences(
        &mut self,
        world: &mut World,
        preferences: workbench::Preferences,
    ) -> Result<()> {
        if self.grid != preferences.grid {
            for &id in &self.lines {
                world.insert(id, Visibility(preferences.grid))?;
            }
        }
        self.grid = preferences.grid;
        self.snap = preferences.snap;
        self.shelf = preferences.shelf;
        self.shadow_quality = preferences.shadow_quality;
        self.hide_scene = preferences.hide_scene;
        self.hide_inspector = preferences.hide_inspector;
        Ok(())
    }

    fn configure_view(&mut self, demo: Demo) {
        if demo == Demo::Workshop {
            self.orbit.center = Vec3::new(0., 1.4, 1.5);
            self.orbit.zoom = 0.56;
            self.status = "Atelier   /   F5 jouer   /   E gros plan   /   R vue photo".into();
        }
        if demo == Demo::Moon {
            self.orbit.center.z = -3.;
            self.orbit.zoom = 0.53;
            self.status = "Baie   /   F5 pour jouer   /   R pour la vue photo".into();
        }
        if demo == Demo::Lagoon {
            self.orbit.center.y += 2.4;
            self.status = "Lagon   /   F5 puis avancez dans le bassin et maintenez Ctrl".into();
        }
        if matches!(demo, Demo::Courtyard | Demo::Twilight) {
            self.orbit.center.z = 3.35;
            self.orbit.zoom = 0.68;
            self.status = "Averse   /   F5 puis flèche gauche pour rejoindre l'abri".into();
        }
        if demo == Demo::Twilight {
            self.status = "Climat   /   F5 pour explorer le ciel et les saisons".into();
        }
    }

    fn install(w: &mut World, scene: Scene, dir: PathBuf) -> Result<Self> {
        let cube = MeshData::unit_cube()?;
        let olive = olive::mesh()?;
        let path = dir.with_file_name("Assets");
        let (catalog, status) = match assets::Catalog::scan(&path) {
            Ok(models) => (
                models,
                "Pavillon   /   Choisissez un modèle puis cliquez au sol",
            ),
            Err(err) => {
                eprintln!("Assets: {err}");
                (
                    assets::Catalog::examples()?,
                    "Dossier Assets indisponible   /   Exemples uniquement",
                )
            }
        };
        catalog.verify(w)?;
        for &id in &scene.roots {
            let key = &w.get::<Name>(id).unwrap().0;
            if key.starts_with('@') {
                let asset = catalog.find(key)?;
                model::mesh(w, id, &asset.geometry, 0xffffff)?;
                asset.bind_materials(w, id)?;
            } else {
                let m = material(key);
                let shape = if m == olive::INDEX { &olive } else { &cube };
                model::mesh(w, id, shape, MATERIALS[m].1)?;
            }
        }
        let mut editor = EditorState::default();
        editor.selection = scene.roots.get(5).or(scene.roots.first()).copied();
        let camera = w.try_spawn(Transform::IDENTITY)?;
        w.insert(camera, Camera::default())?;
        let sun = w.try_spawn(DirectionalLight::default())?;
        let settings = w.remove_resource::<Sun>().unwrap_or_default();
        w.insert(sun, Appearance::Light(settings))?;
        let image = w.remove_resource::<lighting::Image>();
        let procedural = w
            .remove_resource::<procedural_slots::Slots>()
            .unwrap_or_default();
        let mut lines = Vec::new();
        for i in -20..=20 {
            for (a, b) in [(Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X)] {
                let id = w.try_spawn(Transform {
                    translation: a * i as f32 - Vec3::Y * 0.54,
                    scale: b * 41.0 + (a + Vec3::Y) * 0.018,
                    ..Transform::IDENTITY
                })?;
                model::mesh(w, id, &cube, 0x354457)?;
                lines.push(id);
            }
        }
        Ok(Self {
            scene,
            sun,
            image,
            procedural,
            shading: false,
            shadow_quality: lighting::ShadowQuality::default(),
            catalog,
            shelf: true,
            hide_scene: false,
            hide_inspector: false,
            page: 0,
            pending: None,
            editor,
            camera,
            lines,
            cube,
            olive,
            dir,
            project: None,
            orbit: Orbit::default(),
            grid: true,
            snap: true,
            scroll: 0,
            confirm: None,
            status: status.into(),
            drag: None,
            voxel_history: Default::default(),
        })
    }
    fn add(&mut self, w: &mut World, m: usize, t: Transform) -> Result<()> {
        if self.scene.roots.len() >= MAX || !model::valid(t) {
            return Err("limite".into());
        }
        let name = (1..=MAX)
            .map(|i| format!("{} {i:02}", MATERIALS[m].0))
            .find(|n| {
                !self
                    .scene
                    .roots
                    .iter()
                    .any(|&id| w.get::<Name>(id).unwrap().0 == *n)
            })
            .ok_or("nom")?;
        let id = self.scene.spawn_entity(w, name, t)?;
        let shape = if m == olive::INDEX {
            &self.olive
        } else {
            &self.cube
        };
        model::mesh(w, id, shape, MATERIALS[m].1)?;
        self.clear_history(w);
        self.editor.selection = Some(id);
        self.scroll = self.scene.roots.len() - 1;
        self.status = "Volume créé   /   Historique réinitialisé".into();
        Ok(())
    }
    fn place(&mut self, w: &mut World, index: usize, t: Transform) -> Result<()> {
        if self.scene.roots.len() >= MAX || !model::valid(t) {
            return Err("limite".into());
        }
        let asset = &self.catalog.items[index];
        asset.check_material_capacity(w)?;
        let id = self.scene.spawn_entity(w, asset.key.clone(), t)?;
        model::mesh(w, id, &asset.geometry, 0xffffff)?;
        asset.bind_materials(w, id)?;
        let status = format!("{}   /   Modèle placé", assets::label(&asset.key));
        self.scene.name = "Studio 3".into();
        self.clear_history(w);
        self.editor.selection = Some(id);
        self.scroll = self.scene.roots.len() - 1;
        self.status = status;
        Ok(())
    }
    fn apply_edit(&mut self, w: &mut World, command: EditorCommand) -> Result<()> {
        self.editor.apply(w, command)?;
        self.reconcile_voxels(w);
        Ok(())
    }
    fn set(&mut self, w: &mut World, entity: Entity, transform: Transform) -> Result<()> {
        if voxel_volume::marked(w, entity) {
            return Err("Éditez ce cube via les outils voxel".into());
        }
        if !model::valid(transform) {
            return Err("dimensions".into());
        }
        self.apply_edit(w, EditorCommand::SetTransform { entity, transform })
    }
    fn action(&mut self, w: &mut World, a: Action) -> Result<()> {
        use Action::*;
        self.check_access(a)?;
        if a == Idle {
            self.confirm = None;
            return Ok(());
        }
        let previous_pointer = self.pending.take();
        if self.confirm.take() != Some(a) && matches!(a, Load | Delete | ImportHeightmap) {
            self.confirm = Some(a);
            self.status = if a == Load {
                "Recliquez pour remplacer la scène par la dernière sauvegarde"
            } else if a == ImportHeightmap {
                "Confirmez via Monde : import et remise à zéro de l’historique"
            } else {
                "Recliquez pour supprimer et vider l'historique"
            }
            .into();
            return Ok(());
        }
        self.status = "Studio   /   Scène active".into();
        match a {
            Undo => {
                if !self.editor.undo(w)? {
                    self.status = "Rien à annuler".into();
                } else {
                    self.reconcile_voxels(w);
                }
            }
            Redo => {
                if !self.editor.redo(w)? {
                    self.status = "Rien à rétablir".into();
                } else {
                    self.reconcile_voxels(w);
                }
            }
            PlaceLight(spot) => {
                self.pending = Some(pointer::Mode::Light(spot));
                self.status = "Cliquez une surface pour placer la lumière / Échap annule".into();
            }
            PlacePhysical(role @ (BodyRole::Vehicle | BodyRole::Ragdoll | BodyRole::Crate)) => {
                self.pending = Some(pointer::Mode::Physical(role));
                self.status = "Cliquez sur le sol pour placer l’objet / Échap annule".into();
            }
            CycleRole | MarkNpc(_) | MarkNpcPatrol => {
                let entity = self.editor.selection.ok_or("sélectionnez un objet")?;
                if w.get::<lighting::Lamp>(entity).is_some() {
                    return Err("Une lumière n’a pas de rôle physique".into());
                }
                if voxel_volume::marked(w, entity) {
                    return Err("Une cellule voxel doit rester fixe".into());
                }
                let current = w
                    .get::<BodyRole>(entity)
                    .ok_or("Objet sans rôle physique")?;
                let value = match (a, current) {
                    (MarkNpc(false), _) => BodyRole::Npc,
                    (MarkNpc(true), _) => BodyRole::NpcGoal,
                    (MarkNpcPatrol, _) => BodyRole::NpcPatrol,
                    (_, BodyRole::Fixed) => BodyRole::Heavy,
                    (_, BodyRole::Heavy) => BodyRole::Floating,
                    (_, BodyRole::Floating) => BodyRole::Hearth,
                    (_, BodyRole::Hearth) => BodyRole::Start,
                    (_, BodyRole::Start) => BodyRole::Goal,
                    (_, BodyRole::Goal) => BodyRole::Decoration,
                    (_, BodyRole::Decoration) => BodyRole::Npc,
                    (_, BodyRole::Npc) => BodyRole::NpcGoal,
                    (_, BodyRole::NpcGoal) => BodyRole::NpcPatrol,
                    (_, BodyRole::NpcPatrol) => BodyRole::Crate,
                    (_, BodyRole::Crate | BodyRole::Vehicle | BodyRole::Ragdoll) => BodyRole::Fixed,
                };
                self.apply_edit(w, EditorCommand::SetBodyRole { entity, value })?;
                self.status = "Physique   /   Cliquez sur Jouer pour tester".into();
            }
            LinkNpcCharacter(link) => {
                self.check_access(Action::Load)?;
                if self.project.is_none() {
                    return Err("Ouvrez d’abord un projet nommé".into());
                }
                let entity = self.editor.selection.ok_or("Sélectionnez un PNJ")?;
                let value = if link {
                    if w.get::<BodyRole>(entity) != Some(&BodyRole::Npc) {
                        return Err("Transformez d’abord la sélection en PNJ".into());
                    }
                    let value = rig_preview::latest_link(&self.dir)?;
                    rig_preview::validate_play_skin(&self.dir, value)?;
                    Some(value)
                } else {
                    None
                };
                self.editor
                    .apply(w, EditorCommand::SetCharacterLink { entity, value })?;
                self.status = value.map_or_else(
                    || "Personnage délié".into(),
                    |value| format!("Export-{:03} lié au PNJ / F5 pour jouer", value.slot()),
                );
            }
            Inspector(shading) => {
                self.shading = shading;
                self.hide_inspector = false;
            }
            Tune(field, d) => self.tune(w, field, d)?,
            Shelf => self.shelf = !self.shelf,
            ScenePanel => self.hide_scene = !self.hide_scene,
            InspectorPanel => self.hide_inspector = !self.hide_inspector,
            Panels(show) => {
                self.hide_scene = !show;
                self.hide_inspector = !show;
                self.shelf = show;
            }
            Page(step) => {
                self.page = self
                    .page
                    .saturating_add_signed(step as isize)
                    .min((self.catalog.items.len() - 1) / assets::PAGE)
            }
            Refresh => {
                let path = self.dir.with_file_name("Assets");
                std::fs::create_dir_all(&path)?;
                let mut catalog = assets::Catalog::scan(&path)?;
                catalog.verify(w)?;
                // The GPU accounts for distinct Arc allocations. Keep a single
                // allocation across refreshes and later placements of the same mesh.
                for item in &mut catalog.items {
                    if let Ok(old) = self.catalog.find(&item.key) {
                        item.geometry = Arc::clone(&old.geometry);
                    }
                }
                self.page = usize::from(catalog.items.len() > assets::PAGE);
                self.shelf = true;
                self.status = format!(
                    "Assets   /   {} fichiers chargés, {} ignorés",
                    catalog.items.len() - assets::PAGE,
                    catalog.skipped
                );
                self.catalog = catalog;
            }
            Place(i) => {
                self.pending = Some(pointer::Mode::Asset(i));
                self.status = "Cliquez au sol pour placer   /   Échap pour annuler".into()
            }
            Home => self.orbit = Orbit::default(),
            View => {
                self.orbit.perspective = !self.orbit.perspective;
                self.orbit.fly = false;
            }
            Flight => {
                self.orbit.fly = !self.orbit.fly;
                self.orbit.perspective = true;
            }
            Grid => {
                self.grid = !self.grid;
                for &id in &self.lines {
                    w.insert(id, Visibility(self.grid))?;
                }
            }
            Snap => self.snap = !self.snap,
            Save => {
                self.status = format!("Enregistré   /   Scenes/{}", self.write_version(w)?);
            }
            Load => {
                let (mut staged, scene) = model::latest(&self.dir)?;
                let mut next = Self::install(&mut staged, scene, self.dir.clone())?;
                next.project = self.project.clone();
                next.set_view_preferences(&mut staged, self.view_preferences())?;
                next.status = "Dernière version chargée".into();
                *w = staged;
                *self = next;
            }
            Select(id) => self.editor.selection = Some(id),
            Show(entity) => {
                let show = !visible(w, entity);
                if voxel_volume::marked(w, entity) {
                    return Err("Utilisez l’outil voxel pour retirer une cellule".into());
                }
                self.apply_edit(
                    w,
                    EditorCommand::SetVisible {
                        entity,
                        visible: show,
                    },
                )?;
            }
            Add(m) => {
                self.pending = Some(pointer::Mode::Primitive(m));
                self.status = "Cliquez une surface pour placer le volume   /   Échap annule".into();
            }
            MovePointer => {
                if previous_pointer != Some(pointer::Mode::Move) {
                    self.pending = Some(pointer::Mode::Move);
                    self.status = "Glissez un objet horizontalement   /   Échap termine".into();
                }
            }
            ExportHeightmap => {
                heightmap::export(self, w)?;
                self.status = format!("Relief exporté : Assets/{}", heightmap::FILE);
            }
            ImportHeightmap => {
                self.status = if heightmap::import(self, w)? {
                    "Relief importé / Historique vidé / Ctrl+S pour enregistrer".into()
                } else {
                    "Relief identique / Aucun changement".into()
                };
            }
            VoxelBrush(brush) => {
                self.pending = Some(pointer::Mode::Voxel(brush));
                self.status = brush.status().into();
            }
            TerrainBrush(brush) => {
                self.pending = Some(pointer::Mode::Terrain(brush));
                self.status = brush.status().into();
            }
            PaintPointer => {
                if !matches!(previous_pointer, Some(pointer::Mode::Paint(_))) {
                    let source = self
                        .editor
                        .selection
                        .ok_or("sélectionnez un objet source")?;
                    let finish = lighting::surface(w, source);
                    if finish.pattern == 5 && self.image.is_none() {
                        return Err("Texture BMP de la scène indisponible".into());
                    }
                    self.pending = Some(pointer::Mode::Paint(finish));
                    self.status = "Aspect prélevé   /   Cliquez les objets à peindre".into();
                }
            }
            _ => {
                let Some(id) = self.editor.selection else {
                    return Ok(());
                };
                let mut t = *w.get::<Transform>(id).unwrap();
                match a {
                    Frame => {
                        self.orbit.fly = false;
                        self.orbit.center = t.translation;
                        self.orbit.zoom = (7.0 / t.scale.length()).clamp(0.1, 10.0)
                    }
                    Delete => {
                        self.editor.apply(w, EditorCommand::Delete(id))?;
                        self.scene.prune_roots(w);
                        self.clear_history(w);
                        self.status = "Volume supprimé   /   Historique réinitialisé".into()
                    }
                    Copy => {
                        let key = &w.get::<Name>(id).unwrap().0;
                        t.translation += Vec3::X * 0.5;
                        if let Some(mut lamp) = w.get::<lighting::Lamp>(id).copied() {
                            lamp.shadow = false;
                            self.insert_lamp(w, lamp, t)?;
                            return Ok(());
                        }
                        if key.starts_with('@') {
                            let index = self
                                .catalog
                                .items
                                .iter()
                                .position(|a| a.key == *key)
                                .ok_or("référence")?;
                            self.place(w, index, t)?
                        } else {
                            self.add(w, material(key), t)?
                        }
                        let finish = lighting::surface(w, id);
                        w.insert(
                            self.editor.selection.unwrap(),
                            *w.get::<BodyRole>(id).unwrap(),
                        )?;
                        w.insert(self.editor.selection.unwrap(), Appearance::Surface(finish))?;
                    }
                    Step(group, axis, sign) => {
                        let delta = AXIS[axis] * (sign as f32 * if self.snap { 0.25 } else { 0.1 });
                        if group == 0 {
                            t.translation += delta
                        } else {
                            t.scale += delta
                        }
                        self.set(w, id, t)?
                    }
                    Turn(i, d) => {
                        t.rotation =
                            (Quat::from_axis_angle(AXIS[i], 15_f32.to_radians() * d as f32)
                                * t.rotation)
                                .normalized();
                        self.set(w, id, t)?
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn input(
        &mut self,
        w: &mut World,
        input: &Input,
        p: Vec3,
        size: Vec3,
        hit: Option<Action>,
    ) -> Result<()> {
        let buttons = &input.mouse_buttons;
        let left = MouseButton::Left;
        if let Some(d) = self.drag.take() {
            let cancel = input.keys.just_pressed(KeyCode::Escape)
                || (!buttons.pressed(left) && !buttons.just_released(left));
            let mut t = d.start;
            if let Some(anchor) = d.plane {
                if hit.is_none() {
                    if let Some(current) = pointer::plane_at(&self.orbit, p, size, anchor.y) {
                        let shift = current - anchor;
                        t.translation.x += self.snap_offset(shift.x);
                        t.translation.z += self.snap_offset(shift.z);
                    }
                }
            } else {
                let shift = (p - d.origin).dot(d.dir) / d.dir.length_squared();
                let divisor = 1.0 + d.k * shift;
                let length = if divisor > 0.0 { shift / divisor } else { 0.0 };
                t.translation += d.axis * self.snap_offset(length);
            }
            if cancel || !model::valid(t) || self.orbit.project(t.translation, size).is_none() {
                t = d.start;
            }
            if cancel || buttons.just_released(left) {
                *w.get_mut::<Transform>(d.id).unwrap() = d.start;
                if t != d.start {
                    self.set(w, d.id, t)?
                }
            } else {
                *w.get_mut::<Transform>(d.id).unwrap() = t;
                self.drag = Some(d);
            }
            return Ok(());
        }
        if let Some(mode) = self.pending {
            if input.keys.just_pressed(KeyCode::Escape) {
                self.pending = None;
                self.status = "Outil désactivé".into();
                return Ok(());
            }
            if buttons.just_pressed(left) && hit.is_none() {
                self.pointer_click(w, mode, p, size, buttons.pressed(left))?;
                return Ok(());
            }
        }
        if buttons.just_pressed(left) {
            match hit {
                Some(Action::Drag(i)) => {
                    self.confirm = None;
                    let id = self.editor.selection.unwrap();
                    if voxel_volume::marked(w, id) {
                        return Err("Éditez ce cube via les outils voxel".into());
                    }
                    let start = *w.get::<Transform>(id).unwrap();
                    let axis = AXIS[i];
                    let Some((dir, k)) = self.orbit.axis(start.translation, axis, size) else {
                        return Ok(());
                    };
                    if buttons.pressed(left) {
                        self.drag = Some(Drag {
                            id,
                            start,
                            axis,
                            origin: p,
                            dir,
                            k,
                            plane: None,
                        });
                    }
                }
                Some(a) => self.action(w, a)?,
                None => {
                    self.confirm = None;
                    self.editor.selection = self.pointer_pick(w, p, size).map(|pair| pair.0);
                    if let Some(i) = self
                        .scene
                        .roots
                        .iter()
                        .position(|&id| Some(id) == self.editor.selection)
                    {
                        self.scroll = i.saturating_sub(ui::capacity(size.y) / 2)
                    }
                }
            }
        } else if hit.is_none() || matches!(hit, Some(Action::Drag(_))) {
            self.orbit.navigate(input, size);
        } else if !self.hide_scene && p.x < 238.0 && input.mouse.wheel != 0.0 {
            self.scroll = self
                .scroll
                .saturating_add_signed(if input.mouse.wheel > 0.0 { -2 } else { 2 })
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Demo {
    Workshop,
    Pavilion,
    Moon,
    Lagoon,
    Courtyard,
    Twilight,
}

struct App {
    demo: Demo,
    session: Option<play::Session>,
    // Neither the editor nor the saved point belongs to the cloned play state.
    edit: World,
    point: play::Slot,
    projects: projects::Manager,
    engine: Engine<WgpuMeshRenderer>,
    studio: Studio,
    ui: ui::Ui,
    workbench: workbench::Workbench,
    materials: Option<material_editor::Editor>,
    character_export: Option<character_export::Job>,
    rig_preview: Option<rig_preview::Preview>,
    capture_viewport: bool,
    capture_status_dirty: bool,
    ai_draft: Option<projects::AiDraft>,
    local_model: Option<local_model::Pending>,
    ai_edit: Option<scene_edit_plan::Draft>,
    capture_clip: Option<viewport_clip::Clip>,
    extent: (u32, u32),
    cursor: (f32, f32),
    last_frame: std::time::Instant,
}
impl App {
    fn new(mut gpu: MeshRenderer, demo: Demo) -> Result<Self> {
        gpu.set_background([0.11, 0.15, 0.21])?;
        let mut engine =
            Engine::with_mesh_renderer(WgpuMeshRenderer::new(gpu), EngineConfig::default());
        let w = engine.world_mut();
        let scene = match demo {
            Demo::Workshop => model::workshop(w)?,
            Demo::Moon => model::bay(w)?,
            Demo::Lagoon => model::lagoon(w)?,
            Demo::Twilight | Demo::Courtyard => model::courtyard(w)?,
            Demo::Pavilion => model::pavilion(w)?,
        };
        let dir = std::env::current_exe()?
            .parent()
            .ok_or("dossier")?
            .join("Scenes");
        let mut studio = Studio::install(w, scene, dir)?;
        studio.configure_view(demo);
        Ok(Self {
            demo,
            engine,
            studio,
            session: None,
            edit: World::new(),
            point: play::Slot::default(),
            projects: projects::Manager::default(),
            ui: ui::Ui::new(),
            workbench: workbench::Workbench::default(),
            materials: None,
            character_export: None,
            rig_preview: None,
            capture_viewport: false,
            capture_status_dirty: false,
            ai_draft: None,
            local_model: None,
            ai_edit: None,
            capture_clip: None,
            extent: (0, 0),
            cursor: (0.0, 0.0),
            last_frame: std::time::Instant::now(),
        })
    }
    fn load_user_preferences(&mut self) -> Result<()> {
        match self.workbench.connect_preferences() {
            Ok(prefs) => self
                .studio
                .set_view_preferences(self.engine.world_mut(), prefs),
            Err(err) => {
                self.studio.status = format!("Préférences indisponibles   /   {err}");
                Ok(())
            }
        }
    }

    fn frame(&mut self, width: u32, height: u32, input: &Input) -> Result<()> {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.advance(width, height, input, dt)
    }
    fn advance(&mut self, width: u32, height: u32, input: &Input, dt: f32) -> Result<()> {
        let completed = self
            .character_export
            .as_ref()
            .and_then(character_export::Job::poll);
        let changed = completed.is_some();
        if let Some(result) = completed {
            self.character_export = None;
            self.studio.status = match result {
                Ok(name) => format!("Personnage exporté : Assets/Personnages/{name}"),
                Err(error) => format!("Export personnage refusé : {error}"),
            };
        }
        let moving = self.projects.browser.is_none()
            && self.workbench.panel == workbench::Panel::Closed
            && self.materials.is_none()
            && self.rig_preview.is_none()
            && self.session.is_none()
            && self.studio.orbit.fly
            && self.studio.drag.is_none()
            && !input.mouse_buttons.just_pressed(MouseButton::Left)
            && !(input.keys.pressed(KeyCode::Control)
                && (input.keys.pressed(KeyCode::S) || input.keys.pressed(KeyCode::D)))
            && Orbit::movement(input) != Vec3::ZERO;
        if moving {
            self.studio.orbit.travel(input, dt)
        }
        // The GPU retains the last UI batch. Only rebuild it for input or layout changes.
        if changed
            || std::mem::take(&mut self.capture_status_dirty)
            || moving
            || self.rig_preview.as_ref().is_some_and(|p| p.playing)
            || self.projects.browser.is_some()
            || self.session.is_some()
            || input.keys.just_pressed(KeyCode::F5)
            || editor_shortcut(input).is_some()
            || self.extent != (width, height)
            || self.cursor != input.mouse.position
            || self.studio.drag.is_some()
            || input.keys.just_pressed(KeyCode::Escape)
            || input.mouse.wheel != 0.0
            || input.mouse_buttons.just_pressed(MouseButton::Left)
            || input.mouse.delta != (0.0, 0.0)
        {
            self.cursor = input.mouse.position;
            self.update_view(width, height, input, dt)?;
        }
        let capture = std::mem::take(&mut self.capture_viewport);
        let clip_due = self.capture_clip.as_ref().map(|clip| {
            if input.keys.just_pressed(KeyCode::Escape) {
                return Err("Capture annulée".into());
            }
            clip.due(self.studio.dir.parent(), (width, height))
        });
        let capture_clip = match clip_due {
            Some(Ok(due)) => due && !capture,
            Some(Err(error)) => {
                self.capture_clip = None;
                self.studio.status = format!("Vidéo non enregistrée : {error}");
                self.capture_status_dirty = true;
                false
            }
            None => false,
        };
        let wants_capture = if capture || capture_clip {
            match self
                .engine
                .renderer_mut()
                .gpu_mut()
                .request_viewport_capture()
            {
                Ok(()) => true,
                Err(error) => {
                    self.studio.status = format!("Capture indisponible : {error}");
                    if capture_clip {
                        self.capture_clip = None;
                    }
                    self.capture_status_dirty = true;
                    false
                }
            }
        } else {
            false
        };
        self.engine.tick(0.0)?;
        self.engine
            .renderer()
            .last_mesh_result()
            .ok_or("missing frame")?
            .clone()?;
        if wants_capture && capture_clip {
            let outcome = self
                .engine
                .renderer_mut()
                .gpu_mut()
                .take_viewport_capture()
                .map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })
                .and_then(|pixels| {
                    self.capture_clip
                        .as_mut()
                        .expect("active recording")
                        .push(pixels)
                });
            match outcome {
                Ok(None) => (),
                Ok(Some(name)) => {
                    self.capture_clip = None;
                    self.studio.status = format!("Vidéo enregistrée : Captures/{name}");
                    self.capture_status_dirty = true;
                }
                Err(error) => {
                    self.capture_clip = None;
                    self.studio.status = format!("Vidéo non enregistrée : {error}");
                    self.capture_status_dirty = true;
                }
            }
        }
        if wants_capture && capture {
            let result = (|| -> Result<String> {
                let folder = self.studio.dir.parent().ok_or("Projet absent")?;
                let pixels = self
                    .engine
                    .renderer_mut()
                    .gpu_mut()
                    .take_viewport_capture()?;
                viewport_capture::save(folder, width, height, pixels)
            })();
            self.studio.status = match result {
                Ok(name) => format!("Image enregistrée : Captures/{name}"),
                Err(error) => format!("Capture indisponible : {error}"),
            };
            // Publish the notification even with no mouse movement.
            self.capture_status_dirty = true;
        }
        Ok(())
    }
    fn update_view(&mut self, width: u32, height: u32, input: &Input, dt: f32) -> Result<()> {
        let (w, h) = (width as f32, height as f32);
        let scale = (w / 1180.0)
            .min(h / 730.0)
            .floor()
            .max(1.0)
            .min(w / 1180.0)
            .min(h / 730.0);
        let (x, y) = (w / scale, h / scale);
        let unit = ((x - 500.0) / 17.0).min((y - 120.0) / 13.0);
        let p = Vec3::new(
            input.mouse.position.0 / scale,
            input.mouse.position.1 / scale,
            0.0,
        );
        self.engine.set_viewport_aspect(w / h);
        let world = self.engine.world_mut();
        let size = Vec3::new(x, y, unit * self.studio.orbit.zoom);
        let resized = self.extent != (width, height);
        if resized {
            self.extent = (width, height);
            self.ui.scale = scale;
            if let Some(d) = self.studio.drag.take() {
                *world.get_mut::<Transform>(d.id).unwrap() = d.start;
            }
            if let Some(session) = &self.session {
                self.ui.simulation(session, world, size, p, &self.point)
            } else {
                self.ui.edit(&self.studio, world, size, p, &self.projects);
                if self.projects.browser.is_none() {
                    self.ui.workbench(&self.studio, size, self.workbench.panel);
                }
                if let Some(editor) = &self.materials {
                    self.ui.material_editor(editor, size, p);
                }
            }
        }
        let hit = self.ui.hit(p);
        let mut logical = input.clone();
        logical.mouse.delta = (input.mouse.delta.0 / scale, input.mouse.delta.1 / scale);
        let mut click = hit.filter(|_| input.mouse_buttons.just_pressed(MouseButton::Left));
        let browsing = self.projects.browser.is_some();
        let mut overlay_input = false;
        if let Some(edit) = &self.ai_edit {
            overlay_input = true;
            if input.keys.just_pressed(KeyCode::Escape) || click == Some(Action::AiDiscard) {
                self.ai_edit = None;
                self.studio.status = "Déplacement proposé annulé".into();
            } else if click == Some(Action::AiEditApply) {
                match edit.apply(&mut self.studio, world) {
                    Ok(()) => {
                        self.ai_edit = None;
                        self.studio.status = "Déplacement appliqué / Annuler pour revenir".into();
                    }
                    Err(error) => self.studio.status = format!("Déplacement refusé : {error}"),
                }
            }
            click = None;
        } else if self.ai_draft.is_some() {
            overlay_input = true;
            if input.keys.just_pressed(KeyCode::Escape) || click == Some(Action::AiDiscard) {
                self.ai_draft = None;
                self.studio.status = "Aperçu IA annulé / aucun projet créé".into();
            } else if click == Some(Action::AiPublish) {
                match self
                    .projects
                    .publish_ai_plan(self.ai_draft.as_ref().unwrap())
                {
                    Ok(name) => {
                        self.ai_draft = None;
                        self.studio.status = format!("{name} créé / ouvrez-le depuis Projets");
                    }
                    Err(error) => self.studio.status = format!("Création refusée : {error}"),
                }
            }
            click = None;
        } else if let Some(preview) = &mut self.rig_preview {
            overlay_input = true;
            if input.keys.just_pressed(KeyCode::Escape) || click == Some(Action::RigPreviewClose) {
                self.rig_preview = None;
            } else if let Some(Action::RigPreview(command)) = click {
                preview.command(command);
            } else {
                preview.advance(dt);
            }
            click = None;
        } else if let Some(editor) = &mut self.materials {
            use material_editor::Command;
            overlay_input = true;
            if input.keys.just_pressed(KeyCode::Escape)
                || click == Some(Action::Material(Command::Close))
            {
                self.materials = None;
            } else if click == Some(Action::Material(Command::Apply)) {
                editor.status = match self.studio.apply_material_graph(world, &editor.graph) {
                    Ok(()) => "Appliqué à l’objet ; sauvegardez la scène".into(),
                    Err(error) => format!("Refus : {error}"),
                };
            } else if let Some(Action::Material(command)) = click {
                let allowed = if matches!(command, Command::Save | Command::Restore) {
                    if self.studio.project.is_none() {
                        Err("Ouvrez d’abord un projet nommé".into())
                    } else {
                        self.studio.check_access(Action::Save)
                    }
                } else {
                    Ok(())
                };
                if let Err(error) = allowed.and_then(|_| editor.handle(command, &self.studio.dir)) {
                    editor.status = format!("Refus : {error}");
                }
            }
            click = None;
        } else if !browsing && self.session.is_none() && self.studio.drag.is_none() {
            let routed = self.workbench.route(
                click,
                input.keys.just_pressed(KeyCode::Escape),
                self.studio.view_preferences(),
            );
            overlay_input = routed.captured;
            click = routed.action;
            if let Some(prefs) = routed.settings {
                self.studio.set_view_preferences(world, prefs)?;
                self.studio.status = "Préférences enregistrées".into();
            }
            if let Some(err) = routed.error {
                self.studio.status = format!("Préférences indisponibles   /   {err}");
            }
        }
        if let Some(pending) = self.local_model.as_ref().filter(|_| {
            !browsing
                && self.session.is_none()
                && self.studio.drag.is_none()
                && self.ai_draft.is_none()
                && self.ai_edit.is_none()
                && self.materials.is_none()
                && self.rig_preview.is_none()
        }) {
            use std::sync::mpsc::TryRecvError::{Disconnected, Empty};
            let reply = match pending.try_recv() {
                Ok(reply) => Some(reply),
                Err(Disconnected) => Some(Err("Le modèle local n’a pas répondu")),
                Err(Empty) => None,
            };
            if let Some(reply) = reply {
                self.local_model = None;
                overlay_input = true;
                click = None;
                self.studio.status = match reply {
                    Ok(raw) => match projects::AiDraft::validate(raw) {
                        Ok(draft) => {
                            self.ai_draft = Some(draft);
                            "Plan du modèle validé. Aucun projet créé.".into()
                        }
                        Err(_) => "Le modèle a retourné un plan de monde invalide".into(),
                    },
                    Err(error) => error.into(),
                };
            }
        }
        if click == Some(Action::LocalModelPreview) {
            click = None;
            overlay_input = true;
            self.studio.status = if self.local_model.is_some() {
                "Un modèle local est déjà en cours".into()
            } else {
                match local_model::start() {
                    Ok(pending) => {
                        self.local_model = Some(pending);
                        "Brief envoyé au modèle local…".into()
                    }
                    Err(error) => error.into(),
                }
            };
        }
        if click == Some(Action::AiEditPreview) {
            click = None;
            overlay_input = true;
            match scene_edit_plan::Draft::from_project(&self.studio, world) {
                Ok(edit) => {
                    self.ai_edit = Some(edit);
                    self.studio.status = "Déplacement validé. La scène est encore intacte.".into();
                }
                Err(error) => self.studio.status = format!("Proposition IA refusée : {error}"),
            }
        }
        if click == Some(Action::AiPreview) {
            click = None;
            overlay_input = true;
            match self.projects.preview_ai_plan() {
                Ok(draft) => {
                    self.ai_draft = Some(draft);
                    self.studio.status = "Plan validé. Aucun projet créé.".into();
                }
                Err(error) => self.studio.status = format!("Aperçu IA refusé : {error}"),
            }
        }
        if click == Some(Action::Material(material_editor::Command::Open))
            && !browsing
            && self.session.is_none()
            && self.studio.drag.is_none()
        {
            self.materials = Some(material_editor::Editor::new()?);
            click = None;
            overlay_input = true;
        }
        if click == Some(Action::RigPreviewOpen) {
            click = None;
            overlay_input = true;
            self.studio.status = match self.studio.check_access(Action::Load).and_then(|_| {
                if self.studio.project.is_none() {
                    return Err("Ouvrez d’abord un projet nommé".into());
                }
                rig_preview::Preview::open(&self.studio.dir)
            }) {
                Ok(preview) => {
                    self.rig_preview = Some(preview);
                    "Aperçu du personnage / Échap pour fermer".into()
                }
                Err(error) => format!("Aperçu indisponible : {error}"),
            };
        }
        let launch = self.session.is_none()
            && self.studio.drag.is_none()
            && click == Some(Action::Projects(projects::Command::Browse));
        let project_input = browsing || launch;
        if project_input {
            let command = if input.keys.just_pressed(KeyCode::Escape) {
                Some(projects::Command::Back)
            } else if let Some(Action::Projects(cmd)) = click {
                Some(cmd)
            } else {
                None
            };
            if let Some(cmd) = command {
                let preferences = self.studio.view_preferences();
                self.projects
                    .handle(cmd, &mut self.studio, world, &mut self.demo);
                if matches!(cmd, projects::Command::Commit(_)) && self.projects.browser.is_none() {
                    self.studio.set_view_preferences(world, preferences)?;
                }
            }
        }
        let start = !project_input
            && self.session.is_none()
            && self.studio.drag.is_none()
            && (click == Some(Action::Play)
                || (!overlay_input && input.keys.just_pressed(KeyCode::F5)));
        if start {
            self.studio.sync_lighting(world)?;
            match play::Session::start(&self.studio, world) {
                Ok((mut run, preview)) => {
                    self.edit = std::mem::replace(world, preview);
                    self.point = play::Slot::default();
                    if self.demo == Demo::Courtyard {
                        run.courtyard();
                    }
                    if self.demo == Demo::Workshop {
                        run.workshop();
                    }
                    if self.demo == Demo::Moon {
                        run.moonlit();
                    }
                    if self.demo == Demo::Twilight {
                        run.twilight();
                    }
                    self.studio.pending = None;
                    self.studio.confirm = None;
                    self.session = Some(run);
                }
                Err(e) => self.studio.status = format!("Jeu indisponible   /   {e}"),
            }
        }
        let stop = self.session.is_some()
            && (input.keys.just_pressed(KeyCode::Escape) || click == Some(Action::Stop));
        if stop {
            self.session = None;
            self.point = play::Slot::default();
            *world = std::mem::take(&mut self.edit);
            self.studio.status = "Édition   /   Scène restaurée".into();
        }
        if let Some(run) = self.session.as_mut() {
            let action = play::session_action(input, click);
            if !start && matches!(action, Action::SavePoint | Action::RestorePoint) {
                // Transport consumes the frame, including any simultaneous input.
                self.point.command(action, run, world);
            } else {
                if !start {
                    match action {
                        Action::Wear => run.airborne.show_wear = !run.airborne.show_wear,
                        Action::Dust => run.airborne.show_wind = !run.airborne.show_wind,
                        Action::Again => run.drop_again(world),
                        _ => run.control(action),
                    }
                }
                if self.demo == Demo::Workshop && input.keys.just_pressed(KeyCode::E) {
                    run.closeup(world);
                }
                run.update(
                    world,
                    &logical,
                    if start || action == Action::Pause {
                        0.
                    } else {
                        dt
                    },
                    action == Action::NextFrame,
                );
                run.extract_wood(world, &self.studio.olive)?;
            }
            let weather = run.weather(world);
            let contacts = run.contacts(world);
            self.ui.simulation(run, world, size, p, &self.point);
            let imported = assets::draws(world)?;
            let gpu = self.engine.renderer_mut().gpu_mut();
            gpu.set_imported_draws(&imported)?;
            self.studio.procedural.upload(gpu)?;
            gpu.resize(width, height)?;
            gpu.set_landscape(run.bounce, run.sway);
            gpu.set_local_lights(lighting::local_lights(&self.edit, &self.studio.scene))?;
            self.studio
                .shadow_quality
                .upload(gpu, self.studio.sun_settings(&self.edit).shadows)?;
            gpu.set_surface_history(&run.surface_marks(), &contacts)?;
            gpu.set_atmosphere(run.climate.sky.atmosphere(run.climate.front()))?;
            gpu.set_physical_sky(run.climate.sky.physical())?;
            gpu.set_volumetrics(run.climate.sky.volumetrics())?;
            run.climate.upload(gpu)?;
            gpu.set_flame_column(run.climate.flame_column(), run.climate.afterglow())?;
            gpu.set_material_maps(
                self.studio
                    .image
                    .as_ref()
                    .map(|img| Arc::clone(&img.texture)),
                self.studio.image.as_ref().and_then(|i| i.detail.clone()),
                self.studio.sun_settings(&self.edit).shadows,
            )?;
            gpu.set_pool_optics(
                run.climate.refraction,
                run.climate.foam,
                run.climate.turbidity as f32 / 100.,
            )?;
            gpu.set_environment(
                run.climate.reflections,
                if run.climate.show_film {
                    run.climate.wetness
                } else {
                    0.
                },
                &run.climate.gas_field,
            )?;
            gpu.set_rain_film(run.climate.film.mapping(), &run.climate.surface_map)?;
            gpu.set_weather(Some(weather), &run.climate.field, &run.climate.sprites)?;
            gpu.set_overlay(&self.ui.rects)?;
            return Ok(());
        }
        if click == Some(Action::CaptureClip) {
            click = None;
            if self.capture_clip.is_some() {
                self.capture_clip = None;
                self.studio.status = "Capture vidéo annulée".into();
            } else if self.studio.project.is_none() {
                self.studio.status = "Ouvrez un projet avant de filmer la vue".into();
            } else {
                let ready = self.studio.check_access(Action::Load).and_then(|_| {
                    let folder = self.studio.dir.parent().ok_or("Projet absent")?;
                    viewport_clip::Clip::new(folder.to_owned(), (width, height))
                });
                match ready {
                    Ok(clip) => {
                        self.capture_clip = Some(clip);
                        self.studio.status = "Vidéo en cours / Échap annule".into();
                    }
                    Err(error) => self.studio.status = format!("Vidéo indisponible : {error}"),
                }
            }
        }
        if click == Some(Action::CaptureViewport) {
            click = None;
            if self.studio.project.is_none() {
                self.studio.status = "Ouvrez un projet avant de capturer la vue".into();
            } else if let Err(error) = self.studio.check_access(Action::Load) {
                self.studio.status = format!("Capture refusée : {error}");
            } else {
                self.capture_viewport = true;
            }
        }
        if click == Some(Action::CharacterExport) {
            click = None;
            self.studio.status = if self.character_export.is_some() {
                "Un export de personnage est déjà en cours".into()
            } else if self.studio.project.is_none() {
                "Ouvrez un projet ; ajoutez Assets/Personnage-face.png".into()
            } else {
                match self.studio.check_access(Action::Load).and_then(|_| {
                    character_export::Job::start(self.studio.dir.with_file_name("Assets"))
                }) {
                    Ok(job) => {
                        self.character_export = Some(job);
                        "Export du personnage en cours…".into()
                    }
                    Err(error) => format!("Export personnage refusé : {error}"),
                }
            };
        }
        let edit_input = if start || stop || project_input {
            Ok(())
        } else if overlay_input {
            click.map_or(Ok(()), |action| self.studio.action(world, action))
        } else if let Some(action) = editor_shortcut(input).filter(|_| {
            self.studio.drag.is_none()
                && self.studio.pending.is_none()
                && !input.mouse_buttons.pressed(MouseButton::Left)
                && !input.mouse_buttons.pressed(MouseButton::Right)
                && !input.mouse_buttons.pressed(MouseButton::Middle)
                && !input.keys.just_pressed(KeyCode::Escape)
        }) {
            self.studio.action(world, action)
        } else {
            self.studio.input(world, &logical, p, size, hit)
        };
        if let Err(err) = edit_input {
            eprintln!("Studio: {err}");
            self.studio.status = format!(
                "Erreur   /   {}",
                err.to_string().chars().take(48).collect::<String>()
            );
        }
        let orbit = &self.studio.orbit;
        let size = Vec3::new(x, y, unit * orbit.zoom);
        let camera = self.studio.camera;
        world.insert(camera, orbit.transform())?;
        world.get_mut::<Camera>(camera).unwrap().projection = orbit.projection(size);
        self.studio.scroll = self.studio.scroll.min(
            self.studio
                .scene
                .roots
                .len()
                .saturating_sub(ui::capacity(y)),
        );
        self.studio.sync_lighting(world)?;
        let shadows = self.studio.sun_settings(world).shadows;
        self.ui.edit(&self.studio, world, size, p, &self.projects);
        if self.projects.browser.is_none() {
            self.ui.workbench(&self.studio, size, self.workbench.panel);
        }
        if let Some(editor) = &self.materials {
            self.ui.material_editor(editor, size, p);
        }
        if let Some(preview) = &self.rig_preview {
            self.ui.rig_preview(preview, size);
        }
        let local = lighting::local_lights(world, &self.studio.scene);
        let imported = assets::draws(world)?;
        if let Some(draft) = &self.ai_draft {
            self.ui.ai_draft(draft, &self.studio.status, size);
        }
        if let Some(edit) = &self.ai_edit {
            self.ui.ai_edit(edit, &self.studio.status, size);
        }
        let gpu = self.engine.renderer_mut().gpu_mut();
        gpu.set_imported_draws(&imported)?;
        self.studio.procedural.upload(gpu)?;
        gpu.set_landscape(true, false);
        gpu.set_local_lights(local)?;
        self.studio.shadow_quality.upload(gpu, shadows)?;
        gpu.set_material_maps(
            self.studio
                .image
                .as_ref()
                .map(|img| Arc::clone(&img.texture)),
            self.studio.image.as_ref().and_then(|i| i.detail.clone()),
            shadows,
        )?;
        gpu.set_weather(None, &[], &[])?;
        gpu.set_physical_sky(None)?;
        gpu.set_volumetrics(None)?;
        gpu.resize(width, height)?;
        gpu.set_overlay(&self.ui.rects)?;
        Ok(())
    }
}
const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;
fn viewport(v: &[u8]) -> Vec<u8> {
    v.chunks_exact(WIDTH as usize * 4)
        .skip(120)
        // The shelf starts at h-155. Its page count legitimately differs
        // when a packaged editor reloads the scene in an isolated directory.
        .take(HEIGHT as usize - 155 - 120)
        .map(|row| &row[240 * 4..1200 * 4])
        .collect::<Vec<_>>()
        .concat()
}
fn verify_saved_frame(app: &mut App, pixels: &[u8]) -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "extrem-render-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    app.studio.dir = dir.join("Scenes");
    let result = (|| -> Result<()> {
        let world = app.engine.world_mut();
        app.studio.action(world, Action::Save)?;
        let selected = app.studio.editor.selection.ok_or("selection")?;
        app.studio.action(world, Action::Show(selected))?;
        app.studio.action(world, Action::Load)?;
        app.studio.action(world, Action::Load)?;
        let last = *app.studio.scene.roots.last().ok_or("missing model")?;
        assert!(visible(world, last));
        app.studio.action(world, Action::Select(last))?;
        app.extent = (0, 0);
        app.frame(WIDTH, HEIGHT, &Input::default())?;
        let restored = viewport(&app.engine.renderer().gpu().read_rgba()?);
        assert!(
            restored == pixels,
            "saved model changed the rendered viewport"
        );
        // Exercise the file decoder, actual GPU upload, document fingerprint and
        // failed reload against an isolated copy of the scene.
        let assets = dir.join("Assets");
        std::fs::create_dir_all(&assets)?;
        let bitmap = assets.join("Albedo.bmp");
        let relief = assets.join("Relief.bmp");
        let mut bmp = [0u8; 58];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2] = 58;
        bmp[10] = 54;
        bmp[14] = 40;
        bmp[18] = 1;
        bmp[22] = 1;
        bmp[26] = 1;
        bmp[28] = 24;
        bmp[34] = 4;
        bmp[54] = 255;
        std::fs::write(&bitmap, bmp)?;
        let mut detail = bmp;
        detail[54..57].copy_from_slice(&[105, 165, 216]);
        std::fs::write(&relief, detail)?;
        let world = app.engine.world_mut();
        app.studio.action(world, Action::Tune(5, -1))?;
        assert_eq!(lighting::surface(world, last).pattern, 5);
        app.extent = (0, 0);
        app.frame(WIDTH, HEIGHT, &Input::default())?;
        let textured = viewport(&app.engine.renderer().gpu().read_rgba()?);
        assert!(textured != restored, "BMP albedo has no effect");
        let map = app
            .studio
            .image
            .as_mut()
            .unwrap()
            .detail
            .take()
            .ok_or("detail not loaded")?;
        app.extent = (0, 0);
        app.frame(WIDTH, HEIGHT, &Input::default())?;
        let flat = viewport(&app.engine.renderer().gpu().read_rgba()?);
        assert!(
            flat != restored,
            "BMP without a detail map must still tint the model"
        );
        let changed = flat
            .chunks_exact(4)
            .zip(textured.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        println!("Studio 8: normal and roughness map changes {changed} pixels on the same albedo");
        assert!(changed > 20);
        app.studio.image.as_mut().unwrap().detail = Some(map);
        let world = app.engine.world_mut();
        app.studio.action(world, Action::Save)?;
        app.studio.action(world, Action::Load)?;
        app.studio.action(world, Action::Load)?;
        let last = *app
            .studio
            .scene
            .roots
            .last()
            .ok_or("missing textured model")?;
        app.studio.action(world, Action::Select(last))?;
        app.extent = (0, 0);
        app.frame(WIDTH, HEIGHT, &Input::default())?;
        assert!(textured == viewport(&app.engine.renderer().gpu().read_rgba()?));
        let world = app.engine.world_mut();
        let mut changed_detail = detail;
        changed_detail[55] = 0;
        std::fs::write(&relief, changed_detail)?;
        app.studio.action(world, Action::Load)?;
        assert!(app.studio.action(world, Action::Load).is_err());
        assert_eq!(app.studio.editor.selection, Some(last));
        assert!(app.studio.action(world, Action::Save).is_err());
        std::fs::write(&relief, detail)?;
        bmp[55] = 255;
        std::fs::write(&bitmap, bmp)?;
        let world = app.engine.world_mut();
        app.studio.action(world, Action::Load)?;
        assert!(app.studio.action(world, Action::Load).is_err());
        assert_eq!(app.studio.editor.selection, Some(last));
        assert_eq!(lighting::surface(world, last).pattern, 5);
        assert!(app.studio.action(world, Action::Save).is_err());
        println!(
            "Studio 4: external BMP changes pixels, reload matches and changed bytes are rejected"
        );
        Ok(())
    })();
    std::fs::remove_dir_all(dir)?;
    result
}
fn verify_play(app: &mut App, path: &str, initial: &[u8]) -> Result<()> {
    let click = |app: &mut App, x: f32, y: f32, action: Action| -> Result<()> {
        assert_eq!(app.ui.hit(Vec3::new(x, y, 0.)), Some(action));
        let mut input = Input::default();
        input.mouse.move_to(x, y);
        input.mouse_buttons.press(MouseButton::Left);
        app.advance(WIDTH, HEIGHT, &input, 0.)
    };
    let get = |app: &App| app.engine.renderer().gpu().read_rgba();
    let input = Input::default();
    let before = lighting::encode(&app.studio, app.engine.world())?;
    click(app, 910., 30., Action::Play)?;
    let run = app.session.as_mut().ok_or("play did not start")?;
    for _ in 0..120 {
        run.update(app.engine.world_mut(), &input, 1. / 60., false)
    }
    assert_eq!(run.tick, 240);
    assert!(run.grounded && run.climate.hits > 0 && run.climate.gas_count > 0);
    println!(
        "Studio 5: {} steps, {} water impacts, {} hot parcels, {} active bodies",
        run.tick, run.climate.hits, run.climate.gas_count, run.contact.simulated_bodies
    );
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    let pixels = get(app)?;
    assert!(viewport(&pixels) != initial);
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in pixels.chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3])
    }
    std::fs::write(std::path::Path::new(path).with_extension("play.ppm"), ppm)?;
    click(app, 661., 30., Action::Pause)?;
    let frozen = get(app)?;
    click(app, 430., 878., Action::SavePoint)?;
    assert!(app.point.available(), "{:?}", app.point.label());
    assert_eq!(app.session.as_ref().unwrap().tick, 240);
    // Compare the world, excluding both HUD panels and the transport bar.
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .enumerate()
            .filter(|(i, (a, b))| {
                let x = i % WIDTH as usize;
                let y = i / WIDTH as usize;
                (250..1188).contains(&x) && (64..845).contains(&y) && a != b
            })
            .count()
    };
    // Rig inspection is a display-only operation, even at a paused checkpoint.
    click(app, 170., 108., Action::Skeleton)?;
    let bones = get(app)?;
    assert!(changed(&frozen, &bones) > 200);
    assert_eq!(app.session.as_ref().unwrap().tick, 240);
    let mut rig_frame = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in bones.chunks_exact(4) {
        rig_frame.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(
        std::path::Path::new(path).with_extension("skeleton.ppm"),
        rig_frame,
    )?;
    click(app, 170., 108., Action::Skeleton)?;
    assert_eq!(changed(&frozen, &get(app)?), 0);
    for (x, y, index, label) in [
        (104., 609., 13, "rain film"),
        (80., 520., 11, "diffuse bounce"),
        (175., 520., 12, "wind deformation"),
        (1252., 585., 6, "mirror"),
        (1355., 585., 7, "volume"),
        (80., 344., 8, "refraction"),
        (181., 344., 9, "foam"),
        (204., 399., 10, "turbidity"),
    ] {
        click(app, x, y, Action::Weather(index, 1))?;
        let alt = get(app)?;
        let changes = changed(&frozen, &alt);
        println!("Studio 9: {label} changes {changes} scene pixels");
        assert!(changes > 200, "{label} had no visible effect");
        if index == 10 {
            click(app, 162., 399., Action::Weather(10, -1))?;
        } else {
            click(app, x, y, Action::Weather(index, 1))?;
        }
        assert!(viewport(&get(app)?) == viewport(&frozen));
    }
    // A fake grid in the water shader cannot pass this control. Only recolour
    // the deeply submerged floor and compare both paths at the same tick.
    let floor = app
        .engine
        .world()
        .iter::<Transform>()
        .find(|(_, t)| t.translation == Vec3::new(-1.2, 0.005, 2.8))
        .map(|(id, _)| id)
        .ok_or("pool floor absent")?;
    let original = app.engine.world().get::<MeshInstance>(floor).unwrap().color;
    let recolor = |app: &mut App, color: [f32; 4]| -> Result<Vec<u8>> {
        app.engine
            .world_mut()
            .get_mut::<MeshInstance>(floor)
            .unwrap()
            .color = color;
        app.advance(WIDTH, HEIGHT, &input, 0.)?;
        Ok(get(app)?)
    };
    let red = recolor(app, [1., 0.01, 0.02, 1.])?;
    let transmitted = changed(&red, &frozen);
    click(app, 80., 344., Action::Weather(8, 1))?;
    let opaque_red = get(app)?;
    let opaque = recolor(app, original)?;
    let leakage = changed(&opaque_red, &opaque);
    println!(
        "Studio 7: recolouring floor changes {transmitted} pixels through water, {leakage} with transmission disabled"
    );
    assert!(transmitted > 5000 && leakage < transmitted / 100);
    click(app, 80., 344., Action::Weather(8, 1))?;
    assert!(viewport(&get(app)?) == viewport(&frozen));
    // Exercise odd reflection dimensions, resource replacement and restore.
    app.advance(1213, 753, &input, 0.)?;
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    assert!(viewport(&get(app)?) == viewport(&frozen));
    app.advance(WIDTH, HEIGHT, &input, 1.)?;
    assert_eq!(app.session.as_ref().unwrap().tick, 240);
    assert!(viewport(&frozen) == viewport(&get(app)?));
    click(app, 770., 30., Action::NextFrame)?;
    assert_eq!(app.session.as_ref().unwrap().tick, 241);
    click(app, 661., 30., Action::Pause)?;
    let mut jump = Input::default();
    jump.keys.press(KeyCode::Space);
    jump.keys.press(KeyCode::ArrowUp);
    app.advance(WIDTH, HEIGHT, &jump, 0.08)?;
    let run = app.session.as_ref().unwrap();
    assert!(!run.grounded && run.speed > 2.9 && run.height > 0.45);
    let jumped_tick = run.tick;
    let jumped = get(app)?;
    assert!(viewport(&jumped) != viewport(&frozen));
    click(app, 661., 30., Action::Pause)?;
    click(app, 580., 878., Action::RestorePoint)?;
    let restored = app.session.as_ref().unwrap();
    assert!(restored.paused && restored.tick == 240);
    assert_eq!(changed(&frozen, &get(app)?), 0);
    click(app, 770., 30., Action::NextFrame)?;
    click(app, 661., 30., Action::Pause)?;
    app.advance(WIDTH, HEIGHT, &jump, 0.08)?;
    assert_eq!(app.session.as_ref().unwrap().tick, jumped_tick);
    assert_eq!(changed(&jumped, &get(app)?), 0);
    println!(
        "Studio checkpoint: restored step 240 and replayed jump to {jumped_tick}, zero changed scene pixels"
    );
    click(app, 1355., 30., Action::Stop)?;
    assert!(app.session.is_none());
    assert!(!app.point.available());
    assert_eq!(before, lighting::encode(&app.studio, app.engine.world())?);
    assert!(
        viewport(&get(app)?) == initial,
        "Stop must restore original pixels"
    );
    println!(
        "Studio 5: play, pause, single step, resume, jump, stop and exact edit restoration passed"
    );
    Ok(())
}
fn verify_lagoon(path: &str) -> Result<()> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Lagoon)?;
    let mut start = Input::default();
    start.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &start, 0.)?;
    let run = app.session.as_mut().ok_or("lagoon session absent")?;
    let mut forward = Input::default();
    forward.keys.press(KeyCode::W);
    let mut dive = Input::default();
    dive.keys.press(KeyCode::Control);
    for i in 0..240 {
        run.update(
            app.engine.world_mut(),
            if i < 52 { &forward } else { &dive },
            extrem_physics::environment::STEP,
            false,
        );
    }
    assert!(run.diving && run.depth > 1.3);
    let mut look = dive;
    look.mouse_buttons.press(MouseButton::Right);
    look.mouse.delta = (202., -68.);
    app.advance(WIDTH, HEIGHT, &look, 0.)?;
    let underwater = app.engine.renderer().gpu().read_rgba()?;
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for px in underwater.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(std::path::Path::new(path).with_extension("dive.ppm"), ppm)?;
    let empty = Input::default();
    let run = app.session.as_mut().unwrap();
    let depth = run.depth;
    run.control(Action::Weather(10, 6));
    app.advance(WIDTH, HEIGHT, &empty, 0.)?;
    let cloudy = app.engine.renderer().gpu().read_rgba()?;
    let changed = viewport(&underwater)
        .chunks_exact(4)
        .zip(viewport(&cloudy).chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 10000);
    let run = app.session.as_mut().unwrap();
    run.control(Action::Weather(10, -6));
    for _ in 0..240 {
        run.update(
            app.engine.world_mut(),
            &empty,
            extrem_physics::environment::STEP,
            false,
        );
    }
    assert!(run.swimming && !run.diving && (run.depth - 0.44).abs() < 0.1);
    println!(
        "Studio 8: dive {depth:.3} m, turbidity changes {changed} pixels, resurfaced at {:.3} m",
        run.depth
    );
    Ok(())
}
fn verify_courtyard(path: &str) -> Result<()> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Courtyard)?;
    let mut start = Input::default();
    start.keys.press(KeyCode::F5);
    app.advance(WIDTH, HEIGHT, &start, 0.)?;
    let input = Input::default();
    let run = app.session.as_mut().ok_or("courtyard session absent")?;
    for _ in 0..360 {
        run.update(
            app.engine.world_mut(),
            &input,
            extrem_physics::environment::STEP,
            false,
        );
    }
    assert!(run.grounded && !run.climate.sheltered && run.climate.underfoot > 0.5);
    let at_start = run.climate.underfoot;
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    let get = |app: &App| app.engine.renderer().gpu().read_rgba();
    let wet = get(&app)?;
    let gpu = app.engine.renderer_mut().gpu_mut();
    assert!(matches!(
        gpu.set_rain_film([0., 0., 1.], &[0; 4]),
        Err(extrem_gpu::MeshError::Capacity)
    ));
    assert!(matches!(
        gpu.set_rain_film([0., 0., f32::NAN], &vec![0; 128 * 128 * 4]),
        Err(extrem_gpu::MeshError::InvalidMatrix)
    ));
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for px in wet.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(std::path::Path::new(path).with_extension("rain.ppm"), ppm)?;
    let run = app.session.as_mut().unwrap();
    run.control(Action::Pause);
    run.control(Action::Weather(13, 1));
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    let dry = get(&app)?;
    // Probe the same slab on each side of the canopy, at identical time.
    let world = app.engine.world();
    let (id, cam) = world.iter::<Camera>().find(|(_, c)| c.active).unwrap();
    let vp = cam.view_projection(
        *world.get::<Transform>(id).unwrap(),
        WIDTH as f32 / HEIGHT as f32,
    );
    let probe = |x: f32| {
        let p = vp.transform_point3(Vec3::new(x, 0.285, 7.55));
        let x = ((p.x + 1.) * WIDTH as f32 * 0.5) as usize;
        let y = ((1. - p.y) * HEIGHT as f32 * 0.5) as usize;
        assert!(
            (260..1180).contains(&x) && (85..825).contains(&y),
            "probe {x} {y}"
        );
        (y - 12..=y + 12)
            .map(|row| {
                (x - 12..=x + 12)
                    .filter(|col| {
                        let at = 4 * (row * WIDTH as usize + col);
                        wet[at..at + 3] != dry[at..at + 3]
                    })
                    .count()
            })
            .sum::<usize>()
    };
    let covered = probe(-2.39);
    let exposed = probe(1.3);
    println!(
        "Studio 9: {exposed}/625 changed pixels outdoors, {covered}/625 under canopy, {at_start:.3} mm at start"
    );
    assert!(exposed > 550 && covered == 0);
    let run = app.session.as_mut().unwrap();
    run.control(Action::Weather(13, 1));
    run.control(Action::Pause);
    app.advance(WIDTH, HEIGHT, &input, 0.)?;
    assert!(wet == get(&app)?);
    let mut left = Input::default();
    left.keys.press(KeyCode::ArrowLeft);
    let run = app.session.as_mut().unwrap();
    for _ in 0..120 {
        run.update(
            app.engine.world_mut(),
            &left,
            extrem_physics::environment::STEP,
            false,
        );
    }
    assert!(run.grounded && run.climate.sheltered && run.climate.underfoot == 0.);
    Ok(())
}

fn capture(path: String) -> Result<()> {
    forecast::yard_checks(&path)?;
    forecast::moon_checks(&path)?;
    forecast::verify(&path)?;
    verify_courtyard(&path)?;
    verify_lagoon(&path)?;
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Pavilion)?;
    let mut input = Input::default();
    app.frame(WIDTH, HEIGHT, &input)?;
    let pixels = app.engine.renderer().gpu().read_rgba()?;
    let before = viewport(&pixels);
    verify_play(&mut app, &path, &before)?;
    assert!(before.chunks_exact(4).any(|p| p[1] > 130 && p[2] > 130));
    // The top-left pixel now belongs to the menu bar, not the toolbar.
    assert_eq!(&pixels[..3], &[27, 32, 43], "menu-bar background");
    // Compare only the viewport, excluding button hover and status text.
    for (x, y, action, restored) in [
        (1405.0, 246.0, Action::Step(0, 0, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (310.0, 94.0, Action::View, false),
        (310.0, 94.0, Action::View, true),
        (1405.0, 497.0, Action::Turn(0, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1405.0, 531.0, Action::Turn(1, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1405.0, 565.0, Action::Turn(2, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1390.0, 90.0, Action::Inspector(true), true),
        (1405.0, 175.0, Action::Tune(0, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1405.0, 350.0, Action::Tune(5, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1405.0, 465.0, Action::Tune(7, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1330.0, 619.0, Action::Tune(11, 1), false),
        (285.0, 30.0, Action::Undo, true),
        (1250.0, 90.0, Action::Inspector(false), true),
        (462.0, 94.0, Action::Flight, true),
    ] {
        assert_eq!(app.ui.hit(Vec3::new(x, y, 0.0)), Some(action));
        input.mouse.move_to(x, y);
        input.mouse_buttons.press(MouseButton::Left);
        app.frame(WIDTH, HEIGHT, &input)?;
        let current = viewport(&app.engine.renderer().gpu().read_rgba()?);
        assert_eq!(before == current, restored, "viewport after {action:?}");
        if action == Action::View {
            assert_eq!(app.studio.orbit.perspective, restored)
        }
        input.end_frame();
        input.mouse_buttons.release(MouseButton::Left);
        input.end_frame();
    }
    assert!(app.studio.orbit.fly);
    input.mouse.move_to(720.0, 450.0);
    input.mouse_buttons.press(MouseButton::Right);
    app.frame(WIDTH, HEIGHT, &input)?;
    assert!(before != viewport(&app.engine.renderer().gpu().read_rgba()?));
    println!("Studio 2: perspective, orthographic, XYZ edits, undo and free look verified");
    input.mouse_buttons.release(MouseButton::Right);
    input.end_frame();
    // Drive the same shelf and ground hits as in an interactive session.
    for (x, y) in [
        (670.0, 30.0),
        (400.0, 810.0),
        (378.0, 492.0),
        (985.0, 810.0),
        (851.0, 596.0),
        // Raise the vase onto the terrace and resize it through the inspector.
        (1405.0, 271.0),
        (1367.0, 370.0),
        (1367.0, 370.0),
        (1367.0, 404.0),
        (1367.0, 404.0),
        (1367.0, 404.0),
        (1367.0, 404.0),
        (1367.0, 436.0),
        (1367.0, 436.0),
        (1367.0, 271.0),
        (1367.0, 271.0),
        (400.0, 810.0),
        (988.0, 566.0),
        (1390.0, 90.0),
        (1405.0, 465.0),
        (1367.0, 280.0),
    ] {
        input.mouse.move_to(x, y);
        input.mouse_buttons.press(MouseButton::Left);
        app.frame(WIDTH, HEIGHT, &input)?;
        input.end_frame();
        input.mouse_buttons.release(MouseButton::Left);
        input.end_frame();
    }
    assert_eq!(app.studio.scene.roots.len(), 45);
    assert_eq!(app.studio.sun_settings(app.engine.world()).azimuth, -31);
    assert_eq!(
        lighting::surface(app.engine.world(), app.studio.editor.selection.unwrap()).roughness,
        55
    );
    println!("Studio 4: tint, texture, directional light, shadow toggle and exact undo verified");
    let pixels = app.engine.renderer().gpu().read_rgba()?;
    assert!(viewport(&pixels) != before);
    verify_saved_frame(&mut app, &viewport(&pixels))?;
    println!("Studio 3: shelf, three placements and pixel-identical restored viewport verified");
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in pixels.chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3])
    }
    std::fs::write(&path, ppm)?;
    println!(
        "Studio: {} objects, overlay, viewport edit and exact undo verified",
        app.studio.scene.roots.len()
    );
    projects::verify(&mut app, &path)?;
    Ok(())
}
// Stream frames directly so the qualification runner needs no temporary
// raw video file. This exercises the same input and rendering paths as F5.
fn lagoon_reel() -> Result<()> {
    use std::io::Write;
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Lagoon)?;
    let mut pipe = std::io::stdout().lock();
    for frame in 0..192 {
        let mut input = Input::default();
        let click = |input: &mut Input, x: f32, y: f32| {
            input.mouse.position = (x, y);
            input.mouse_buttons.press(MouseButton::Left);
        };
        match frame {
            15 => input.keys.press(KeyCode::F5),
            29 | 127 => click(&mut input, 1210., 30.),
            133 | 144 => click(&mut input, 1380., 210.),
            167 => input.keys.press(KeyCode::P),
            181 => input.keys.press(KeyCode::Escape),
            _ => {}
        }
        if (30..41).contains(&frame) {
            input.keys.press(KeyCode::W);
        }
        if (48..96).contains(&frame) {
            input.keys.press(KeyCode::Control);
        }
        for (start, end, dx, dy) in [
            (55, 71, 12.0, -5.0),
            (76, 95, 2.4, -3.3),
            (97, 119, -10.8, 2.85),
        ] {
            if (start..end).contains(&frame) {
                input.mouse_buttons.press(MouseButton::Right);
                input.mouse.delta = (dx, dy);
            }
        }
        app.advance(WIDTH, HEIGHT, &input, 1. / 24.)?;
        pipe.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
    }
    assert!(app.session.is_none());
    Ok(())
}
// The rain, camera and play controls follow the normal user input path.
// The two surface comparisons are made at exactly the same simulation tick.
fn courtyard_reel() -> Result<()> {
    use std::io::Write;
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?, Demo::Courtyard)?;
    let mut pipe = std::io::stdout().lock();
    for frame in 0..192 {
        let mut input = Input::default();
        match frame {
            0 => input.keys.press(KeyCode::F5),
            42..=66 => input.keys.press(KeyCode::ArrowLeft),
            81..=105 => input.keys.press(KeyCode::ArrowRight),
            111 | 151 => input.keys.press(KeyCode::P),
            116 | 135 => {
                input.mouse.position = (104., 609.);
                input.mouse_buttons.press(MouseButton::Left);
            }
            153..=191 => {
                input.mouse_buttons.press(MouseButton::Right);
                let t = (frame - 153) as f32 / 38.;
                let ease = (t * std::f32::consts::PI).sin();
                input.mouse.delta = (2.7 * ease, -0.73 * ease);
            }
            _ => {}
        }
        app.advance(WIDTH, HEIGHT, &input, 1. / 24.)?;
        let run = app.session.as_ref().unwrap();
        if frame == 76 {
            assert!(run.climate.sheltered);
        }
        if frame == 124 {
            assert!(run.paused && !run.climate.show_film);
        }
        if frame == 145 {
            assert!(run.paused && run.climate.show_film && !run.climate.sheltered);
        }
        pipe.write_all(&app.engine.renderer().gpu().read_rgba()?)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    let demo = match mode.as_deref() {
        Some("--verify-citizen-scene") => {
            let path = args.next().ok_or("Dossier d’essai manquant")?;
            if args.next().is_some() {
                return Err("Options d’essai non reconnues".into());
            }
            play::verify_citizen_scene(PathBuf::from(path))?;
            println!("STUDIO_CITIZEN_SCENE_OK");
            return Ok(());
        }
        Some("--materiau") => {
            let input = args
                .next()
                .ok_or("Usage : studio --materiau GRAPHE.json NOUVEAU_DOSSIER")?;
            let output = args.next().ok_or("Dossier d’export manquant")?;
            if args.next().is_some() {
                return Err("Options d’export non reconnues".into());
            }
            material_bake::export(std::path::Path::new(&input), std::path::Path::new(&output))?;
            return Ok(());
        }
        Some("--materiau-exemple") => {
            if args.next().is_some() {
                return Err("Options d’exemple non reconnues".into());
            }
            println!("{}", material_bake::example_json()?);
            return Ok(());
        }
        Some("--mcp") => {
            if args.next().is_some() {
                return Err("Options MCP non reconnues".into());
            }
            return Ok(projects::serve_worlds()?);
        }
        Some("--atelier") => Demo::Workshop,
        Some("--lune") => Demo::Moon,
        Some("--lagon") => Demo::Lagoon,
        Some("--averse") => Demo::Courtyard,
        Some("--climat") => Demo::Twilight,
        Some("--studies") => return play::studies::record(args.next()),
        Some("--negative") => return negative::export(args.next(), args.next()),
        Some("--depth") => return forecast::export_depth(args.next().ok_or("missing path")?),
        Some("--exposure") => return forecast::exposure(args.next(), args.next()),
        Some("--inspect-yard") => return forecast::inspect(&args.next().ok_or("missing path")?),
        Some("--headless") => return capture(args.next().ok_or("missing path")?),
        Some("--reel-rgba") => return forecast::yard_reel(),
        Some("--reel-lune-rgba") => return forecast::moon_reel(),
        Some("--reel-climat-rgba") => return forecast::reel(),
        Some("--reel-averse-rgba") => return courtyard_reel(),
        Some("--reel-lagon-rgba") => return lagoon_reel(),
        _ => Demo::Pavilion,
    };
    let mut app = None;
    WindowHost::try_run_with_text(
        WindowConfig {
            title: "Extrem Studio 14   /   Éditeur 3D".into(),
            width: WIDTH,
            height: HEIGHT,
        },
        move |window, input, text| {
            let s = window.inner_size();
            if let Some(App {
                session: Some(run), ..
            }) = app.as_mut()
            {
                if !window.has_focus() || s.width == 0 || s.height == 0 {
                    run.paused = true;
                }
            }
            if s.width == 0 || s.height == 0 {
                return Ok(());
            }
            if app.is_none() {
                let mut studio_app = App::new(
                    MeshRenderer::for_surface(Arc::clone(window), s.width, s.height)?,
                    demo,
                )?;
                studio_app.load_user_preferences()?;
                app = Some(studio_app);
            }
            let app = app.as_mut().unwrap();
            app.projects.edit(text);
            app.frame(s.width, s.height, input)
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewport_excludes_catalog_pagination_but_includes_bottom_edge() {
        let mut frame = vec![0; WIDTH as usize * HEIGHT as usize * 4];
        let reference = viewport(&frame);
        let edge = 4 * ((HEIGHT as usize - 155) * WIDTH as usize + 1080);
        frame[edge] = 255;
        assert!(reference == viewport(&frame));
        frame[edge - 4 * WIDTH as usize] = 255;
        assert!(reference != viewport(&frame));
    }
    #[test]
    fn physics_roles_save_and_undo() -> Result<()> {
        let mut w = World::new();
        let scene = model::pavilion(&mut w)?;
        let dir = std::env::temp_dir().join("studio-roles").join("Scenes");
        let mut s = Studio::install(&mut w, scene, dir.clone())?;
        let id = s.editor.selection.unwrap();
        s.action(&mut w, Action::CycleRole)?;
        s.action(&mut w, Action::CycleRole)?;
        s.action(&mut w, Action::Undo)?;
        assert_eq!(w.get::<BodyRole>(id), Some(&BodyRole::Heavy));
        s.action(&mut w, Action::Redo)?;
        let data = lighting::encode(&s, &w)?;
        let mut restored = World::new();
        let scene = lighting::decode(
            &mut restored,
            &data,
            extrem_engine::SceneLoadLimits::new(1_048_576, 88, MAX, 0)?,
            &dir,
        )?;
        assert_eq!(
            restored.get::<BodyRole>(scene.roots[5]),
            Some(&BodyRole::Floating)
        );
        Ok(())
    }
    #[test]
    fn legacy_defaults_history_copy_and_invalid_surface() -> Result<()> {
        let mut world = World::new();
        let data = model::pavilion(&mut world)?.to_ron(&world)?;
        let dir = std::env::temp_dir()
            .join(format!("legacy-{}", std::process::id()))
            .join("Scenes");
        let mut world = World::new();
        let scene = lighting::decode(
            &mut world,
            &data,
            extrem_engine::SceneLoadLimits::new(1_048_576, 88, MAX, 0)?,
            &dir,
        )?;
        let mut s = Studio::install(&mut world, scene, dir)?;
        let id = s.editor.selection.unwrap();
        let initial = lighting::surface(&world, id);
        assert_eq!(initial, lighting::preset(3));
        s.action(&mut world, Action::Tune(4, 1))?;
        let modified = lighting::surface(&world, id);
        assert_eq!(modified.metallic, 5);
        for value in [
            Appearance::Light(Sun::default()),
            Appearance::Surface(Finish {
                roughness: 0,
                ..modified
            }),
        ] {
            assert!(
                s.editor
                    .apply(
                        &mut world,
                        EditorCommand::SetAppearance { entity: id, value }
                    )
                    .is_err()
            );
            assert_eq!(lighting::surface(&world, id), modified);
        }
        s.action(&mut world, Action::Undo)?;
        assert_eq!(lighting::surface(&world, id), initial);
        s.action(&mut world, Action::Redo)?;
        s.action(&mut world, Action::Copy)?;
        let other = s.editor.selection.unwrap();
        assert_ne!(other, id);
        assert_eq!(lighting::surface(&world, other), modified);
        s.action(&mut world, Action::Tune(4, 1))?;
        assert_eq!(lighting::surface(&world, id), modified);
        assert_eq!(lighting::surface(&world, other).metallic, 10);
        Ok(())
    }

    #[test]
    fn assets_roundtrip_and_missing_or_changed_file_is_transactional() -> Result<()> {
        use std::fs;
        let root = std::env::temp_dir().join(format!(
            "studio-assets-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let folder = root.join("Assets");
        fs::create_dir(&folder)?;
        let path = folder.join("Arbre.gltf");
        fs::write(&path, include_bytes!("Pin.gltf"))?;
        fs::write(folder.join("Broken.glb"), b"broken")?;
        let mut world = World::new();
        let mut s = Studio::install(&mut world, Scene::new("Studio 1"), root.join("Scenes"))?;
        assert_eq!(s.catalog.skipped, 1);
        assert_eq!(s.catalog.items.len(), 4);
        for item in &s.catalog.items {
            assert!(item.preview.iter().any(|&p| p != 0))
        }
        let asset = &s.catalog.items[3];
        let t = Transform {
            scale: asset.dimensions,
            translation: Vec3::new(1.0, 2.0, 3.0),
            rotation: Quat::from_euler(0.1, 0.2, 0.3),
        };
        let vertices = asset.geometry.vertices().to_vec();
        let key = asset.key.clone();
        s.place(&mut world, 3, t)?;
        s.action(&mut world, Action::Refresh)?;
        assert_eq!(s.page, 1);
        assert!(Arc::ptr_eq(
            &s.catalog.items[3].geometry,
            &world
                .get::<MeshInstance>(s.scene.roots[0])
                .unwrap()
                .geometry
        ));
        s.action(&mut world, Action::Copy)?;
        s.action(&mut world, Action::Save)?;
        s.action(&mut world, Action::Load)?;
        s.action(&mut world, Action::Load)?;
        let first = s.scene.roots[0];
        let other = s.scene.roots[1];
        assert_eq!(world.get::<Name>(first).unwrap().0, key);
        assert_eq!(world.get::<Transform>(first), Some(&t));
        let geometry = &world.get::<MeshInstance>(first).unwrap().geometry;
        assert_eq!(geometry.vertices(), vertices);
        assert!(Arc::ptr_eq(
            geometry,
            &world.get::<MeshInstance>(other).unwrap().geometry
        ));
        fs::remove_file(&path)?;
        for modified in [false, true] {
            if modified {
                fs::write(&path, include_bytes!("Vase.gltf"))?;
            }
            s.action(&mut world, Action::Load)?;
            assert!(s.action(&mut world, Action::Load).is_err());
            assert_eq!(
                world
                    .get::<MeshInstance>(first)
                    .unwrap()
                    .geometry
                    .vertices(),
                vertices
            );
            assert!(s.action(&mut world, Action::Save).is_err());
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }
    #[test]
    fn asset_selection_rejects_empty_corners_and_escape_cancels_placement() -> Result<()> {
        let mut world = World::new();
        let mut s = Studio::install(&mut world, Scene::new("Studio 1"), PathBuf::new())?;
        let mesh = &s.catalog.items[0].geometry;
        let ray = Vec3::new(0.0, 0.0, -1.0);
        assert!(
            assets::triangle_hit(mesh, Transform::IDENTITY, Vec3::new(0.45, 0.45, 1.0), ray)
                .is_none()
        );
        assert!(
            assets::triangle_hit(mesh, Transform::IDENTITY, Vec3::new(0.02, 0.0, 1.0), ray)
                .is_some()
        );
        s.action(&mut world, Action::Place(0))?;
        let mut input = Input::default();
        input.keys.press(KeyCode::Escape);
        s.input(
            &mut world,
            &input,
            Vec3::ZERO,
            Vec3::new(1440.0, 900.0, 50.0),
            None,
        )?;
        assert!(s.pending.is_none());
        assert!(s.scene.roots.is_empty());
        Ok(())
    }
    #[test]
    fn olives_share_geometry_and_keep_distinct_edits() -> Result<()> {
        let mut w = World::new();
        let mut s = Studio::install(&mut w, Scene::new("Studio 1"), PathBuf::new())?;
        s.add(
            &mut w,
            olive::INDEX,
            Transform {
                scale: olive::SIZE,
                translation: Vec3::Y * (olive::SIZE.y * 0.5),
                ..Transform::IDENTITY
            },
        )?;
        let first = s.editor.selection.unwrap();
        s.action(&mut w, Action::Copy)?;
        let second = s.editor.selection.unwrap();
        assert_ne!(first, second);
        s.sync_lighting(&mut w)?;
        assert!(Arc::ptr_eq(
            &w.get::<MeshInstance>(first).unwrap().geometry,
            &w.get::<MeshInstance>(second).unwrap().geometry
        ));
        assert_eq!(
            w.get::<extrem_gpu::PbrMaterial>(first).unwrap().pattern,
            extrem_gpu::SurfacePattern::Foliage
        );
        s.action(&mut w, Action::Tune(1, -1))?;
        assert_ne!(lighting::surface(&w, first), lighting::surface(&w, second));
        s.action(&mut w, Action::Undo)?;
        assert_eq!(lighting::surface(&w, first), lighting::surface(&w, second));
        Ok(())
    }
    #[test]
    fn edit_roundtrip_and_failed_reload() -> Result<()> {
        let mut w = World::new();
        let scene = model::pavilion(&mut w)?;
        let dir = std::env::temp_dir().join(format!(
            "extrem-studio-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        let mut s = Studio::install(&mut w, scene, dir.clone())?;
        let id = s.editor.selection.unwrap();
        let before = *w.get::<Transform>(id).unwrap();
        s.action(&mut w, Action::Turn(1, 1))?;
        s.action(&mut w, Action::Step(1, 0, 1))?;
        let after = *w.get::<Transform>(id).unwrap();
        assert_ne!(before.rotation, after.rotation);
        assert_ne!(before.scale, after.scale);
        for _ in 0..2 {
            s.action(&mut w, Action::Undo)?
        }
        assert_eq!(w.get::<Transform>(id), Some(&before));
        for _ in 0..2 {
            s.action(&mut w, Action::Redo)?
        }
        s.action(&mut w, Action::Show(id))?;
        s.action(&mut w, Action::Save)?;
        s.action(&mut w, Action::Copy)?;
        s.action(&mut w, Action::Load)?;
        s.action(&mut w, Action::Load)?;
        let id = s.scene.roots[5];
        assert_eq!(w.get::<Transform>(id), Some(&after));
        assert!(!visible(&w, id));
        std::fs::write(dir.join("studio-99999999999999999999.ron"), "invalid")?;
        s.action(&mut w, Action::Load)?;
        assert!(s.action(&mut w, Action::Load).is_err());
        assert_eq!(w.get::<Transform>(id), Some(&after));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn deletion_requires_confirmation_and_clears_history() -> Result<()> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let mut s = Studio::install(&mut world, scene, PathBuf::new())?;
        let id = s.editor.selection.unwrap();
        s.action(&mut world, Action::Delete)?;
        assert!(world.contains(id));
        s.action(&mut world, Action::Turn(1, 1))?;
        s.action(&mut world, Action::Delete)?;
        assert!(world.contains(id));
        s.action(&mut world, Action::Delete)?;
        assert!(!world.contains(id));
        assert_eq!(s.editor.selection, None);
        assert_eq!(s.editor.undo_len(), 0);
        assert_eq!(s.scene.roots.len(), 41);
        s.scene.to_ron(&world)?;
        Ok(())
    }
    #[test]
    fn pick_and_drag_one_transaction() -> Result<()> {
        let mut w = World::new();
        let mut scene = Scene::new("Studio 1");
        let id = scene.spawn_entity(&mut w, "Bois 01", Transform::IDENTITY)?;
        let mut s = Studio::install(&mut w, scene, PathBuf::new())?;
        let size = Vec3::new(1440.0, 900.0, 50.0);
        let p = s.orbit.project(Vec3::ZERO, size).unwrap();
        assert!(s.orbit.pick(p, size, Transform::IDENTITY).is_some());
        assert!(
            s.orbit
                .pick(Vec3::ZERO, size, Transform::IDENTITY)
                .is_none()
        );
        let one = s.orbit.project(Vec3::X, size).unwrap();
        let two = s.orbit.project(Vec3::X * 2.0, size).unwrap();
        let mut input = Input::default();
        input.mouse_buttons.press(MouseButton::Left);
        s.input(&mut w, &input, p, size, Some(Action::Drag(0)))?;
        input.end_frame();
        s.input(&mut w, &input, one, size, None)?;
        input.mouse_buttons.release(MouseButton::Left);
        s.input(&mut w, &input, two, size, None)?;
        assert_eq!(w.get::<Transform>(id).unwrap().translation, Vec3::X * 2.0);
        assert_eq!(s.editor.undo_len(), 1);
        s.action(&mut w, Action::Undo)?;
        assert_eq!(w.get::<Transform>(id), Some(&Transform::IDENTITY));
        Ok(())
    }
}
