//! Sparse, region-based heightfield terrain.
//!
//! A [`Terrain`] is a regular grid of vertices laid out on the X/Z plane with
//! Y up. Storage is split into square [`Region`]s that are only allocated
//! where the world actually has terrain, so a large world made of a few
//! islands pays only for the islands.
//!
//! Each vertex carries three values:
//!
//! * a height (`f32`, world units),
//! * a packed [`ControlWord`] (texture layers, blend, UV variation, hole,
//!   navigability and automatic-texturing flags),
//! * an RGBA [`VertexColor`] tint.
//!
//! One map texel is one vertex. [`TerrainConfig::vertex_spacing`] stretches
//! the grid horizontally; every public function that takes `x`/`z` expects
//! absolute world coordinates and performs the division internally.
//!
//! The surface is triangulated with a fixed diagonal per grid quad (see
//! [`Terrain::height_at`]), and that same triangulation is used by
//! [`Terrain::extract_geometry`]. Gameplay queries, collision geometry and
//! navigation input therefore agree exactly with each other.

pub mod brush;
pub mod collision;
pub mod control;
pub mod format;
pub mod geometry;
pub mod height_image;
pub mod instancer;
pub mod lod;
pub mod region;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use extrem_math::Vec3;
use serde::{Deserialize, Serialize};

pub use brush::{Brush, BrushOp, EditRecord, Falloff};
pub use collision::HeightfieldTile;
pub use control::{ControlFields, ControlWord, MAX_TEXTURE_ID};
pub use format::{BINARY_VERSION, FormatError};
pub use geometry::{GeometryFilter, GeometryRequest, TerrainGeometry, TriangleFlags};
pub use height_image::{HeightExport, HeightImage, HeightImageError};
pub use instancer::{InstanceCell, InstanceLayer, InstanceTransform, Instancer, ScatterSettings};
pub use lod::{LodSettings, PatchMesh, TerrainPalette, TerrainPatch};
pub use region::{DEFAULT_COLOR, Region, RegionCoord, VertexColor};

/// Region sizes accepted by [`TerrainConfig::new`]: powers of two in this
/// inclusive range.
pub const MIN_REGION_SIZE: u32 = 64;
pub const MAX_REGION_SIZE: u32 = 2048;
/// Accepted horizontal distance between two neighbouring vertices.
pub const MIN_VERTEX_SPACING: f32 = 0.25;
pub const MAX_VERTEX_SPACING: f32 = 100.0;
/// Upper bound on allocated regions, so hostile documents or runaway brushes
/// cannot exhaust memory.
pub const MAX_REGIONS: usize = 4096;
/// Current serialized document version.
pub const DOCUMENT_VERSION: u32 = 1;

/// Errors raised by terrain construction, editing and loading.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainError {
    InvalidRegionSize(u32),
    InvalidVertexSpacing(f32),
    RegionLimitReached,
    RegionExists(RegionCoord),
    MissingRegion(RegionCoord),
    CoordinateOutOfRange,
    RegionSizeMismatch {
        coord: RegionCoord,
        expected: u32,
        found: u32,
    },
    MapLengthMismatch {
        coord: RegionCoord,
    },
    NonFiniteHeight {
        coord: RegionCoord,
    },
    NonFiniteValue,
    DuplicateRegion(RegionCoord),
    UnsupportedVersion(u32),
    SampleCountMismatch {
        expected: usize,
        found: usize,
    },
    InvalidLodStep(u32),
    InvalidLodSettings,
    GeometryTooLarge,
}

