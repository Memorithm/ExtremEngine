//! Interactive block terrain. Scene roots keep one ordinary fixed cube per
//! occupied cell, so saved versions and runtime collisions share the edit.
use super::{BodyRole, EditorCommand, Entity, Name, Result, Studio, Transform, World, model};
use extrem_math::Vec3;
use extrem_voxel::{AIR, EditMode, VoxelBuffer, VoxelMap, VoxelPos, VoxelTool};
use std::collections::BTreeMap;

/// Placement order including inactive cells still referenced by native history.
/// Inactive cells are absent from the saved/played forest and not rendered.
#[derive(Default)]
pub(super) struct History {
    order: Vec<Entity>,
}

impl History {
    fn begin(&mut self, roots: &[Entity]) {
        if self.order.is_empty() {
            self.order.extend_from_slice(roots);
        }
    }

    pub fn reconcile(
        &mut self,
        roots: &mut Vec<Entity>,
        editor: &mut super::EditorState,
        world: &mut World,
    ) {
        if self.order.is_empty() {
            return;
        }
        let retained: std::collections::BTreeSet<_> = editor.visibility_batch_entities().collect();
        roots.clear();
        let mut has_inactive = false;
        self.order.retain(|&id| {
            if !world.contains(id) {
                return false;
            }
            if marked(world, id) && !super::visible(world, id) {
                if editor.selection == Some(id) {
                    editor.selection = None;
                }
                if retained.contains(&id) {
                    has_inactive = true;
                    return true;
                }
                world.despawn(id).expect("live unreferenced voxel");
                return false;
            }
            roots.push(id);
            true
        });
        if !has_inactive && retained.is_empty() {
            self.order.clear();
        }
    }
}

impl Studio {
    pub(super) fn reconcile_voxels(&mut self, world: &mut World) {
        if self.voxel_history.order.is_empty() {
            return;
        }
        self.voxel_history
            .reconcile(&mut self.scene.roots, &mut self.editor, world);
        self.scroll = self.scroll.min(self.scene.roots.len().saturating_sub(1));
    }

    pub(super) fn clear_history(&mut self, world: &mut World) {
        self.editor.clear_history();
        // Non-voxel structural edits may already have changed the root list.
        // Never reconstruct from the old tape across a structural barrier.
        for id in self.voxel_history.order.drain(..) {
            if world.contains(id)
                && marked(world, id)
                && !super::visible(world, id)
                && !self.scene.roots.contains(&id)
            {
                if self.editor.selection == Some(id) {
                    self.editor.selection = None;
                }
                world.despawn(id).expect("live unreferenced voxel");
            }
        }
    }
}

const PREFIX: &str = "Terre Vx ";
const SOLID: u16 = 1;
const EDGE: i32 = 96;
const VOLUME_CAP: usize = 96;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Brush {
    Seed,
    Add,
    Carve,
}

impl Brush {
    pub fn status(self) -> &'static str {
        match self {
            Self::Seed => "Voxel : cliquez le sol pour créer 3 × 3 × 3 / Échap",
            Self::Add => "Voxel : cliquez une face pour ajouter un cube / Échap",
            Self::Carve => "Voxel : cliquez un cube à retirer / Échap",
        }
    }
}

pub(super) fn marked(world: &World, id: Entity) -> bool {
    world
        .get::<Name>(id)
        .is_some_and(|n| n.0.starts_with(PREFIX))
}

fn name(pos: VoxelPos) -> String {
    format!("{PREFIX}{},{},{}", pos[0], pos[1], pos[2])
}

fn parse(name: &str) -> Option<VoxelPos> {
    let (x, tail) = name.strip_prefix(PREFIX)?.split_once(',')?;
    let (y, z) = tail.split_once(',')?;
    let pos = [x.parse().ok()?, y.parse().ok()?, z.parse().ok()?];
    valid(pos).then_some(pos)
}

fn valid(pos: VoxelPos) -> bool {
    pos.iter().all(|n| (-EDGE..EDGE).contains(n))
}

fn pose(pos: VoxelPos) -> Transform {
    let [x, y, z] = pos.map(|n| n as f32 + 0.5);
    Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::IDENTITY
    }
}

