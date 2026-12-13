//! Backend-neutral extraction of the existing camera/translation command stream.
use extrem_ecs::{Entity, World};
use extrem_math::{Mat4, Transform, Vec3};
use extrem_render::{RenderBackend, RenderCommand};
use extrem_scene::{Camera, CameraPriority, GlobalTransform, is_hierarchically_visible};
use std::cmp::Reverse;

/// Work observed during one extraction, not elapsed time or allocator telemetry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderExtractionStats {
    /// Active cameras that have a global or local transform.
    pub eligible_cameras: usize,
    /// Highest camera priority, then lowest eligible entity ID.
    pub selected_camera: Option<Entity>,
    /// Actual calls to camera view-projection construction (zero or one).
    pub camera_matrices: usize,
    /// Translation commands, excluding the optional camera command.
    pub transform_commands: usize,
    /// Retained capacity in `(Entity, Vec3)` entries, not bytes or allocations.
    pub scratch_capacity: usize,
}

/// Reusable scratch for the current renderer's camera/translation contract.
///
/// Each call rereads the World. Global transforms take precedence over locals;
/// global-only entities remain visible to extraction. Commands are submitted in
/// ascending entity order after the selected camera, exactly as in the old path.
/// This does not add visibility filtering, mesh rendering or numeric validation.
///
/// # Examples
///
/// ```
/// use extrem_ecs::World;
/// use extrem_engine::RenderExtractor;
/// use extrem_math::Transform;
/// use extrem_render::{FrameInfo, NullRenderer, RenderBackend};
///
/// let mut world = World::new();
/// world.try_spawn(Transform::IDENTITY)?;
/// let mut extractor = RenderExtractor::default();
/// let mut renderer = NullRenderer::default();
/// renderer.begin_frame(FrameInfo { index: 1, delta_seconds: 0.0 });
/// let stats = extractor.submit(&world, 1.0, &mut renderer);
/// assert_eq!(stats.transform_commands, 1);
/// assert_eq!(renderer.end_frame().submitted_commands, 1);
/// # Ok::<(), extrem_ecs::WorldError>(())
/// ```
#[derive(Debug, Default)]
pub struct RenderExtractor {
    translations: Vec<(Entity, Vec3)>,
}

impl RenderExtractor {
    /// Extracts and submits without beginning/ending a backend frame.
    ///
    /// Selects a camera before constructing its matrix, avoiding computations for
    /// discarded candidates. Sorting uses unique Entity keys, so an unstable sort
    /// preserves the old observable order without a stable-sort scratch buffer.
    /// Backend panics, allocation failure and invalid numerics are not intercepted.
    pub fn submit<R: RenderBackend>(
        &mut self,
        world: &World,
        aspect: f32,
        renderer: &mut R,
    ) -> RenderExtractionStats {
        self.submit_filtered(world, aspect, renderer, false)
    }

    pub(crate) fn submit_visible<R: RenderBackend>(
        &mut self,
        world: &World,
        aspect: f32,
        renderer: &mut R,
    ) -> RenderExtractionStats {
        self.submit_filtered(world, aspect, renderer, true)
    }

    fn submit_filtered<R: RenderBackend>(
        &mut self,
        world: &World,
        aspect: f32,
        renderer: &mut R,
        visible_only: bool,
    ) -> RenderExtractionStats {
        self.translations.clear();
        let mut stats = RenderExtractionStats::default();
        let selected = active_camera(world, &mut stats.eligible_cameras);
        if let Some((entity, camera, transform)) = selected {
            stats.selected_camera = Some(entity);
            let view_projection = camera.view_projection(transform, aspect);
            stats.camera_matrices += 1;
            renderer.submit(RenderCommand::SetCamera {
                entity,
                view_projection,
                world_position: transform.translation,
            });
        }

        self.translations.extend(
            world
                .iter::<GlobalTransform>()
                .map(|(entity, global)| (entity, global.0.translation)),
        );
        self.translations.extend(
            world
                .iter::<Transform>()
                .filter(|(entity, _)| world.get::<GlobalTransform>(*entity).is_none())
                .map(|(entity, local)| (entity, local.translation)),
        );
        if visible_only {
            self.translations
                .retain(|(entity, _)| is_hierarchically_visible(world, *entity));
        }
        // Each component map has unique Entity keys, and the two sets are disjoint.
        self.translations
            .sort_unstable_by_key(|(entity, _)| *entity);
        stats.transform_commands = self.translations.len();
        for &(entity, translation) in &self.translations {
            renderer.submit(RenderCommand::Transform {
                entity,
                translation,
            });
        }
        stats.scratch_capacity = self.translations.capacity();
        stats
    }

