//! Navigation mesh generation for walking characters.
//!
//! [`build_nav_mesh`] turns level triangles into convex polygons covering the
//! floor that a character of a given height, radius, step height and slope
//! limit can stand on. The pipeline is:
//!
//! 1. voxelize the triangles into solid column spans, marking tops of gentle
//!    triangles as walkable;
//! 2. keep low obstacles walkable, reject ledges and spans without head room;
//! 3. link neighbouring floors and shrink the floor by the character radius;
//! 4. optionally smooth area ids, then relabel the floor inside
//!    [`AreaVolume`]s;
//! 5. split the floor into regions with the chosen [`Partition`];
//! 6. trace and simplify each region outline, bridging holes into the
//!    outline around them;
//! 7. triangulate outlines and merge triangles into convex polygons with
//!    shared-edge adjacency;
//! 8. sample the floor inside each polygon and triangulate it so that
//!    [`NavMesh::height_at`] follows the relief within
//!    `detail_sample_max_error`.
//!
//! Space is Y-up. Triangles face up when `(b − a) × (c − a)` points to +Y,
//! which is the counter-clockwise front-face convention of the engine meshes.
//! Polygon and detail heights are those of the voxel floor, within one
//! `cell_height`.
//! Everything is computed on the calling thread with ordered containers: the
//! same input and configuration produce the same mesh.

mod compact;
mod contour;
mod crowd;
mod detail;
mod geom;
mod heightfield;
mod polymesh;
mod query;
mod region;
mod serial;
mod tiles;

use std::fmt;

use compact::CompactHeightfield;
pub use crowd::{
    Agent, AgentId, AgentParams, AvoidanceParams, Crowd, CrowdError, DetachedCrowd, MAX_NEIGHBORS,
    MoveState,
};
pub use detail::DETAIL_EDGE_BOUNDARY;
use detail::{DetailParams, DetailSubmesh};
use heightfield::{Heightfield, SPAN_MAX};
pub use query::{
    Corner, CornerKind, NavMeshQuery, PathSearch, PolyPath, PolyRef, QueryFilter, RaycastHit,
    WallHit,
};
pub use serial::NavDataError;
pub use tiles::{Obstacle, ObstacleId, TileSettings, TiledNavMesh};

/// Area id of surfaces nobody can walk on.
pub const NULL_AREA: u8 = 0;
/// Default area id given to walkable triangles.
pub const WALKABLE_AREA: u8 = 63;
/// Largest number of vertices a navigation polygon may have.
pub const MAX_VERTS_PER_POLYGON: usize = 12;
/// Largest grid accepted, in columns, to bound memory before allocation.
pub const MAX_GRID_COLUMNS: usize = 1 << 24;

/// Voxel resolution and character dimensions, in world units unless noted.
#[derive(Clone, Debug, PartialEq)]
pub struct NavMeshConfig {
    /// Horizontal size of a voxel column.
    pub cell_size: f32,
    /// Vertical size of a voxel.
    pub cell_height: f32,
    /// Minimum head room above a walkable floor.
    pub agent_height: f32,
    /// Clearance kept between the floor edge and walls or drops.
    pub agent_radius: f32,
    /// Highest step a character can climb or descend.
    pub agent_max_climb: f32,
    /// Steepest walkable triangle, in degrees from horizontal.
    pub agent_max_slope_degrees: f32,
    /// Connected floor patches smaller than this many cells are discarded.
    pub min_region_area: u32,
    /// Regions up to this many cells join a neighbour when possible.
    pub merge_region_area: u32,
    /// How the walkable floor is split into regions.
    pub partition: Partition,
    /// Smooths area ids with a 3×3 median before partitioning.
    pub median_area_filter: bool,
    /// Longest polygon edge along walls; `0.0` disables the limit.
    pub max_edge_length: f32,
    /// Largest distance, in cells, between a simplified wall and the voxels.
    pub max_simplification_error: f32,
    /// Vertex limit of merged polygons, from 3 to [`MAX_VERTS_PER_POLYGON`].
    pub max_verts_per_polygon: usize,
    /// Spacing of the floor height samples used for the detail triangles;
    /// `0.0` keeps the polygon outlines only.
    pub detail_sample_distance: f32,
    /// Largest height gap between the detail triangles and the sampled floor.
    pub detail_sample_max_error: f32,
}

