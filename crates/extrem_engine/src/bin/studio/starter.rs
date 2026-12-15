//! Shared starter-world construction for the project browser and local tools.
use super::*;
use serde::Deserialize;

pub(super) const PRESETS: [(&str, &str, usize); 4] = [
    ("prairie", "Prairie", 4),
    ("cour", "Cour", 5),
    ("ile", "Île", 6),
    ("vallons", "Vallons", terrain::TEMPLATE),
];

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Block,
    Wall,
    Platform,
    Tree,
    Start,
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
}

impl Plan {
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
    if scene.roots.len() >= MAX || !model::valid(transform) {
        return Err("Objet hors des limites du monde".into());
    }
    let entity = scene.spawn_entity(world, name, transform)?;
    world.insert(entity, role)?;
    Ok(())
}

pub(super) fn build(
    world: &mut World,
    template: usize,
    objects: &[Object],
    settings: Option<terrain::Settings>,
) -> Result<Scene> {
    let terrain = (template == terrain::TEMPLATE).then(|| settings.unwrap_or_default());
    if settings.is_some() && (terrain.is_none() || !settings.is_some_and(terrain::Settings::valid))
    {
        return Err("Relief ou graine réservé aux Vallons (0 à 9999)".into());
    }
    if !PRESETS.iter().any(|(_, _, i)| *i == template)
        || objects.len() > 32
        || objects.iter().filter(|o| o.kind == Kind::Start).count() > 1
        || objects.iter().any(|o| {
            !(-30. ..=30.).contains(&o.x)
                || !(-30. ..=30.).contains(&o.z)
                || terrain.is_some_and(|t| t.surface(o.x, o.z).is_none())
        })
    {
        return Err("Modèle, objets ou coordonnées invalides".into());
    }
    let mut scene = Scene::new("Studio 1");
    let mut add =
        |name: &str, position, scale, role| object(world, &mut scene, name, position, scale, role);
    use BodyRole::{Fixed, Goal, Start};
    let ground = |x, z| terrain.and_then(|t| t.surface(x, z)).unwrap_or(0.);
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
        terrain::TEMPLATE => {
            let config = terrain.expect("configuration normalisée");
            for row in 0..terrain::SIDE {
                for col in 0..terrain::SIDE {
                    let top = config.height(col, row);
                    let material = if col == terrain::SIDE / 2 {
                        "Terre"
                    } else {
                        "Végétation"
                    };
                    let label = format!("{material} Tuile {:02}-{:02}", row + 1, col + 1);
                    add(
                        &label,
                        [terrain::center(col), (top - 1.) * 0.5, terrain::center(row)],
                        [terrain::SIZE, top + 1., terrain::SIZE],
                        Fixed,
                    )?;
                }
            }
        }
        _ => return Err("Modèle absent".into()),
    }
    let (x, z) = objects
        .iter()
        .find(|o| o.kind == Kind::Start)
        .map_or((0., 7.), |o| (o.x, o.z));
    add(
        "Acier Départ",
        [x, ground(x, z) + 0.08, z],
        [0.65, 0.12, 0.65],
        Start,
    )?;
    add(
        "Végétation Arrivée",
        [0., 0.54, -7.],
        [0.8, 1.08, 0.8],
        Goal,
    )?;
    for o in objects.iter().filter(|o| o.kind != Kind::Start) {
        let (name, scale) = match o.kind {
            Kind::Block => ("Béton Bloc", [0.9, 0.9, 0.9]),
            Kind::Wall => ("Béton Mur", [2.8, 1.8, 0.45]),
            Kind::Platform => ("Bois Plateforme", [3., 0.35, 3.]),
            Kind::Tree => ("Olivier", [2.4, 3., 2.4]),
            Kind::Start => continue,
        };
        add(
            name,
            [o.x, ground(o.x, o.z) + scale[1] * 0.5, o.z],
            scale,
            Fixed,
        )?;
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
            let scene = build(&mut world, index, &[], None)?;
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
            assert!(build(&mut w, p.template()?, &p.objects, p.terrain).is_err());
            assert_eq!(w.entity_count(), 0);
        }
        Ok(())
    }
}