fn face_neighbor(pos: VoxelPos, hit: Vec3) -> Result<VoxelPos> {
    let local = hit - pose(pos).translation;
    let offset = [local.x, local.y, local.z];
    let (axis, component) = offset
        .into_iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .ok_or("Face voxel absente")?;
    if !(0.49..=0.51).contains(&component.abs()) {
        return Err("Visez une face visible du cube".into());
    }
    let mut next = pos;
    next[axis] += if component.is_sign_positive() { 1 } else { -1 };
    Ok(next)
}

/// Rebuild native occupancy strictly from the normal scene document. There is
/// no sidecar or second editable copy that could drift from Save/F5.
fn occupancy(studio: &Studio, world: &World) -> Result<(VoxelMap, BTreeMap<VoxelPos, Entity>)> {
    let mut map = VoxelMap::new(2)?;
    let mut cells = BTreeMap::new();
    for &id in &studio.scene.roots {
        if !marked(world, id) {
            continue;
        }
        let label = &world.get::<Name>(id).expect("marked cell has a name").0;
        let pos = parse(label).ok_or("Coordonnées de voxel invalides")?;
        if *label != name(pos)
            || world.get::<Transform>(id) != Some(&pose(pos))
            || world.get::<BodyRole>(id) != Some(&BodyRole::Fixed)
            || !super::visible(world, id)
            || cells.insert(pos, id).is_some()
        {
            return Err("Cellule voxel déplacée ou dupliquée hors de l’outil".into());
        }
        load_cell(&mut map, pos)?;
        map.set_voxel(pos, SOLID, -0.5)?;
    }
    Ok((map, cells))
}

fn load_cell(map: &mut VoxelMap, pos: VoxelPos) -> Result<()> {
    let block = map.voxel_to_block(pos);
    if !map.has_block(block) {
        map.insert_block(block, VoxelBuffer::new([map.block_size() as u32; 3])?)?;
    }
    Ok(())
}

pub(super) fn click(
    studio: &mut Studio,
    world: &mut World,
    brush: Brush,
    cursor: Vec3,
    size: Vec3,
) -> Result<()> {
    let hit = studio.pointer_pick(world, cursor, size).map(|(id, depth)| {
        let (origin, ray) = studio.orbit.ray(cursor, size);
        (id, origin + ray * depth)
    });
    let (mut map, existing) = occupancy(studio, world)?;
    if brush == Brush::Carve || brush == Brush::Add {
        let (id, point) = hit.ok_or("Cliquez un voxel existant")?;
        let (&pos, _) = existing
            .iter()
            .find(|(_, entity)| **entity == id)
            .ok_or("Cliquez un voxel existant")?;
        if brush == Brush::Carve {
            let removed = VoxelTool::new(&mut map).set_voxel(pos, EditMode::Remove);
            if removed.changed != 1 || map.voxel_type(pos) != Some(AIR) {
                return Err("Impossible de creuser ce voxel".into());
            }
            studio
                .editor
                .apply(world, EditorCommand::SetVisibilityBatch(vec![(id, false)]))?;
            studio.voxel_history.begin(&studio.scene.roots);
            studio.reconcile_voxels(world);
            studio.status = "Voxel creusé / Ctrl+S enregistrer".into();
            return Ok(());
        }
        let next = face_neighbor(pos, point)?;
        return add(studio, world, &mut map, existing.len(), &[next]);
    }

    let point = match hit {
        Some((id, _)) if marked(world, id) => return Err("Choisissez le sol, pas un voxel".into()),
        Some((_, point)) => point,
        None => studio.orbit.ground(cursor, size).ok_or("Sol hors champ")?,
    };
    let center = [
        point.x.floor() as i32,
        (point.y - 0.001).ceil() as i32,
        point.z.floor() as i32,
    ];
    if !valid(center) {
        return Err("Zone voxel hors limites".into());
    }
    let mut cells = Vec::with_capacity(27);
    for dz in -1..=1 {
        for dy in 0..3 {
            for dx in -1..=1 {
                cells.push([center[0] + dx, center[1] + dy, center[2] + dz]);
            }
        }
    }
    add(studio, world, &mut map, existing.len(), &cells)?;
    studio.pending = None;
    Ok(())
}

