use super::*;
use crate::workbench::{Command as C, Field, Item, Menu, Panel};

const TABS: [(Menu, &str, f32, f32); 9] = [
    (Menu::File, "Fichier", 47., 89.),
    (Menu::Edit, "Édition", 141., 87.),
    (Menu::View, "Affichage", 233., 113.),
    (Menu::Play, "Simulation", 351., 126.),
    (Menu::Help, "Aide", 482., 68.),
    (Menu::World, "Monde", 555., 88.),
    (Menu::Characters, "Personnages", 648., 132.),
    (Menu::Capture, "Capture", 785., 108.),
    (Menu::Ai, "IA / MCP", 900., 108.),
];

impl Ui {
    pub(crate) fn ai_draft(&mut self, draft: &crate::projects::AiDraft, status: &str, size: Vec3) {
        let scrim = [0., 0., size.x, size.y];
        self.rect(scrim, 0x080d16);
        self.rects.last_mut().unwrap().rgba[3] = 220;
        self.hits.push((scrim, Action::Idle));
        let x = (size.x - 560.) * 0.5;
        let y = (size.y - 288.) * 0.5;
        self.rect([x, y, 560., 288.], PANEL);
        self.rect([x, y, 560., 3.], BLUE);
        self.text(x + 24., y + 22., "Aperçu du plan IA", INK);
        self.text(x + 24., y + 67., &format!("Projet : {}", draft.name), INK);
        self.text(
            x + 24.,
            y + 102.,
            &format!("Modèle : {} / {}", draft.template, draft.scenario),
            DIM,
        );
        self.text(
            x + 24.,
            y + 137.,
            &format!("Éléments générés : {}", draft.entities),
            DIM,
        );
        let short = status.chars().take(55).collect::<String>();
        self.text(x + 24., y + 180., &short, INK);
        self.button(
            [x + 24., y + 225., 136., 36.],
            "Annuler",
            Action::AiDiscard,
            false,
        );
        self.button(
            [x + 340., y + 225., 196., 36.],
            "Créer le projet",
            Action::AiPublish,
            true,
        );
    }

    pub(crate) fn ai_edit(
        &mut self,
        edit: &crate::scene_edit_plan::Draft,
        status: &str,
        size: Vec3,
    ) {
        let scrim = [0., 0., size.x, size.y];
        self.rect(scrim, 0x080d16);
        self.rects.last_mut().unwrap().rgba[3] = 220;
        self.hits.push((scrim, Action::Idle));
        let x = (size.x - 560.) * 0.5;
        let y = (size.y - 288.) * 0.5;
        self.rect([x, y, 560., 288.], PANEL);
        self.rect([x, y, 560., 3.], BLUE);
        self.text(x + 24., y + 22., "Aperçu du déplacement IA", INK);
        let object = edit.object.chars().take(42).collect::<String>();
        self.text(x + 24., y + 67., &format!("Objet : {object}"), INK);
        self.text(x + 24., y + 102., &edit.details(), DIM);
        let short = status.chars().take(55).collect::<String>();
        self.text(x + 24., y + 180., &short, INK);
        self.button(
            [x + 24., y + 225., 136., 36.],
            "Annuler",
            Action::AiDiscard,
            false,
        );
        self.button(
            [x + 340., y + 225., 196., 36.],
            "Appliquer",
            Action::AiEditApply,
            true,
        );
    }

