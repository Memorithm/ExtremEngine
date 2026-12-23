//! Voxel sculpting sessions with stroke-level undo.
//!
//! A stroke groups every brush dab between [`VoxelEditor::begin_stroke`] and
//! [`VoxelEditor::end_stroke`] into one history entry, so dragging the mouse across
//! the terrain undoes in one step. History is bounded by entry count and by
//! approximate memory. Undo and redo write voxels of loaded blocks only: a block
//! unloaded in between keeps whatever its stream saved, and the skipped voxels are
//! reported.

use std::collections::VecDeque;
use std::fmt;

use extrem_math::Vec3;
use extrem_voxel::{
    EditMode, EditRecord, EditReport, MesherKind, VoxelGenerator, VoxelTerrain, VoxelTool,
};

/// Bounds on retained voxel history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelEditorLimits {
    /// Maximum strokes kept for undo. Zero disables history, not editing.
    pub max_strokes: usize,
    /// Maximum approximate bytes kept across undo and redo.
    pub max_bytes: usize,
}

impl Default for VoxelEditorLimits {
    fn default() -> Self {
        Self {
            max_strokes: 64,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Brush volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VoxelShape {
    /// Ball of the given radius, in voxels.
    Sphere(f32),
    /// Cube of voxels within the given half extent around the centre voxel.
    Cube(i32),
}

/// Current tool: a brush volume and what it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelBrush {
    pub shape: VoxelShape,
    pub mode: EditMode,
}

impl Default for VoxelBrush {
    fn default() -> Self {
        Self {
            shape: VoxelShape::Sphere(2.5),
            mode: EditMode::Add(1),
        }
    }
}

/// Errors raised by voxel editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoxelEditError {
    NoActiveStroke,
    StrokeAlreadyActive,
    /// The brush size is not finite and positive, or the centre is not finite.
    InvalidBrush,
}

impl fmt::Display for VoxelEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveStroke => write!(f, "no voxel stroke is active"),
            Self::StrokeAlreadyActive => write!(f, "a voxel stroke is already active"),
            Self::InvalidBrush => write!(f, "invalid voxel brush"),
        }
    }
}

impl std::error::Error for VoxelEditError {}

/// Voxel sculpting session: active brush, current stroke and history.
#[derive(Debug, Default)]
pub struct VoxelEditor {
    pub brush: VoxelBrush,
    stroke: Option<EditRecord>,
    undo_stack: VecDeque<EditRecord>,
    redo_stack: VecDeque<EditRecord>,
    limits: VoxelEditorLimits,
}