impl Default for NavMeshConfig {
    fn default() -> Self {
        Self {
            cell_size: 0.3,
            cell_height: 0.2,
            agent_height: 2.0,
            agent_radius: 0.6,
            agent_max_climb: 0.9,
            agent_max_slope_degrees: 45.0,
            min_region_area: 64,
            merge_region_area: 400,
            partition: Partition::Watershed,
            median_area_filter: false,
            max_edge_length: 12.0,
            max_simplification_error: 1.3,
            max_verts_per_polygon: 6,
            detail_sample_distance: 1.8,
            detail_sample_max_error: 0.2,
        }
    }
}

impl NavMeshConfig {
    pub fn validate(&self) -> Result<(), NavMeshError> {
        let positive = |value: f32, name: &'static str| {
            if value.is_finite() && value > 0.0 {
                Ok(())
            } else {
                Err(NavMeshError::InvalidConfig(name))
            }
        };
        let non_negative = |value: f32, name: &'static str| {
            if value.is_finite() && value >= 0.0 {
                Ok(())
            } else {
                Err(NavMeshError::InvalidConfig(name))
            }
        };
        positive(self.cell_size, "cell_size")?;
        positive(self.cell_height, "cell_height")?;
        positive(self.agent_height, "agent_height")?;
        non_negative(self.agent_radius, "agent_radius")?;
        non_negative(self.agent_max_climb, "agent_max_climb")?;
        non_negative(self.max_edge_length, "max_edge_length")?;
        non_negative(self.max_simplification_error, "max_simplification_error")?;
        non_negative(self.detail_sample_distance, "detail_sample_distance")?;
        non_negative(self.detail_sample_max_error, "detail_sample_max_error")?;
        if !(self.agent_max_slope_degrees.is_finite()
            && (0.0..90.0).contains(&self.agent_max_slope_degrees))
        {
            return Err(NavMeshError::InvalidConfig("agent_max_slope_degrees"));
        }
        if !(3..=MAX_VERTS_PER_POLYGON).contains(&self.max_verts_per_polygon) {
            return Err(NavMeshError::InvalidConfig("max_verts_per_polygon"));
        }
        let voxels = [
            self.agent_height / self.cell_height,
            self.agent_max_climb / self.cell_height,
            self.agent_radius / self.cell_size,
            self.max_edge_length / self.cell_size,
        ];
        if voxels
            .iter()
            .any(|v| !v.is_finite() || *v >= SPAN_MAX as f32)
        {
            return Err(NavMeshError::InvalidConfig("dimensions exceed voxel range"));
        }
        Ok(())
    }

    fn walkable_height(&self) -> i32 {
        (self.agent_height / self.cell_height).ceil() as i32
    }

    fn walkable_climb(&self) -> i32 {
        (self.agent_max_climb / self.cell_height).floor() as i32
    }

    fn walkable_radius(&self) -> i32 {
        (self.agent_radius / self.cell_size).ceil() as i32
    }
}

/// Strategy used to split the walkable floor into regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Partition {
    /// Compact regions grown from the middle of open spaces. Best polygon
    /// layout; the slowest of the three.
    #[default]
    Watershed,
    /// Row sweep. Fastest and hole-free, with long thin polygons.
    Monotone,
    /// Row sweep joined into non-overlapping layers. Few large regions.
    Layers,
}

/// A volume that assigns an area id to the walkable floor inside it, after
/// the radius is applied: water, grass, a forbidden zone ([`NULL_AREA`]).
/// Later volumes override earlier ones.
#[derive(Clone, Debug, PartialEq)]
pub enum AreaVolume {
    /// Vertical prism over a simple polygon given on the XZ plane.
    Prism {
        points: Vec<[f32; 2]>,
        min_y: f32,
        max_y: f32,
        area: u8,
    },
    /// Axis-aligned box.
    Box {
        min: [f32; 3],
        max: [f32; 3],
        area: u8,
    },
    /// Upright cylinder standing on `base`.
    Cylinder {
        base: [f32; 3],
        radius: f32,
        height: f32,
        area: u8,
    },
}