impl fmt::Display for TerrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRegionSize(size) => write!(
                f,
                "region size {size} must be a power of two in {MIN_REGION_SIZE}..={MAX_REGION_SIZE}"
            ),
            Self::InvalidVertexSpacing(spacing) => write!(
                f,
                "vertex spacing {spacing} must be finite and in {MIN_VERTEX_SPACING}..={MAX_VERTEX_SPACING}"
            ),
            Self::RegionLimitReached => write!(f, "terrain already holds {MAX_REGIONS} regions"),
            Self::RegionExists(coord) => write!(f, "region {coord:?} already exists"),
            Self::MissingRegion(coord) => write!(f, "region {coord:?} is not allocated"),
            Self::CoordinateOutOfRange => write!(f, "coordinate is outside the addressable grid"),
            Self::RegionSizeMismatch {
                coord,
                expected,
                found,
            } => write!(
                f,
                "region {coord:?} has size {found}, terrain expects {expected}"
            ),
            Self::MapLengthMismatch { coord } => {
                write!(f, "region {coord:?} has maps of inconsistent length")
            }
            Self::NonFiniteHeight { coord } => {
                write!(f, "region {coord:?} contains a non-finite height")
            }
            Self::NonFiniteValue => write!(f, "input contains a non-finite value"),
            Self::DuplicateRegion(coord) => write!(f, "region {coord:?} appears twice"),
            Self::UnsupportedVersion(version) => {
                write!(f, "terrain document version {version} is not supported")
            }
            Self::SampleCountMismatch { expected, found } => {
                write!(f, "expected {expected} height samples, found {found}")
            }
            Self::InvalidLodStep(step) => write!(
                f,
                "lod step {step} must be a power of two no larger than the region size"
            ),
            Self::InvalidLodSettings => write!(
                f,
                "lod patch size must be a power of two in 4..=region size and the patch budget must cover every region"
            ),
            Self::GeometryTooLarge => write!(
                f,
                "geometry request exceeds {} quads",
                geometry::MAX_GEOMETRY_QUADS
            ),
        }
    }
}

impl std::error::Error for TerrainError {}

/// Grid layout shared by every region of a terrain.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TerrainConfig {
    region_size: u32,
    vertex_spacing: f32,
}

impl Default for TerrainConfig {
    fn default() -> Self {
        Self {
            region_size: 256,
            vertex_spacing: 1.0,
        }
    }
}

impl TerrainConfig {
    pub fn new(region_size: u32, vertex_spacing: f32) -> Result<Self, TerrainError> {
        let config = Self {
            region_size,
            vertex_spacing,
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), TerrainError> {
        if !self.region_size.is_power_of_two()
            || !(MIN_REGION_SIZE..=MAX_REGION_SIZE).contains(&self.region_size)
        {
            return Err(TerrainError::InvalidRegionSize(self.region_size));
        }
        if !self.vertex_spacing.is_finite()
            || !(MIN_VERTEX_SPACING..=MAX_VERTEX_SPACING).contains(&self.vertex_spacing)
        {
            return Err(TerrainError::InvalidVertexSpacing(self.vertex_spacing));
        }
        Ok(())
    }

    /// Vertices along one side of a region.
    pub fn region_size(&self) -> u32 {
        self.region_size
    }

    /// World distance between two neighbouring vertices.
    pub fn vertex_spacing(&self) -> f32 {
        self.vertex_spacing
    }

    /// World length of one region side.
    pub fn region_world_size(&self) -> f32 {
        self.region_size as f32 * self.vertex_spacing
    }

    /// Region that owns the global vertex `(gx, gz)`, plus the local
    /// position inside it.
    pub fn locate_vertex(&self, gx: i64, gz: i64) -> Option<(RegionCoord, u32, u32)> {
        let size = i64::from(self.region_size);
        let rx = i32::try_from(gx.div_euclid(size)).ok()?;
        let rz = i32::try_from(gz.div_euclid(size)).ok()?;
        Some((
            RegionCoord::new(rx, rz),
            gx.rem_euclid(size) as u32,
            gz.rem_euclid(size) as u32,
        ))
    }

    /// Region containing the world position `(x, z)`.
    pub fn region_at(&self, x: f32, z: f32) -> Option<RegionCoord> {
        let (gx, gz) = self.world_to_vertex_floor(x, z)?;
        self.locate_vertex(gx, gz).map(|(coord, _, _)| coord)
    }

    /// Global vertex whose quad contains the world position.
    pub fn world_to_vertex_floor(&self, x: f32, z: f32) -> Option<(i64, i64)> {
        let fx = (x / self.vertex_spacing).floor();
        let fz = (z / self.vertex_spacing).floor();
        let limit = i64::MAX as f32 / 2.0;
        if !fx.is_finite() || !fz.is_finite() || fx.abs() > limit || fz.abs() > limit {
            return None;
        }
        Some((fx as i64, fz as i64))
    }

    /// World position of a global vertex at the given height.
    pub fn vertex_position(&self, gx: i64, gz: i64, height: f32) -> Vec3 {
        Vec3::new(
            gx as f32 * self.vertex_spacing,
            height,
            gz as f32 * self.vertex_spacing,
        )
    }
}

/// Every value stored for one vertex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexData {
    pub height: f32,
    pub control: ControlWord,
    pub color: VertexColor,
}

