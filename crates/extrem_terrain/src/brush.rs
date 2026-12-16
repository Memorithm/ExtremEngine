//! Sculpting and painting brushes with reversible edit records.
//!
//! [`Terrain::apply_brush`] modifies every vertex inside a circular brush
//! and returns an [`EditRecord`] holding the previous values, which
//! [`Terrain::revert`] restores. Editors build undo stacks from these
//! records; games can use the same calls for runtime deformation.

use std::collections::BTreeSet;

use crate::{Region, RegionCoord, Terrain, TerrainError, VertexColor, VertexData};

/// Largest brush radius, in vertices, accepted by [`Terrain::apply_brush`].
pub const MAX_BRUSH_RADIUS_VERTICES: f32 = 2048.0;

/// How the brush weight decays from the centre (1) to the rim.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Falloff {
    /// Full weight everywhere inside the radius.
    Constant,
    /// Weight decreases linearly to zero at the rim.
    Linear,
    /// Weight follows a smooth S-curve to zero at the rim.
    #[default]
    Smooth,
}

impl Falloff {
    /// Weight at normalized distance `d` in `0.0..=1.0`.
    pub fn weight(self, d: f32) -> f32 {
        let d = d.clamp(0.0, 1.0);
        match self {
            Self::Constant => 1.0,
            Self::Linear => 1.0 - d,
            Self::Smooth => 1.0 - d * d * (3.0 - 2.0 * d),
        }
    }
}

/// Circular brush shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// World-space radius.
    pub radius: f32,
    /// Operation strength. Its unit depends on the operation: world units
    /// per application for raise/lower, a `0..=1` blend factor otherwise.
    pub strength: f32,
    pub falloff: Falloff,
    /// Allocate missing regions under the brush instead of skipping them.
    pub allocate_regions: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            radius: 8.0,
            strength: 0.5,
            falloff: Falloff::Smooth,
            allocate_regions: false,
        }
    }
}

/// What a brush application does to each vertex it covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BrushOp {
    /// Adds `strength * weight` to the height.
    Raise,
    /// Subtracts `strength * weight` from the height.
    Lower,
    /// Moves heights toward a target height.
    Flatten { height: f32 },
    /// Moves heights toward the average of their 3x3 neighbourhood.
    Smooth,
    /// Sets the base texture layer and fades the overlay out.
    PaintBase { texture: u8 },
    /// Sets the overlay texture layer and fades it in.
    SprayOverlay { texture: u8 },
    /// Moves the vertex tint toward a colour.
    Tint { color: VertexColor },
    /// Cuts or fills holes.
    SetHole(bool),
    /// Marks vertices as usable (or not) by navigation mesh generation.
    SetNavigable(bool),
    /// Switches between automatic and manual texturing.
    SetAutomatic(bool),
}

/// Previous state of every vertex touched by one or more brush
/// applications.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditRecord {
    pub previous: Vec<(i64, i64, VertexData)>,
    /// Regions that the edit allocated and that [`Terrain::revert`] removes.
    pub allocated: Vec<RegionCoord>,
    /// Whole regions that [`Terrain::revert`] puts back (used when undoing
    /// an undo that removed allocated regions).
    pub removed: Vec<Region>,
}

impl EditRecord {
    pub fn is_empty(&self) -> bool {
        self.previous.is_empty() && self.allocated.is_empty() && self.removed.is_empty()
    }

    /// Appends a later edit so both are reverted together, later first.
    pub fn append(&mut self, mut later: EditRecord) {
        self.previous.append(&mut later.previous);
        self.allocated.append(&mut later.allocated);
        self.removed.append(&mut later.removed);
    }

    /// Approximate heap footprint, for bounding undo history.
    pub fn approx_bytes(&self) -> usize {
        let vertex = std::mem::size_of::<(i64, i64, VertexData)>();
        let regions: usize = self
            .removed
            .iter()
            .map(|region| {
                let count = (region.size() as usize).pow(2);
                count * (4 + 4 + 4)
            })
            .sum();
        self.previous.len() * vertex
            + self.allocated.len() * std::mem::size_of::<RegionCoord>()
            + regions
    }

    /// Regions whose data changed, for GPU upload or collision rebuild.
    pub fn touched_regions(&self, terrain: &Terrain) -> BTreeSet<RegionCoord> {
        self.previous
            .iter()
            .filter_map(|&(gx, gz, _)| terrain.config().locate_vertex(gx, gz))
            .map(|(coord, _, _)| coord)
            .chain(self.allocated.iter().copied())
            .collect()
    }
}

