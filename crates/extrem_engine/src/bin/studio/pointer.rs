//! Mouse tools share scene picking, placement and the editor's undo history.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Asset(usize),
    Primitive(usize),
    Physical(BodyRole),
    Light(lighting::LampKind),
    Move,
    Paint(Finish),
    Terrain(terrain::Brush),
    Voxel(voxel_volume::Brush),
}

pub(super) fn plane_at(orbit: &Orbit, p: Vec3, size: Vec3, height: f32) -> Option<Vec3> {
    let (eye, ray) = orbit.ray(p, size);
    let point = eye + ray * ((height - eye.y) / ray.y);
    orbit.project(point, size)?;
    point
        .is_finite()
        .then_some(Vec3::new(point.x, height, point.z))
}

impl Studio {
    pub(super) fn snap_offset(&self, x: f32) -> f32 {
        if self.snap {
            (x * 4.0).round() * 0.25
        } else {
            x
        }
    }

    pub(super) fn pointer_pick(&self, w: &World, p: Vec3, size: Vec3) -> Option<(Entity, f32)> {
        let (eye, ray) = self.orbit.ray(p, size);
        self.scene
            .roots
            .iter()
            .copied()
            .filter(|&id| visible(w, id))
            .filter_map(|id| {
                let t = *w.get::<Transform>(id)?;
                let near = self.orbit.pick(p, size, t)?;
                let mesh = &w.get::<MeshInstance>(id)?.geometry;
                let depth = if Arc::ptr_eq(mesh, &self.cube) {
                    near
                } else {
                    assets::triangle_hit(mesh, t, eye, ray)?
                };
                Some((id, depth))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    pub(super) fn placement(&self, world: &World, p: Vec3, size: Vec3) -> Option<Transform> {
        let scale = match self.pending? {
            Mode::Asset(i) => self.catalog.items.get(i)?.dimensions,
            Mode::Light(_) => Vec3::ONE * 0.30,
            Mode::Physical(BodyRole::Vehicle) => Vec3::new(1.8, 1.5, 4.),
            Mode::Physical(BodyRole::Ragdoll) => Vec3::new(0.55, 1.8, 0.4),
            Mode::Physical(BodyRole::Crate) => Vec3::ONE * 0.8,
            Mode::Primitive(m) if m == olive::INDEX => olive::SIZE,
            Mode::Primitive(m) if m < MATERIALS.len() => Vec3::new(1.0, 1.0, 1.0),
            _ => return None,
        };
        let mut point = if let Some((_, depth)) = self.pointer_pick(world, p, size) {
            let (origin, ray) = self.orbit.ray(p, size);
            origin + ray * depth
        } else {
            self.orbit.ground(p, size)?
        };
        point.x = self.snap_offset(point.x);
        point.z = self.snap_offset(point.z);
        point.y += scale.y * 0.5;
        let t = Transform {
            translation: point,
            scale,
            ..Transform::IDENTITY
        };
        model::valid(t).then_some(t)
    }

    pub(super) fn pointer_click(
        &mut self,
        w: &mut World,
        mode: Mode,
        p: Vec3,
        size: Vec3,
        left_held: bool,
    ) -> Result<()> {
        self.confirm = None;
        match mode {
            Mode::Asset(i) | Mode::Primitive(i) => {
                let t = self.placement(w, p, size).ok_or("surface hors champ")?;
                if matches!(mode, Mode::Asset(_)) {
                    self.place(w, i, t)?;
                } else {
                    self.add(w, i, t)?;
                }
                self.pending = None;
            }
            Mode::Light(kind) => {
                let mut t = self.placement(w, p, size).ok_or("surface hors champ")?;
                t.translation.y += 1.35;
                if kind != lighting::LampKind::Point {
                    t.rotation = Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
                }
                self.add_lamp(w, kind, t)?;
                self.pending = None;
            }
            Mode::Physical(role) => {
                let t = self.placement(w, p, size).ok_or("surface hors champ")?;
                let label = match role {
                    BodyRole::Vehicle => "Véhicule",
                    BodyRole::Crate => "Caisse",
                    _ => "Mannequin",
                };
                if self.scene.roots.len() >= MAX {
                    return Err("limite".into());
                }
                let name = (1..=MAX)
                    .map(|i| format!("{label} {i:02}"))
                    .find(|name| {
                        !self
                            .scene
                            .roots
                            .iter()
                            .any(|&id| w.get::<Name>(id).is_some_and(|n| n.0 == *name))
                    })
                    .ok_or("nom")?;
                let id = self.scene.spawn_entity(w, name, t)?;
                model::mesh(w, id, &self.cube, 0xd98036)?;
                w.insert(id, role)?;
                if role == BodyRole::Crate {
                    let wood = lighting::preset(model::material("Bois"));
                    w.insert(id, Appearance::Surface(wood))?;
                }
                self.clear_history(w);
                self.editor.selection = Some(id);
                self.scroll = self.scene.roots.len() - 1;
                self.pending = None;
                self.status = "Objet placé / F5 pour le tester".into();
            }
            Mode::Voxel(brush) => voxel_volume::click(self, w, brush, p, size)?,
            Mode::Terrain(brush) => {
                let Some((id, _)) = self.pointer_pick(w, p, size) else {
                    return Ok(());
                };
                let name = &w.get::<Name>(id).ok_or("Objet absent")?.0;
                let role = *w.get::<BodyRole>(id).ok_or("Rôle absent")?;
                let old = *w.get::<Transform>(id).ok_or("Transformation absente")?;
                let Some(pose) = brush.sculpt(name, role, old) else {
                    self.status = "Cliquez une tuile d’un terrain généré".into();
                    return Ok(());
                };
                if old != pose {
                    self.set(w, id, pose)?;
                    self.editor.selection = Some(id);
                }
            }
            Mode::Move | Mode::Paint(_) => {
                let Some((id, depth)) = self.pointer_pick(w, p, size) else {
                    return Ok(());
                };
                self.editor.selection = Some(id);
                match mode {
                    Mode::Move if left_held => {
                        if voxel_volume::marked(w, id) {
                            return Err("Éditez ce cube via les outils voxel".into());
                        }
                        let start = *w.get::<Transform>(id).ok_or("Objet absent")?;
                        let (origin, ray) = self.orbit.ray(p, size);
                        self.drag = Some(Drag {
                            id,
                            start,
                            axis: Vec3::ZERO,
                            origin: p,
                            dir: Vec3::ZERO,
                            k: 0.0,
                            plane: Some(origin + ray * depth),
                        });
                    }
                    Mode::Paint(finish) => {
                        let value = Appearance::Surface(finish);
                        if w.get::<Appearance>(id) != Some(&value) {
                            self.apply_edit(w, EditorCommand::SetAppearance { entity: id, value })?;
                            self.status =
                                "Aspect appliqué   /   Annuler restaure le précédent".into();
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SIZE: Vec3 = Vec3::new(1440., 900., 50.);

    fn click(studio: &mut Studio, w: &mut World, p: Vec3, hit: Option<Action>) -> Result<()> {
        let mut input = Input::default();
        input.mouse_buttons.press(MouseButton::Left);
        studio.input(w, &input, p, SIZE, hit)
    }

    #[test]
    fn terrain_brush_mouse_undo_reload_and_play_agree() -> Result<()> {
        let path = PathBuf::new();
        let mut world = World::new();
        let mut scene = Scene::new("Studio 1");
        scene.spawn_entity(
            &mut world,
            "Terre Tuile 05-05",
            Transform {
                translation: Vec3::new(0., -0.5, 0.),
                scale: Vec3::new(4., 1., 4.),
                ..Transform::IDENTITY
            },
        )?;
        let mut studio = Studio::install(&mut world, scene, path.clone())?;
        let id = studio.scene.roots[0];
        let before = *world.get::<Transform>(id).unwrap();
        let screen = studio.orbit.project(Vec3::ZERO, SIZE).ok_or("projection")?;
        click(
            &mut studio,
            &mut world,
            screen,
            Some(Action::TerrainBrush(terrain::Brush::Raise)),
        )?;
        click(&mut studio, &mut world, screen, None)?;
        let raised = *world.get::<Transform>(id).unwrap();
        assert_eq!(raised.scale.y, 1.25);
        assert_eq!(raised.translation.y - raised.scale.y * 0.5, -1.);
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(world.get::<Transform>(id), Some(&before));
        studio.action(&mut world, Action::Redo)?;
        assert_eq!(world.get::<Transform>(id), Some(&raised));
        let saved = lighting::encode(&studio, &world)?;
        let mut reopened = World::new();
        let scene = lighting::decode(&mut reopened, &saved, Default::default(), &path)?;
        let studio = Studio::install(&mut reopened, scene, path)?;
        studio.sync_lighting(&mut reopened)?;
        let (_, runtime) = play::Session::start(&studio, &reopened)?;
        assert_eq!(lighting::encode(&studio, &reopened)?, saved);
        assert!(
            runtime
                .iter::<extrem_engine::BoxCollider>()
                .any(|(entity, collider)| {
                    runtime.get::<Transform>(entity) == Some(&raised)
                        && collider.half_extents.y == 0.625
                })
        );
        assert!(
            terrain::Brush::Lower
                .sculpt("Cube", BodyRole::Fixed, raised)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn palette_arms_placement_and_uses_picked_platform_elevation() -> Result<()> {
        let mut w = World::new();
        let mut scene = Scene::new("Studio 1");
        scene.spawn_entity(
            &mut w,
            "Bois 01",
            Transform {
                translation: Vec3::new(0., 1.5, 0.),
                scale: Vec3::new(8., 1., 8.),
                ..Transform::IDENTITY
            },
        )?;
        let mut studio = Studio::install(&mut w, scene, PathBuf::new())?;
        let p = studio
            .orbit
            .project(Vec3::new(0.33, 2., -0.61), SIZE)
            .ok_or("projection")?;
        click(&mut studio, &mut w, p, Some(Action::Add(0)))?;
        assert_eq!(studio.scene.roots.len(), 1);
        click(&mut studio, &mut w, p, Some(Action::Idle))?;
        assert_eq!(studio.scene.roots.len(), 1);
        click(&mut studio, &mut w, p, None)?;
        assert_eq!(studio.scene.roots.len(), 2);
        let id = studio.editor.selection.ok_or("sélection")?;
        let t = w.get::<Transform>(id).ok_or("transformation")?;
        assert_eq!((t.translation.x, t.translation.z), (0.25, -0.5));
        assert!((t.translation.y - 2.5).abs() < 1e-4);
        assert!(studio.pending.is_none());
        Ok(())
    }

    #[test]
    fn direct_drag_is_snapped_and_commits_one_undo_without_moving_camera() -> Result<()> {
        let mut w = World::new();
        let mut scene = Scene::new("Studio 1");
        let start = Transform::from_translation(Vec3::Y);
        let id = scene.spawn_entity(&mut w, "Bois 01", start)?;
        let mut studio = Studio::install(&mut w, scene, PathBuf::new())?;
        studio.action(&mut w, Action::MovePointer)?;
        let from = studio
            .orbit
            .project(Vec3::new(0., 1.5, 0.), SIZE)
            .ok_or("projection")?;
        let to = studio
            .orbit
            .project(Vec3::new(1.38, 1.5, -0.36), SIZE)
            .ok_or("projection")?;
        let camera = studio.orbit.transform();
        let mut input = Input::default();
        input.mouse_buttons.press(MouseButton::Left);
        studio.input(&mut w, &input, from, SIZE, None)?;
        input.end_frame();
        studio.input(&mut w, &input, to, SIZE, None)?;
        assert_eq!(studio.editor.undo_len(), 0);
        input.mouse_buttons.release(MouseButton::Left);
        studio.input(&mut w, &input, to, SIZE, None)?;
        assert_eq!(studio.editor.undo_len(), 1);
        assert_eq!(studio.orbit.transform(), camera);
        assert_eq!(
            w.get::<Transform>(id).unwrap().translation,
            Vec3::new(1.5, 1., -0.25)
        );
        studio.action(&mut w, Action::Undo)?;
        assert_eq!(w.get::<Transform>(id), Some(&start));
        Ok(())
    }

    #[test]
    fn drag_escape_or_releasing_on_a_panel_restores_the_original_position() -> Result<()> {
        for esc in [true, false] {
            let mut w = World::new();
            let mut scene = Scene::new("Studio 1");
            let id = scene.spawn_entity(&mut w, "Bois 01", Transform::IDENTITY)?;
            let mut studio = Studio::install(&mut w, scene, PathBuf::new())?;
            studio.action(&mut w, Action::MovePointer)?;
            let from = studio
                .orbit
                .project(Vec3::Y * 0.5, SIZE)
                .ok_or("projection")?;
            let to = studio
                .orbit
                .project(Vec3::new(1.0, 0.5, 0.0), SIZE)
                .ok_or("projection")?;
            let mut input = Input::default();
            input.mouse_buttons.press(MouseButton::Left);
            studio.input(&mut w, &input, from, SIZE, None)?;
            input.end_frame();
            studio.input(&mut w, &input, to, SIZE, None)?;
            assert_ne!(w.get::<Transform>(id), Some(&Transform::IDENTITY));
            if esc {
                input.keys.press(KeyCode::Escape);
                studio.input(&mut w, &input, to, SIZE, None)?;
            } else {
                input.mouse_buttons.release(MouseButton::Left);
                studio.input(&mut w, &input, to, SIZE, Some(Action::Idle))?;
            }
            assert_eq!(w.get::<Transform>(id), Some(&Transform::IDENTITY));
            assert_eq!(studio.editor.undo_len(), 0);
        }
        Ok(())
    }

    #[test]
    fn painting_copies_finish_without_geometry_change_and_survives_save_reload() -> Result<()> {
        let mut w = World::new();
        let mut scene = Scene::new("Studio 1");
        let source = scene.spawn_entity(
            &mut w,
            "Bois 01",
            Transform::from_translation(Vec3::X * -3.),
        )?;
        let target = scene.spawn_entity(&mut w, "Béton 01", Transform::IDENTITY)?;
        let mut studio = Studio::install(&mut w, scene, PathBuf::new())?;
        let before = lighting::surface(&w, target);
        let finish = lighting::surface(&w, source);
        let target_geometry = Arc::clone(&w.get::<MeshInstance>(target).unwrap().geometry);
        let p = studio.orbit.project(Vec3::ZERO, SIZE).ok_or("projection")?;
        assert_ne!(before, finish);
        studio.action(&mut w, Action::Select(source))?;
        studio.action(&mut w, Action::PaintPointer)?;
        click(&mut studio, &mut w, p, Some(Action::Idle))?;
        assert_eq!(lighting::surface(&w, target), before);
        click(&mut studio, &mut w, p, None)?;
        assert_eq!(lighting::surface(&w, target), finish);
        click(&mut studio, &mut w, p, None)?;
        assert_eq!(studio.editor.undo_len(), 1);
        assert!(Arc::ptr_eq(
            &target_geometry,
            &w.get::<MeshInstance>(target).unwrap().geometry
        ));
        studio.action(&mut w, Action::Undo)?;
        assert_eq!(lighting::surface(&w, target), before);
        studio.action(&mut w, Action::Redo)?;
        let ron = lighting::encode(&studio, &w)?;
        let (reopened, scene) = model::decode_revision(&studio.dir, &ron)?;
        assert_eq!(lighting::surface(&reopened, scene.roots[1]), finish);
        Ok(())
    }
}