    pub(crate) fn workbench(&mut self, studio: &Studio, size: Vec3, panel: Panel) {
        use Action::Workbench as Work;
        if matches!(
            panel,
            Panel::Preferences(_) | Panel::Help | Panel::CharacterHelp
        ) {
            let scrim = [0., 0., size.x, size.y];
            self.rect(scrim, 0x080d16);
            self.rects.last_mut().unwrap().rgba[3] = 220;
            self.hits.push((scrim, Work(C::Close)));
            let x = (size.x - 560.) * 0.5;
            let y = (size.y - 340.) * 0.5;
            self.rect([x, y, 560., 340.], PANEL);
            self.rect([x, y, 560., 3.], BLUE);
            self.hits.push(([x, y, 560., 340.], Work(C::Hold)));
            match panel {
                Panel::Preferences(p) => {
                    self.text(x + 24., y + 23., "Préférences de l'éditeur", INK);
                    self.text(
                        x + 24.,
                        y + 59.,
                        "Appliquées au démarrage et à la scène actuelle.",
                        DIM,
                    );
                    for (i, (field, label, enabled)) in [
                        (Field::Grid, "Afficher la grille", p.grid),
                        (Field::Snap, "Déplacement par pas de 0,25", p.snap),
                        (Field::Shelf, "Afficher les ressources", p.shelf),
                        (Field::Scene, "Afficher la hiérarchie", !p.hide_scene),
                        (Field::Inspector, "Afficher l’inspecteur", !p.hide_inspector),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let top = y + 91. + i as f32 * 31.;
                        self.text(x + 26., top + 8., label, INK);
                        self.button(
                            [x + 431., top, 102., 28.],
                            if enabled { "Oui" } else { "Non" },
                            Work(C::Toggle(field)),
                            enabled,
                        );
                    }
                    self.text(x + 26., y + 253., "Qualité des ombres du soleil", INK);
                    self.button(
                        [x + 387., y + 243., 146., 27.],
                        p.shadow_quality.label(),
                        Work(C::Toggle(Field::Shadows)),
                        false,
                    );
                    if studio.status.starts_with("Préférences indisponibles") {
                        let warning: String = studio.status.chars().take(56).collect();
                        self.text(x + 24., y + 78., &warning, 0xffbc8b);
                    }
                    self.button(
                        [x + 24., y + 274., 138., 37.],
                        "Réinitialiser",
                        Work(C::Reset),
                        false,
                    );
                    self.button(
                        [x + 301., y + 274., 106., 37.],
                        "Annuler",
                        Work(C::Close),
                        false,
                    );
                    self.button(
                        [x + 414., y + 274., 119., 37.],
                        "Appliquer",
                        Work(C::Apply),
                        true,
                    );
                }
                Panel::CharacterHelp => {
                    self.text(x + 24., y + 23., "Personnage 3D depuis des images", INK);
                    for (i, hint) in [
                        "Ouvrez un projet et placez les PNG dans son dossier Assets.",
                        "Personnage-face.png : corps entier sur fond uni (requis).",
                        "Personnage-profil.png : silhouette tournée à droite.",
                        "Personnage-dos.png : même posture, vue de dos.",
                        "Profil et dos sont facultatifs. Maximum 768 × 768.",
                        "GLB et squelette exportés dans Assets/Personnages.",
                        "L’export ne crée pas encore un PNJ animé dans la scène.",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.text(x + 26., y + 57. + i as f32 * 27., hint, DIM);
                    }
                    self.button(
                        [x + 24., y + 274., 112., 37.],
                        "Fermer",
                        Work(C::Close),
                        false,
                    );
                    if studio.project.is_some() {
                        self.button(
                            [x + 357., y + 274., 176., 37.],
                            "Lancer l’export",
                            Work(C::Invoke(Item::CharacterExport)),
                            true,
                        );
                    } else {
                        self.text(x + 200., y + 285., "Ouvrez d’abord un projet nommé.", DIM);
                    }
                }
                Panel::Help => {
                    self.text(x + 24., y + 23., "Repères d'Extrem Studio", INK);
                    for (i, hint) in [
                        "Fichier : créer, ouvrir et enregistrer un projet",
                        "Édition : annuler, rétablir et régler l'éditeur",
                        "Clic droit : tourner la vue",
                        "Clic milieu : déplacer la vue",
                        "Molette : zoomer",
                        "F5 : jouer   /   Échap : revenir à l'éditeur",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.text(x + 26., y + 66. + i as f32 * 29., hint, DIM);
                    }
                    self.button(
                        [x + 414., y + 274., 119., 37.],
                        "Fermer",
                        Work(C::Close),
                        false,
                    );
                }
                _ => {}
            }
            return;
        }

        if let Panel::Menu(_) = panel {
            self.hits.push(([0., 0., size.x, size.y], Work(C::Close)));
        }
        self.rect([0., 0., size.x, 23.], PANEL);
        self.rect([0., 22., size.x, 1.], 0x384657);
        for (menu, title, x, width) in TABS {
            self.button(
                [x, 1., width, 21.],
                title,
                Work(C::Menu(menu)),
                panel == Panel::Menu(menu),
            );
        }
        let Panel::Menu(menu) = panel else { return };
        const MENU_WIDTH: f32 = 340.;
        let x = TABS
            .iter()
            .find(|t| t.0 == menu)
            .unwrap()
            .2
            .min((size.x - MENU_WIDTH).max(0.));
        let entries: &[(&str, C, bool)] = match menu {
            Menu::File => &[
                ("Projets…", C::Invoke(Item::Projects), true),
                ("Atelier matériaux", C::Invoke(Item::Materials), true),
                ("Enregistrer   Ctrl+S", C::Invoke(Item::Save), true),
                ("Recharger la version", C::Invoke(Item::Reload), true),
            ],
            Menu::Edit => &[
                (
                    "Annuler",
                    C::Invoke(Item::Undo),
                    studio.editor.undo_len() > 0,
                ),
                (
                    "Rétablir",
                    C::Invoke(Item::Redo),
                    studio.editor.redo_len() > 0,
                ),
                ("Préférences…", C::Preferences, true),
                (
                    "Dupliquer   Ctrl+D",
                    C::Invoke(Item::Copy),
                    studio.editor.selection.is_some(),
                ),
            ],
            Menu::View => &[
                (
                    if studio.grid {
                        "Masquer la grille"
                    } else {
                        "Afficher la grille"
                    },
                    C::Invoke(Item::Grid),
                    true,
                ),
                (
                    if studio.snap {
                        "Désactiver le pas"
                    } else {
                        "Activer le pas"
                    },
                    C::Invoke(Item::Snap),
                    true,
                ),
                (
                    if studio.shelf {
                        "Masquer les ressources"
                    } else {
                        "Afficher les ressources"
                    },
                    C::Invoke(Item::Shelf),
                    true,
                ),
                ("Vue initiale", C::Invoke(Item::Home), true),
                (
                    "Cadrer la sélection",
                    C::Invoke(Item::Frame),
                    studio.editor.selection.is_some(),
                ),
                ("Perspective / orthographique", C::Invoke(Item::View), true),
                ("Orbite / vol libre", C::Invoke(Item::Flight), true),
                (
                    if studio.hide_scene {
                        "Afficher la hiérarchie"
                    } else {
                        "Masquer la hiérarchie"
                    },
                    C::Invoke(Item::Scene),
                    true,
                ),
                (
                    if studio.hide_inspector {
                        "Afficher l’inspecteur"
                    } else {
                        "Masquer l’inspecteur"
                    },
                    C::Invoke(Item::Inspector),
                    true,
                ),
                ("Vue dégagée", C::Invoke(Item::Focus), true),
                ("Disposition standard", C::Invoke(Item::Standard), true),
            ],
            Menu::Capture => &[
                (
                    "Enregistrer la vue en PNG",
                    C::Invoke(Item::CaptureViewport),
                    true,
                ),
                (
                    "Filmer 5 s / arrêter (AVI)",
                    C::Invoke(Item::CaptureClip),
                    true,
                ),
            ],
            Menu::Play => &[("Jouer   F5", C::Invoke(Item::Play), true)],
            Menu::World => &[
                ("Projets et générateurs…", C::Invoke(Item::Projects), true),
                ("Actualiser les modèles 3D", C::Invoke(Item::Assets), true),
                ("Peindre les surfaces", C::Invoke(Item::Paint), true),
                ("Inspecteur du soleil", C::Invoke(Item::Lighting), true),
                (
                    "Ajouter une lumière ponctuelle",
                    C::Invoke(Item::PlacePoint),
                    true,
                ),
                ("Ajouter un spot", C::Invoke(Item::PlaceSpot), true),
                (
                    "Ajouter un panneau lumineux",
                    C::Invoke(Item::PlaceRectangle),
                    true,
                ),
                ("Ajouter un véhicule", C::Invoke(Item::Vehicle), true),
                (
                    "Terrain : monter une tuile",
                    C::Invoke(Item::RaiseTerrain),
                    true,
                ),
                (
                    "Terrain : creuser une tuile",
                    C::Invoke(Item::LowerTerrain),
                    true,
                ),
                (
                    "Exporter le relief PGM",
                    C::Invoke(Item::ExportHeightmap),
                    true,
                ),
                (
                    "Importer le relief PGM",
                    C::Invoke(Item::ImportHeightmap),
                    true,
                ),
                (
                    "Voxel : créer un bloc 3 × 3 × 3",
                    C::Invoke(Item::SeedVoxel),
                    true,
                ),
                (
                    "Voxel : ajouter à une face",
                    C::Invoke(Item::AddVoxel),
                    true,
                ),
                ("Voxel : creuser un cube", C::Invoke(Item::CarveVoxel), true),
                ("Ajouter une caisse physique", C::Invoke(Item::Crate), true),
            ],
            Menu::Characters => &[
                (
                    "Exporter un personnage depuis des PNG",
                    C::CharacterHelp,
                    true,
                ),
                (
                    "Transformer la sélection en PNJ",
                    C::Invoke(Item::CharacterRole),
                    studio.editor.selection.is_some(),
                ),
                (
                    "Définir la sélection comme objectif PNJ",
                    C::Invoke(Item::CharacterGoal),
                    studio.editor.selection.is_some(),
                ),
                (
                    "Définir le retour de patrouille",
                    C::Invoke(Item::CharacterPatrol),
                    studio.editor.selection.is_some(),
                ),
                (
                    "Lier le dernier export au PNJ sélectionné",
                    C::Invoke(Item::CharacterLink),
                    studio.editor.selection.is_some() && studio.project.is_some(),
                ),
                (
                    "Délier le personnage sélectionné",
                    C::Invoke(Item::CharacterUnlink),
                    studio.editor.selection.is_some() && studio.project.is_some(),
                ),
                (
                    "Prévisualiser le dernier squelette",
                    C::Invoke(Item::RigPreview),
                    true,
                ),
                (
                    "Ajouter un mannequin articulé",
                    C::Invoke(Item::Ragdoll),
                    true,
                ),
            ],
            Menu::Help => &[("Prise en main", C::Help, true)],
            Menu::Ai => &[
                (
                    "Proposer via modèle local",
                    C::Invoke(Item::LocalModelPreview),
                    true,
                ),
                (
                    "Prévisualiser Plan-IA.json",
                    C::Invoke(Item::AiPreview),
                    true,
                ),
                (
                    "Prévisualiser un déplacement",
                    C::Invoke(Item::AiEditPreview),
                    studio.project.is_some(),
                ),
            ],
        };
        let height = entries.len() as f32 * 33. + 12.;
        self.rect([x, 23., MENU_WIDTH, height], BG);
        self.rect([x, 23., MENU_WIDTH, 2.], BLUE);
        self.hits
            .push(([x, 23., MENU_WIDTH, height], Work(C::Hold)));
        for (i, &(label, command, enabled)) in entries.iter().enumerate() {
            let r = [x + 6., 29. + i as f32 * 33., MENU_WIDTH - 12., 30.];
            if enabled {
                self.button(r, label, Work(command), false);
            } else {
                self.text(r[0] + 9., r[1] + 6., label, DIM);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::Preferences;

    #[test]
    fn capture_menu_routes_the_png_action() -> Result<()> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let studio = Studio::install(&mut world, scene, PathBuf::new())?;
        let mut ui = Ui::new();
        let mut router = crate::workbench::Workbench::default();
        let size = Vec3::new(1180., 730., 1.);
        ui.workbench(&studio, size, Panel::Closed);
        let tab = ui.hit(Vec3::new(800., 10., 0.));
        assert_eq!(tab, Some(Action::Workbench(C::Menu(Menu::Capture))));
        router.route(tab, false, studio.view_preferences());
        ui.workbench(&studio, size, router.panel);
        let click = ui.hit(Vec3::new(810., 42., 0.));
        assert_eq!(
            router.route(click, false, studio.view_preferences()).action,
            Some(Action::CaptureViewport),
        );
        Ok(())
    }

    #[test]
    fn character_menu_opens_help_and_world_commands_route() -> Result<()> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let studio = Studio::install(&mut world, scene, PathBuf::new())?;
        let mut ui = Ui::new();
        let mut router = crate::workbench::Workbench::default();
        let size = Vec3::new(1180., 730., 1.);
        ui.workbench(&studio, size, Panel::Closed);
        let tab = ui.hit(Vec3::new(660., 10., 0.));
        assert_eq!(tab, Some(Action::Workbench(C::Menu(Menu::Characters))));
        assert!(router.route(tab, false, studio.view_preferences()).captured);
        ui.workbench(&studio, size, router.panel);
        let export = ui.hit(Vec3::new(663., 42., 0.));
        assert_eq!(export, Some(Action::Workbench(C::CharacterHelp)));
        assert!(
            router
                .route(export, false, studio.view_preferences())
                .action
                .is_none()
        );
        assert_eq!(router.panel, Panel::CharacterHelp);
        let allowed = router.route(
            Some(Action::Workbench(C::Invoke(Item::CharacterExport))),
            false,
            studio.view_preferences(),
        );
        assert_eq!(allowed.action, Some(Action::CharacterExport));
        router.route(
            Some(Action::Workbench(C::Menu(Menu::World))),
            false,
            studio.view_preferences(),
        );
        ui.workbench(&studio, size, router.panel);
        let lighting = ui.hit(Vec3::new(566., 141., 0.));
        assert_eq!(
            router
                .route(lighting, false, studio.view_preferences())
                .action,
            Some(Action::Inspector(true))
        );
        Ok(())
    }

    #[test]
    fn voxel_menu_creates_and_carves_through_xyz_with_persistent_collisions() -> Result<()> {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Scratch(std::env::temp_dir().join(format!(
            "extrem-voxel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
        )));
        std::fs::create_dir(&dir.0)?;
        let mut world = World::new();
        let mut studio = Studio::install(&mut world, Scene::new("Studio 1"), dir.0.clone())?;
        let size = Vec3::new(1180., 730., 50.);
        let arm = |studio: &mut Studio, w: &mut World, row, expected| -> Result<()> {
            let mut ui = Ui::new();
            let mut router = crate::workbench::Workbench::default();
            ui.workbench(studio, size, Panel::Closed);
            let tab = ui.hit(Vec3::new(566., 10., 0.));
            router.route(tab, false, studio.view_preferences());
            assert_eq!(router.panel, Panel::Menu(Menu::World));
            ui.workbench(studio, size, router.panel);
            let menu = ui.hit(Vec3::new(570., 42. + row as f32 * 33., 0.));
            let action = router.route(menu, false, studio.view_preferences()).action;
            assert_eq!(action, Some(Action::VoxelBrush(expected)));
            studio.action(w, action.ok_or("menu voxel absent")?)
        };
        let click_world = |studio: &mut Studio, world: &mut World, point| -> Result<()> {
            let p = studio.orbit.project(point, size).ok_or("projection")?;
            let mut input = Input::default();
            input.mouse_buttons.press(MouseButton::Left);
            studio.input(world, &input, p, size, None)
        };
        use crate::voxel_volume::Brush;
        arm(&mut studio, &mut world, 12, Brush::Seed)?;
        click_world(&mut studio, &mut world, Vec3::new(0.5, 0., 0.5))?;
        assert_eq!(studio.scene.roots.len(), 27);
        let seed_ids = studio.scene.roots.clone();
        let seed_scene = lighting::encode(&studio, &world)?;
        assert_eq!(studio.editor.undo_len(), 1);
        studio.action(&mut world, Action::Undo)?;
        assert!(studio.scene.roots.is_empty());
        assert!(
            seed_ids
                .iter()
                .all(|&id| world.contains(id) && !visible(&world, id))
        );
        studio.action(&mut world, Action::Redo)?;
        assert_eq!(studio.scene.roots, seed_ids);
        assert_eq!(lighting::encode(&studio, &world)?, seed_scene);
        let mesh = |world: &World, name: &str| {
            world
                .iter::<Name>()
                .find_map(|(id, n)| (n.0 == name && visible(world, id)).then_some(id))
        };
        let supported_height = mesh(&world, "Terre Vx 0,2,0").ok_or("voxel supérieur")?;
        assert!(world.get::<MeshInstance>(supported_height).is_some());
        studio.orbit.yaw = 0.;
        studio.orbit.pitch = 0.;
        arm(&mut studio, &mut world, 14, Brush::Carve)?;
        for z in [1, 0, -1] {
            click_world(&mut studio, &mut world, Vec3::new(0.5, 1.5, 0.5))?;
            assert!(mesh(&world, &format!("Terre Vx 0,1,{z}")).is_none());
        }
        assert!(world.contains(supported_height));
        assert_eq!(studio.scene.roots.len(), 24);
        let tunnel = lighting::encode(&studio, &world)?;
        let tunnel_roots = studio.scene.roots.clone();
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(studio.scene.roots.len(), 25);
        assert!(
            studio.scene.roots.contains(
                &seed_ids
                    .iter()
                    .copied()
                    .find(|&id| world
                        .get::<Name>(id)
                        .is_some_and(|n| n.0 == "Terre Vx 0,1,-1"))
                    .ok_or("identité préservée")?
            )
        );
        let histories = (studio.editor.undo_len(), studio.editor.redo_len());
        let undone = lighting::encode(&studio, &world)?;
        arm(&mut studio, &mut world, 13, Brush::Add)?;
        assert!(click_world(&mut studio, &mut world, Vec3::new(25., 14., 0.)).is_err());
        assert_eq!(
            (studio.editor.undo_len(), studio.editor.redo_len()),
            histories
        );
        assert_eq!(lighting::encode(&studio, &world)?, undone);
        studio.action(&mut world, Action::Redo)?;
        assert_eq!(studio.scene.roots, tunnel_roots);
        assert_eq!(lighting::encode(&studio, &world)?, tunnel);
        arm(&mut studio, &mut world, 13, Brush::Add)?;
        click_world(&mut studio, &mut world, Vec3::new(0.5, 2.5, 2.))?;
        assert!(mesh(&world, "Terre Vx 0,2,2").is_some());
        assert_eq!(studio.scene.roots.len(), 25);
        let before = lighting::encode(&studio, &world)?;
        let extension = studio.editor.selection.ok_or("extension sélectionnée")?;
        studio.action(&mut world, Action::Undo)?;
        assert!(!studio.scene.roots.contains(&extension) && world.contains(extension));
        studio.action(&mut world, Action::Redo)?;
        assert!(studio.scene.roots.contains(&extension));
        assert_eq!(lighting::encode(&studio, &world)?, before);
        studio.action(&mut world, Action::Save)?;
        studio.action(&mut world, Action::Load)?;
        studio.action(&mut world, Action::Load)?;
        assert_eq!(lighting::encode(&studio, &world)?, before);
        studio.sync_lighting(&mut world)?;
        let (_, runtime) = play::Session::start(&studio, &world)?;
        let solid = |point| {
            runtime
                .iter::<extrem_engine::BoxCollider>()
                .any(|(id, collider)| {
                    collider.half_extents == Vec3::ONE * 0.5
                        && runtime
                            .get::<Transform>(id)
                            .is_some_and(|t| t.translation == point)
                })
        };
        assert!(solid(Vec3::new(0.5, 2.5, 2.5)));
        for z in [-0.5, 0.5, 1.5] {
            assert!(solid(Vec3::new(0.5, 2.5, z)));
            assert!(!solid(Vec3::new(0.5, 1.5, z)));
        }
        Ok(())
    }

    #[test]
    fn layout_hides_panels_without_leaving_invisible_hits() -> Result<()> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let mut studio = Studio::install(&mut world, scene, PathBuf::new())?;
        let mut ui = Ui::new();
        let size = Vec3::new(1180., 730., 1.);
        let left = Vec3::new(70., 95., 0.);
        let right = Vec3::new(1020., 90., 0.);
        ui.paint(&studio, &world, size, Vec3::ZERO);
        assert_eq!(ui.hit(left), Some(Action::Idle));
        assert_eq!(ui.hit(right), Some(Action::Inspector(false)));
        studio.snap = false;
        let selection = studio.editor.selection;
        let roots = studio.scene.roots.clone();
        studio.action(&mut world, Action::Panels(false))?;
        assert!(!studio.shelf);
        ui.paint(&studio, &world, size, Vec3::ZERO);
        assert_eq!(ui.hit(left), None);
        assert_eq!(ui.hit(right), None);
        studio.action(&mut world, Action::Panels(true))?;
        assert!(studio.shelf);
        assert!(!studio.snap);
        assert_eq!(studio.editor.selection, selection);
        assert_eq!(studio.scene.roots, roots);
        ui.paint(&studio, &world, size, Vec3::ZERO);
        assert_eq!(ui.hit(left), Some(Action::Idle));
        assert_eq!(ui.hit(right), Some(Action::Inspector(false)));
        Ok(())
    }