/// World-space axis-aligned bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainBounds {
    pub min: Vec3,
    pub max: Vec3,
}

/// Result of [`Terrain::raycast`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub position: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// Serializable snapshot of a whole terrain.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TerrainDocument {
    pub version: u32,
    pub config: TerrainConfig,
    pub regions: Vec<Region>,
}

/// Sparse heightfield terrain made of equally sized regions.
///
/// Equality compares configuration and stored data only, not revisions.
#[derive(Clone, Debug, Default)]
pub struct Terrain {
    config: TerrainConfig,
    regions: BTreeMap<RegionCoord, Region>,
    revisions: BTreeMap<RegionCoord, u64>,
    next_revision: u64,
    changes: VecDeque<Change>,
    /// Changes at or below this revision were dropped from the log.
    change_floor: u64,
}

/// Inclusive rectangle of global vertex indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VertexRect {
    pub min: (i64, i64),
    pub max: (i64, i64),
}

impl VertexRect {
    pub fn new(min: (i64, i64), max: (i64, i64)) -> Self {
        Self { min, max }
    }

    /// A single vertex.
    pub fn point(gx: i64, gz: i64) -> Self {
        Self::new((gx, gz), (gx, gz))
    }

    pub fn intersects(&self, other: &VertexRect) -> bool {
        self.min.0 <= other.max.0
            && other.min.0 <= self.max.0
            && self.min.1 <= other.max.1
            && other.min.1 <= self.max.1
    }

    /// Whether `other` lies entirely inside this rectangle.
    pub fn contains(&self, other: &VertexRect) -> bool {
        self.min.0 <= other.min.0
            && self.min.1 <= other.min.1
            && other.max.0 <= self.max.0
            && other.max.1 <= self.max.1
    }

    /// Vertices covered.
    pub fn area(&self) -> u128 {
        let width = (i128::from(self.max.0) - i128::from(self.min.0) + 1).max(0) as u128;
        let depth = (i128::from(self.max.1) - i128::from(self.min.1) + 1).max(0) as u128;
        width * depth
    }

    pub fn union(&self, other: &VertexRect) -> VertexRect {
        VertexRect::new(
            (self.min.0.min(other.min.0), self.min.1.min(other.min.1)),
            (self.max.0.max(other.max.0), self.max.1.max(other.max.1)),
        )
    }
}

/// One entry of the change log: the vertices of `region` touched up to
/// `revision`.
#[derive(Clone, Copy, Debug)]
struct Change {
    revision: u64,
    region: RegionCoord,
    rect: VertexRect,
}

/// Entries kept in the change log before the oldest are dropped.
const CHANGE_LOG_CAPACITY: usize = 1024;
/// Recent entries searched for one of the same region to merge into.
const CHANGE_MERGE_WINDOW: usize = 8;
/// Largest merged rectangle, in vertices. Merging bumps the entry's
/// revision, so a large entry would make a small later edit look like a
/// large one; past this size a new entry starts instead.
const CHANGE_MERGE_AREA: u128 = 1024;

impl PartialEq for Terrain {
    fn eq(&self, other: &Self) -> bool {
        self.config == other.config && self.regions == other.regions
    }
}

impl Terrain {
    pub fn new(config: TerrainConfig) -> Self {
        Self {
            config,
            regions: BTreeMap::new(),
            revisions: BTreeMap::new(),
            next_revision: 0,
            changes: VecDeque::new(),
            change_floor: 0,
        }
    }

    /// Change counter of a region. It increases whenever the region is
    /// allocated, replaced or mutably accessed, so caches (render meshes,
    /// colliders, navigation tiles) can rebuild only what changed.
    pub fn region_revision(&self, coord: RegionCoord) -> Option<u64> {
        self.revisions.get(&coord).copied()
    }

    /// Latest revision handed out by any change, `0` for a terrain never
    /// changed.
    pub fn revision(&self) -> u64 {
        self.next_revision
    }