impl AreaVolume {
    pub fn area(&self) -> u8 {
        match self {
            Self::Prism { area, .. } | Self::Box { area, .. } | Self::Cylinder { area, .. } => {
                *area
            }
        }
    }

    pub(crate) fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        match self {
            Self::Prism {
                points,
                min_y,
                max_y,
                ..
            } => {
                let mut lo = [f32::INFINITY, *min_y, f32::INFINITY];
                let mut hi = [f32::NEG_INFINITY, *max_y, f32::NEG_INFINITY];
                for p in points {
                    lo[0] = lo[0].min(p[0]);
                    lo[2] = lo[2].min(p[1]);
                    hi[0] = hi[0].max(p[0]);
                    hi[2] = hi[2].max(p[1]);
                }
                (lo, hi)
            }
            Self::Box { min, max, .. } => (*min, *max),
            Self::Cylinder {
                base,
                radius,
                height,
                ..
            } => (
                [base[0] - radius, base[1], base[2] - radius],
                [base[0] + radius, base[1] + height, base[2] + radius],
            ),
        }
    }

    pub(crate) fn contains_xz(&self, x: f32, z: f32) -> bool {
        match self {
            Self::Prism { points, .. } => {
                let mut inside = false;
                let n = points.len();
                let mut j = n - 1;
                for i in 0..n {
                    let (pi, pj) = (points[i], points[j]);
                    if (pi[1] > z) != (pj[1] > z)
                        && x < (pj[0] - pi[0]) * (z - pi[1]) / (pj[1] - pi[1]) + pi[0]
                    {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
            Self::Box { .. } => true,
            Self::Cylinder { base, radius, .. } => {
                let dx = x - base[0];
                let dz = z - base[2];
                dx * dx + dz * dz <= radius * radius
            }
        }
    }

    fn validate(&self) -> Result<(), NavMeshError> {
        let finite = |values: &[f32]| values.iter().all(|v| v.is_finite());
        let valid = match self {
            Self::Prism {
                points,
                min_y,
                max_y,
                ..
            } => {
                points.len() >= 3
                    && points.iter().all(|p| finite(p))
                    && finite(&[*min_y, *max_y])
                    && min_y <= max_y
            }
            Self::Box { min, max, .. } => {
                finite(min) && finite(max) && (0..3).all(|a| min[a] <= max[a])
            }
            Self::Cylinder {
                base,
                radius,
                height,
                ..
            } => finite(base) && finite(&[*radius, *height]) && *radius > 0.0 && *height >= 0.0,
        };
        if valid {
            Ok(())
        } else {
            Err(NavMeshError::InvalidVolume)
        }
    }
}

/// Indexed triangle list describing the level, in world space.
#[derive(Clone, Copy, Debug)]
pub struct TriangleMesh<'a> {
    pub vertices: &'a [[f32; 3]],
    /// Three vertex indices per triangle.
    pub indices: &'a [u32],
    /// Optional area id per triangle. [`NULL_AREA`] marks a triangle as
    /// solid but never walkable; other ids are kept on the polygons. Without
    /// it, gentle triangles receive [`WALKABLE_AREA`].
    pub areas: Option<&'a [u8]>,
    /// Volumes that relabel the floor, applied in order.
    pub volumes: &'a [AreaVolume],
    /// Hand-placed connections between floors, such as jumps and ladders.
    pub links: &'a [OffMeshLink],
}

/// A connection the floor does not provide, such as a jump down, a gap to
/// leap or a ladder. Each end attaches to the nearest polygon within
/// `radius` horizontally and the agent's climb height vertically.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffMeshLink {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub radius: f32,
    /// Also usable from `end` to `start`.
    pub bidirectional: bool,
    /// Area id, for filter costs and exclusions. Not [`NULL_AREA`].
    pub area: u8,
    /// Free value for the game, for instance the animation to play.
    pub user_id: u32,
}

impl OffMeshLink {
    fn validate(&self) -> Result<(), NavMeshError> {
        let finite = self.start.iter().chain(&self.end).all(|v| v.is_finite());
        if finite && self.radius.is_finite() && self.radius > 0.0 && self.area != NULL_AREA {
            Ok(())
        } else {
            Err(NavMeshError::InvalidLink)
        }
    }
}