    #[test]
    fn editor_shortcuts_are_edge_triggered() {
        let mut input = Input::default();
        input.keys.press(KeyCode::S);
        assert_eq!(editor_shortcut(&input), None);
        input.keys.release(KeyCode::S);
        input.end_frame();
        input.keys.press(KeyCode::Control);
        input.keys.press(KeyCode::S);
        input.keys.press(KeyCode::D);
        assert_eq!(editor_shortcut(&input), Some(Action::Save));
        input.end_frame();
        assert_eq!(editor_shortcut(&input), None);
        input.keys.release(KeyCode::D);
        input.keys.press(KeyCode::D);
        assert_eq!(editor_shortcut(&input), Some(Action::Copy));
    }

    #[test]
    fn workbench_consumes_toolbar_clicks_while_preferences_are_open() -> Result<()> {
        let mut world = World::new();
        let scene = model::pavilion(&mut world)?;
        let studio = Studio::install(&mut world, scene, PathBuf::new())?;
        let mut ui = Ui::new();
        let size = Vec3::new(1180., 730., 1.);
        let position = |x, y| Vec3::new(x, y, 0.);
        ui.paint(&studio, &world, size, Vec3::ZERO);
        ui.workbench(&studio, size, Panel::Closed);
        assert_eq!(
            ui.hit(position(160., 10.)),
            Some(Action::Workbench(C::Menu(Menu::Edit)))
        );
        ui.workbench(&studio, size, Panel::Menu(Menu::Edit));
        assert_eq!(
            ui.hit(position(180., 38.)),
            Some(Action::Workbench(C::Hold))
        );
        assert_eq!(
            ui.hit(position(180., 100.)),
            Some(Action::Workbench(C::Preferences))
        );
        assert_eq!(
            ui.hit(position(920., 36.)),
            Some(Action::Workbench(C::Close))
        );
        ui.workbench(&studio, size, Panel::Preferences(Preferences::default()));
        assert_eq!(
            ui.hit(position(100., 35.)),
            Some(Action::Workbench(C::Close))
        );
        assert_eq!(
            ui.hit(position(756., 484.)),
            Some(Action::Workbench(C::Apply))
        );
        Ok(())
    }
}
