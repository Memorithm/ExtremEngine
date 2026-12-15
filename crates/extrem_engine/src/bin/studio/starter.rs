//! Shared starter-world construction for the project browser and local tools.
use super::*;
use serde::Deserialize;

pub(super) const MOUNTAIN: usize = 11;
pub(super) const RIVER: usize = 12;
pub(super) const PRESETS: [(&str, &str, usize); 9] = [
    ("prairie", "Prairie", 4),
    ("cour", "Cour", 5),
    ("ile", "Île", 6),
    ("vallons", "Vallons", terrain::TEMPLATE),
    ("labyrinthe", "Labyrinthe", underground::MAZE),
    ("grotte", "Grotte", underground::CAVE),
    ("conduites", "Conduites", underground::PIPE),
    ("montagne", "Montagne", MOUNTAIN),
    ("riviere", "Rivière", RIVER),
];

pub(super) fn landscape(template: usize) -> bool {
    matches!(template, terrain::TEMPLATE | MOUNTAIN | RIVER)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Scenario {
    #[default]
    Parcours,
    Exploration,
}

impl Scenario {
    pub fn next(self) -> Self {
        match self {
            Self::Parcours => Self::Exploration,
            Self::Exploration => Self::Parcours,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Parcours => "Parcours",
            Self::Exploration => "Exploration",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Options {
    pub terrain: Option<terrain::Settings>,
    pub souterrain: Option<underground::Settings>,
    pub scenario: Scenario,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Block,
    Wall,
    Platform,
    Tree,
    Conifere,
    Feuillu,
    Buisson,
    Start,
}

impl Kind {
    fn plant(self) -> Option<vegetation::Kind> {
        match self {
            Self::Conifere => Some(vegetation::Kind::Conifere),
            Self::Feuillu => Some(vegetation::Kind::Feuillu),
            Self::Buisson => Some(vegetation::Kind::Buisson),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Object {
    kind: Kind,
    x: f32,
    z: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub name: String,
    template: String,
    #[serde(default)]
    pub objects: Vec<Object>,
    pub terrain: Option<terrain::Settings>,
    pub souterrain: Option<underground::Settings>,
    #[serde(default)]
    pub scenario: Scenario,
}

impl Plan {
    pub fn options(&self) -> Options {
        Options {
            terrain: self.terrain,
            souterrain: self.souterrain,
            scenario: self.scenario,
        }
    }

    pub fn template(&self) -> Result<usize> {
        Ok(PRESETS
            .iter()
            .find(|(key, _, _)| *key == self.template)
            .ok_or("Modèle de monde absent")?
            .2)
    }
}

fn object(
    world: &mut World,
    scene: &mut Scene,
    name: &str,
    position: [f32; 3],
    scale: [f32; 3],
    role: BodyRole,
) -> Result<()> {
    let transform = Transform {
        translation: Vec3::new(position[0], position[1], position[2]),
        scale: Vec3::new(scale[0], scale[1], scale[2]),
        ..Transform::IDENTITY
    };
    if scene.roots.len() >= MAX || name.chars().count() > 22 || !model::valid(transform) {
        return Err("Objet hors des limites du monde".into());
    }
    let entity = scene.spawn_entity(world, name, transform)?;
    world.insert(entity, role)?;
    Ok(())
}

fn surface_cell(
    template: usize,
    config: terrain::Settings,
    col: usize,
    row: usize,
) -> landforms::Cell {
    if template == terrain::TEMPLATE {
        return landforms::Cell {
            top: config.height(col, row),
            water: None,
        };
    }
    let kind = if template == MOUNTAIN {
        landforms::Kind::Montagne
    } else {
        landforms::Kind::Riviere
    };
    let cell = landforms::cell(
        kind,
        config.seed,
        config.relief == terrain::Relief::Marque,
        col,
        row,
    );
    if template == RIVER {
        // Keep the entire bed above the runtime's zero-height fallback floor.
        landforms::Cell {
            top: cell.top + 1.,
            water: cell.water.map(|y| y + 1.),
        }
    } else {
        cell
    }
}

pub(super) fn build(
    world: &mut World,
    template: usize,
    objects: &[Object],
    options: Options,
) -> Result<Scene> {
    let terrain = landscape(template).then(|| options.terrain.unwrap_or_default());
    let underground = if underground::preset(template) {
        let config = options.souterrain.unwrap_or_default();
        if config.seed > terrain::SEED_MAX {
            return Err("Graine souterraine hors limites".into());
        }
        Some(underground::build(template, config.seed, config.largeur))
    } else {
        None
    };
    if (options.terrain.is_some()
        && (terrain.is_none() || !options.terrain.is_some_and(terrain::Settings::valid)))
        || (options.souterrain.is_some() && underground.is_none())
    {
        return Err("Options du terrain incompatibles (graine de 0 à 9999)".into());
    }
    let plant_parts: usize = objects
        .iter()
        .filter(|o| o.kind != Kind::Start)
        .map(|o| {
            o.kind
                .plant()
                .map_or(1, |kind| vegetation::parts(kind).len())
        })
        .sum();
    let base_count = underground.as_ref().map_or(
        if template == RIVER {
            terrain::SIDE * terrain::SIDE * 2
        } else if terrain.is_some() {
            terrain::SIDE * terrain::SIDE
        } else {
            8
        },
        |layout| layout.volumes.len(),
    );
    if !PRESETS.iter().any(|(_, _, i)| *i == template)
        || objects.len() > 32
        || base_count + plant_parts + 16 > MAX
        || objects.iter().filter(|o| o.kind == Kind::Start).count() > 1
        || objects.iter().any(|o| {
            !(-30. ..=30.).contains(&o.x)
                || !(-30. ..=30.).contains(&o.z)
                || (terrain.is_some() && terrain::coordinates(o.x, o.z).is_none())
                || underground
                    .as_ref()
                    .is_some_and(|layout| o.kind == Kind::Start || !layout.supports(o.x, o.z))
        })
    {
        return Err("Modèle, budget d'objets ou coordonnées invalides".into());
    }
    let mut scene = Scene::new("Studio 1");
    let mut add =
        |name: &str, position, scale, role| object(world, &mut scene, name, position, scale, role);
    use BodyRole::{Decoration, Fixed, Goal, Start};
    let ground = |x, z| {
        terrain
            .and_then(|config| {
                let (col, row) = terrain::coordinates(x, z)?;
                Some(surface_cell(template, config, col, row).top)
            })
            .unwrap_or(0.)
    };
    match template {
        4 => {
            add("Terre Prairie", [0., -0.5, 0.], [64., 1., 64.], Fixed)?;
            for (x, z) in [(-6., 3.), (6., 2.), (-7., -5.), (8., -8.)] {
                add("Olivier", [x, 1.5, z], [2.4, 3., 2.4], Fixed)?;
            }
        }
        5 => {
            add("Béton Cour", [0., -0.5, 0.], [64., 1., 64.], Fixed)?;
            for x in [-5., 5.] {
                add("Pierre Mur", [x, 0.9, 0.], [0.55, 1.8, 24.], Fixed)?;
                for z in [4., -4.] {
                    add("Bois Caisse", [x * 0.62, 0.45, z], [0.9, 0.9, 0.9], Fixed)?;
                }
            }
        }
        6 => {
            add("Terre Fond", [0., -1.6, 0.], [64., 1., 64.], Fixed)?;
            add("Eau Lagon", [0., -0.22, 0.], [28., 0.05, 29.], Fixed)?;
            for z in [7., -7.] {
                add("Terre Îlot", [0., -0.5, z], [15., 1., 9.], Fixed)?;
                add("Olivier", [4., 1.2, z], [2., 2.4, 2.], Fixed)?;
            }
            add("Bois Passerelle", [0., -0.08, 0.], [2.8, 0.16, 6.], Fixed)?;
        }
        terrain::TEMPLATE | MOUNTAIN | RIVER => {
            let config = terrain.expect("configuration normalisée");
            for row in 0..terrain::SIDE {
                for col in 0..terrain::SIDE {
                    let cell = surface_cell(template, config, col, row);
                    let top = cell.top;
                    let x = terrain::center(col);
                    let z = terrain::center(row);
                    let material = if col == terrain::SIDE / 2 || cell.water.is_some() {
                        "Terre"
                    } else if template == MOUNTAIN && top >= 5. {
                        "Pierre"
                    } else {
                        "Végétation"
                    };
                    let label = format!("{material} Tuile {:02}-{:02}", row + 1, col + 1);
                    add(
                        &label,
                        [x, (top - 1.) * 0.5, z],
                        [terrain::SIZE, top + 1., terrain::SIZE],
                        Fixed,
                    )?;
                    if let Some(level) = cell.water {
                        add(
                            "Eau Courant",
                            [x, level - 0.034, z],
                            [terrain::SIZE, 0.068, terrain::SIZE],
                            Decoration,
                        )?;
                    }
                }
            }
        }
        underground::MAZE | underground::CAVE | underground::PIPE => {
            for volume in &underground.as_ref().expect("galerie générée").volumes {
                add(volume.name, volume.position, volume.scale, Fixed)?;
            }
        }
        _ => return Err("Modèle absent".into()),
    }
    let [x, z] = objects.iter().find(|o| o.kind == Kind::Start).map_or_else(
        || underground.as_ref().map_or([0., 7.], |map| map.start),
        |o| [o.x, o.z],
    );
    add(
        "Acier Départ",
        [x, ground(x, z) + 0.08, z],
        [0.65, 0.12, 0.65],
        Start,
    )?;
    if options.scenario == Scenario::Parcours {
        let [gx, gz] = underground.as_ref().map_or([0., -7.], |map| map.goal);
        add(
            "Végétation Arrivée",
            [gx, ground(gx, gz) + 0.54, gz],
            [0.8, 1.08, 0.8],
            Goal,
        )?;
    }
    if terrain.is_some() && template != terrain::TEMPLATE {
        for (kind, x, z) in [
            (vegetation::Kind::Conifere, 8., 7.),
            (vegetation::Kind::Feuillu, 12., -5.),
            (vegetation::Kind::Buisson, 5., -10.),
        ] {
            for part in vegetation::parts(kind) {
                let [dx, dy, dz] = part.offset;
                add(
                    part.name,
                    [x + dx, ground(x, z) + dy, z + dz],
                    part.scale,
                    Decoration,
                )?;
            }
        }
    }
    for o in objects.iter().filter(|o| o.kind != Kind::Start) {
        let y = ground(o.x, o.z);
        if let Some(kind) = o.kind.plant() {
            for part in vegetation::parts(kind) {
                let [dx, dy, dz] = part.offset;
                add(
                    part.name,
                    [o.x + dx, y + dy, o.z + dz],
                    part.scale,
                    Decoration,
                )?;
            }
            continue;
        }
        let (name, scale) = match o.kind {
            Kind::Block => ("Béton Bloc", [0.9, 0.9, 0.9]),
            Kind::Wall => ("Béton Mur", [2.8, 1.8, 0.45]),
            Kind::Platform => ("Bois Plateforme", [3., 0.35, 3.]),
            Kind::Tree => ("Olivier", [2.4, 3., 2.4]),
            Kind::Start | Kind::Conifere | Kind::Feuillu | Kind::Buisson => continue,
        };
        add(name, [o.x, y + scale[1] * 0.5, o.z], scale, Fixed)?;
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_starters_have_one_start_one_goal_and_editable_roots() -> Result<()> {
        for (_, _, index) in PRESETS {
            let mut world = World::new();
            let scene = build(&mut world, index, &[], Options::default())?;
            for role in [BodyRole::Start, BodyRole::Goal] {
                assert_eq!(
                    scene
                        .roots
                        .iter()
                        .filter(|id| world.get::<BodyRole>(**id) == Some(&role))
                        .count(),
                    1
                );
            }
            assert!(scene.roots.len() >= 5);
        }
        Ok(())
    }

    #[test]
    fn invalid_plan_does_not_create_entities() -> Result<()> {
        for invalid in [
            r#"{"name":"Test","template":"prairie","objects":[{"kind":"tree","x":31,"z":0}]}"#,
            r#"{"name":"Test","template":"prairie","objects":[{"kind":"start","x":1,"z":0},{"kind":"start","x":2,"z":0}]}"#,
        ] {
            let p: Plan = serde_json::from_str(invalid)?;
            let mut w = World::new();
            assert!(build(&mut w, p.template()?, &p.objects, p.options()).is_err());
            assert_eq!(w.entity_count(), 0);
        }
        Ok(())
    }
}