    /// Retained entry capacity; this is not an allocation-count measurement.
    pub fn scratch_capacity(&self) -> usize {
        self.translations.capacity()
    }

    /// Drops retained scratch, without promising an operating-system RSS reduction.
    pub fn release_memory(&mut self) {
        self.translations = Vec::new();
    }
}

fn active_camera(world: &World, eligible: &mut usize) -> Option<(Entity, Camera, Transform)> {
    let mut selected: Option<(Entity, Camera, Transform)> = None;
    let mut best = None;
    for (entity, camera) in world.iter::<Camera>() {
        if !camera.active {
            continue;
        }
        let transform = world
            .get::<GlobalTransform>(entity)
            .map(|global| global.0)
            .or_else(|| world.get::<Transform>(entity).copied());
        let Some(transform) = transform else {
            continue;
        };
        *eligible += 1;
        let priority = world
            .get::<CameraPriority>(entity)
            .copied()
            .unwrap_or_default();
        if Some((priority, Reverse(entity))) > best {
            best = Some((priority, Reverse(entity)));
            selected = Some((entity, *camera, transform));
        }
    }
    selected
}

pub fn select_camera(world: &World, aspect: f32) -> Option<(Entity, Mat4)> {
    let (entity, camera, transform) = active_camera(world, &mut 0)?;
    Some((entity, camera.view_projection(transform, aspect)))
}

/// Returns the visible command stream without requiring a graphics device.
pub fn extract_transforms(world: &World) -> Vec<RenderCommand> {
    let mut commands: Vec<_> = world
        .iter::<GlobalTransform>()
        .map(|(id, global)| (id, global.0.translation))
        .chain(
            world
                .iter::<Transform>()
                .filter(|(id, _)| world.get::<GlobalTransform>(*id).is_none())
                .map(|(id, local)| (id, local.translation)),
        )
        .filter(|(id, _)| is_hierarchically_visible(world, *id))
        .collect();
    commands.sort_unstable_by_key(|(id, _)| *id);
    commands
        .into_iter()
        .map(|(entity, translation)| RenderCommand::Transform {
            entity,
            translation,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{extract_transforms, select_camera};
    use extrem_ecs::World;
    use extrem_math::Transform;
    use extrem_render::RenderCommand;
    use extrem_scene::{Camera, CameraPriority, Visibility};

    #[test]
    fn higher_priority_camera_wins() {
        let mut world = World::new();
        let low = world.spawn(Transform::IDENTITY);
        let high = world.spawn(Transform::IDENTITY);
        world.insert(low, Camera::default()).expect("cam");
        world.insert(high, Camera::default()).expect("cam");
        world.insert(high, CameraPriority(10)).expect("priority");
        let selected = select_camera(&world, 1.0).expect("camera");
        assert_eq!(selected.0, high);
        assert!(low < high);
    }

    #[test]
    fn hidden_entities_are_not_extracted() {
        let mut world = World::new();
        let visible = world.spawn(Transform::IDENTITY);
        let hidden = world.spawn(Transform::IDENTITY);
        world.insert(hidden, Visibility(false)).expect("hide");
        let commands = extract_transforms(&world);
        assert_eq!(commands.len(), 1);
        match commands[0] {
            RenderCommand::Transform { entity, .. } => assert_eq!(entity, visible),
            _ => panic!("expected transform command"),
        }
    }
}