/// An off-mesh link attached to the mesh. Its [`PolyRef`] is the polygon
/// count plus its index in [`NavMesh::links`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavLink {
    /// Ends snapped onto their polygons.
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub start_polygon: PolyRef,
    pub end_polygon: PolyRef,
    pub bidirectional: bool,
    pub area: u8,
    pub user_id: u32,
}

impl<'a> TriangleMesh<'a> {
    pub fn new(vertices: &'a [[f32; 3]], indices: &'a [u32]) -> Self {
        Self {
            vertices,
            indices,
            areas: None,
            volumes: &[],
            links: &[],
        }
    }

    fn validate(&self) -> Result<(), NavMeshError> {
        if !self.indices.len().is_multiple_of(3) {
            return Err(NavMeshError::IndexCountNotMultipleOfThree(
                self.indices.len(),
            ));
        }
        if self.indices.is_empty() || self.vertices.is_empty() {
            return Err(NavMeshError::EmptyGeometry);
        }
        if let Some(index) = self
            .vertices
            .iter()
            .position(|v| !v.iter().all(|c| c.is_finite()))
        {
            return Err(NavMeshError::NonFiniteVertex(index));
        }
        if let Some(&index) = self
            .indices
            .iter()
            .find(|&&i| i as usize >= self.vertices.len())
        {
            return Err(NavMeshError::IndexOutOfRange {
                index,
                vertex_count: self.vertices.len(),
            });
        }
        if let Some(areas) = self.areas.filter(|a| a.len() != self.indices.len() / 3) {
            return Err(NavMeshError::AreaCountMismatch {
                areas: areas.len(),
                triangles: self.indices.len() / 3,
            });
        }
        self.volumes.iter().try_for_each(AreaVolume::validate)?;
        self.links.iter().try_for_each(OffMeshLink::validate)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NavMeshError {
    InvalidConfig(&'static str),
    IndexCountNotMultipleOfThree(usize),
    EmptyGeometry,
    NonFiniteVertex(usize),
    IndexOutOfRange { index: u32, vertex_count: usize },
    AreaCountMismatch { areas: usize, triangles: usize },
    GridTooLarge { width: usize, depth: usize },
    HeightRangeTooLarge,
    TooManyLayers { x: usize, z: usize },
    TooManyRegions,
    InvalidVolume,
    InvalidLink,
}

impl fmt::Display for NavMeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(field) => write!(f, "invalid navigation configuration: {field}"),
            Self::IndexCountNotMultipleOfThree(n) => {
                write!(f, "{n} indices do not form whole triangles")
            }
            Self::EmptyGeometry => write!(f, "no triangles to voxelize"),
            Self::NonFiniteVertex(i) => write!(f, "vertex {i} is not finite"),
            Self::IndexOutOfRange {
                index,
                vertex_count,
            } => write!(f, "index {index} exceeds {vertex_count} vertices"),
            Self::AreaCountMismatch { areas, triangles } => {
                write!(f, "{areas} area ids for {triangles} triangles")
            }
            Self::GridTooLarge { width, depth } => write!(
                f,
                "{width}×{depth} columns exceed the {MAX_GRID_COLUMNS}-column limit"
            ),
            Self::HeightRangeTooLarge => write!(f, "level height exceeds the voxel range"),
            Self::TooManyLayers { x, z } => write!(f, "column ({x}, {z}) has too many floors"),
            Self::TooManyRegions => write!(f, "too many floor regions"),
            Self::InvalidVolume => write!(f, "area volume is degenerate or not finite"),
            Self::InvalidLink => write!(f, "off-mesh link is not finite or has no area"),
        }
    }
}

impl std::error::Error for NavMeshError {}

/// Counts observed at each stage of a build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavMeshBuildReport {
    pub grid_width: usize,
    pub grid_depth: usize,
    pub solid_spans: usize,
    pub walkable_spans: usize,
    pub regions: usize,
    pub contours: usize,
    /// Holes bridged into the outline of the region around them.
    pub merged_holes: usize,
    /// Holes left out because no bridge to their region outline was found.
    pub skipped_contours: usize,
    /// Outlines whose triangulation stopped before covering them.
    pub triangulation_failures: usize,
    pub polygons: usize,
    /// Detail vertices over all polygons, polygon vertices included.
    pub detail_vertices: usize,
    pub detail_triangles: usize,
    /// Off-mesh links attached at both ends.
    pub links: usize,
    /// Off-mesh links left out because an end found no polygon.
    pub unattached_links: usize,
}