impl VoxelEditor {
    pub fn with_limits(limits: VoxelEditorLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn limits(&self) -> VoxelEditorLimits {
        self.limits
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn is_stroking(&self) -> bool {
        self.stroke.is_some()
    }

    /// Drops history and any open stroke without touching the terrain. Call it when the
    /// terrain is replaced or edited outside the editor.
    pub fn clear_history(&mut self) {
        self.stroke = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn begin_stroke(&mut self) -> Result<(), VoxelEditError> {
        if self.stroke.is_some() {
            return Err(VoxelEditError::StrokeAlreadyActive);
        }
        self.stroke = Some(EditRecord::default());
        Ok(())
    }

    /// Applies the brush centred on a point in voxel space inside the active stroke.
    pub fn dab<G: VoxelGenerator>(
        &mut self,
        terrain: &mut VoxelTerrain<G>,
        center: Vec3,
    ) -> Result<EditReport, VoxelEditError> {
        let Some(stroke) = self.stroke.as_mut() else {
            return Err(VoxelEditError::NoActiveStroke);
        };
        if !center.is_finite() {
            return Err(VoxelEditError::InvalidBrush);
        }
        let mut tool = VoxelTool::recording(terrain.map_mut(), stroke);
        match self.brush.shape {
            VoxelShape::Sphere(radius) if radius.is_finite() && radius > 0.0 => {
                Ok(tool.sphere(center, radius, self.brush.mode))
            }
            VoxelShape::Cube(half) if half >= 0 => {
                let c = [center.x, center.y, center.z].map(|v| v.round() as i32);
                Ok(tool.aabb(c.map(|v| v - half), c.map(|v| v + half), self.brush.mode))
            }
            _ => Err(VoxelEditError::InvalidBrush),
        }
    }

    /// Applies the brush where a world-space picking ray meets the terrain. Adding is
    /// centred on an empty voxel in front of the surface, removing and painting on a solid
    /// voxel behind it. Returns the hit point in world units, or `None` on a miss.
    pub fn dab_ray<G: VoxelGenerator>(
        &mut self,
        terrain: &mut VoxelTerrain<G>,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> Result<Option<Vec3>, VoxelEditError> {
        if self.stroke.is_none() {
            return Err(VoxelEditError::NoActiveStroke);
        }
        let Some(hit) = terrain.raycast(origin, direction, max_distance) else {
            return Ok(None);
        };
        let adding = matches!(self.brush.mode, EditMode::Add(_));
        let target = match terrain.settings().mesher {
            MesherKind::Blocky if adding => hit.previous,
            MesherKind::Blocky => hit.voxel,
            // The smooth hit is a point on the zero crossing; step three quarters of a voxel
            // along the normal so that rounding lands on an empty sample (adding) or a solid
            // one (removing, painting) whatever the fractional position of the surface.
            MesherKind::Smooth => {
                let p = terrain.world_to_voxel(hit.point);
                let step = if adding { 0.75 } else { -0.75 };
                let q = p + hit.normal.normalized() * step;
                [q.x.round() as i32, q.y.round() as i32, q.z.round() as i32]
            }
        };
        let center = Vec3::new(target[0] as f32, target[1] as f32, target[2] as f32);
        self.dab(terrain, center)?;
        Ok(Some(hit.point))
    }

    /// Closes the stroke and records it. Returns whether anything changed.
    pub fn end_stroke(&mut self) -> Result<bool, VoxelEditError> {
        let stroke = self.stroke.take().ok_or(VoxelEditError::NoActiveStroke)?;
        if stroke.is_empty() {
            return Ok(false);
        }
        self.redo_stack.clear();
        self.push_undo(stroke);
        Ok(true)
    }

    /// Reverts the open stroke, if any, without recording it.
    pub fn cancel_stroke<G: VoxelGenerator>(&mut self, terrain: &mut VoxelTerrain<G>) {
        if let Some(stroke) = self.stroke.take() {
            stroke.revert(terrain.map_mut());
        }
    }

    /// Reverts the latest stroke. Returns `None` when there is nothing to undo.
    pub fn undo<G: VoxelGenerator>(
        &mut self,
        terrain: &mut VoxelTerrain<G>,
    ) -> Result<Option<EditReport>, VoxelEditError> {
        if self.stroke.is_some() {
            return Err(VoxelEditError::StrokeAlreadyActive);
        }
        let Some(record) = self.undo_stack.pop_back() else {
            return Ok(None);
        };
        let report = record.revert(terrain.map_mut());
        self.redo_stack.push_back(record);
        self.trim();
        Ok(Some(report))
    }

    /// Writes the latest undone stroke again. Returns `None` when there is nothing to redo.
    pub fn redo<G: VoxelGenerator>(
        &mut self,
        terrain: &mut VoxelTerrain<G>,
    ) -> Result<Option<EditReport>, VoxelEditError> {
        if self.stroke.is_some() {
            return Err(VoxelEditError::StrokeAlreadyActive);
        }
        let Some(record) = self.redo_stack.pop_back() else {
            return Ok(None);
        };
        let report = record.reapply(terrain.map_mut());
        self.push_undo(record);
        Ok(Some(report))
    }

    fn push_undo(&mut self, record: EditRecord) {
        if self.limits.max_strokes == 0 {
            return;
        }
        if self.undo_stack.len() == self.limits.max_strokes {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(record);
        self.trim();
    }

    /// Evicts the oldest entries until history fits the byte budget.
    fn trim(&mut self) {
        let mut total: usize = self
            .undo_stack
            .iter()
            .chain(&self.redo_stack)
            .map(EditRecord::approx_bytes)
            .sum();
        while total > self.limits.max_bytes {
            let evicted = if let Some(record) = self.undo_stack.pop_front() {
                record
            } else if let Some(record) = self.redo_stack.pop_front() {
                record
            } else {
                break;
            };
            total = total.saturating_sub(evicted.approx_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_voxel::generator::FlatGenerator;
    use extrem_voxel::{MesherKind, TerrainSettings};

    fn terrain() -> VoxelTerrain<FlatGenerator> {
        let settings = TerrainSettings {
            block_size_po2: 3,
            view_distance: 2,
            vertical_view_distance: 1,
            max_loads_per_update: 1000,
            max_meshes_per_update: 1000,
            mesher: MesherKind::Smooth,
            worker_threads: 1,
            ..TerrainSettings::default()
        };
        let mut terrain = VoxelTerrain::new(
            settings,
            FlatGenerator {
                height: 4.0,
                voxel_type: 1,
            },
        )
        .unwrap();
        terrain.update(Vec3::ZERO);
        terrain
    }

    fn snapshot(terrain: &VoxelTerrain<FlatGenerator>) -> Vec<(u16, u32)> {
        let map = terrain.map();
        let mut out = Vec::new();
        for z in -8..8 {
            for y in 0..12 {
                for x in -8..8 {
                    out.push((
                        map.voxel_type([x, y, z]).unwrap(),
                        map.sdf([x, y, z]).unwrap().to_bits(),
                    ));
                }
            }
        }
        out
    }

    #[test]
    fn a_stroke_of_many_dabs_undoes_and_redoes_in_one_step() {
        let mut terrain = terrain();
        let original = snapshot(&terrain);
        let mut editor = VoxelEditor {
            brush: VoxelBrush {
                shape: VoxelShape::Sphere(2.0),
                mode: EditMode::Remove,
            },
            ..VoxelEditor::default()
        };
        editor.begin_stroke().unwrap();
        for x in -3..=3 {
            let hit = editor
                .dab_ray(
                    &mut terrain,
                    Vec3::new(x as f32, 10.0, 0.0),
                    Vec3::new(0.0, -1.0, 0.0),
                    20.0,
                )
                .unwrap();
            assert!(hit.is_some());
        }
        assert!(editor.end_stroke().unwrap());
        let carved = snapshot(&terrain);
        assert_ne!(carved, original);
        assert_eq!(editor.undo_len(), 1);

        let report = editor.undo(&mut terrain).unwrap().unwrap();
        assert_eq!(report.skipped, 0);
        assert_eq!(snapshot(&terrain), original);
        assert!(terrain.map().dirty_blocks().next().is_some());
        editor.redo(&mut terrain).unwrap();
        assert_eq!(snapshot(&terrain), carved);
        assert_eq!((editor.undo_len(), editor.redo_len()), (1, 0));
    }

    #[test]
    fn adding_builds_in_front_of_the_surface_and_misses_change_nothing() {
        let mut terrain = terrain();
        let mut editor = VoxelEditor {
            brush: VoxelBrush {
                shape: VoxelShape::Cube(0),
                mode: EditMode::Add(7),
            },
            ..VoxelEditor::default()
        };
        editor.begin_stroke().unwrap();
        let miss = editor
            .dab_ray(
                &mut terrain,
                Vec3::new(0.0, 10.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                20.0,
            )
            .unwrap();
        assert!(miss.is_none());
        assert!(!editor.end_stroke().unwrap());
        assert_eq!(editor.undo_len(), 0);

        editor.begin_stroke().unwrap();
        editor
            .dab_ray(
                &mut terrain,
                Vec3::new(1.0, 10.0, 1.0),
                Vec3::new(0.0, -1.0, 0.0),
                20.0,
            )
            .unwrap()
            .unwrap();
        editor.end_stroke().unwrap();
        let map = terrain.map();
        let built: Vec<i32> = (0..12)
            .filter(|&y| map.voxel_type([1, y, 1]) == Some(7))
            .collect();
        assert_eq!(built.len(), 1);
        assert!(built[0] >= 4, "{built:?}");
    }

    #[test]
    fn strokes_are_exclusive_and_history_is_bounded() {
        let mut terrain = terrain();
        let mut editor = VoxelEditor::with_limits(VoxelEditorLimits {
            max_strokes: 2,
            max_bytes: usize::MAX,
        });
        assert_eq!(
            editor.dab(&mut terrain, Vec3::ZERO),
            Err(VoxelEditError::NoActiveStroke)
        );
        for i in 0..3 {
            editor.begin_stroke().unwrap();
            assert_eq!(
                editor.begin_stroke(),
                Err(VoxelEditError::StrokeAlreadyActive)
            );
            assert_eq!(
                editor.undo(&mut terrain),
                Err(VoxelEditError::StrokeAlreadyActive)
            );
            editor
                .dab(&mut terrain, Vec3::new(i as f32 * 4.0, 4.0, 0.0))
                .unwrap();
            editor.end_stroke().unwrap();
        }
        assert_eq!(editor.undo_len(), 2);

        editor.brush.shape = VoxelShape::Sphere(f32::NAN);
        editor.begin_stroke().unwrap();
        assert_eq!(
            editor.dab(&mut terrain, Vec3::ZERO),
            Err(VoxelEditError::InvalidBrush)
        );
        let before = snapshot(&terrain);
        editor.brush.shape = VoxelShape::Sphere(3.0);
        editor.dab(&mut terrain, Vec3::new(0.0, 4.0, 0.0)).unwrap();
        editor.cancel_stroke(&mut terrain);
        assert_eq!(snapshot(&terrain), before);
        assert!(!editor.is_stroking());

        let mut tiny = VoxelEditor::with_limits(VoxelEditorLimits {
            max_strokes: 8,
            max_bytes: 1,
        });
        tiny.begin_stroke().unwrap();
        tiny.dab(&mut terrain, Vec3::new(0.0, 4.0, 0.0)).unwrap();
        tiny.end_stroke().unwrap();
        assert_eq!(tiny.undo_len(), 0);
    }

    #[test]
    fn painting_one_smooth_voxel_targets_matter_not_the_empty_side() {
        let mut terrain = terrain();
        let mut editor = VoxelEditor {
            brush: VoxelBrush {
                shape: VoxelShape::Cube(0),
                mode: EditMode::Paint(7),
            },
            ..VoxelEditor::default()
        };
        for x in [0.0f32, 2.3, -2.45] {
            editor.begin_stroke().unwrap();
            editor
                .dab_ray(
                    &mut terrain,
                    Vec3::new(x, 10.0, 0.25),
                    Vec3::new(0.0, -1.0, 0.0),
                    20.0,
                )
                .unwrap()
                .unwrap();
            assert!(
                editor.end_stroke().unwrap(),
                "paint at x = {x} changed nothing"
            );
        }
        for x in [0, 2, -2] {
            assert_eq!(terrain.map().voxel_type([x, 3, 0]), Some(7));
        }

        editor.brush.mode = EditMode::Add(5);
        editor.begin_stroke().unwrap();
        editor
            .dab_ray(
                &mut terrain,
                Vec3::new(5.0, 10.0, 5.0),
                Vec3::new(0.0, -1.0, 0.0),
                20.0,
            )
            .unwrap()
            .unwrap();
        assert!(editor.end_stroke().unwrap());
        assert_eq!(terrain.map().voxel_type([5, 3, 5]), Some(1));
        assert!((4..6).any(|y| terrain.map().voxel_type([5, y, 5]) == Some(5)));
    }
}