    /// Rectangles of vertices changed after `revision`, so caches can
    /// rebuild only what a brush touched. Removed regions count as fully
    /// changed. Returns `None` when the log no longer reaches back that
    /// far; callers must then treat every region as changed.
    pub fn changes_since(&self, revision: u64) -> Option<Vec<VertexRect>> {
        if revision < self.change_floor {
            return None;
        }
        Some(
            self.changes
                .iter()
                .filter(|change| change.revision > revision)
                .map(|change| change.rect)
                .collect(),
        )
    }

    fn region_rect(&self, coord: RegionCoord) -> VertexRect {
        let size = i64::from(self.config.region_size);
        let x0 = i64::from(coord.x) * size;
        let z0 = i64::from(coord.z) * size;
        VertexRect::new((x0, z0), (x0 + size - 1, z0 + size - 1))
    }

    fn touch(&mut self, coord: RegionCoord) {
        let rect = self.region_rect(coord);
        self.touch_rect(coord, rect);
    }

    fn touch_rect(&mut self, coord: RegionCoord, rect: VertexRect) {
        self.next_revision += 1;
        let revision = self.next_revision;
        self.revisions.insert(coord, revision);
        // An entry may absorb the new rectangle when the result stays small,
        // or when the new rectangle already covers it.
        if let Some(change) = self
            .changes
            .iter_mut()
            .rev()
            .take(CHANGE_MERGE_WINDOW)
            .find(|change| {
                change.region == coord
                    && (rect.contains(&change.rect)
                        || change.rect.union(&rect).area() <= CHANGE_MERGE_AREA)
            })
        {
            change.rect = change.rect.union(&rect);
            change.revision = revision;
            return;
        }
        if self.changes.len() >= CHANGE_LOG_CAPACITY {
            if let Some(dropped) = self.changes.pop_front() {
                self.change_floor = self.change_floor.max(dropped.revision);
            }
        }
        self.changes.push_back(Change {
            revision,
            region: coord,
            rect,
        });
    }

    pub fn config(&self) -> &TerrainConfig {
        &self.config
    }

    // ----- regions -----------------------------------------------------

    /// Allocates a flat region. Fails if it already exists or the region
    /// budget is spent.
    pub fn add_region(&mut self, coord: RegionCoord) -> Result<&mut Region, TerrainError> {
        if self.regions.contains_key(&coord) {
            return Err(TerrainError::RegionExists(coord));
        }
        self.ensure_region(coord)
    }

    /// Returns the region, allocating it first if needed.
    pub fn ensure_region(&mut self, coord: RegionCoord) -> Result<&mut Region, TerrainError> {
        if !self.regions.contains_key(&coord) && self.regions.len() >= MAX_REGIONS {
            return Err(TerrainError::RegionLimitReached);
        }
        let size = self.config.region_size;
        self.touch(coord);
        Ok(self
            .regions
            .entry(coord)
            .or_insert_with(|| Region::new(coord, size)))
    }

    /// Inserts a pre-built region after validating it against the config.
    pub fn insert_region(&mut self, region: Region) -> Result<Option<Region>, TerrainError> {
        region.validate(self.config.region_size)?;
        if !self.regions.contains_key(&region.coord()) && self.regions.len() >= MAX_REGIONS {
            return Err(TerrainError::RegionLimitReached);
        }
        self.touch(region.coord());
        Ok(self.regions.insert(region.coord(), region))
    }

    pub fn remove_region(&mut self, coord: RegionCoord) -> Option<Region> {
        let removed = self.regions.remove(&coord);
        if removed.is_some() {
            self.touch(coord);
        }
        self.revisions.remove(&coord);
        removed
    }

    pub fn region(&self, coord: RegionCoord) -> Option<&Region> {
        self.regions.get(&coord)
    }

    pub fn has_region(&self, coord: RegionCoord) -> bool {
        self.regions.contains_key(&coord)
    }