fn add(
    studio: &mut Studio,
    world: &mut World,
    map: &mut VoxelMap,
    count: usize,
    cells: &[VoxelPos],
) -> Result<()> {
    if count + cells.len() > VOLUME_CAP || studio.scene.roots.len() + cells.len() > super::MAX {
        return Err("Limite de 96 voxels ou scène pleine".into());
    }
    for &pos in cells {
        if !valid(pos) {
            return Err("Zone voxel hors limites".into());
        }
        load_cell(map, pos)?;
        if map.voxel_type(pos) != Some(AIR) {
            return Err("Cellule voxel déjà occupée".into());
        }
        let edit = VoxelTool::new(map).set_voxel(pos, EditMode::Add(SOLID));
        if edit.changed != 1 || map.voxel_type(pos) != Some(SOLID) {
            return Err("Impossible d’ajouter le voxel".into());
        }
    }
    let first = studio.scene.roots.len();
    let result = cells.iter().try_for_each(|&pos| -> Result<()> {
        let id = studio.scene.spawn_entity(world, name(pos), pose(pos))?;
        model::mesh(world, id, &studio.cube, super::MATERIALS[6].1)?;
        world.insert(id, super::Visibility(false))?;
        Ok(())
    });
    if let Err(error) = result {
        for id in studio.scene.roots.drain(first..) {
            world.despawn(id)?;
        }
        return Err(error);
    }
    let raised = studio.scene.roots.split_off(first);
    let command = EditorCommand::SetVisibilityBatch(raised.iter().map(|&id| (id, true)).collect());
    if let Err(error) = studio.editor.apply(world, command) {
        for id in raised {
            world.despawn(id)?;
        }
        return Err(error.into());
    }
    studio.voxel_history.begin(&studio.scene.roots);
    studio.voxel_history.order.extend(raised);
    studio.reconcile_voxels(world);
    studio.editor.selection = studio.scene.roots.last().copied();
    studio.scroll = studio.scene.roots.len() - 1;
    studio.status = "Voxel ajouté / Ctrl+S enregistrer".into();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, PathBuf, Scene, pointer};

    #[test]
    fn voxel_history_interleaves_ordinary_edits_and_releases_abandoned_cells() -> Result<()> {
        let mut world = World::new();
        let mut scene = Scene::new("Studio 1");
        let anchor = scene.spawn_entity(
            &mut world,
            "Béton 01",
            Transform {
                translation: Vec3::new(12., 1., 12.),
                ..Transform::IDENTITY
            },
        )?;
        let mut studio = Studio::install(&mut world, scene, PathBuf::new())?;
        let original = *world.get::<Transform>(anchor).ok_or("ancre")?;
        let moved = Transform {
            translation: original.translation + Vec3::X,
            ..original
        };
        studio.set(&mut world, anchor, moved)?;
        let size = Vec3::new(1180., 730., 50.);
        let cursor = studio
            .orbit
            .project(Vec3::new(0.5, 0., 0.5), size)
            .ok_or("projection")?;
        studio.pointer_click(
            &mut world,
            pointer::Mode::Voxel(Brush::Seed),
            cursor,
            size,
            true,
        )?;
        let all = studio.scene.roots.clone();
        let cells = &all[1..];
        assert_eq!(all.len(), 28);
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(studio.scene.roots, [anchor]);
        assert_eq!(world.get::<Transform>(anchor), Some(&moved));
        studio.action(&mut world, Action::Undo)?;
        assert_eq!(world.get::<Transform>(anchor), Some(&original));
        studio.action(&mut world, Action::Redo)?;
        studio.action(&mut world, Action::Redo)?;
        assert_eq!(studio.scene.roots, all);
        assert_eq!(world.get::<Transform>(anchor), Some(&moved));
        studio.action(&mut world, Action::Undo)?;
        // A regular structural edit abandons all pending voxel replays and
        // releases the detached ECS cells without discarding the new root.
        studio.add(&mut world, 0, Transform::IDENTITY)?;
        assert_eq!(studio.scene.roots.len(), 2);
        assert_eq!(studio.scene.roots[0], anchor);
        assert_eq!(studio.editor.redo_len(), 0);
        assert!(cells.iter().all(|&id| !world.contains(id)));
        Ok(())
    }
}
