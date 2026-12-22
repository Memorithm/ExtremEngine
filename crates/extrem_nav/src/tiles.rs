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
//!
//! Tiles can also be taken out of the mesh and put back, to keep only the
//! zones near the player loaded: [`TiledNavMesh::unload_tile`] releases a
//! tile and returns its polygons and detail as bytes, and
//! [`TiledNavMesh::load_tile`] restores them without voxelizing, unless an
//! obstacle or the geometry under the tile changed meanwhile.

use std::collections::BTreeMap;

use crate::compact::CompactHeightfield;
use crate::detail::DetailSubmesh;
use crate::heightfield::{Heightfield, SPAN_MAX};
use crate::polymesh::{RawPolyMesh, RawPolygon, build_adjacency};
use crate::serial::{
    NavDataError, Reader, TILE_MAGIC, TILES_MAGIC, TILES_VERSION, Writer, fingerprint, read_config,
    read_detail, read_report, write_config, write_detail, write_link, write_report, write_volume,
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
    /// Detail meshes of `polygons` before stitching, for a tile restored
    /// without its floor.
    base_detail: Option<Vec<DetailSubmesh>>,
    report: NavMeshBuildReport,
    /// Taken out of the mesh by [`TiledNavMesh::unload_tile`].
    unloaded: bool,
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
    /// Tiles were unloaded or loaded since the last assembly.
    dirty: bool,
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
            dirty: false,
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

    /// No change waits for [`Self::update`]: no pending tile, and no tile
    /// loaded or unloaded since the last assembly.
    pub fn is_up_to_date(&self) -> bool {
        self.pending.is_empty() && !self.dirty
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
        // Unloaded tiles are checked again when they are loaded.
        let tiles = &self.tiles;
        self.pending.retain(|&t, _| !tiles[t].unloaded);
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

    /// Encodes the tiles: configuration, layout, obstacles, polygons and
    /// detail meshes. The level geometry is not included; [`Self::load`]
    /// takes it again and checks it is the same.
    pub fn save(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes.extend(TILES_MAGIC);
        w.u32(TILES_VERSION);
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
            write_obstacle(&mut w, o);
        }
        w.len(self.pending.len());
        for (&t, &kind) in &self.pending {
            w.len(t);
            w.u8(match kind {
                Pending::Polygons => 0,
                Pending::Voxels => 1,
            });
        }
        for t in 0..self.tiles.len() {
            w.bool(self.tiles[t].unloaded);
            if !self.tiles[t].unloaded {
                self.write_tile(&mut w, t);
            }
        }
        w.bytes
    }

    fn write_tile(&self, w: &mut Writer, t: usize) {
        let tile = &self.tiles[t];
        write_report(w, &tile.report);
        write_polygons(w, &tile.polygons);
        for d in &self.base_detail(t) {
            write_detail(w, d);
        }
        // The stitched detail, reused while the neighbours stay the same.
        match &tile.detail {
            Some((shapes, detail)) => {
                w.bool(true);
                w.len(shapes.len());
                for shape in shapes {
                    w.len(shape.len());
                    shape.iter().for_each(|v| v.iter().for_each(|&c| w.i32(c)));
                }
                detail.iter().for_each(|d| write_detail(w, d));
            }
            None => w.bool(false),
        }
    }

    /// Reads what [`Self::write_tile`] wrote for tile `t`.
    fn read_tile(&self, r: &mut Reader<'_>, t: usize) -> Result<Tile, NavDataError> {
        let (tx, tz) = ((t % self.columns) as i32, (t / self.columns) as i32);
        let tc = self.tile_cells as i32;
        let report = read_report(r)?;
        let polygons = read_polygons(r, [tx * tc, tz * tc], tc)?;
        let base_detail = polygons
            .iter()
            .map(|p| read_detail(r, p.vertices.len(), None))
            .collect::<Result<Vec<_>, _>>()?;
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
                .map(|shape| read_detail(r, shape.len(), None))
                .collect::<Result<Vec<_>, _>>()?;
            Some((shapes, detail))
        } else {
            None
        };
        Ok(Tile {
            polygons,
            detail,
            base_detail: Some(base_detail),
            report,
            ..Tile::default()
        })
    }

    /// Detail meshes of the tile's polygons before stitching.
    fn base_detail(&self, t: usize) -> Vec<DetailSubmesh> {
        let tile = &self.tiles[t];
        match &tile.base_detail {
            Some(detail) => detail.clone(),
            None => self.tile_detail(t, &tile.polygons),
        }
    }

    /// Restores tiles written by [`Self::save`] for the same geometry,
    /// without rebuilding them. A loaded tile is voxelized again only when
    /// an obstacle or a geometry change reaches it.
    pub fn load(bytes: &[u8], input: &TriangleMesh<'_>) -> Result<Self, NavDataError> {
        input.validate()?;
        let mut r = Reader::new(bytes);
        r.header(TILES_MAGIC, TILES_VERSION)?;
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
            let o = read_obstacle(&mut r)?;
            if id >= next_obstacle || obstacles.insert(id, o).is_some() {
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
            tiles: Vec::with_capacity(count.min(4096)),
            pending: BTreeMap::new(),
            dirty: false,
            mesh: NavMesh::empty(origin, bmax),
        };
        for t in 0..count {
            let tile = if r.bool()? {
                Tile {
                    unloaded: true,
                    ..Tile::default()
                }
            } else {
                tiled.read_tile(&mut r, t)?
            };
            tiled.tiles.push(tile);
        }
        r.finish()?;
        tiled.store_geometry(input)?;
        if tiled.geometry.fingerprint() != fingerprint {
            return Err(NavDataError::GeometryMismatch);
        }
        if pending.is_empty() {
            tiled.assemble();
        } else {
            tiled.pending = pending;
            tiled.update()?;
        }
        Ok(tiled)
    }

    /// Tiles whose square overlaps the world XZ rectangle `min`..`max`.
    pub fn tiles_overlapping(&self, min: [f32; 2], max: [f32; 2]) -> Vec<(usize, usize)> {
        let size = self.tile_size();
        let range = |lo: f32, hi: f32, origin: f32, count: usize| {
            if !(lo.is_finite() && hi.is_finite()) || hi < lo {
                return 0..0;
            }
            let first = ((lo - origin) / size).floor().max(0.0) as usize;
            let last = ((hi - origin) / size).floor();
            if last < 0.0 {
                return 0..0;
            }
            first..(last as usize + 1).min(count)
        };
        let mut out = Vec::new();
        for tz in range(min[1], max[1], self.origin[2], self.rows) {
            for tx in range(min[0], max[0], self.origin[0], self.columns) {
                out.push((tx, tz));
            }
        }
        out
    }

    /// The tile is part of the mesh (not taken out by [`Self::unload_tile`]).
    pub fn is_tile_loaded(&self, tx: usize, tz: usize) -> bool {
        tx < self.columns && tz < self.rows && !self.tiles[tz * self.columns + tx].unloaded
    }

    /// Takes tile `(tx, tz)` out of the mesh at the next [`Self::update`]
    /// and releases its floor, polygons and detail. Returns them encoded,
    /// for [`Self::load_tile`]; `None` for a tile outside the grid or
    /// already unloaded. A tile with changes pending is saved as stale and
    /// rebuilt when loaded.
    pub fn unload_tile(&mut self, tx: usize, tz: usize) -> Option<Vec<u8>> {
        if !self.is_tile_loaded(tx, tz) {
            return None;
        }
        let t = tz * self.columns + tx;
        let stale = self.pending.remove(&t).is_some();
        let mut w = Writer::default();
        w.bytes.extend(TILE_MAGIC);
        w.u32(TILES_VERSION);
        self.write_tile_header(&mut w, t);
        w.bool(stale);
        self.write_tile(&mut w, t);
        self.tiles[t] = Tile {
            unloaded: true,
            ..Tile::default()
        };
        self.dirty = true;
        Some(w.bytes)
    }

    /// What a tile's data must match: layout, geometry and the obstacles
    /// over the tile.
    fn write_tile_header(&self, w: &mut Writer, t: usize) {
        write_config(w, &self.config);
        w.len(self.tile_cells);
        w.vec3(self.origin);
        w.len(self.columns);
        w.len(self.rows);
        w.len(t);
        w.u64(self.geometry.fingerprint());
        w.u64(self.obstacle_stamp(t));
    }

    /// Fingerprint of the obstacles whose volume overlaps tile `t`.
    fn obstacle_stamp(&self, t: usize) -> u64 {
        let mut w = Writer::default();
        for (&id, o) in &self.obstacles {
            if self
                .tiles_touched(&o.volume(self.config.agent_radius), 0.0)
                .contains(&t)
            {
                w.u32(id);
                write_obstacle(&mut w, o);
            }
        }
        fingerprint(&w.bytes)
    }

    /// Puts back a tile returned by [`Self::unload_tile`]; it joins the
    /// mesh at the next [`Self::update`]. The tile is rebuilt instead when
    /// the geometry or the obstacles over it changed since it was unloaded.
    /// Returns its coordinates.
    pub fn load_tile(&mut self, bytes: &[u8]) -> Result<(usize, usize), NavDataError> {
        let mut r = Reader::new(bytes);
        r.header(TILE_MAGIC, TILES_VERSION)?;
        let config = read_config(&mut r)?;
        let layout_matches = config == self.config
            && r.u32()? as usize == self.tile_cells
            && r.vec3()? == self.origin
            && r.u32()? as usize == self.columns
            && r.u32()? as usize == self.rows;
        if !layout_matches {
            return Err(NavDataError::Invalid("tile layout"));
        }
        let t = r.u32()? as usize;
        if t >= self.tiles.len() {
            return Err(NavDataError::Invalid("tile index"));
        }
        if !self.tiles[t].unloaded {
            return Err(NavDataError::Invalid("tile already loaded"));
        }
        let geometry = r.u64()?;
        let obstacles = r.u64()?;
        let stale = r.bool()?;
        let tile = self.read_tile(&mut r, t)?;
        r.finish()?;
        self.tiles[t] = tile;
        if stale || geometry != self.geometry.fingerprint() || obstacles != self.obstacle_stamp(t) {
            self.pending.insert(t, Pending::Voxels);
        }
        self.dirty = true;
        Ok((t % self.columns, t / self.columns))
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
        // Obstacles are cut after erosion, so only the tiles whose square
        // they overlap change. New geometry also changes the erosion and
        // filters of the tiles whose border it reaches.
        let margin = match kind {
            Pending::Polygons => 0.0,
            Pending::Voxels => self.border as f32 * self.config.cell_size,
        };
        for t in self.tiles_touched(volume, margin) {
            let entry = self.pending.entry(t).or_insert(kind);
            *entry = (*entry).max(kind);
        }
    }

    /// Tiles whose square, grown by `margin`, overlaps the volume.
    fn tiles_touched(&self, volume: &AreaVolume, margin: f32) -> Vec<usize> {
        let (lo, hi) = volume.bounds();
        let size = self.tile_size();
        let range = |lo: f32, hi: f32, origin: f32, count: usize| {
            let first = ((lo - margin - origin) / size).floor().max(0.0) as usize;
            let last = ((hi + margin - origin) / size).floor();
            if last < 0.0 {
                return 0..0;
            }
            first..(last as usize + 1).min(count)
        };
        let mut out = Vec::new();
        for tz in range(lo[2], hi[2], self.origin[2], self.rows) {
            for tx in range(lo[0], hi[0], self.origin[0], self.columns) {
                out.push(tz * self.columns + tx);
            }
        }
        out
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
        tile.base_detail = None;
        tile.unloaded = false;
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
        self.dirty = false;
        for t in 0..self.tiles.len() {
            if self.tiles[t].unloaded {
                continue;
            }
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
                    let d = self.stitched_detail(t, &stitched);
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

    /// Detail meshes of the stitched polygons of tile `t`: built from its
    /// floor when it has one, otherwise from its saved detail with the side
    /// vertices inserted.
    fn stitched_detail(&self, t: usize, stitched: &[TilePolygon]) -> Vec<DetailSubmesh> {
        let tile = &self.tiles[t];
        let Some(base) = tile.base_detail.as_ref().filter(|_| tile.regions.is_none()) else {
            return self.tile_detail(t, stitched);
        };
        let cs = self.config.cell_size;
        let ch = self.config.cell_height;
        let world = |v: [i32; 3]| {
            [
                self.origin[0] + v[0] as f32 * cs,
                self.origin[1] + v[1] as f32 * ch,
                self.origin[2] + v[2] as f32 * cs,
            ]
        };
        tile.polygons
            .iter()
            .zip(base)
            .zip(stitched)
            .map(|((p, d), s)| {
                stitch_detail(d, &p.vertices, &s.vertices, world).unwrap_or_else(|| {
                    // Fall back to a fan over the stitched outline.
                    let vertices: Vec<[f32; 3]> = s.vertices.iter().map(|&v| world(v)).collect();
                    let n = vertices.len().min(255);
                    DetailSubmesh {
                        vertices,
                        triangles: (1..n.saturating_sub(1))
                            .map(|i| [0, i as u8, i as u8 + 1, 0])
                            .collect(),
                    }
                })
            })
            .collect()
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

fn write_obstacle(w: &mut Writer, o: &Obstacle) {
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

fn read_obstacle(r: &mut Reader<'_>) -> Result<Obstacle, NavDataError> {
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
    if !o.valid() {
        return Err(NavDataError::Invalid("obstacle"));
    }
    Ok(o)
}

/// Detail mesh of a polygon whose outline `outline` became `stitched` by
/// gaining vertices on its sides: each new vertex splits the boundary
/// triangle edge it lies on, and the vertices are reordered so that the
/// stitched outline comes first. `None` when a vertex lies on no boundary
/// edge or the detail mesh would exceed 255 vertices.
fn stitch_detail(
    base: &DetailSubmesh,
    outline: &[[i32; 3]],
    stitched: &[[i32; 3]],
    world: impl Fn([i32; 3]) -> [f32; 3],
) -> Option<DetailSubmesh> {
    if base.vertices.len() < outline.len() {
        return None;
    }
    let mut vertices = base.vertices.clone();
    let mut triangles = base.triangles.clone();
    let mut order = Vec::with_capacity(stitched.len());
    let mut next = 0;
    for &v in stitched {
        if outline.get(next) == Some(&v) {
            order.push(next);
            next += 1;
            continue;
        }
        let p = world(v);
        if vertices.len() >= 255 {
            return None;
        }
        let (tri, edge, t) = triangles.iter().enumerate().find_map(|(i, tri)| {
            (0..3).find_map(|k| {
                if (tri[3] >> (2 * k)) & 0b11 == 0 {
                    return None;
                }
                let a = vertices[usize::from(tri[k])];
                let b = vertices[usize::from(tri[(k + 1) % 3])];
                let t = along_segment(p, a, b)?;
                Some((i, k, t))
            })
        })?;
        let old = triangles[tri];
        let (a, b) = (old[edge], old[(edge + 1) % 3]);
        let c = old[(edge + 2) % 3];
        let (pa, pb) = (vertices[usize::from(a)], vertices[usize::from(b)]);
        let index = vertices.len() as u8;
        vertices.push([p[0], pa[1] + (pb[1] - pa[1]) * t, p[2]]);
        // Flags of the edges a-b, b-c and c-a of the old triangle.
        let flag = |k: usize| (old[3] >> (2 * ((edge + k) % 3))) & 0b11;
        let boundary = flag(0);
        triangles[tri] = [a, index, c, boundary | (flag(2) << 4)];
        triangles.push([index, b, c, boundary | (flag(1) << 2)]);
        order.push(usize::from(index));
    }
    if next != outline.len() {
        return None;
    }
    // Stitched outline first, then the remaining detail vertices.
    let mut remap = vec![usize::MAX; vertices.len()];
    let mut reordered = Vec::with_capacity(vertices.len());
    for &o in &order {
        remap[o] = reordered.len();
        reordered.push(vertices[o]);
    }
    for (i, v) in vertices.iter().enumerate() {
        if remap[i] == usize::MAX {
            remap[i] = reordered.len();
            reordered.push(*v);
        }
    }
    let triangles = triangles
        .into_iter()
        .map(|t| {
            [
                remap[usize::from(t[0])] as u8,
                remap[usize::from(t[1])] as u8,
                remap[usize::from(t[2])] as u8,
                t[3],
            ]
        })
        .collect();
    Some(DetailSubmesh {
        vertices: reordered,
        triangles,
    })
}

/// Position of `p` along `a`..`b` in XZ, strictly between the ends and
/// within 1 mm of the segment.
fn along_segment(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = dx * dx + dz * dz;
    if len2 <= 0.0 {
        return None;
    }
    let t = ((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / len2;
    let (qx, qz) = (a[0] + dx * t - p[0], a[2] + dz * t - p[2]);
    (t > 1e-4 && t < 1.0 - 1e-4 && qx * qx + qz * qz < 1e-6).then_some(t)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detail::DETAIL_EDGE_BOUNDARY;

    fn area(d: &DetailSubmesh) -> f32 {
        d.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| d.vertices[usize::from(t[k])]);
                ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])) * 0.5
            })
            .sum()
    }

    #[test]
    fn stitching_splits_boundary_edges_and_puts_the_outline_first() {
        let b = DETAIL_EDGE_BOUNDARY;
        let outline = [[0, 0, 0], [0, 2, 10], [10, 4, 10], [10, 0, 0]];
        let world = |v: [i32; 3]| [v[0] as f32, v[1] as f32 * 0.5, v[2] as f32];
        let mut vertices: Vec<[f32; 3]> = outline.iter().map(|&v| world(v)).collect();
        // An inner sample, as detail meshes have.
        vertices.push([5.0, 1.0, 5.0]);
        let base = DetailSubmesh {
            vertices,
            triangles: vec![[0, 1, 4, b], [1, 2, 4, b], [2, 3, 4, b], [3, 0, 4, b]],
        };
        let stitched = [
            [0, 0, 0],
            [0, 1, 5],
            [0, 2, 10],
            [10, 4, 10],
            [10, 2, 5],
            [10, 0, 0],
        ];
        let d = stitch_detail(&base, &outline, &stitched, world).unwrap();
        let expected: Vec<[f32; 3]> = stitched.iter().map(|&v| world(v)).collect();
        assert_eq!(d.vertices[..6], expected[..]);
        assert_eq!(d.vertices[6], [5.0, 1.0, 5.0]);
        assert_eq!(d.triangles.len(), 6);
        assert!((area(&d) - area(&base)).abs() < 1e-4);
        assert!(area(&base).abs() > 99.0);
        // Every outline edge is a boundary edge of exactly one triangle.
        let n = stitched.len();
        for i in 0..n {
            let (p, q) = (i as u8, ((i + 1) % n) as u8);
            let owners = d
                .triangles
                .iter()
                .filter(|t| {
                    (0..3).any(|k| {
                        let (a, c) = (t[k], t[(k + 1) % 3]);
                        ((a, c) == (p, q) || (a, c) == (q, p)) && (t[3] >> (2 * k)) & 0b11 == b
                    })
                })
                .count();
            assert_eq!(owners, 1, "edge {p}-{q}");
        }
        // A vertex on no boundary edge cannot be stitched in.
        let wrong = [[0, 0, 0], [3, 0, 3], [0, 2, 10], [10, 4, 10], [10, 0, 0]];
        assert!(stitch_detail(&base, &outline, &wrong, world).is_none());
    }
}