    /// Regions in deterministic (Z-major, then X) coordinate order.
    pub fn regions(&self) -> impl Iterator<Item = &Region> {
        self.regions.values()
    }

    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// World bounds of every allocated region, including its height range.
    pub fn bounds(&self) -> Option<TerrainBounds> {
        let mut regions = self.regions.values();
        let first = regions.next()?;
        let mut bounds = self.region_bounds(first);
        for region in regions {
            let next = self.region_bounds(region);
            bounds.min = Vec3::new(
                bounds.min.x.min(next.min.x),
                bounds.min.y.min(next.min.y),
                bounds.min.z.min(next.min.z),
            );
            bounds.max = Vec3::new(
                bounds.max.x.max(next.max.x),
                bounds.max.y.max(next.max.y),
                bounds.max.z.max(next.max.z),
            );
        }
        Some(bounds)
    }

    /// World bounds covered by one region's quads.
    pub fn region_bounds(&self, region: &Region) -> TerrainBounds {
        let world = self.config.region_world_size();
        let (lo, hi) = region.height_range();
        let coord = region.coord();
        TerrainBounds {
            min: Vec3::new(coord.x as f32 * world, lo, coord.z as f32 * world),
            max: Vec3::new(
                (coord.x as f32 + 1.0) * world,
                hi,
                (coord.z as f32 + 1.0) * world,
            ),
        }
    }

    // ----- per-vertex access --------------------------------------------

    /// All data stored for the global vertex, or `None` where no region is
    /// allocated.
    pub fn vertex(&self, gx: i64, gz: i64) -> Option<VertexData> {
        let (coord, x, z) = self.config.locate_vertex(gx, gz)?;
        let region = self.regions.get(&coord)?;
        Some(VertexData {
            height: region.height(x, z),
            control: region.control_at(x, z),
            color: region.color_at(x, z),
        })
    }

    pub fn vertex_height(&self, gx: i64, gz: i64) -> Option<f32> {
        self.vertex(gx, gz).map(|vertex| vertex.height)
    }

    pub fn set_vertex_height(&mut self, gx: i64, gz: i64, height: f32) -> Result<(), TerrainError> {
        if !height.is_finite() {
            return Err(TerrainError::NonFiniteValue);
        }
        let (region, x, z) = self.region_for_vertex_mut(gx, gz)?;
        region.set_height(x, z, height);
        Ok(())
    }

    pub fn set_vertex_control(
        &mut self,
        gx: i64,
        gz: i64,
        control: ControlWord,
    ) -> Result<(), TerrainError> {
        let (region, x, z) = self.region_for_vertex_mut(gx, gz)?;
        region.set_control(x, z, control);
        Ok(())
    }

    pub fn set_vertex_color(
        &mut self,
        gx: i64,
        gz: i64,
        color: VertexColor,
    ) -> Result<(), TerrainError> {
        let (region, x, z) = self.region_for_vertex_mut(gx, gz)?;
        region.set_color(x, z, color);
        Ok(())
    }

    /// Writes every value of a vertex at once.
    pub fn set_vertex(&mut self, gx: i64, gz: i64, data: VertexData) -> Result<(), TerrainError> {
        if !data.height.is_finite() {
            return Err(TerrainError::NonFiniteValue);
        }
        let (region, x, z) = self.region_for_vertex_mut(gx, gz)?;
        region.set_height(x, z, data.height);
        region.set_control(x, z, data.control);
        region.set_color(x, z, data.color);
        Ok(())
    }

    fn region_for_vertex_mut(
        &mut self,
        gx: i64,
        gz: i64,
    ) -> Result<(&mut Region, u32, u32), TerrainError> {
        let (coord, x, z) = self
            .config
            .locate_vertex(gx, gz)
            .ok_or(TerrainError::CoordinateOutOfRange)?;
        if !self.regions.contains_key(&coord) {
            return Err(TerrainError::MissingRegion(coord));
        }
        self.touch_rect(coord, VertexRect::point(gx, gz));
        let region = self
            .regions
            .get_mut(&coord)
            .ok_or(TerrainError::MissingRegion(coord))?;
        Ok((region, x, z))
    }

    /// Smooth normal at a vertex, from central differences of its
    /// neighbours. Missing neighbours fall back to the vertex itself.
    pub fn vertex_normal(&self, gx: i64, gz: i64) -> Option<Vec3> {
        let center = self.vertex_height(gx, gz)?;
        let sample = |x: i64, z: i64| self.vertex_height(x, z).unwrap_or(center);
        let dx = sample(gx + 1, gz) - sample(gx - 1, gz);
        let dz = sample(gx, gz + 1) - sample(gx, gz - 1);
        let spacing = self.config.vertex_spacing;
        Some(Vec3::new(-dx, 2.0 * spacing, -dz).normalized())
    }

