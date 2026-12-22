pub mod terrain;
pub mod voxel;

pub use terrain::{TerrainEditError, TerrainEditor, TerrainEditorLimits, TerrainTool};
pub use voxel::{VoxelBrush, VoxelEditError, VoxelEditor, VoxelEditorLimits, VoxelShape};

use extrem_ecs::{Entity, World, WorldError};
use extrem_math::{Transform, Vec3};
use extrem_scene::{
    Appearance, BodyRole, CharacterLink, HierarchyError, Name, Visibility, despawn_recursive,
    validate_hierarchy,
};
use std::collections::{BTreeSet, VecDeque};

const MAX_VISIBILITY_BATCH: usize = 256;
use std::fmt;

/// Commands that can be sent by a GUI, CLI or remote editor client.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorCommand {
    Select(Entity),
    SetBodyRole {
        entity: Entity,
        value: BodyRole,
    },
    SetCharacterLink {
        entity: Entity,
        value: Option<CharacterLink>,
    },
    SetAppearance {
        entity: Entity,
        value: Appearance,
    },
    Rename {
        entity: Entity,
        name: String,
    },
    Translate {
        entity: Entity,
        delta: Vec3,
    },
    /// Assigns an absolute position; also used for exact history replay.
    SetTranslation {
        entity: Entity,
        translation: Vec3,
    },
    SetTransform {
        entity: Entity,
        transform: Transform,
    },
    SetVisible {
        entity: Entity,
        visible: bool,
    },
    /// Assigns existing visibility fields atomically as one history entry.
    SetVisibilityBatch(Vec<(Entity, bool)>),
    /// Removes the component instead of replacing absence with `Visibility(true)`.
    RemoveVisibility(Entity),
    /// Deletes a validated subtree. Successful deletion clears both history stacks.
    Delete(Entity),
}

impl EditorCommand {
    fn entity(&self) -> Option<Entity> {
        match self {
            Self::Select(entity) | Self::RemoveVisibility(entity) | Self::Delete(entity) => {
                Some(*entity)
            }
            Self::SetBodyRole { entity, .. }
            | Self::SetCharacterLink { entity, .. }
            | Self::SetAppearance { entity, .. }
            | Self::Rename { entity, .. }
            | Self::Translate { entity, .. }
            | Self::SetTranslation { entity, .. }
            | Self::SetTransform { entity, .. }
            | Self::SetVisible { entity, .. } => Some(*entity),
            Self::SetVisibilityBatch(_) => None,
        }
    }
}

/// A command record coupling exact forward and inverse assignments.
///
/// Translation records store absolute positions, not an arithmetic inverse delta.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandRecord {
    pub forward: EditorCommand,
    pub inverse: EditorCommand,
}

/// Read-only representation suitable for an inspector panel.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorSnapshot {
    pub entity: Entity,
    pub name: Option<String>,
    pub transform: Option<Transform>,
    pub visible: Option<bool>,
}

/// Limits for retained history and names copied into history records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorLimits {
    /// Maximum combined undo/redo records. Zero disables recording, not editing.
    pub max_history_entries: usize,
    /// Maximum UTF-8 bytes in either the old or the new name of a rename.
    pub max_name_bytes: usize,
}

impl Default for EditorLimits {
    fn default() -> Self {
        Self {
            max_history_entries: 256,
            max_name_bytes: 4096,
        }
    }
}

/// Editor-side errors with stable user-facing messages.
#[derive(Debug)]
pub enum EditorError {
    World(WorldError),
    Hierarchy(HierarchyError),
    MissingTransform(Entity),
    InvalidTransform(Entity),
    InvalidAppearance(Entity),
    MissingName(Entity),
    InvalidVisibilityBatch,
    MissingBodyRole(Entity),
    NonFiniteTranslation(Entity),
    NameTooLong { max_bytes: usize },
}

impl fmt::Display for EditorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::World(error) => error.fmt(formatter),
            Self::Hierarchy(error) => error.fmt(formatter),
            Self::MissingTransform(entity) => write!(formatter, "{entity} has no transform"),
            Self::MissingBodyRole(entity) => write!(formatter, "missing body role on {entity}"),
            Self::InvalidAppearance(entity) => {
                write!(formatter, "invalid or missing appearance on {entity}")
            }
            Self::InvalidTransform(entity) => write!(formatter, "invalid transform for {entity}"),
            Self::InvalidVisibilityBatch => {
                formatter.write_str("invalid, duplicate or incomplete visibility batch")
            }
            Self::MissingName(entity) => write!(formatter, "{entity} has no name"),
            Self::NonFiniteTranslation(entity) => {
                write!(formatter, "translation for {entity} must remain finite")
            }
            Self::NameTooLong { max_bytes } => {
                write!(formatter, "editor name exceeds {max_bytes} UTF-8 bytes")
            }
        }
    }
}

