//! Painted placement of repeated meshes (grass, rocks, trees) on terrain.
//!
//! Instances are grouped by mesh layer and by square world cells so that
//! renderers can stream nearby cells and editors can rebuild only what a
//! brush touched. Scattering is deterministic: the same seed, brush and
//! terrain always produce the same instances.

use std::collections::BTreeMap;

use extrem_math::Vec3;
use serde::{Deserialize, Serialize};

use crate::{Terrain, TerrainError};

/// Upper bound on instances held by one [`Instancer`].
pub const MAX_INSTANCES: usize = 4_000_000;
/// Upper bound on candidate points examined by one scatter call.
pub const MAX_SCATTER_CANDIDATES: usize = 1_000_000;

/// Mesh layer identifier chosen by the game (index into its mesh table).
pub type InstanceLayer = u16;

/// Placement of one instance.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct InstanceTransform {
    pub position: Vec3,
    /// Rotation around +Y, in radians.
    pub yaw: f32,
    /// Uniform scale.
    pub scale: f32,
    /// sRGB-encoded tint multiplier.
    pub tint: [u8; 4],
}

/// How a scatter brush places instances.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterSettings {
    /// Target instances per square world unit.
    pub density: f32,
    /// Fraction of candidate points kept, `0..=1`.
    pub coverage: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    pub random_yaw: bool,
    /// Instances are only placed where the surface normal's Y component is
    /// at least this value (`0` accepts vertical cliffs, `1` only flat).
    pub min_normal_y: f32,
    /// Vertical offset added to the surface height.
    pub height_offset: f32,
    /// Only vertices flagged navigable receive instances when set (keeps
    /// paths clear when navigation flags mark roads as non-navigable, or
    /// the reverse, depending on the game's convention).
    pub navigable_only: bool,
    pub seed: u64,
}

impl Default for ScatterSettings {
    fn default() -> Self {
        Self {
            density: 0.5,
            coverage: 1.0,
            min_scale: 0.8,
            max_scale: 1.2,
            random_yaw: true,
            min_normal_y: 0.7,
            height_offset: 0.0,
            navigable_only: false,
            seed: 0x5EED,
        }
    }
}

impl ScatterSettings {
    fn validate(&self) -> Result<(), TerrainError> {
        let finite = [
            self.density,
            self.coverage,
            self.min_scale,
            self.max_scale,
            self.min_normal_y,
            self.height_offset,
        ]
        .iter()
        .all(|value| value.is_finite());
        if !finite
            || self.density <= 0.0
            || !(0.0..=1.0).contains(&self.coverage)
            || self.min_scale <= 0.0
            || self.max_scale < self.min_scale
        {
            return Err(TerrainError::NonFiniteValue);
        }
        Ok(())
    }
}

/// Key of an instance cell.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct InstanceCell {
    pub layer: InstanceLayer,
    pub x: i32,
    pub z: i32,
}

/// Instances of every layer, bucketed by world cell.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Instancer {
    cell_size: f32,
    cells: BTreeMap<InstanceCell, Vec<InstanceTransform>>,
    #[serde(skip)]
    revisions: BTreeMap<InstanceCell, u64>,
    #[serde(skip)]
    next_revision: u64,
    count: usize,
}

impl Default for Instancer {
    fn default() -> Self {
        Self {
            cell_size: 32.0,
            cells: BTreeMap::new(),
            revisions: BTreeMap::new(),
            next_revision: 0,
            count: 0,
        }
    }
}

impl Instancer {
    pub fn new(cell_size: f32) -> Result<Self, TerrainError> {
        if !cell_size.is_finite() || cell_size < 1.0 {
            return Err(TerrainError::NonFiniteValue);
        }
        Ok(Self {
            cell_size,
            ..Self::default()
        })
    }

    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Change counter of a cell; `None` once it is empty or never existed.
    pub fn cell_revision(&self, cell: InstanceCell) -> Option<u64> {
        self.revisions.get(&cell).copied()
    }

    pub fn cell(&self, cell: InstanceCell) -> &[InstanceTransform] {
        self.cells.get(&cell).map_or(&[], Vec::as_slice)
    }

    /// Non-empty cells in deterministic order.
    pub fn cells(&self) -> impl Iterator<Item = (InstanceCell, &[InstanceTransform])> {
        self.cells
            .iter()
            .map(|(cell, items)| (*cell, items.as_slice()))
    }

    /// Non-empty cells overlapping a world X/Z rectangle.
    pub fn cells_in(
        &self,
        min: [f32; 2],
        max: [f32; 2],
    ) -> impl Iterator<Item = (InstanceCell, &[InstanceTransform])> {
        let lo = self.cell_coords(min[0], min[1]);
        let hi = self.cell_coords(max[0], max[1]);
        self.cells().filter(move |(cell, _)| {
            (lo.0..=hi.0).contains(&cell.x) && (lo.1..=hi.1).contains(&cell.z)
        })
    }