    // ----- surface queries ----------------------------------------------

    /// Whether the grid quad whose lowest corner is `(gx, gz)` is solid:
    /// all four corners exist and the corner vertex is not flagged as a hole.
    pub fn quad_is_solid(&self, gx: i64, gz: i64) -> bool {
        self.quad_heights(gx, gz).is_some()
    }

    fn quad_heights(&self, gx: i64, gz: i64) -> Option<[f32; 4]> {
        let corner = self.vertex(gx, gz)?;
        if corner.control.is_hole() {
            return None;
        }
        Some([
            corner.height,
            self.vertex_height(gx + 1, gz)?,
            self.vertex_height(gx, gz + 1)?,
            self.vertex_height(gx + 1, gz + 1)?,
        ])
    }

    /// Surface height at a world position, or `None` over holes and
    /// unallocated space.
    ///
    /// Each quad is split along the diagonal from its `(0, 0)` corner to
    /// its `(1, 1)` corner and heights are interpolated linearly on the
    /// triangle that contains the point. This matches the extracted mesh.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.surface_at(x, z).map(|(height, _)| height)
    }

    /// Face normal of the surface triangle under a world position.
    pub fn normal_at(&self, x: f32, z: f32) -> Option<Vec3> {
        self.surface_at(x, z).map(|(_, normal)| normal)
    }

    /// Packed control word of the vertex nearest to the world position.
    pub fn control_at(&self, x: f32, z: f32) -> Option<ControlWord> {
        let spacing = self.config.vertex_spacing;
        let (gx, gz) = self
            .config
            .world_to_vertex_floor(x + spacing * 0.5, z + spacing * 0.5)?;
        self.vertex(gx, gz).map(|vertex| vertex.control)
    }

    fn surface_at(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let (gx, gz) = self.config.world_to_vertex_floor(x, z)?;
        let [h00, h10, h01, h11] = self.quad_heights(gx, gz)?;
        let spacing = self.config.vertex_spacing;
        let u = x / spacing - gx as f32;
        let v = z / spacing - gz as f32;
        let (height, normal) = if u >= v {
            let height = h00 + u * (h10 - h00) + v * (h11 - h10);
            let normal = Vec3::new(-(h10 - h00), spacing, -(h11 - h10));
            (height, normal)
        } else {
            let height = h00 + v * (h01 - h00) + u * (h11 - h01);
            let normal = Vec3::new(-(h11 - h01), spacing, -(h01 - h00));
            (height, normal)
        };
        Some((height, normal.normalized()))
    }

    /// First intersection of a ray with the surface, within `max_distance`.
    ///
    /// The ray is clipped to [`Terrain::bounds`], marched at half the vertex
    /// spacing and refined by bisection. Rays that start below the surface
    /// do not report a hit until they cross it from above.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        if !origin.is_finite() || !direction.is_finite() || !max_distance.is_finite() {
            return None;
        }
        let direction = direction.normalized();
        if direction == Vec3::ZERO || max_distance <= 0.0 {
            return None;
        }
        let mut bounds = self.bounds()?;
        // Pad vertically so flat terrain is entered from strictly above.
        let pad = self.config.vertex_spacing;
        bounds.min.y -= pad;
        bounds.max.y += pad;
        let (enter, exit) = clip_ray(origin, direction, bounds)?;
        let start = enter.max(0.0);
        let end = exit.min(max_distance);
        if start > end {
            return None;
        }

        let step = self.config.vertex_spacing * 0.5;
        let steps = ((end - start) / step).ceil().min(4_000_000.0) as u32 + 1;
        let above = |t: f32| -> Option<bool> {
            let point = origin + direction * t;
            self.height_at(point.x, point.z).map(|h| point.y >= h)
        };

        let mut previous: Option<(f32, bool)> = None;
        for i in 0..=steps {
            let t = (start + i as f32 * step).min(end);
            match above(t) {
                Some(is_above) => {
                    if let Some((t_prev, true)) = previous {
                        if !is_above {
                            return Some(self.refine_hit(origin, direction, t_prev, t));
                        }
                    }
                    previous = Some((t, is_above));
                }
                None => previous = None,
            }
            if t >= end {
                break;
            }
        }
        None
    }

    fn refine_hit(&self, origin: Vec3, direction: Vec3, mut lo: f32, mut hi: f32) -> RayHit {
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            let point = origin + direction * mid;
            match self.height_at(point.x, point.z) {
                Some(h) if point.y >= h => lo = mid,
                Some(_) => hi = mid,
                None => break,
            }
        }
        let distance = 0.5 * (lo + hi);
        let mut position = origin + direction * distance;
        let surface = self.surface_at(position.x, position.z);
        if let Some((height, _)) = surface {
            position.y = height;
        }
        RayHit {
            position,
            normal: surface.map_or(Vec3::Y, |(_, normal)| normal),
            distance,
        }
    }

    // ----- bulk import --------------------------------------------------

    /// Writes a rectangular block of heights starting at global vertex
    /// `origin = (x, z)`, allocating regions as needed.
    ///
    /// `samples` is row-major with `extent.0` samples per row and
    /// `extent.1` rows. Each stored height is `sample * scale + offset`.
    pub fn import_heights(
        &mut self,
        origin: (i64, i64),
        extent: (u32, u32),
        samples: &[f32],
        scale: f32,
        offset: f32,
    ) -> Result<(), TerrainError> {
        let (origin_x, origin_z) = origin;
        let (width, depth) = extent;
        let expected = (width as usize) * (depth as usize);
        if samples.len() != expected {
            return Err(TerrainError::SampleCountMismatch {
                expected,
                found: samples.len(),
            });
        }
        if !scale.is_finite() || !offset.is_finite() {
            return Err(TerrainError::NonFiniteValue);
        }
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err(TerrainError::NonFiniteValue);
        }
        for z in 0..depth {
            for x in 0..width {
                let gx = origin_x + i64::from(x);
                let gz = origin_z + i64::from(z);
                let (coord, lx, lz) = self
                    .config
                    .locate_vertex(gx, gz)
                    .ok_or(TerrainError::CoordinateOutOfRange)?;
                let height = samples[(z as usize) * (width as usize) + x as usize] * scale + offset;
                if !height.is_finite() {
                    return Err(TerrainError::NonFiniteValue);
                }
                self.ensure_region(coord)?.set_height(lx, lz, height);
            }
        }
        Ok(())
    }

    // ----- persistence --------------------------------------------------

    /// Snapshot suitable for serialization.
    pub fn to_document(&self) -> TerrainDocument {
        TerrainDocument {
            version: DOCUMENT_VERSION,
            config: self.config,
            regions: self.regions.values().cloned().collect(),
        }
    }

    /// Rebuilds a terrain from a document, validating every field.
    pub fn from_document(document: TerrainDocument) -> Result<Self, TerrainError> {
        if document.version != DOCUMENT_VERSION {
            return Err(TerrainError::UnsupportedVersion(document.version));
        }
        document.config.validate()?;
        if document.regions.len() > MAX_REGIONS {
            return Err(TerrainError::RegionLimitReached);
        }
        let mut terrain = Self::new(document.config);
        for region in document.regions {
            let coord = region.coord();
            if terrain.has_region(coord) {
                return Err(TerrainError::DuplicateRegion(coord));
            }
            terrain.insert_region(region)?;
        }
        Ok(terrain)
    }
}

/// Slab test of a ray against bounds; returns the entry and exit distances.
fn clip_ray(origin: Vec3, direction: Vec3, bounds: TerrainBounds) -> Option<(f32, f32)> {
    let mut enter = f32::NEG_INFINITY;
    let mut exit = f32::INFINITY;
    let axes = [
        (origin.x, direction.x, bounds.min.x, bounds.max.x),
        (origin.y, direction.y, bounds.min.y, bounds.max.y),
        (origin.z, direction.z, bounds.min.z, bounds.max.z),
    ];
    for (o, d, lo, hi) in axes {
        if d.abs() <= f32::EPSILON {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let a = (lo - o) / d;
        let b = (hi - o) / d;
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    (enter <= exit && exit >= 0.0).then_some((enter, exit))
}