impl Terrain {
    /// Applies a brush centred on world position `(x, z)`.
    pub fn apply_brush(
        &mut self,
        center: [f32; 2],
        brush: &Brush,
        op: BrushOp,
    ) -> Result<EditRecord, TerrainError> {
        let spacing = self.config().vertex_spacing();
        if !center[0].is_finite()
            || !center[1].is_finite()
            || !brush.radius.is_finite()
            || !brush.strength.is_finite()
            || brush.radius <= 0.0
        {
            return Err(TerrainError::NonFiniteValue);
        }
        if let BrushOp::Flatten { height } = op {
            if !height.is_finite() {
                return Err(TerrainError::NonFiniteValue);
            }
        }
        let radius_vertices = brush.radius / spacing;
        if radius_vertices > MAX_BRUSH_RADIUS_VERTICES {
            return Err(TerrainError::CoordinateOutOfRange);
        }

        let (cx, cz) = (center[0] / spacing, center[1] / spacing);
        let reach = radius_vertices.ceil() as i64;
        let (base_x, base_z) = self
            .config()
            .world_to_vertex_floor(center[0], center[1])
            .ok_or(TerrainError::CoordinateOutOfRange)?;

        // Collect covered vertices and their weights first, so smoothing
        // reads a consistent snapshot.
        let mut record = EditRecord::default();
        let mut targets: Vec<(i64, i64, f32)> = Vec::new();
        for gz in (base_z - reach)..=(base_z + reach + 1) {
            for gx in (base_x - reach)..=(base_x + reach + 1) {
                let dx = gx as f32 - cx;
                let dz = gz as f32 - cz;
                let distance = (dx * dx + dz * dz).sqrt() / radius_vertices;
                if distance > 1.0 {
                    continue;
                }
                let Some((coord, _, _)) = self.config().locate_vertex(gx, gz) else {
                    continue;
                };
                if !self.has_region(coord) {
                    if !brush.allocate_regions {
                        continue;
                    }
                    self.ensure_region(coord)?;
                    record.allocated.push(coord);
                }
                targets.push((gx, gz, brush.falloff.weight(distance)));
            }
        }

        let mut updates: Vec<(i64, i64, VertexData)> = Vec::with_capacity(targets.len());
        for &(gx, gz, weight) in &targets {
            let Some(before) = self.vertex(gx, gz) else {
                continue;
            };
            let after = self.brush_vertex(gx, gz, before, weight, brush.strength, op);
            if !after.height.is_finite() {
                return Err(TerrainError::NonFiniteValue);
            }
            if after != before {
                updates.push((gx, gz, after));
                record.previous.push((gx, gz, before));
            }
        }
        for (gx, gz, data) in updates {
            self.set_vertex(gx, gz, data)?;
        }
        Ok(record)
    }

    fn brush_vertex(
        &self,
        gx: i64,
        gz: i64,
        mut data: VertexData,
        weight: f32,
        strength: f32,
        op: BrushOp,
    ) -> VertexData {
        let amount = (strength * weight).clamp(0.0, 1.0);
        match op {
            BrushOp::Raise => data.height += strength * weight,
            BrushOp::Lower => data.height -= strength * weight,
            BrushOp::Flatten { height } => data.height += (height - data.height) * amount,
            BrushOp::Smooth => {
                let mut sum = 0.0;
                let mut count = 0.0;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        if let Some(height) = self.vertex_height(gx + dx, gz + dz) {
                            sum += height;
                            count += 1.0;
                        }
                    }
                }
                if count > 0.0 {
                    data.height += (sum / count - data.height) * amount;
                }
            }
            BrushOp::PaintBase { texture } => {
                let blend = f32::from(data.control.blend()) * (1.0 - amount);
                data.control = data
                    .control
                    .with_base_texture(texture)
                    .with_blend(blend.round() as u8)
                    .with_automatic(false);
            }
            BrushOp::SprayOverlay { texture } => {
                let blend = f32::from(data.control.blend()) + 255.0 * amount;
                data.control = data
                    .control
                    .with_overlay_texture(texture)
                    .with_blend(blend.round().min(255.0) as u8)
                    .with_automatic(false);
            }
            BrushOp::Tint { color } => {
                for (channel, target) in data.color.iter_mut().zip(color) {
                    let value = f32::from(*channel);
                    *channel = (value + (f32::from(target) - value) * amount).round() as u8;
                }
            }
            BrushOp::SetHole(on) => data.control = data.control.with_hole(on),
            BrushOp::SetNavigable(on) => data.control = data.control.with_navigable(on),
            BrushOp::SetAutomatic(on) => data.control = data.control.with_automatic(on),
        }
        data
    }

    /// Restores the state captured by an [`EditRecord`]. Records must be
    /// reverted in reverse order of application.
    pub fn revert(&mut self, record: &EditRecord) {
        for region in &record.removed {
            // Regions in a record were validated when captured.
            let _ = self.insert_region(region.clone());
        }
        for &(gx, gz, data) in record.previous.iter().rev() {
            // Vertices of allocated regions are discarded below anyway.
            let _ = self.set_vertex(gx, gz, data);
        }
        for coord in &record.allocated {
            self.remove_region(*coord);
        }
    }

    /// Reverts a record and returns the record that re-applies it, so
    /// editors can implement redo without replaying brush maths.
    pub fn revert_with_inverse(&mut self, record: &EditRecord) -> EditRecord {
        let allocated: BTreeSet<RegionCoord> = record.allocated.iter().copied().collect();
        let mut inverse = EditRecord {
            removed: allocated
                .iter()
                .filter_map(|coord| self.region(*coord).cloned())
                .collect(),
            allocated: record.removed.iter().map(Region::coord).collect(),
            previous: Vec::new(),
        };
        let mut seen = BTreeSet::new();
        for &(gx, gz, _) in &record.previous {
            let in_allocated = self
                .config()
                .locate_vertex(gx, gz)
                .is_some_and(|(coord, _, _)| allocated.contains(&coord));
            if in_allocated || !seen.insert((gx, gz)) {
                continue;
            }
            if let Some(current) = self.vertex(gx, gz) {
                inverse.previous.push((gx, gz, current));
            }
        }
        self.revert(record);
        inverse
    }
}