    fn cell_coords(&self, x: f32, z: f32) -> (i32, i32) {
        let clamp = |v: f32| {
            (v / self.cell_size)
                .floor()
                .clamp(i32::MIN as f32, i32::MAX as f32) as i32
        };
        (clamp(x), clamp(z))
    }

    fn touch(&mut self, cell: InstanceCell) {
        self.next_revision += 1;
        if self.cells.get(&cell).is_some_and(|items| !items.is_empty()) {
            self.revisions.insert(cell, self.next_revision);
        } else {
            self.cells.remove(&cell);
            self.revisions.remove(&cell);
        }
    }

    /// Adds one instance, keyed by its position.
    pub fn insert(
        &mut self,
        layer: InstanceLayer,
        instance: InstanceTransform,
    ) -> Result<InstanceCell, TerrainError> {
        if !instance.position.is_finite()
            || !instance.yaw.is_finite()
            || !instance.scale.is_finite()
        {
            return Err(TerrainError::NonFiniteValue);
        }
        if self.count >= MAX_INSTANCES {
            return Err(TerrainError::GeometryTooLarge);
        }
        let (x, z) = self.cell_coords(instance.position.x, instance.position.z);
        let cell = InstanceCell { layer, x, z };
        self.cells.entry(cell).or_default().push(instance);
        self.count += 1;
        self.touch(cell);
        Ok(cell)
    }

    /// Scatters instances of `layer` inside a world-space circle.
    ///
    /// Candidates come from a jittered grid whose pitch follows
    /// `settings.density`; a candidate is rejected over holes, missing
    /// terrain, steep slopes, filtered navigability, or when an instance
    /// of the same layer already lies closer than half the pitch. Returns
    /// the number of instances added.
    pub fn scatter(
        &mut self,
        terrain: &Terrain,
        center: [f32; 2],
        radius: f32,
        layer: InstanceLayer,
        settings: &ScatterSettings,
    ) -> Result<usize, TerrainError> {
        settings.validate()?;
        if !center[0].is_finite() || !center[1].is_finite() || !radius.is_finite() || radius <= 0.0
        {
            return Err(TerrainError::NonFiniteValue);
        }
        let pitch = settings.density.recip().sqrt();
        let reach = (radius / pitch).ceil();
        if (2.0 * reach + 1.0).powi(2) > MAX_SCATTER_CANDIDATES as f32 {
            return Err(TerrainError::GeometryTooLarge);
        }
        let reach = reach as i64;
        let base_x = (center[0] / pitch).round() as i64;
        let base_z = (center[1] / pitch).round() as i64;
        let min_distance_sq = (0.5 * pitch).powi(2);
        let mut added = 0;
        for j in (base_z - reach)..=(base_z + reach) {
            for i in (base_x - reach)..=(base_x + reach) {
                let mut rng = Rng::new(settings.seed, layer, i, j);
                let x = (i as f32 + rng.next_f32() - 0.5) * pitch;
                let z = (j as f32 + rng.next_f32() - 0.5) * pitch;
                let keep = rng.next_f32();
                let scale_t = rng.next_f32();
                let yaw_t = rng.next_f32();
                let dx = x - center[0];
                let dz = z - center[1];
                if dx * dx + dz * dz > radius * radius || keep >= settings.coverage {
                    continue;
                }
                let (Some(height), Some(normal)) =
                    (terrain.height_at(x, z), terrain.normal_at(x, z))
                else {
                    continue;
                };
                if normal.y < settings.min_normal_y {
                    continue;
                }
                if settings.navigable_only
                    && !terrain
                        .control_at(x, z)
                        .is_some_and(|control| control.is_navigable())
                {
                    continue;
                }
                if self.has_neighbour(layer, x, z, min_distance_sq) {
                    continue;
                }
                let instance = InstanceTransform {
                    position: Vec3::new(x, height + settings.height_offset, z),
                    yaw: if settings.random_yaw {
                        yaw_t * std::f32::consts::TAU
                    } else {
                        0.0
                    },
                    scale: settings.min_scale + (settings.max_scale - settings.min_scale) * scale_t,
                    tint: [255; 4],
                };
                self.insert(layer, instance)?;
                added += 1;
            }
        }
        Ok(added)
    }

