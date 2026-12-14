//! Native volume editor. Scene roots are the only authored objects.
mod camera;
mod model;
mod ui;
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
struct Drag {
    id: Entity,
    start: Transform,
    axis: Vec3,
    origin: Vec3,
    dir: Vec3,
    k: f32,
}
struct Studio {
    scene: Scene,
    editor: EditorState,
    orbit: Orbit,
    camera: Entity,
    lines: Vec<Entity>,
    cube: Arc<MeshData>,
    grid: bool,
    snap: bool,
    scroll: usize,
    confirm: Option<Action>,
    status: String,
    dir: PathBuf,
    drag: Option<Drag>,
}
impl Studio {
    fn install(w: &mut World, scene: Scene, dir: PathBuf) -> Result<Self> {
        let cube = MeshData::unit_cube()?;
        for &id in &scene.roots {
            let m = material(&w.get::<Name>(id).unwrap().0);
            model::mesh(w, id, &cube, MATERIALS[m].1)?;
        }
        let mut editor = EditorState::default();
        editor.selection = scene.roots.get(5).or(scene.roots.first()).copied();
        let camera = w.try_spawn(Transform::IDENTITY)?;
        w.insert(camera, Camera::default())?;
        w.try_spawn(DirectionalLight {
            direction_to_light: Vec3::new(-0.45, 0.85, 0.4),
            intensity: 0.86,
            ambient: 0.35,
            ..Default::default()
        })?;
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
            editor,
            camera,
            lines,
            cube,
            dir,
            orbit: Orbit::default(),
            grid: true,
            snap: true,
            scroll: 0,
            confirm: None,
            status: "Pavillon   /   Sélectionnez un volume ou glissez un axe".into(),
            drag: None,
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
        model::mesh(w, id, &self.cube, MATERIALS[m].1)?;
        self.editor.clear_history();
        self.editor.selection = Some(id);
        self.scroll = self.scene.roots.len() - 1;
        self.status = "Volume créé   /   Historique réinitialisé".into();
        Ok(())
    }
    fn set(&mut self, w: &mut World, entity: Entity, transform: Transform) -> Result<()> {
        if !model::valid(transform) {
            return Err("dimensions".into());
        }
        self.editor
            .apply(w, EditorCommand::SetTransform { entity, transform })?;
        Ok(())
    }
    fn action(&mut self, w: &mut World, a: Action) -> Result<()> {
        use Action::*;
        if self.confirm.take() != Some(a) && matches!(a, Load | Delete) {
            self.confirm = Some(a);
            self.status = if a == Load {
                "Recliquez pour remplacer la scène par la dernière sauvegarde"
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
                    self.status = "Rien à annuler".into()
                }
            }
            Redo => {
                if !self.editor.redo(w)? {
                    self.status = "Rien à rétablir".into()
                }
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
                self.status = format!(
                    "Enregistré   /   Scenes/{}",
                    model::save(&self.dir, &self.scene, w)?
                );
            }
            Load => {
                let (mut staged, scene) = model::latest(&self.dir)?;
                let mut next = Self::install(&mut staged, scene, self.dir.clone())?;
                next.status = "Dernière version chargée".into();
                *w = staged;
                *self = next;
            }
            Select(id) => self.editor.selection = Some(id),
            Show(entity) => {
                let show = !visible(w, entity);
                self.editor.apply(
                    w,
                    EditorCommand::SetVisible {
                        entity,
                        visible: show,
                    },
                )?;
            }
            Add(m) => self.add(w, m, Transform::from_translation(self.orbit.center))?,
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
                        self.status = "Volume supprimé   /   Historique réinitialisé".into()
                    }
                    Copy => {
                        let m = material(&w.get::<Name>(id).unwrap().0);
                        t.translation += Vec3::X * 0.5;
                        self.add(w, m, t)?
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
            let shift = (p - d.origin).dot(d.dir) / d.dir.length_squared();
            let divisor = 1.0 + d.k * shift;
            let mut length = if divisor > 0.0 { shift / divisor } else { 0.0 };
            if self.snap {
                length = (length * 4.0).round() * 0.25
            }
            t.translation += d.axis * length;
            if cancel || !model::valid(t) || self.orbit.project(t.translation, size).is_none() {
                t = d.start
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
        if buttons.just_pressed(left) {
            match hit {
                Some(Action::Drag(i)) => {
                    self.confirm = None;
                    let id = self.editor.selection.unwrap();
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
                        });
                    }
                }
                Some(a) => self.action(w, a)?,
                None => {
                    self.confirm = None;
                    self.editor.selection = self
                        .scene
                        .roots
                        .iter()
                        .copied()
                        .filter(|&id| visible(w, id))
                        .filter_map(|id| {
                            self.orbit
                                .pick(p, size, *w.get::<Transform>(id)?)
                                .map(|z| (id, z))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|pair| pair.0);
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
        } else if p.x < 238.0 && input.mouse.wheel != 0.0 {
            self.scroll = self
                .scroll
                .saturating_add_signed(if input.mouse.wheel > 0.0 { -2 } else { 2 })
        }
        Ok(())
    }
}

struct App {
    engine: Engine<WgpuMeshRenderer>,
    studio: Studio,
    ui: ui::Ui,
    extent: (u32, u32),
    cursor: (f32, f32),
    last_frame: std::time::Instant,
}
impl App {
    fn new(mut gpu: MeshRenderer) -> Result<Self> {
        gpu.set_background([0.11, 0.15, 0.21])?;
        let mut engine =
            Engine::with_mesh_renderer(WgpuMeshRenderer::new(gpu), EngineConfig::default());
        let w = engine.world_mut();
        let scene = model::pavilion(w)?;
        let dir = std::env::current_exe()?
            .parent()
            .ok_or("dossier")?
            .join("Scenes");
        let studio = Studio::install(w, scene, dir)?;
        Ok(Self {
            engine,
            studio,
            ui: ui::Ui::new(),
            extent: (0, 0),
            cursor: (0.0, 0.0),
            last_frame: std::time::Instant::now(),
        })
    }
    fn frame(&mut self, width: u32, height: u32, input: &Input) -> Result<()> {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        let moving = self.studio.orbit.fly
            && self.studio.drag.is_none()
            && !input.mouse_buttons.just_pressed(MouseButton::Left)
            && Orbit::movement(input) != Vec3::ZERO;
        if moving {
            self.studio.orbit.travel(input, dt)
        }
        // The GPU retains the last UI batch. Only rebuild it for input or layout changes.
        if moving
            || self.extent != (width, height)
            || self.cursor != input.mouse.position
            || self.studio.drag.is_some()
            || input.mouse.wheel != 0.0
            || input.mouse_buttons.just_pressed(MouseButton::Left)
            || input.mouse.delta != (0.0, 0.0)
        {
            self.cursor = input.mouse.position;
            self.update_view(width, height, input)?;
        }
        self.engine.tick(0.0)?;
        self.engine
            .renderer()
            .last_mesh_result()
            .ok_or("missing frame")?
            .clone()?;
        Ok(())
    }
    fn update_view(&mut self, width: u32, height: u32, input: &Input) -> Result<()> {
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
            self.ui.paint(&self.studio, world, size, p);
        }
        let hit = self.ui.hit(p);
        let mut logical = input.clone();
        logical.mouse.delta = (input.mouse.delta.0 / scale, input.mouse.delta.1 / scale);
        if let Err(err) = self.studio.input(world, &logical, p, size, hit) {
            eprintln!("Studio: {err}");
            self.studio.status =
                "Action impossible   /   Vérifiez les limites ou le dossier Scenes".into();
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
        self.ui.paint(&self.studio, world, size, p);
        let gpu = self.engine.renderer_mut().gpu_mut();
        gpu.resize(width, height)?;
        gpu.set_overlay(&self.ui.rects)?;
        Ok(())
    }
}
const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;
fn capture(path: String) -> Result<()> {
    let mut app = App::new(MeshRenderer::headless(WIDTH, HEIGHT)?)?;
    let mut input = Input::default();
    app.frame(WIDTH, HEIGHT, &input)?;
    let pixels = app.engine.renderer().gpu().read_rgba()?;
    let viewport = |v: &[u8]| {
        v.chunks_exact(WIDTH as usize * 4)
            .skip(120)
            .take(720)
            .map(|row| &row[240 * 4..1200 * 4])
            .collect::<Vec<_>>()
            .concat()
    };
    let before = viewport(&pixels);
    assert!(before.chunks_exact(4).any(|p| p[1] > 130 && p[2] > 130));
    assert_eq!(&pixels[..3], &[20, 24, 32]);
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
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in pixels.chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3])
    }
    std::fs::write(path, ppm)?;
    println!(
        "Studio: {} objects, overlay, viewport edit and exact undo verified",
        app.studio.scene.roots.len()
    );
    Ok(())
}
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--headless") {
        return capture(args.next().ok_or("missing path")?);
    }
    let mut app = None;
    WindowHost::try_run_with_input(
        WindowConfig {
            title: "Extrem Studio 2   /   Éditeur 3D".into(),
            width: WIDTH,
            height: HEIGHT,
        },
        move |window, input| {
            let s = window.inner_size();
            if s.width == 0 || s.height == 0 {
                return Ok(());
            }
            if app.is_none() {
                app = Some(App::new(MeshRenderer::for_surface(
                    Arc::clone(window),
                    s.width,
                    s.height,
                )?)?)
            }
            app.as_mut().unwrap().frame(s.width, s.height, input)
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(s.scene.roots.len(), 34);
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