impl std::error::Error for EditorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::World(error) => Some(error),
            Self::Hierarchy(error) => Some(error),
            _ => None,
        }
    }
}

impl From<WorldError> for EditorError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

impl From<HierarchyError> for EditorError {
    fn from(error: HierarchyError) -> Self {
        Self::Hierarchy(error)
    }
}

/// Maintains selection and bounded transaction history for one caller-owned world.
///
/// Returned errors leave the world, selection and history unchanged. This is not
/// a panic/OOM recovery boundary. Replay restores only the edited component field;
/// callers must clear history when replacing the world or discarding external edits.
#[derive(Debug, Default)]
pub struct EditorState {
    pub selection: Option<Entity>,
    undo_stack: VecDeque<CommandRecord>,
    redo_stack: VecDeque<CommandRecord>,
    limits: EditorLimits,
}

impl EditorState {
    pub fn with_limits(limits: EditorLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn limits(&self) -> EditorLimits {
        self.limits
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Entities retained by a reversible visibility batch, including redo.
    pub fn visibility_batch_entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.undo_stack
            .iter()
            .chain(&self.redo_stack)
            .flat_map(|record| {
                let entries = match &record.forward {
                    EditorCommand::SetVisibilityBatch(entries) => entries.as_slice(),
                    _ => &[],
                };
                entries.iter().map(|(entity, _)| *entity)
            })
    }

    /// Drops retained records without changing world state or selection.
    pub fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Applies a validated command. Selection alone does not invalidate redo.
    ///
    /// Deletion is an explicit irreversible history barrier, not a fake undoable edit.
    pub fn apply(&mut self, world: &mut World, command: EditorCommand) -> Result<(), EditorError> {
        if let Some(entity) = command.entity() {
            ensure_alive(world, entity)?;
        }
        let record = self.prepare_record(world, &command)?;
        let forward = record.as_ref().map_or(&command, |record| &record.forward);
        self.execute_raw(world, forward)?;

        if matches!(command, EditorCommand::Delete(_)) {
            self.clear_history();
        } else if let Some(record) = record {
            self.redo_stack.clear();
            if self.limits.max_history_entries > 0 {
                if self.undo_stack.len() == self.limits.max_history_entries {
                    drop(self.undo_stack.pop_front());
                }
                self.undo_stack.push_back(record);
            }
        }
        self.clean_selection(world);
        Ok(())
    }

    /// Restores the previous field value; a failed replay retains its record for retry.
    pub fn undo(&mut self, world: &mut World) -> Result<bool, EditorError> {
        let Some(record) = self.undo_stack.pop_back() else {
            return Ok(false);
        };
        if let Err(error) = self.execute_raw(world, &record.inverse) {
            self.undo_stack.push_back(record);
            return Err(error);
        }
        self.redo_stack.push_back(record);
        self.clean_selection(world);
        Ok(true)
    }

    /// Restores the recorded forward value; a failed replay retains its record for retry.
    pub fn redo(&mut self, world: &mut World) -> Result<bool, EditorError> {
        let Some(record) = self.redo_stack.pop_back() else {
            return Ok(false);
        };
        if let Err(error) = self.execute_raw(world, &record.forward) {
            self.redo_stack.push_back(record);
            return Err(error);
        }
        self.undo_stack.push_back(record);
        self.clean_selection(world);
        Ok(true)
    }

    pub fn inspect(&self, world: &World, entity: Entity) -> Result<InspectorSnapshot, EditorError> {
        ensure_alive(world, entity)?;
        Ok(InspectorSnapshot {
            entity,
            name: world.get::<Name>(entity).map(|name| name.0.clone()),
            transform: world.get::<Transform>(entity).copied(),
            visible: world.get::<Visibility>(entity).map(|value| value.0),
        })
    }

    fn prepare_record(
        &self,
        world: &World,
        command: &EditorCommand,
    ) -> Result<Option<CommandRecord>, EditorError> {
        let record = match command {
            EditorCommand::Select(_) | EditorCommand::Delete(_) => return Ok(None),
            EditorCommand::SetBodyRole { entity, .. } => {
                let value = *world
                    .get::<BodyRole>(*entity)
                    .ok_or(EditorError::MissingBodyRole(*entity))?;
                CommandRecord {
                    forward: command.clone(),
                    inverse: EditorCommand::SetBodyRole {
                        entity: *entity,
                        value,
                    },
                }
            }
            EditorCommand::SetCharacterLink { entity, .. } => CommandRecord {
                forward: command.clone(),
                inverse: EditorCommand::SetCharacterLink {
                    entity: *entity,
                    value: world.get::<CharacterLink>(*entity).copied(),
                },
            },
            EditorCommand::SetAppearance { entity, .. } => {
                let previous = *world
                    .get::<Appearance>(*entity)
                    .filter(|a| a.valid())
                    .ok_or(EditorError::InvalidAppearance(*entity))?;
                CommandRecord {
                    forward: command.clone(),
                    inverse: EditorCommand::SetAppearance {
                        entity: *entity,
                        value: previous,
                    },
                }
            }
            EditorCommand::Rename { entity, name } => {
                self.validate_name(name)?;
                let previous = &world
                    .get::<Name>(*entity)
                    .ok_or(EditorError::MissingName(*entity))?
                    .0;
                self.validate_name(previous)?;
                CommandRecord {
                    forward: command.clone(),
                    inverse: EditorCommand::Rename {
                        entity: *entity,
                        name: previous.clone(),
                    },
                }
            }
            EditorCommand::Translate { entity, delta } => {
                let previous = translation(world, *entity)?;
                validate_translation(*entity, *delta)?;
                let next = previous + *delta;
                validate_translation(*entity, next)?;
                translation_record(*entity, previous, next)
            }
            EditorCommand::SetTranslation {
                entity,
                translation: next,
            } => {
                let previous = translation(world, *entity)?;
                validate_translation(*entity, *next)?;
                translation_record(*entity, previous, *next)
            }
            EditorCommand::SetTransform { entity, transform } => {
                let previous = *world
                    .get::<Transform>(*entity)
                    .ok_or(EditorError::MissingTransform(*entity))?;
                if !previous.is_valid() || !transform.is_valid() {
                    return Err(EditorError::InvalidTransform(*entity));
                }
                CommandRecord {
                    forward: command.clone(),
                    inverse: EditorCommand::SetTransform {
                        entity: *entity,
                        transform: previous,
                    },
                }
            }
            EditorCommand::SetVisibilityBatch(entries) => {
                validate_visibility_batch(world, entries)?;
                CommandRecord {
                    forward: command.clone(),
                    inverse: EditorCommand::SetVisibilityBatch(
                        entries
                            .iter()
                            .map(|&(entity, _)| {
                                (
                                    entity,
                                    world
                                        .get::<Visibility>(entity)
                                        .expect("validated visibility")
                                        .0,
                                )
                            })
                            .collect(),
                    ),
                }
            }
            EditorCommand::SetVisible { entity, .. } | EditorCommand::RemoveVisibility(entity) => {
                let inverse = match world.get::<Visibility>(*entity) {
                    Some(previous) => EditorCommand::SetVisible {
                        entity: *entity,
                        visible: previous.0,
                    },
                    None => EditorCommand::RemoveVisibility(*entity),
                };
                CommandRecord {
                    forward: command.clone(),
                    inverse,
                }
            }
        };
        Ok(Some(record))
    }

    fn execute_raw(
        &mut self,
        world: &mut World,
        command: &EditorCommand,
    ) -> Result<(), EditorError> {
        if let Some(entity) = command.entity() {
            ensure_alive(world, entity)?;
        }
        match command {
            EditorCommand::Select(entity) => self.selection = Some(*entity),
            EditorCommand::SetBodyRole { entity, value } => {
                *world
                    .get_mut::<BodyRole>(*entity)
                    .ok_or(EditorError::MissingBodyRole(*entity))? = *value;
            }
            EditorCommand::SetCharacterLink { entity, value } => {
                if let Some(link) = value {
                    world.insert(*entity, *link)?;
                } else {
                    world.remove::<CharacterLink>(*entity)?;
                }
            }
            EditorCommand::SetAppearance { entity, value } => {
                let component = world
                    .get_mut::<Appearance>(*entity)
                    .ok_or(EditorError::InvalidAppearance(*entity))?;
                if !value.valid()
                    || std::mem::discriminant(component) != std::mem::discriminant(value)
                {
                    return Err(EditorError::InvalidAppearance(*entity));
                }
                *component = *value;
            }
            EditorCommand::Rename { entity, name } => {
                self.validate_name(name)?;
                world
                    .get_mut::<Name>(*entity)
                    .ok_or(EditorError::MissingName(*entity))?
                    .0
                    .clone_from(name);
            }
            EditorCommand::Translate { entity, delta } => {
                let previous = translation(world, *entity)?;
                validate_translation(*entity, *delta)?;
                set_translation(world, *entity, previous + *delta)?;
            }
            EditorCommand::SetTranslation {
                entity,
                translation,
            } => set_translation(world, *entity, *translation)?,
            EditorCommand::SetTransform { entity, transform } => {
                if !transform.is_valid() {
                    return Err(EditorError::InvalidTransform(*entity));
                }
                *world
                    .get_mut::<Transform>(*entity)
                    .ok_or(EditorError::MissingTransform(*entity))? = *transform;
            }
            EditorCommand::SetVisible { entity, visible } => {
                world.insert(*entity, Visibility(*visible))?;
            }
            EditorCommand::SetVisibilityBatch(entries) => {
                validate_visibility_batch(world, entries)?;
                for &(entity, visible) in entries {
                    world
                        .get_mut::<Visibility>(entity)
                        .expect("validated visibility")
                        .0 = visible;
                }
            }
            EditorCommand::RemoveVisibility(entity) => {
                world.remove::<Visibility>(*entity)?;
            }
            EditorCommand::Delete(entity) => {
                // Validate before mutating: a corrupt edge must not authorize deletion.
                validate_hierarchy(world)?;
                despawn_recursive(world, *entity)?;
            }
        }
        Ok(())
    }

    fn validate_name(&self, name: &str) -> Result<(), EditorError> {
        if name.len() > self.limits.max_name_bytes {
            return Err(EditorError::NameTooLong {
                max_bytes: self.limits.max_name_bytes,
            });
        }
        Ok(())
    }

    fn clean_selection(&mut self, world: &World) {
        if self.selection.is_some_and(|entity| !world.contains(entity)) {
            self.selection = None;
        }
    }
}

fn validate_visibility_batch(world: &World, entries: &[(Entity, bool)]) -> Result<(), EditorError> {
    if entries.is_empty() || entries.len() > MAX_VISIBILITY_BATCH {
        return Err(EditorError::InvalidVisibilityBatch);
    }
    let mut seen = BTreeSet::new();
    if entries
        .iter()
        .any(|&(entity, _)| !seen.insert(entity) || world.get::<Visibility>(entity).is_none())
    {
        return Err(EditorError::InvalidVisibilityBatch);
    }
    Ok(())
}

fn ensure_alive(world: &World, entity: Entity) -> Result<(), EditorError> {
    if !world.contains(entity) {
        return Err(WorldError::EntityNotFound(entity).into());
    }
    Ok(())
}

fn validate_translation(entity: Entity, value: Vec3) -> Result<(), EditorError> {
    if !value.is_finite() {
        return Err(EditorError::NonFiniteTranslation(entity));
    }
    Ok(())
}

fn translation(world: &World, entity: Entity) -> Result<Vec3, EditorError> {
    let value = world
        .get::<Transform>(entity)
        .ok_or(EditorError::MissingTransform(entity))?
        .translation;
    validate_translation(entity, value)?;
    Ok(value)
}

fn set_translation(world: &mut World, entity: Entity, value: Vec3) -> Result<(), EditorError> {
    validate_translation(entity, value)?;
    world
        .get_mut::<Transform>(entity)
        .ok_or(EditorError::MissingTransform(entity))?
        .translation = value;
    Ok(())
}

fn translation_record(entity: Entity, previous: Vec3, next: Vec3) -> CommandRecord {
    CommandRecord {
        forward: EditorCommand::SetTranslation {
            entity,
            translation: next,
        },
        inverse: EditorCommand::SetTranslation {
            entity,
            translation: previous,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorCommand, EditorState};
    use extrem_ecs::World;
    use extrem_math::{Transform, Vec3};
    use extrem_scene::Name;

    #[test]
    fn editor_commands_can_be_undone_and_redone() {
        let mut world = World::new();
        let entity = world.spawn(Transform::default());
        world.insert(entity, Name::from("before")).expect("entity");
        let mut editor = EditorState::default();

        editor
            .apply(
                &mut world,
                EditorCommand::Translate {
                    entity,
                    delta: Vec3::new(2.0, 0.0, 0.0),
                },
            )
            .expect("translate");
        assert_eq!(world.get::<Transform>(entity).unwrap().translation.x, 2.0);

        // Undo translates back to 0
        editor.undo(&mut world).expect("undo");
        assert_eq!(world.get::<Transform>(entity).unwrap().translation.x, 0.0);

        // Redo replays forward translation to 2.0 (NOT -2.0!)
        editor.redo(&mut world).expect("redo");
        assert_eq!(world.get::<Transform>(entity).unwrap().translation.x, 2.0);
    }

    #[test]
    fn delete_clears_selection_if_selected_and_preserves_valid_selection() {
        let mut world = World::new();
        let e1 = world.spawn(Transform::default());
        let e2 = world.spawn(Transform::default());
        let mut editor = EditorState::default();

        editor
            .apply(&mut world, EditorCommand::Select(e1))
            .expect("select e1");
        assert_eq!(editor.selection, Some(e1));

        // Delete unselected e2 does not clear selection e1
        editor
            .apply(&mut world, EditorCommand::Delete(e2))
            .expect("delete e2");
        assert_eq!(editor.selection, Some(e1));

        // Delete selected e1 clears selection
        editor
            .apply(&mut world, EditorCommand::Delete(e1))
            .expect("delete e1");
        assert_eq!(editor.selection, None);
    }
}