/// A convex navigation polygon. Edge `i` runs from `vertices[i]` to
/// `vertices[(i + 1) % n]` and `neighbors[i]` is the polygon across it.
#[derive(Clone, Debug, PartialEq)]
pub struct NavPolygon {
    pub vertices: Vec<u32>,
    pub neighbors: Vec<Option<u32>>,
    pub region: u16,
    pub area: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavMesh {
    vertices: Vec<[f32; 3]>,
    polygons: Vec<NavPolygon>,
    links: Vec<NavLink>,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    detail: Vec<DetailSubmesh>,
    report: NavMeshBuildReport,
}

/// Detail triangles of one polygon. Indices below the polygon's vertex
/// count are its own vertices, in order; the rest are added floor samples.
#[derive(Clone, Copy, Debug)]
pub struct NavDetail<'a> {
    pub vertices: &'a [[f32; 3]],
    /// Three local vertex indices, then boundary flags: bit `2k` is
    /// [`DETAIL_EDGE_BOUNDARY`] for edge `k` (from vertex `k` to `k + 1`).
    pub triangles: &'a [[u8; 4]],
}

impl NavMesh {
    pub(crate) fn empty(bounds_min: [f32; 3], bounds_max: [f32; 3]) -> Self {
        Self {
            vertices: Vec::new(),
            polygons: Vec::new(),
            links: Vec::new(),
            bounds_min,
            bounds_max,
            detail: Vec::new(),
            report: NavMeshBuildReport::default(),
        }
    }

    pub fn vertices(&self) -> &[[f32; 3]] {
        &self.vertices
    }

    pub fn polygons(&self) -> &[NavPolygon] {
        &self.polygons
    }

    /// Attached off-mesh links.
    pub fn links(&self) -> &[NavLink] {
        &self.links
    }

    /// The link a [`PolyRef`] names, if it names one.
    pub fn link(&self, poly: PolyRef) -> Option<&NavLink> {
        (poly as usize)
            .checked_sub(self.polygons.len())
            .and_then(|i| self.links.get(i))
    }

    /// Replaces the links, attaching each end to the nearest polygon.
    pub(crate) fn attach_links(&mut self, links: &[OffMeshLink], config: &NavMeshConfig) {
        self.links.clear();
        let mut attached = Vec::new();
        let mut unattached = 0;
        {
            let query = NavMeshQuery::new(self, 1);
            let filter = QueryFilter::default();
            let reach = config.agent_max_climb + config.cell_height;
            for link in links {
                let extents = [link.radius, reach, link.radius];
                let ends = (
                    query.find_nearest_polygon(link.start, extents, &filter),
                    query.find_nearest_polygon(link.end, extents, &filter),
                );
                match ends {
                    (Some((sp, start)), Some((ep, end))) if sp != ep => attached.push(NavLink {
                        start,
                        end,
                        start_polygon: sp,
                        end_polygon: ep,
                        bidirectional: link.bidirectional,
                        area: link.area,
                        user_id: link.user_id,
                    }),
                    _ => unattached += 1,
                }
            }
        }
        self.report.links = attached.len();
        self.report.unattached_links = unattached;
        self.links = attached;
    }