    fn has_neighbour(&self, layer: InstanceLayer, x: f32, z: f32, distance_sq: f32) -> bool {
        let (cx, cz) = self.cell_coords(x, z);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let cell = InstanceCell {
                    layer,
                    x: cx.saturating_add(dx),
                    z: cz.saturating_add(dz),
                };
                if self.cell(cell).iter().any(|other| {
                    let ox = other.position.x - x;
                    let oz = other.position.z - z;
                    ox * ox + oz * oz < distance_sq
                }) {
                    return true;
                }
            }
        }
        false
    }

    /// Removes instances inside a circle. `layer` limits removal to one
    /// layer; `fraction` (`0..=1`) thins instead of clearing, keeping the
    /// choice deterministic per instance. Returns the number removed.
    pub fn erase(
        &mut self,
        center: [f32; 2],
        radius: f32,
        layer: Option<InstanceLayer>,
        fraction: f32,
    ) -> Result<usize, TerrainError> {
        if !center[0].is_finite()
            || !center[1].is_finite()
            || !radius.is_finite()
            || !fraction.is_finite()
        {
            return Err(TerrainError::NonFiniteValue);
        }
        let fraction = fraction.clamp(0.0, 1.0);
        let lo = self.cell_coords(center[0] - radius, center[1] - radius);
        let hi = self.cell_coords(center[0] + radius, center[1] + radius);
        let targets: Vec<InstanceCell> = self
            .cells
            .keys()
            .filter(|cell| {
                layer.is_none_or(|layer| cell.layer == layer)
                    && (lo.0..=hi.0).contains(&cell.x)
                    && (lo.1..=hi.1).contains(&cell.z)
            })
            .copied()
            .collect();
        let mut removed = 0;
        for cell in targets {
            let Some(items) = self.cells.get_mut(&cell) else {
                continue;
            };
            let before = items.len();
            items.retain(|item| {
                let dx = item.position.x - center[0];
                let dz = item.position.z - center[1];
                let inside = dx * dx + dz * dz <= radius * radius;
                !(inside && instance_hash(item) < fraction)
            });
            let gone = before - items.len();
            if gone > 0 {
                removed += gone;
                self.count -= gone;
                self.touch(cell);
            }
        }
        Ok(removed)
    }

    /// Re-projects instances inside a world rectangle onto the terrain,
    /// keeping each one's offset above the old surface, and removes those
    /// now over holes or missing terrain. Call after sculpting. Returns the
    /// number of instances removed.
    pub fn snap_to_terrain(
        &mut self,
        terrain: &Terrain,
        previous: &Terrain,
        min: [f32; 2],
        max: [f32; 2],
    ) -> usize {
        let lo = self.cell_coords(min[0], min[1]);
        let hi = self.cell_coords(max[0], max[1]);
        let targets: Vec<InstanceCell> = self
            .cells
            .keys()
            .filter(|cell| (lo.0..=hi.0).contains(&cell.x) && (lo.1..=hi.1).contains(&cell.z))
            .copied()
            .collect();
        let mut removed = 0;
        for cell in targets {
            let Some(items) = self.cells.get_mut(&cell) else {
                continue;
            };
            let before = items.len();
            let mut changed = false;
            items.retain_mut(|item| {
                let (x, z) = (item.position.x, item.position.z);
                let Some(height) = terrain.height_at(x, z) else {
                    return false;
                };
                let offset = previous
                    .height_at(x, z)
                    .map_or(0.0, |old| item.position.y - old);
                let y = height + offset;
                if y != item.position.y {
                    item.position.y = y;
                    changed = true;
                }
                true
            });
            let gone = before - items.len();
            removed += gone;
            self.count -= gone;
            if changed || gone > 0 {
                self.touch(cell);
            }
        }
        removed
    }

    /// Restores revision bookkeeping after deserialization and checks
    /// every value, rejecting corrupt documents.
    pub fn validated(mut self) -> Result<Self, TerrainError> {
        if !self.cell_size.is_finite() || self.cell_size < 1.0 {
            return Err(TerrainError::NonFiniteValue);
        }
        let mut count = 0usize;
        for (cell, items) in &self.cells {
            for item in items {
                if !item.position.is_finite() || !item.yaw.is_finite() || !item.scale.is_finite() {
                    return Err(TerrainError::NonFiniteValue);
                }
                let (x, z) = self.cell_coords(item.position.x, item.position.z);
                if (x, z) != (cell.x, cell.z) {
                    return Err(TerrainError::CoordinateOutOfRange);
                }
            }
            count += items.len();
        }
        if count > MAX_INSTANCES {
            return Err(TerrainError::GeometryTooLarge);
        }
        self.count = count;
        self.cells.retain(|_, items| !items.is_empty());
        let cells: Vec<InstanceCell> = self.cells.keys().copied().collect();
        self.revisions.clear();
        for cell in cells {
            self.touch(cell);
        }
        Ok(self)
    }
}

/// Small deterministic generator (SplitMix64) seeded per grid point.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, layer: InstanceLayer, i: i64, j: i64) -> Self {
        let mut state = seed ^ u64::from(layer).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        state ^= (i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        state ^= (j as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
        Self(state)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Stable value in `0..1` derived from an instance's placement.
fn instance_hash(item: &InstanceTransform) -> f32 {
    let mut rng = Rng(u64::from(item.position.x.to_bits())
        ^ (u64::from(item.position.z.to_bits()) << 32)
        ^ u64::from(item.yaw.to_bits()).rotate_left(17));
    rng.next_f32()
}
