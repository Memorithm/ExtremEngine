//! Terrain sculpting and painting sessions with stroke-level undo.
//!
//! A stroke groups every brush dab between [`TerrainEditor::begin_stroke`]
//! and [`TerrainEditor::end_stroke`] into one history entry, so dragging
//! the mouse across the terrain undoes in one step. History is bounded by
//! entry count and by approximate memory.

use std::collections::VecDeque;
use std::fmt;

use extrem_math::Vec3;
use extrem_terrain::{Brush, BrushOp, EditRecord, Terrain, TerrainError};

/// Bounds on retained terrain history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainEditorLimits {
    /// Maximum strokes kept for undo. Zero disables history, not editing.
    pub max_strokes: usize,
    /// Maximum approximate bytes kept across undo and redo.
    pub max_bytes: usize,
}

impl Default for TerrainEditorLimits {
    fn default() -> Self {
        Self {
            max_strokes: 64,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Current tool: a brush shape and what it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainTool {
    pub brush: Brush,
    pub op: BrushOp,
}

impl Default for TerrainTool {
    fn default() -> Self {
        Self {
            brush: Brush::default(),
            op: BrushOp::Raise,
        }
    }
}

/// Errors raised by terrain editing.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainEditError {
    Terrain(TerrainError),
    NoActiveStroke,
    StrokeAlreadyActive,
}

impl fmt::Display for TerrainEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Terrain(error) => write!(f, "{error}"),
            Self::NoActiveStroke => write!(f, "no terrain stroke is active"),
            Self::StrokeAlreadyActive => write!(f, "a terrain stroke is already active"),
        }
    }
}

impl std::error::Error for TerrainEditError {}

impl From<TerrainError> for TerrainEditError {
    fn from(error: TerrainError) -> Self {
        Self::Terrain(error)
    }
}

/// Terrain editing session: active tool, current stroke and history.
#[derive(Debug, Default)]
pub struct TerrainEditor {
    pub tool: TerrainTool,
    stroke: Option<EditRecord>,
    undo_stack: VecDeque<EditRecord>,
    redo_stack: VecDeque<EditRecord>,
    limits: TerrainEditorLimits,
}

