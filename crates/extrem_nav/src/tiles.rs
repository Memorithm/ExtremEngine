//! Navigation mesh split into square tiles that are rebuilt independently.
//!
//! Every tile voxelizes the level inside its square plus a border wide enough
//! for erosion and filters, so that a tile alone gives the same floor as a
//! whole-level build. Outlines stop exactly on the tile sides. When tiles are
//! assembled, each side is split at the vertices of the tile across it, so
//! that both sides share their edges and become neighbours.
//!
//! A tile keeps its eroded compact heightfield. Adding or removing an
//! obstacle then only repeats the partition and polygon steps of the tiles it
//! covers. Replacing part of the geometry repeats the voxelization of the
//! tiles it touches. [`TiledNavMesh::update`] applies the pending changes and
//! assembles a new [`NavMesh`].

use std::collections::BTreeMap;

use crate::compact::CompactHeightfield;
use crate::detail::DetailSubmesh;
use crate::heightfield::{Heightfield, SPAN_MAX};
use crate::polymesh::{RawPolyMesh, RawPolygon, build_adjacency};
use crate::serial::{
    NavDataError, Reader, TILES_MAGIC, VERSION, Writer, fingerprint, read_config, read_detail,
    read_report, write_config, write_detail, write_link, write_report, write_volume,
};
use crate::{
    AreaVolume, MAX_GRID_COLUMNS, NULL_AREA, NavMesh, NavMeshBuildReport, NavMeshConfig,
    NavMeshError, NavPolygon, OffMeshLink, TriangleMesh, build_detail_for, polygonize, voxelize,
};

/// Tiling of a [`TiledNavMesh`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileSettings {
    /// Side of a tile in cells, at least 8.
    pub tile_cells: usize,
    /// World box the tiles must cover, for geometry added later. `None`
    /// covers the bounds of the first geometry.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

impl Default for TileSettings {
    fn default() -> Self {
        Self {
            tile_cells: 64,
            bounds: None,
        }
    }
}

/// Handle of an obstacle in a [`TiledNavMesh`].
pub type ObstacleId = u32;

/// Temporary obstacle cut out of the floor, widened by the agent radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Obstacle {
    /// Upright cylinder standing on `base`.
    Cylinder {
        base: [f32; 3],
        radius: f32,
        height: f32,
    },
    /// Axis-aligned box.
    Box { min: [f32; 3], max: [f32; 3] },
}

impl Obstacle {
    fn valid(&self) -> bool {
        match *self {
            Self::Cylinder {
                base,
                radius,
                height,
            } => {
                base.iter().all(|v| v.is_finite())
                    && radius.is_finite()
                    && radius > 0.0
                    && height.is_finite()
                    && height > 0.0
            }
            Self::Box { min, max } => (0..3).all(|a| min[a].is_finite() && max[a] >= min[a]),
        }
    }