    /// World bounds of the voxel grid the mesh was built in.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.bounds_min, self.bounds_max)
    }

    pub fn report(&self) -> NavMeshBuildReport {
        self.report
    }

    /// Area of polygon `index` projected on the XZ plane.
    pub fn polygon_area_xz(&self, index: usize) -> f32 {
        let poly = &self.polygons[index];
        let n = poly.vertices.len();
        let mut twice = 0.0f32;
        for i in 0..n {
            let a = self.vertices[poly.vertices[i] as usize];
            let b = self.vertices[poly.vertices[(i + 1) % n] as usize];
            twice += a[0] * b[2] - b[0] * a[2];
        }
        twice.abs() * 0.5
    }

    /// Detail triangles of polygon `index`.
    pub fn detail(&self, index: usize) -> NavDetail<'_> {
        let d = &self.detail[index];
        NavDetail {
            vertices: &d.vertices,
            triangles: &d.triangles,
        }
    }

    /// Floor height of polygon `index` under `(x, z)`, from its detail
    /// triangles, or `None` when the point is outside the polygon.
    pub fn height_at(&self, index: usize, x: f32, z: f32) -> Option<f32> {
        let d = &self.detail[index];
        d.triangles.iter().find_map(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| d.vertices[usize::from(t[k])]);
            let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
            if det.abs() <= f32::EPSILON {
                return None;
            }
            let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / det;
            let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / det;
            let w = 1.0 - u - v;
            const EPS: f32 = 1e-4;
            (u >= -EPS && v >= -EPS && w >= -EPS).then(|| u * a[1] + v * b[1] + w * c[1])
        })
    }

    /// Total walkable area projected on the XZ plane.
    pub fn total_area_xz(&self) -> f32 {
        (0..self.polygons.len())
            .map(|i| self.polygon_area_xz(i))
            .sum()
    }
}

/// Builds a navigation mesh for one character profile.
pub fn build_nav_mesh(
    input: &TriangleMesh<'_>,
    config: &NavMeshConfig,
) -> Result<NavMesh, NavMeshError> {
    config.validate()?;
    input.validate()?;

    let mut bmin = input.vertices[0];
    let mut bmax = input.vertices[0];
    for v in input.vertices {
        for a in 0..3 {
            bmin[a] = bmin[a].min(v[a]);
            bmax[a] = bmax[a].max(v[a]);
        }
    }
    let columns = |extent: f32| ((extent / config.cell_size) + 0.5) as usize;
    let width = columns(bmax[0] - bmin[0]).max(1);
    let depth = columns(bmax[2] - bmin[2]).max(1);
    if width
        .checked_mul(depth)
        .is_none_or(|n| n > MAX_GRID_COLUMNS)
    {
        return Err(NavMeshError::GridTooLarge { width, depth });
    }
    if (bmax[1] - bmin[1]) / config.cell_height >= (SPAN_MAX - 1) as f32 {
        return Err(NavMeshError::HeightRangeTooLarge);
    }

    let mut hf = Heightfield::new(
        width,
        depth,
        bmin,
        bmax,
        config.cell_size,
        config.cell_height,
    );
    let chf = voxelize(&mut hf, input.vertices, input.indices, input.areas, config)?;
    let stage = polygonize(chf, config, input.volumes, None)?;
    let detail = build_detail_for(&stage.chf, &stage.mesh, config);
    let (raw, contours, regions) = (stage.mesh, stage.contours, stage.regions);
    let walkable_spans = stage.walkable_spans;
    let detail_vertices = detail.iter().map(|d| d.vertices.len()).sum();
    let detail_triangles = detail.iter().map(|d| d.triangles.len()).sum();

    let vertices = raw
        .vertices
        .iter()
        .map(|v| {
            [
                bmin[0] + v[0] as f32 * config.cell_size,
                bmin[1] + v[1] as f32 * config.cell_height,
                bmin[2] + v[2] as f32 * config.cell_size,
            ]
        })
        .collect();
    let polygons: Vec<NavPolygon> = raw
        .polygons
        .into_iter()
        .map(|p| NavPolygon {
            vertices: p.vertices,
            neighbors: p.neighbors,
            region: p.region,
            area: p.area,
        })
        .collect();
    let report = NavMeshBuildReport {
        grid_width: width,
        grid_depth: depth,
        solid_spans: hf.span_count(),
        walkable_spans,
        regions: usize::from(regions),
        contours: contours.contours.len(),
        merged_holes: contours.merged_holes,
        skipped_contours: contours.skipped,
        triangulation_failures: raw.triangulation_failures,
        polygons: polygons.len(),
        detail_vertices,
        detail_triangles,
        ..NavMeshBuildReport::default()
    };
    let mut mesh = NavMesh {
        vertices,
        polygons,
        links: Vec::new(),
        bounds_min: bmin,
        bounds_max: bmax,
        detail,
        report,
    };
    mesh.attach_links(input.links, config);
    Ok(mesh)
}