impl TerrainEditor {
    pub fn with_limits(limits: TerrainEditorLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn limits(&self) -> TerrainEditorLimits {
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

    /// Drops history and any open stroke without touching the terrain.
    /// Call it when the terrain is replaced or edited outside the editor.
    pub fn clear_history(&mut self) {
        self.stroke = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn begin_stroke(&mut self) -> Result<(), TerrainEditError> {
        if self.stroke.is_some() {
            return Err(TerrainEditError::StrokeAlreadyActive);
        }
        self.stroke = Some(EditRecord::default());
        Ok(())
    }

    /// Applies the current tool at a world X/Z position inside the active
    /// stroke.
    pub fn dab(&mut self, terrain: &mut Terrain, center: [f32; 2]) -> Result<(), TerrainEditError> {
        let Some(stroke) = self.stroke.as_mut() else {
            return Err(TerrainEditError::NoActiveStroke);
        };
        let record = terrain.apply_brush(center, &self.tool.brush, self.tool.op)?;
        stroke.append(record);
        Ok(())
    }

    /// Applies the current tool where a picking ray hits the surface.
    /// Returns the hit position, or `None` when the ray misses.
    pub fn dab_ray(
        &mut self,
        terrain: &mut Terrain,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> Result<Option<Vec3>, TerrainEditError> {
        if self.stroke.is_none() {
            return Err(TerrainEditError::NoActiveStroke);
        }
        let Some(hit) = terrain.raycast(origin, direction, max_distance) else {
            return Ok(None);
        };
        self.dab(terrain, [hit.position.x, hit.position.z])?;
        Ok(Some(hit.position))
    }

    /// Closes the stroke and records it. Returns whether anything changed.
    pub fn end_stroke(&mut self) -> Result<bool, TerrainEditError> {
        let stroke = self.stroke.take().ok_or(TerrainEditError::NoActiveStroke)?;
        if stroke.is_empty() {
            return Ok(false);
        }
        self.redo_stack.clear();
        self.push_undo(stroke);
        Ok(true)
    }

    /// Reverts the open stroke, if any, without recording it.
    pub fn cancel_stroke(&mut self, terrain: &mut Terrain) {
        if let Some(stroke) = self.stroke.take() {
            terrain.revert(&stroke);
        }
    }

    pub fn undo(&mut self, terrain: &mut Terrain) -> Result<bool, TerrainEditError> {
        if self.stroke.is_some() {
            return Err(TerrainEditError::StrokeAlreadyActive);
        }
        let Some(record) = self.undo_stack.pop_back() else {
            return Ok(false);
        };
        let redo = terrain.revert_with_inverse(&record);
        self.redo_stack.push_back(redo);
        self.trim();
        Ok(true)
    }

    pub fn redo(&mut self, terrain: &mut Terrain) -> Result<bool, TerrainEditError> {
        if self.stroke.is_some() {
            return Err(TerrainEditError::StrokeAlreadyActive);
        }
        let Some(record) = self.redo_stack.pop_back() else {
            return Ok(false);
        };
        let undo = terrain.revert_with_inverse(&record);
        self.push_undo(undo);
        Ok(true)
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
    use extrem_terrain::{Falloff, RegionCoord, TerrainConfig};

    fn terrain() -> Terrain {
        let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
        terrain.add_region(RegionCoord::new(0, 0)).unwrap();
        terrain
    }

    fn editor() -> TerrainEditor {
        TerrainEditor {
            tool: TerrainTool {
                brush: Brush {
                    radius: 3.0,
                    strength: 1.0,
                    falloff: Falloff::Smooth,
                    allocate_regions: false,
                },
                op: BrushOp::Raise,
            },
            ..TerrainEditor::default()
        }
    }

    #[test]
    fn a_stroke_of_many_dabs_undoes_and_redoes_in_one_step() {
        let mut terrain = terrain();
        let original = terrain.clone();
        let mut editor = editor();

        editor.begin_stroke().unwrap();
        for step in 0..10 {
            editor
                .dab(&mut terrain, [10.0 + step as f32, 10.0])
                .unwrap();
        }
        assert!(editor.end_stroke().unwrap());
        let sculpted = terrain.clone();
        assert_ne!(sculpted, original);
        assert_eq!(editor.undo_len(), 1);

        assert!(editor.undo(&mut terrain).unwrap());
        assert_eq!(terrain, original);
        assert!(editor.redo(&mut terrain).unwrap());
        assert_eq!(terrain, sculpted);
        assert!(editor.undo(&mut terrain).unwrap());
        assert_eq!(terrain, original);
        assert!(!editor.undo(&mut terrain).unwrap());
    }

    #[test]
    fn new_strokes_clear_redo_and_ray_dabs_hit_the_surface() {
        let mut terrain = terrain();
        let mut editor = editor();
        editor.begin_stroke().unwrap();
        let hit = editor
            .dab_ray(
                &mut terrain,
                Vec3::new(20.0, 50.0, 20.0),
                Vec3::new(0.0, -1.0, 0.0),
                100.0,
            )
            .unwrap()
            .unwrap();
        assert!((hit.x - 20.0).abs() < 1e-3 && hit.y.abs() < 1e-3);
        assert!(
            editor
                .dab_ray(
                    &mut terrain,
                    Vec3::new(20.0, 50.0, 20.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    100.0,
                )
                .unwrap()
                .is_none()
        );
        editor.end_stroke().unwrap();
        assert!(terrain.vertex_height(20, 20).unwrap() > 0.0);

        editor.undo(&mut terrain).unwrap();
        assert_eq!(editor.redo_len(), 1);
        editor.begin_stroke().unwrap();
        editor.dab(&mut terrain, [5.0, 5.0]).unwrap();
        editor.end_stroke().unwrap();
        assert_eq!(editor.redo_len(), 0);
    }

    #[test]
    fn misuse_and_limits_are_reported() {
        let mut terrain = terrain();
        let mut editor = editor();
        assert_eq!(
            editor.dab(&mut terrain, [1.0, 1.0]),
            Err(TerrainEditError::NoActiveStroke)
        );
        assert_eq!(editor.end_stroke(), Err(TerrainEditError::NoActiveStroke));
        editor.begin_stroke().unwrap();
        assert_eq!(
            editor.begin_stroke(),
            Err(TerrainEditError::StrokeAlreadyActive)
        );
        // Strokes over empty space record nothing.
        editor.dab(&mut terrain, [-500.0, -500.0]).unwrap();
        assert!(!editor.end_stroke().unwrap());

        // Cancel reverts the open stroke.
        let original = terrain.clone();
        editor.begin_stroke().unwrap();
        editor.dab(&mut terrain, [9.0, 9.0]).unwrap();
        editor.cancel_stroke(&mut terrain);
        assert_eq!(terrain, original);
        assert_eq!(editor.undo_len(), 0);

        let mut tiny = TerrainEditor::with_limits(TerrainEditorLimits {
            max_strokes: 2,
            max_bytes: usize::MAX,
        });
        tiny.tool = editor.tool;
        for step in 0..4 {
            tiny.begin_stroke().unwrap();
            tiny.dab(&mut terrain, [10.0 + step as f32 * 8.0, 10.0])
                .unwrap();
            tiny.end_stroke().unwrap();
        }
        assert_eq!(tiny.undo_len(), 2);

        let mut budget = TerrainEditor::with_limits(TerrainEditorLimits {
            max_strokes: 100,
            max_bytes: 1,
        });
        budget.tool = editor.tool;
        budget.begin_stroke().unwrap();
        budget.dab(&mut terrain, [30.0, 30.0]).unwrap();
        budget.end_stroke().unwrap();
        assert_eq!(budget.undo_len(), 0);
    }
}