    /// The carved volume, widened by `margin` on the XZ plane.
    fn volume(&self, margin: f32) -> AreaVolume {
        match *self {
            Self::Cylinder {
                base,
                radius,
                height,
            } => AreaVolume::Cylinder {
                base,
                radius: radius + margin,
                height,
                area: NULL_AREA,
            },
            Self::Box { min, max } => AreaVolume::Box {
                min: [min[0] - margin, min[1], min[2] - margin],
                max: [max[0] + margin, max[1], max[2] + margin],
                area: NULL_AREA,
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Tile {
    /// Eroded floor of the tile and its border.
    base: Option<CompactHeightfield>,
    /// Floor with regions, for the detail mesh.
    regions: Option<CompactHeightfield>,
    /// Polygons in global voxel coordinates.
    polygons: Vec<TilePolygon>,
    /// Detail meshes for the stitched polygons they were built from.
    detail: Option<CachedDetail>,
    report: NavMeshBuildReport,
}

/// Stitched polygon outlines and the detail meshes built for them.
type CachedDetail = (Vec<Vec<[i32; 3]>>, Vec<DetailSubmesh>);

#[derive(Clone, Debug, PartialEq)]
struct TilePolygon {
    vertices: Vec<[i32; 3]>,
    region: u16,
    area: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pending {
    Polygons,
    Voxels,
}

/// Owned geometry kept to rebuild tiles.
#[derive(Clone, Debug, Default)]
struct Geometry {
    vertices: Vec<[f32; 3]>,
    indices: Vec<u32>,
    areas: Option<Vec<u8>>,
    volumes: Vec<AreaVolume>,
    links: Vec<OffMeshLink>,
}

impl Geometry {
    fn fingerprint(&self) -> u64 {
        let mut w = Writer::default();
        w.len(self.vertices.len());
        self.vertices.iter().for_each(|&v| w.vec3(v));
        w.len(self.indices.len());
        self.indices.iter().for_each(|&i| w.u32(i));
        match &self.areas {
            Some(areas) => {
                w.bool(true);
                w.bytes.extend(areas);
            }
            None => w.bool(false),
        }
        w.len(self.volumes.len());
        self.volumes.iter().for_each(|v| write_volume(&mut w, v));
        w.len(self.links.len());
        self.links.iter().for_each(|l| write_link(&mut w, l));
        fingerprint(&w.bytes)
    }
}

fn write_polygons(w: &mut Writer, polygons: &[TilePolygon]) {
    w.len(polygons.len());
    for p in polygons {
        w.len(p.vertices.len());
        p.vertices
            .iter()
            .for_each(|v| v.iter().for_each(|&c| w.i32(c)));
        w.u16(p.region);
        w.u8(p.area);
    }
}

/// Polygons of the tile whose square starts at `min` (global cells) and is
/// `side` cells wide; every vertex must lie in that square.
fn read_polygons(
    r: &mut Reader<'_>,
    min: [i32; 2],
    side: i32,
) -> Result<Vec<TilePolygon>, NavDataError> {
    let n = r.len(7)?;
    let mut polygons = Vec::with_capacity(n);
    for _ in 0..n {
        let count = r.len(12)?;
        if count < 3 {
            return Err(NavDataError::Invalid("polygon with fewer than 3 vertices"));
        }
        let vertices = (0..count)
            .map(|_| Ok([r.i32()?, r.i32()?, r.i32()?]))
            .collect::<Result<Vec<_>, NavDataError>>()?;
        let inside = |c: i32, m: i32| (m..=m + side).contains(&c);
        if !vertices
            .iter()
            .all(|v| inside(v[0], min[0]) && inside(v[2], min[1]) && v[1] >= 0)
        {
            return Err(NavDataError::Invalid("tile polygon outside its tile"));
        }
        polygons.push(TilePolygon {
            vertices,
            region: r.u16()?,
            area: r.u8()?,
        });
    }
    Ok(polygons)
}

/// A navigation mesh made of independently rebuilt tiles.
#[derive(Clone, Debug)]
pub struct TiledNavMesh {
    config: NavMeshConfig,
    tile_cells: usize,
    border: usize,
    origin: [f32; 3],
    top: f32,
    columns: usize,
    rows: usize,
    geometry: Geometry,
    obstacles: BTreeMap<ObstacleId, Obstacle>,
    next_obstacle: ObstacleId,
    tiles: Vec<Tile>,
    pending: BTreeMap<usize, Pending>,
    mesh: NavMesh,
}

impl TiledNavMesh {
    /// Builds every tile and assembles the mesh.
    pub fn build(
        input: &TriangleMesh<'_>,
        config: &NavMeshConfig,
        settings: &TileSettings,
    ) -> Result<Self, NavMeshError> {
        config.validate()?;
        input.validate()?;
        if settings.tile_cells < 8 {
            return Err(NavMeshError::InvalidConfig("tile_cells"));
        }
        let (bmin, bmax) = match settings.bounds {
            Some((lo, hi)) => {
                if !(0..3).all(|a| lo[a].is_finite() && hi[a] > lo[a]) {
                    return Err(NavMeshError::InvalidConfig("bounds"));
                }
                (lo, hi)
            }
            None => geometry_bounds(input.vertices),
        };
        let cs = config.cell_size;
        let width = (((bmax[0] - bmin[0]) / cs).ceil() as usize).max(1);
        let depth = (((bmax[2] - bmin[2]) / cs).ceil() as usize).max(1);
        let columns = width.div_ceil(settings.tile_cells);
        let rows = depth.div_ceil(settings.tile_cells);
        let border = config.walkable_radius() as usize + 3;
        let side = settings.tile_cells + 2 * border;
        if side.checked_mul(side).is_none_or(|n| n > MAX_GRID_COLUMNS)
            || columns
                .checked_mul(rows)
                .and_then(|n| n.checked_mul(settings.tile_cells * settings.tile_cells))
                .is_none_or(|n| n > MAX_GRID_COLUMNS)
        {
            return Err(NavMeshError::GridTooLarge { width, depth });
        }
        if (bmax[1] - bmin[1]) / config.cell_height >= (SPAN_MAX - 1) as f32 {
            return Err(NavMeshError::HeightRangeTooLarge);
        }
        let mut tiled = Self {
            config: config.clone(),
            tile_cells: settings.tile_cells,
            border,
            origin: bmin,
            top: bmax[1],
            columns,
            rows,
            geometry: Geometry::default(),
            obstacles: BTreeMap::new(),
            next_obstacle: 0,
            tiles: vec![Tile::default(); columns * rows],
            pending: (0..columns * rows).map(|t| (t, Pending::Voxels)).collect(),
            mesh: NavMesh::empty(bmin, bmax),
        };
        tiled.store_geometry(input)?;
        tiled.update()?;
        Ok(tiled)
    }

    /// The assembled mesh, as of the last [`Self::update`].
    pub fn mesh(&self) -> &NavMesh {
        &self.mesh
    }

    /// Number of tiles along X and Z.
    pub fn tile_grid(&self) -> (usize, usize) {
        (self.columns, self.rows)
    }

    /// Side of a tile in world units.
    pub fn tile_size(&self) -> f32 {
        self.tile_cells as f32 * self.config.cell_size
    }

    /// World XZ corners of tile `(tx, tz)`.
    pub fn tile_bounds(&self, tx: usize, tz: usize) -> ([f32; 2], [f32; 2]) {
        let size = self.tile_size();
        let min = [
            self.origin[0] + tx as f32 * size,
            self.origin[2] + tz as f32 * size,
        ];
        (min, [min[0] + size, min[1] + size])
    }

    /// Tiles waiting for [`Self::update`], in index order.
    pub fn pending_tiles(&self) -> Vec<(usize, usize)> {
        self.pending
            .keys()
            .map(|&t| (t % self.columns, t / self.columns))
            .collect()
    }

    pub fn obstacles(&self) -> impl Iterator<Item = (ObstacleId, &Obstacle)> {
        self.obstacles.iter().map(|(&id, o)| (id, o))
    }

    /// Adds an obstacle. The floor changes at the next [`Self::update`].
    pub fn add_obstacle(&mut self, obstacle: Obstacle) -> Result<ObstacleId, NavMeshError> {
        if !obstacle.valid() {
            return Err(NavMeshError::InvalidVolume);
        }
        let id = self.next_obstacle;
        self.next_obstacle = self
            .next_obstacle
            .checked_add(1)
            .ok_or(NavMeshError::InvalidVolume)?;
        self.obstacles.insert(id, obstacle);
        self.touch(
            &obstacle.volume(self.config.agent_radius),
            Pending::Polygons,
        );
        Ok(id)
    }

    /// Removes an obstacle. Returns `false` for an unknown id.
    pub fn remove_obstacle(&mut self, id: ObstacleId) -> bool {
        match self.obstacles.remove(&id) {
            Some(obstacle) => {
                self.touch(
                    &obstacle.volume(self.config.agent_radius),
                    Pending::Polygons,
                );
                true
            }
            None => false,
        }
    }

    /// Replaces the level geometry. Only the tiles overlapping `changed`
    /// (world box) are voxelized again at the next [`Self::update`].
    pub fn replace_geometry(
        &mut self,
        input: &TriangleMesh<'_>,
        changed: ([f32; 3], [f32; 3]),
    ) -> Result<(), NavMeshError> {
        input.validate()?;
        self.store_geometry(input)?;
        let box_volume = AreaVolume::Box {
            min: changed.0,
            max: changed.1,
            area: NULL_AREA,
        };
        self.touch(&box_volume, Pending::Voxels);
        Ok(())
    }

    /// Rebuilds the pending tiles and assembles the mesh again. Returns the
    /// rebuilt tiles.
    pub fn update(&mut self) -> Result<Vec<(usize, usize)>, NavMeshError> {
        // A tile loaded from saved data has no floor to rebuild its detail
        // from; rebuild it fully when a neighbour changes its sides.
        let around: Vec<usize> = self
            .pending
            .keys()
            .flat_map(|&t| self.neighbors_of(t))
            .filter(|n| self.tiles[*n].regions.is_none() && !self.pending.contains_key(n))
            .collect();
        for n in around {
            self.pending.insert(n, Pending::Voxels);
        }
        let pending = std::mem::take(&mut self.pending);
        let mut rebuilt = Vec::with_capacity(pending.len());
        for (&t, &kind) in &pending {
            if let Err(error) = self.rebuild_tile(t, kind) {
                // Keep what is left for a later attempt.
                self.pending.extend(pending.range(t..));
                return Err(error);
            }
            rebuilt.push((t % self.columns, t / self.columns));
        }
        self.assemble();
        Ok(rebuilt)
    }

    fn neighbors_of(&self, t: usize) -> Vec<usize> {
        let (tx, tz) = (t % self.columns, t / self.columns);
        let mut out = Vec::with_capacity(4);
        if tx > 0 {
            out.push(t - 1);
        }
        if tx + 1 < self.columns {
            out.push(t + 1);
        }
        if tz > 0 {
            out.push(t - self.columns);
        }
        if tz + 1 < self.rows {
            out.push(t + self.columns);
        }
        out
    }

    /// Encodes the tiles: configuration, layout, obstacles, polygons and
    /// detail meshes. The level geometry is not included; [`Self::load`]
    /// takes it again and checks it is the same.
    pub fn save(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes.extend(TILES_MAGIC);
        w.u32(VERSION);
        write_config(&mut w, &self.config);
        w.len(self.tile_cells);
        w.len(self.border);
        w.vec3(self.origin);
        w.f32(self.top);
        w.len(self.columns);
        w.len(self.rows);
        w.u64(self.geometry.fingerprint());
        w.u32(self.next_obstacle);
        w.len(self.obstacles.len());
        for (&id, o) in &self.obstacles {
            w.u32(id);
            match *o {
                Obstacle::Cylinder {
                    base,
                    radius,
                    height,
                } => {
                    w.u8(0);
                    w.vec3(base);
                    w.f32(radius);
                    w.f32(height);
                }
                Obstacle::Box { min, max } => {
                    w.u8(1);
                    w.vec3(min);
                    w.vec3(max);
                }
            }
        }
        w.len(self.pending.len());
        for (&t, &kind) in &self.pending {
            w.len(t);
            w.u8(match kind {
                Pending::Polygons => 0,
                Pending::Voxels => 1,
            });
        }
        for tile in &self.tiles {
            write_report(&mut w, &tile.report);
            write_polygons(&mut w, &tile.polygons);
            match &tile.detail {
                Some((shapes, detail)) => {
                    w.bool(true);
                    w.len(shapes.len());
                    for shape in shapes {
                        w.len(shape.len());
                        shape.iter().for_each(|v| v.iter().for_each(|&c| w.i32(c)));
                    }
                    detail.iter().for_each(|d| write_detail(&mut w, d));
                }
                None => w.bool(false),
            }
        }
        w.bytes
    }

    /// Restores tiles written by [`Self::save`] for the same geometry,
    /// without rebuilding them. A loaded tile is voxelized again only when
    /// an obstacle or a geometry change reaches it or a neighbour.
    pub fn load(bytes: &[u8], input: &TriangleMesh<'_>) -> Result<Self, NavDataError> {
        input.validate()?;
        let mut r = Reader::new(bytes);
        r.header(TILES_MAGIC)?;
        let config = read_config(&mut r)?;
        let tile_cells = r.u32()? as usize;
        let border = r.u32()? as usize;
        let origin = r.vec3()?;
        let top = r.f32()?;
        let columns = r.u32()? as usize;
        let rows = r.u32()? as usize;
        if tile_cells < 8
            || border != config.walkable_radius() as usize + 3
            || top < origin[1]
            || columns == 0
            || rows == 0
            || columns
                .checked_mul(rows)
                .and_then(|n| n.checked_mul(tile_cells * tile_cells))
                .is_none_or(|n| n > MAX_GRID_COLUMNS)
        {
            return Err(NavDataError::Invalid("tile layout"));
        }
        let fingerprint = r.u64()?;
        let next_obstacle = r.u32()?;
        let mut obstacles = BTreeMap::new();
        for _ in 0..r.len(5)? {
            let id = r.u32()?;
            let o = match r.u8()? {
                0 => Obstacle::Cylinder {
                    base: r.vec3()?,
                    radius: r.f32()?,
                    height: r.f32()?,
                },
                1 => Obstacle::Box {
                    min: r.vec3()?,
                    max: r.vec3()?,
                },
                _ => return Err(NavDataError::Invalid("obstacle kind")),
            };
            if !o.valid() || id >= next_obstacle || obstacles.insert(id, o).is_some() {
                return Err(NavDataError::Invalid("obstacle"));
            }
        }
        let count = columns * rows;
        let mut pending = BTreeMap::new();
        for _ in 0..r.len(5)? {
            let t = r.u32()? as usize;
            let kind = match r.u8()? {
                0 => Pending::Polygons,
                1 => Pending::Voxels,
                _ => return Err(NavDataError::Invalid("pending kind")),
            };
            if t >= count {
                return Err(NavDataError::Invalid("pending tile"));
            }
            pending.insert(t, kind);
        }
        let mut tiles = Vec::with_capacity(count.min(4096));
        for t in 0..count {
            let (tx, tz) = ((t % columns) as i32, (t / columns) as i32);
            let tc = tile_cells as i32;
            let report = read_report(&mut r)?;
            let polygons = read_polygons(&mut r, [tx * tc, tz * tc], tc)?;
            let detail = if r.bool()? {
                let shapes = (0..r.len(4)?)
                    .map(|_| {
                        (0..r.len(12)?)
                            .map(|_| Ok([r.i32()?, r.i32()?, r.i32()?]))
                            .collect::<Result<Vec<_>, NavDataError>>()
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if shapes.len() != polygons.len() {
                    return Err(NavDataError::Invalid("tile detail count"));
                }
                let detail = shapes
                    .iter()
                    .map(|shape| read_detail(&mut r, shape.len(), None))
                    .collect::<Result<Vec<_>, _>>()?;
                Some((shapes, detail))
            } else {
                None
            };
            if detail.is_none() && !pending.contains_key(&t) {
                // No detail to reuse: rebuild this tile on load.
                pending.insert(t, Pending::Voxels);
            }
            tiles.push(Tile {
                base: None,
                regions: None,
                polygons,
                detail,
                report,
            });
        }
        r.finish()?;
        let bmax = [
            origin[0] + (columns * tile_cells) as f32 * config.cell_size,
            top,
            origin[2] + (rows * tile_cells) as f32 * config.cell_size,
        ];
        let mut tiled = Self {
            config,
            tile_cells,
            border,
            origin,
            top,
            columns,
            rows,
            geometry: Geometry::default(),
            obstacles,
            next_obstacle,
            tiles,
            pending: BTreeMap::new(),
            mesh: NavMesh::empty(origin, bmax),
        };
        tiled.store_geometry(input)?;
        if tiled.geometry.fingerprint() != fingerprint {
            return Err(NavDataError::GeometryMismatch);
        }
        // Saved detail meshes are reused only for the outlines they were
        // built for; any other tile is rebuilt.
        for t in 0..count {
            let shapes: Vec<Vec<[i32; 3]>> =
                tiled.stitched(t).into_iter().map(|p| p.vertices).collect();
            if tiled.tiles[t]
                .detail
                .as_ref()
                .is_none_or(|(key, _)| *key != shapes)
            {
                pending.entry(t).or_insert(Pending::Voxels);
            }
        }
        if pending.is_empty() {
            tiled.assemble();
        } else {
            tiled.pending = pending;
            tiled.update()?;
        }
        Ok(tiled)
    }

    fn store_geometry(&mut self, input: &TriangleMesh<'_>) -> Result<(), NavMeshError> {
        let (lo, hi) = geometry_bounds(input.vertices);
        let eps = self.config.cell_height;
        if lo[1] < self.origin[1] - eps || hi[1] > self.top + eps {
            return Err(NavMeshError::HeightRangeTooLarge);
        }
        self.geometry = Geometry {
            vertices: input.vertices.to_vec(),
            indices: input.indices.to_vec(),
            areas: input.areas.map(<[u8]>::to_vec),
            volumes: input.volumes.to_vec(),
            links: input.links.to_vec(),
        };
        Ok(())
    }

    /// Marks the tiles whose square plus border overlaps the volume.
    fn touch(&mut self, volume: &AreaVolume, kind: Pending) {
        let (lo, hi) = volume.bounds();
        let size = self.tile_size();
        // Obstacles are cut after erosion, so only the tiles whose square
        // they overlap change. New geometry also changes the erosion and
        // filters of the tiles whose border it reaches.
        let margin = match kind {
            Pending::Polygons => 0.0,
            Pending::Voxels => self.border as f32 * self.config.cell_size,
        };
        let range = |lo: f32, hi: f32, origin: f32, count: usize| {
            let first = ((lo - margin - origin) / size).floor().max(0.0) as usize;
            let last = ((hi + margin - origin) / size).floor();
            if last < 0.0 {
                return 0..0;
            }
            first..(last as usize + 1).min(count)
        };
        for tz in range(lo[2], hi[2], self.origin[2], self.rows) {
            for tx in range(lo[0], hi[0], self.origin[0], self.columns) {
                let entry = self.pending.entry(tz * self.columns + tx).or_insert(kind);
                *entry = (*entry).max(kind);
            }
        }
    }

    fn tile_origin(&self, t: usize) -> [f32; 3] {
        let (tx, tz) = (t % self.columns, t / self.columns);
        let cs = self.config.cell_size;
        [
            self.origin[0] + (tx * self.tile_cells) as f32 * cs - self.border as f32 * cs,
            self.origin[1],
            self.origin[2] + (tz * self.tile_cells) as f32 * cs - self.border as f32 * cs,
        ]
    }

    fn rebuild_tile(&mut self, t: usize, kind: Pending) -> Result<(), NavMeshError> {
        let config = &self.config;
        let side = self.tile_cells + 2 * self.border;
        let bmin = self.tile_origin(t);
        let extent = side as f32 * config.cell_size;
        let bmax = [bmin[0] + extent, self.top, bmin[2] + extent];
        let mut solid_spans = self.tiles[t].report.solid_spans;
        if kind == Pending::Voxels || self.tiles[t].base.is_none() {
            let mut hf =
                Heightfield::new(side, side, bmin, bmax, config.cell_size, config.cell_height);
            let g = &self.geometry;
            let chf = voxelize(&mut hf, &g.vertices, &g.indices, g.areas.as_deref(), config)?;
            solid_spans = hf.span_count();
            self.tiles[t].base = Some(chf);
        }
        let mut volumes = self.geometry.volumes.clone();
        volumes.extend(
            self.obstacles
                .values()
                .map(|o| o.volume(config.agent_radius)),
        );
        let base = self.tiles[t].base.clone().expect("voxelized above");
        let stage = polygonize(
            base,
            config,
            &volumes,
            Some((self.border, self.border + self.tile_cells)),
        )?;
        let (tx, tz) = (t % self.columns, t / self.columns);
        let shift = [
            (tx * self.tile_cells) as i32 - self.border as i32,
            (tz * self.tile_cells) as i32 - self.border as i32,
        ];
        let polygons = stage
            .mesh
            .polygons
            .iter()
            .map(|p| TilePolygon {
                vertices: p
                    .vertices
                    .iter()
                    .map(|&v| {
                        let [x, y, z] = stage.mesh.vertices[v as usize];
                        [x + shift[0], y, z + shift[1]]
                    })
                    .collect(),
                region: p.region,
                area: p.area,
            })
            .collect();
        let tile = &mut self.tiles[t];
        tile.report = NavMeshBuildReport {
            grid_width: side,
            grid_depth: side,
            solid_spans,
            walkable_spans: stage.walkable_spans,
            regions: usize::from(stage.regions),
            contours: stage.contours.contours.len(),
            merged_holes: stage.contours.merged_holes,
            skipped_contours: stage.contours.skipped,
            triangulation_failures: stage.mesh.triangulation_failures,
            ..NavMeshBuildReport::default()
        };
        tile.polygons = polygons;
        tile.regions = Some(stage.chf);
        tile.detail = None;
        Ok(())
    }

    /// Vertices of tile `t` lying on its side `side` (0: min X, 1: max X,
    /// 2: min Z, 3: max Z), keyed by their position along that side.
    fn side_points(&self, t: usize, side: usize) -> BTreeMap<i32, [i32; 3]> {
        let (tx, tz) = (t % self.columns, t / self.columns);
        let tc = self.tile_cells as i32;
        let (axis, line) = match side {
            0 => (0, tx as i32 * tc),
            1 => (0, (tx as i32 + 1) * tc),
            2 => (2, tz as i32 * tc),
            _ => (2, (tz as i32 + 1) * tc),
        };
        let along = 2 - axis;
        let mut points = BTreeMap::new();
        for p in &self.tiles[t].polygons {
            for v in &p.vertices {
                if v[axis] == line {
                    points.entry(v[along]).or_insert(*v);
                }
            }
        }
        points
    }

    /// Polygons of tile `t` with every side edge split at the vertices the
    /// tile across has on that side.
    fn stitched(&self, t: usize) -> Vec<TilePolygon> {
        let (tx, tz) = (t % self.columns, t / self.columns);
        let tc = self.tile_cells as i32;
        // For each side: the line, the axis it is constant on, the points
        // of the tile across.
        let mut sides = Vec::new();
        let across = [
            (tx > 0).then(|| (t - 1, 1, 0, tx as i32 * tc)),
            (tx + 1 < self.columns).then(|| (t + 1, 0, 0, (tx as i32 + 1) * tc)),
            (tz > 0).then(|| (t - self.columns, 3, 2, tz as i32 * tc)),
            (tz + 1 < self.rows).then(|| (t + self.columns, 2, 2, (tz as i32 + 1) * tc)),
        ];
        for (other, other_side, axis, line) in across.into_iter().flatten() {
            sides.push((axis, line, self.side_points(other, other_side)));
        }
        self.tiles[t]
            .polygons
            .iter()
            .map(|p| {
                let n = p.vertices.len();
                let mut vertices = Vec::with_capacity(n);
                for i in 0..n {
                    let (a, b) = (p.vertices[i], p.vertices[(i + 1) % n]);
                    vertices.push(a);
                    for (axis, line, points) in &sides {
                        if a[*axis] != *line || b[*axis] != *line {
                            continue;
                        }
                        let along = 2 - axis;
                        let (lo, hi) = (a[along].min(b[along]), a[along].max(b[along]));
                        let inner: Vec<[i32; 3]> =
                            points.range(lo + 1..hi).map(|(_, v)| *v).collect();
                        if a[along] < b[along] {
                            vertices.extend(inner);
                        } else {
                            vertices.extend(inner.into_iter().rev());
                        }
                    }
                }
                TilePolygon {
                    vertices,
                    region: p.region,
                    area: p.area,
                }
            })
            .collect()
    }

    fn assemble(&mut self) {
        let cs = self.config.cell_size;
        let ch = self.config.cell_height;
        let mut vertices: Vec<[i32; 3]> = Vec::new();
        let mut lookup: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        let mut polygons: Vec<RawPolygon> = Vec::new();
        let mut detail: Vec<DetailSubmesh> = Vec::new();
        let mut report = NavMeshBuildReport {
            grid_width: self.columns * self.tile_cells,
            grid_depth: self.rows * self.tile_cells,
            ..NavMeshBuildReport::default()
        };
        for t in 0..self.tiles.len() {
            let stitched = self.stitched(t);
            let shapes: Vec<Vec<[i32; 3]>> = stitched.iter().map(|p| p.vertices.clone()).collect();
            let cached = self.tiles[t]
                .detail
                .as_ref()
                .filter(|(key, _)| *key == shapes)
                .map(|(_, d)| d.clone());
            let tile_detail = match cached {
                Some(d) => d,
                None => {
                    let d = self.tile_detail(t, &stitched);
                    self.tiles[t].detail = Some((shapes, d.clone()));
                    d
                }
            };
            for (p, mut d) in stitched.into_iter().zip(tile_detail) {
                let indices: Vec<u32> = p
                    .vertices
                    .iter()
                    .map(|&v| add_vertex(&mut vertices, &mut lookup, v))
                    .collect();
                // Detail meshes start with the polygon vertices; use the
                // shared ones so that both always agree exactly.
                for (k, &i) in indices.iter().enumerate() {
                    let v = vertices[i as usize];
                    d.vertices[k] = [
                        self.origin[0] + v[0] as f32 * cs,
                        self.origin[1] + v[1] as f32 * ch,
                        self.origin[2] + v[2] as f32 * cs,
                    ];
                }
                let n = indices.len();
                polygons.push(RawPolygon {
                    vertices: indices,
                    neighbors: vec![None; n],
                    region: p.region,
                    area: p.area,
                });
                detail.push(d);
            }
            let r = self.tiles[t].report;
            report.solid_spans += r.solid_spans;
            report.walkable_spans += r.walkable_spans;
            report.regions += r.regions;
            report.contours += r.contours;
            report.merged_holes += r.merged_holes;
            report.skipped_contours += r.skipped_contours;
            report.triangulation_failures += r.triangulation_failures;
        }
        build_adjacency(&mut polygons);
        report.polygons = polygons.len();
        report.detail_vertices = detail.iter().map(|d| d.vertices.len()).sum();
        report.detail_triangles = detail.iter().map(|d| d.triangles.len()).sum();
        let world = vertices
            .iter()
            .map(|v| {
                [
                    self.origin[0] + v[0] as f32 * cs,
                    self.origin[1] + v[1] as f32 * ch,
                    self.origin[2] + v[2] as f32 * cs,
                ]
            })
            .collect();
        let extent = [
            self.origin[0] + (self.columns * self.tile_cells) as f32 * cs,
            self.top,
            self.origin[2] + (self.rows * self.tile_cells) as f32 * cs,
        ];
        self.mesh = NavMesh {
            links: Vec::new(),
            vertices: world,
            polygons: polygons
                .into_iter()
                .map(|p| NavPolygon {
                    vertices: p.vertices,
                    neighbors: p.neighbors,
                    region: p.region,
                    area: p.area,
                })
                .collect(),
            bounds_min: self.origin,
            bounds_max: extent,
            detail,
            report,
        };
        self.mesh.attach_links(&self.geometry.links, &self.config);
    }

    fn tile_detail(&self, t: usize, polygons: &[TilePolygon]) -> Vec<DetailSubmesh> {
        let Some(chf) = &self.tiles[t].regions else {
            return Vec::new();
        };
        let (tx, tz) = (t % self.columns, t / self.columns);
        let shift = [
            (tx * self.tile_cells) as i32 - self.border as i32,
            (tz * self.tile_cells) as i32 - self.border as i32,
        ];
        let mut mesh = RawPolyMesh::default();
        for p in polygons {
            let first = mesh.vertices.len() as u32;
            mesh.vertices.extend(
                p.vertices
                    .iter()
                    .map(|v| [v[0] - shift[0], v[1], v[2] - shift[1]]),
            );
            let n = p.vertices.len() as u32;
            mesh.polygons.push(RawPolygon {
                vertices: (first..first + n).collect(),
                neighbors: vec![None; n as usize],
                region: p.region,
                area: p.area,
            });
        }
        build_detail_for(chf, &mesh, &self.config)
    }
}

fn geometry_bounds(vertices: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut lo = vertices[0];
    let mut hi = vertices[0];
    for v in vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a]);
            hi[a] = hi[a].max(v[a]);
        }
    }
    (lo, hi)
}

/// Shares vertices at the same column corner whose heights differ by at most
/// two voxels, as within one build.
fn add_vertex(
    vertices: &mut Vec<[i32; 3]>,
    lookup: &mut BTreeMap<(i32, i32), Vec<u32>>,
    v: [i32; 3],
) -> u32 {
    let bucket = lookup.entry((v[0], v[2])).or_default();
    for &index in bucket.iter() {
        if (vertices[index as usize][1] - v[1]).abs() <= 2 {
            return index;
        }
    }
    let index = vertices.len() as u32;
    vertices.push(v);
    bucket.push(index);
    index
}