/// Rasterizes the triangles into `hf`, applies the span filters and returns
/// the eroded compact heightfield.
pub(crate) fn voxelize(
    hf: &mut Heightfield,
    vertices: &[[f32; 3]],
    indices: &[u32],
    areas: Option<&[u8]>,
    config: &NavMeshConfig,
) -> Result<CompactHeightfield, NavMeshError> {
    let walkable_height = config.walkable_height();
    let walkable_climb = config.walkable_climb();
    let walkable_cos = config.agent_max_slope_degrees.to_radians().cos();
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        let v = [
            vertices[tri[0] as usize],
            vertices[tri[1] as usize],
            vertices[tri[2] as usize],
        ];
        let requested = areas.map_or(WALKABLE_AREA, |areas| areas[t]);
        let area = if is_walkable_slope(v, walkable_cos) {
            requested
        } else {
            NULL_AREA
        };
        hf.rasterize_triangle(v, area, walkable_climb);
    }
    hf.filter_low_hanging_obstacles(walkable_climb);
    hf.filter_ledges(walkable_height, walkable_climb);
    hf.filter_low_height_spans(walkable_height);

    let mut chf = CompactHeightfield::build(hf, walkable_height, walkable_climb)?;
    chf.erode(config.walkable_radius());
    if config.median_area_filter {
        chf.median_filter_areas();
    }
    Ok(chf)
}

/// Polygons of one compact heightfield, with the intermediate counts.
pub(crate) struct Polygonized {
    pub chf: CompactHeightfield,
    pub mesh: polymesh::RawPolyMesh,
    pub contours: contour::ContourSet,
    pub regions: u16,
    pub walkable_spans: usize,
}

/// Marks the volumes, partitions the floor and builds the polygons. With
/// `interior = Some((min, max))`, only cells with `min <= x, z < max` produce
/// polygons; the cells around them only shape regions and outlines.
pub(crate) fn polygonize(
    mut chf: CompactHeightfield,
    config: &NavMeshConfig,
    volumes: &[AreaVolume],
    interior: Option<(usize, usize)>,
) -> Result<Polygonized, NavMeshError> {
    for volume in volumes {
        chf.mark_volume(volume);
    }
    let walkable_spans = chf.walkable_span_count();
    // Around a tile, the border is left out of the partition, so regions
    // stay inside the tile, then labelled so that outlines stop on its sides.
    let border = interior.map(|(lo, hi)| (chf.outside(lo, hi), chf.areas.clone()));
    let keep = border.as_ref().map(|(outside, _)| {
        let keep = chf.touching(outside);
        for (area, &out) in chf.areas.iter_mut().zip(outside) {
            if out {
                *area = NULL_AREA;
            }
        }
        keep
    });
    let regions = region::build_regions(
        &mut chf,
        config.partition,
        config.min_region_area,
        config.merge_region_area,
        keep.as_deref(),
    )?;
    if let (Some((outside, areas)), Some((lo, hi))) = (border, interior) {
        chf.areas = areas;
        chf.mark_border(&outside, lo, hi);
    }
    let max_edge = (config.max_edge_length / config.cell_size) as i32;
    let contours = contour::build_contours(&chf, config.max_simplification_error, max_edge);
    let mesh = polymesh::build_poly_mesh(&contours.contours, config.max_verts_per_polygon);
    Ok(Polygonized {
        chf,
        mesh,
        contours,
        regions,
        walkable_spans,
    })
}

pub(crate) fn build_detail_for(
    chf: &CompactHeightfield,
    mesh: &polymesh::RawPolyMesh,
    config: &NavMeshConfig,
) -> Vec<DetailSubmesh> {
    detail::build_detail(
        chf,
        mesh,
        &DetailParams {
            sample_distance: config.detail_sample_distance,
            sample_max_error: config.detail_sample_max_error,
            height_search_radius: (config.max_simplification_error.ceil() as i32).max(1),
        },
    )
}

fn is_walkable_slope(v: [[f32; 3]; 3], walkable_cos: f32) -> bool {
    let e0 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
    let e1 = [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]];
    let n = [
        e0[1] * e1[2] - e0[2] * e1[1],
        e0[2] * e1[0] - e0[0] * e1[2],
        e0[0] * e1[1] - e0[1] * e1[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    len > 0.0 && n[1] / len > walkable_cos
}
