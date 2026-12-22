//! Versioned little-endian encoding of navigation meshes and tile sets.
//!
//! Decoding is fail-closed: every count is checked against the bytes left
//! before anything is allocated, every index against what it points into,
//! and every float for finiteness, so a damaged or hostile file gives an
//! error instead of a mesh that panics later.

use std::fmt;

use crate::detail::DetailSubmesh;
use crate::{
    AreaVolume, NavLink, NavMesh, NavMeshBuildReport, NavMeshConfig, NavMeshError, NavPolygon,
    OffMeshLink, Partition,
};

pub(crate) const MESH_MAGIC: [u8; 4] = *b"XNVM";
pub(crate) const TILES_MAGIC: [u8; 4] = *b"XNVT";
pub(crate) const TILE_MAGIC: [u8; 4] = *b"XNVC";
/// Version of the mesh format.
pub(crate) const VERSION: u32 = 1;
/// Version of the tile set format (2: every tile keeps its own detail).
pub(crate) const TILES_VERSION: u32 = 2;

/// Failure while decoding navigation data.
#[derive(Clone, Debug, PartialEq)]
pub enum NavDataError {
    /// The data ends before the structure it describes.
    Truncated,
    /// The data does not start with the expected tag.
    WrongMagic,
    UnsupportedVersion(u32),
    /// A value is out of range or inconsistent; names what.
    Invalid(&'static str),
    /// Saved tiles were built from other geometry than the one supplied.
    GeometryMismatch,
    /// The saved configuration or geometry is refused by the builder.
    Build(NavMeshError),
}

impl fmt::Display for NavDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "navigation data is truncated"),
            Self::WrongMagic => write!(f, "not navigation data"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported navigation data version {v}"),
            Self::Invalid(what) => write!(f, "invalid navigation data: {what}"),
            Self::GeometryMismatch => write!(f, "saved tiles do not match this geometry"),
            Self::Build(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for NavDataError {}

impl From<NavMeshError> for NavDataError {
    fn from(error: NavMeshError) -> Self {
        Self::Build(error)
    }
}

#[derive(Default)]
pub(crate) struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }

    pub fn u16(&mut self, v: u16) {
        self.bytes.extend(v.to_le_bytes());
    }

    pub fn u32(&mut self, v: u32) {
        self.bytes.extend(v.to_le_bytes());
    }

    pub fn i32(&mut self, v: i32) {
        self.bytes.extend(v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.bytes.extend(v.to_le_bytes());
    }

    pub fn f32(&mut self, v: f32) {
        self.bytes.extend(v.to_le_bytes());
    }

    pub fn len(&mut self, n: usize) {
        self.u32(u32::try_from(n).expect("navigation data counts fit in 32 bits"));
    }

    pub fn vec3(&mut self, v: [f32; 3]) {
        v.into_iter().for_each(|c| self.f32(c));
    }

    pub fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], NavDataError> {
        let end = self.at.checked_add(n).ok_or(NavDataError::Truncated)?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or(NavDataError::Truncated)?;
        self.at = end;
        Ok(slice)
    }

    pub fn finish(&self) -> Result<(), NavDataError> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(NavDataError::Invalid("trailing bytes"))
        }
    }

    pub fn header(&mut self, magic: [u8; 4], version: u32) -> Result<(), NavDataError> {
        if self.take(4)? != magic {
            return Err(NavDataError::WrongMagic);
        }
        match self.u32()? {
            v if v == version => Ok(()),
            v => Err(NavDataError::UnsupportedVersion(v)),
        }
    }

    pub fn u8(&mut self) -> Result<u8, NavDataError> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, NavDataError> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("2 bytes"),
        ))
    }

    pub fn u32(&mut self) -> Result<u32, NavDataError> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    pub fn i32(&mut self) -> Result<i32, NavDataError> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    pub fn u64(&mut self) -> Result<u64, NavDataError> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }

    pub fn f32(&mut self) -> Result<f32, NavDataError> {
        let v = f32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes"));
        if v.is_finite() {
            Ok(v)
        } else {
            Err(NavDataError::Invalid("non-finite number"))
        }
    }

    /// A count of items each taking at least `min_size` bytes.
    pub fn len(&mut self, min_size: usize) -> Result<usize, NavDataError> {
        let n = self.u32()? as usize;
        let left = self.bytes.len() - self.at;
        if n.saturating_mul(min_size.max(1)) > left {
            return Err(NavDataError::Truncated);
        }
        Ok(n)
    }

    pub fn vec3(&mut self) -> Result<[f32; 3], NavDataError> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    pub fn bool(&mut self) -> Result<bool, NavDataError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(NavDataError::Invalid("boolean")),
        }
    }
}

pub(crate) fn write_config(w: &mut Writer, c: &NavMeshConfig) {
    for v in [
        c.cell_size,
        c.cell_height,
        c.agent_height,
        c.agent_radius,
        c.agent_max_climb,
        c.agent_max_slope_degrees,
    ] {
        w.f32(v);
    }
    w.u32(c.min_region_area);
    w.u32(c.merge_region_area);
    w.u8(match c.partition {
        Partition::Watershed => 0,
        Partition::Monotone => 1,
        Partition::Layers => 2,
    });
    w.bool(c.median_area_filter);
    w.f32(c.max_edge_length);
    w.f32(c.max_simplification_error);
    w.len(c.max_verts_per_polygon);
    w.f32(c.detail_sample_distance);
    w.f32(c.detail_sample_max_error);
}

pub(crate) fn read_config(r: &mut Reader<'_>) -> Result<NavMeshConfig, NavDataError> {
    let config = NavMeshConfig {
        cell_size: r.f32()?,
        cell_height: r.f32()?,
        agent_height: r.f32()?,
        agent_radius: r.f32()?,
        agent_max_climb: r.f32()?,
        agent_max_slope_degrees: r.f32()?,
        min_region_area: r.u32()?,
        merge_region_area: r.u32()?,
        partition: match r.u8()? {
            0 => Partition::Watershed,
            1 => Partition::Monotone,
            2 => Partition::Layers,
            _ => return Err(NavDataError::Invalid("partition")),
        },
        median_area_filter: r.bool()?,
        max_edge_length: r.f32()?,
        max_simplification_error: r.f32()?,
        max_verts_per_polygon: r.u32()? as usize,
        detail_sample_distance: r.f32()?,
        detail_sample_max_error: r.f32()?,
    };
    config.validate()?;
    Ok(config)
}

pub(crate) fn write_report(w: &mut Writer, r: &NavMeshBuildReport) {
    for v in [
        r.grid_width,
        r.grid_depth,
        r.solid_spans,
        r.walkable_spans,
        r.regions,
        r.contours,
        r.merged_holes,
        r.skipped_contours,
        r.triangulation_failures,
        r.polygons,
        r.detail_vertices,
        r.detail_triangles,
        r.links,
        r.unattached_links,
    ] {
        w.u64(v as u64);
    }
}

pub(crate) fn read_report(r: &mut Reader<'_>) -> Result<NavMeshBuildReport, NavDataError> {
    let mut next = || -> Result<usize, NavDataError> {
        usize::try_from(r.u64()?).map_err(|_| NavDataError::Invalid("report count"))
    };
    Ok(NavMeshBuildReport {
        grid_width: next()?,
        grid_depth: next()?,
        solid_spans: next()?,
        walkable_spans: next()?,
        regions: next()?,
        contours: next()?,
        merged_holes: next()?,
        skipped_contours: next()?,
        triangulation_failures: next()?,
        polygons: next()?,
        detail_vertices: next()?,
        detail_triangles: next()?,
        links: next()?,
        unattached_links: next()?,
    })
}

pub(crate) fn write_detail(w: &mut Writer, d: &DetailSubmesh) {
    w.len(d.vertices.len());
    d.vertices.iter().for_each(|&v| w.vec3(v));
    w.len(d.triangles.len());
    for t in &d.triangles {
        w.bytes.extend(t);
    }
}

/// A detail mesh starting with the `corners` polygon vertices, which must
/// equal `exact` when given.
pub(crate) fn read_detail(
    r: &mut Reader<'_>,
    corners: usize,
    exact: Option<&[[f32; 3]]>,
) -> Result<DetailSubmesh, NavDataError> {
    let nv = r.len(12)?;
    let vertices = (0..nv).map(|_| r.vec3()).collect::<Result<Vec<_>, _>>()?;
    let nt = r.len(4)?;
    let mut triangles = Vec::with_capacity(nt);
    for _ in 0..nt {
        let t: [u8; 4] = r.take(4)?.try_into().expect("4 bytes");
        if t[..3].iter().any(|&i| usize::from(i) >= nv) {
            return Err(NavDataError::Invalid("detail triangle index"));
        }
        triangles.push(t);
    }
    if nv < corners || exact.is_some_and(|p| vertices[..corners] != *p) {
        return Err(NavDataError::Invalid(
            "detail mesh does not start with its polygon",
        ));
    }
    Ok(DetailSubmesh {
        vertices,
        triangles,
    })
}

pub(crate) fn write_volume(w: &mut Writer, v: &AreaVolume) {
    match v {
        AreaVolume::Prism {
            points,
            min_y,
            max_y,
            area,
        } => {
            w.u8(0);
            w.len(points.len());
            for p in points {
                w.f32(p[0]);
                w.f32(p[1]);
            }
            w.f32(*min_y);
            w.f32(*max_y);
            w.u8(*area);
        }
        AreaVolume::Box { min, max, area } => {
            w.u8(1);
            w.vec3(*min);
            w.vec3(*max);
            w.u8(*area);
        }
        AreaVolume::Cylinder {
            base,
            radius,
            height,
            area,
        } => {
            w.u8(2);
            w.vec3(*base);
            w.f32(*radius);
            w.f32(*height);
            w.u8(*area);
        }
    }
}

pub(crate) fn write_link(w: &mut Writer, l: &OffMeshLink) {
    w.vec3(l.start);
    w.vec3(l.end);
    w.f32(l.radius);
    w.bool(l.bidirectional);
    w.u8(l.area);
    w.u32(l.user_id);
}

impl NavMesh {
    /// Encodes the mesh, with its detail meshes, links and report.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes.extend(MESH_MAGIC);
        w.u32(VERSION);
        self.write_body(&mut w);
        w.bytes
    }

    /// Decodes a mesh written by [`Self::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NavDataError> {
        let mut r = Reader::new(bytes);
        r.header(MESH_MAGIC, VERSION)?;
        let mesh = Self::read_body(&mut r)?;
        r.finish()?;
        Ok(mesh)
    }

    fn write_body(&self, w: &mut Writer) {
        w.vec3(self.bounds_min);
        w.vec3(self.bounds_max);
        w.len(self.vertices.len());
        self.vertices.iter().for_each(|&v| w.vec3(v));
        w.len(self.polygons.len());
        for (p, d) in self.polygons.iter().zip(&self.detail) {
            w.len(p.vertices.len());
            for (&v, n) in p.vertices.iter().zip(&p.neighbors) {
                w.u32(v);
                w.u32(n.unwrap_or(u32::MAX));
            }
            w.u16(p.region);
            w.u8(p.area);
            write_detail(w, d);
        }
        w.len(self.links.len());
        for l in &self.links {
            w.vec3(l.start);
            w.vec3(l.end);
            w.u32(l.start_polygon);
            w.u32(l.end_polygon);
            w.bool(l.bidirectional);
            w.u8(l.area);
            w.u32(l.user_id);
        }
        write_report(w, &self.report);
    }

    fn read_body(r: &mut Reader<'_>) -> Result<Self, NavDataError> {
        let bounds_min = r.vec3()?;
        let bounds_max = r.vec3()?;
        let nv = r.len(12)?;
        let vertices = (0..nv).map(|_| r.vec3()).collect::<Result<Vec<_>, _>>()?;
        let np = r.len(4)?;
        let mut polygons = Vec::with_capacity(np);
        let mut detail = Vec::with_capacity(np);
        for _ in 0..np {
            let n = r.len(8)?;
            if n < 3 {
                return Err(NavDataError::Invalid("polygon with fewer than 3 vertices"));
            }
            let mut poly = NavPolygon {
                vertices: Vec::with_capacity(n),
                neighbors: Vec::with_capacity(n),
                region: 0,
                area: 0,
            };
            for _ in 0..n {
                let v = r.u32()?;
                if v as usize >= nv {
                    return Err(NavDataError::Invalid("polygon vertex index"));
                }
                let nb = r.u32()?;
                if nb != u32::MAX && nb as usize >= np {
                    return Err(NavDataError::Invalid("polygon neighbour index"));
                }
                poly.vertices.push(v);
                poly.neighbors.push((nb != u32::MAX).then_some(nb));
            }
            poly.region = r.u16()?;
            poly.area = r.u8()?;
            let corners: Vec<[f32; 3]> = poly
                .vertices
                .iter()
                .map(|&v| vertices[v as usize])
                .collect();
            detail.push(read_detail(r, corners.len(), Some(&corners))?);
            polygons.push(poly);
        }
        let nl = r.len(38)?;
        let mut links = Vec::with_capacity(nl);
        for _ in 0..nl {
            let link = NavLink {
                start: r.vec3()?,
                end: r.vec3()?,
                start_polygon: r.u32()?,
                end_polygon: r.u32()?,
                bidirectional: r.bool()?,
                area: r.u8()?,
                user_id: r.u32()?,
            };
            if link.start_polygon as usize >= np
                || link.end_polygon as usize >= np
                || link.area == crate::NULL_AREA
            {
                return Err(NavDataError::Invalid("link"));
            }
            links.push(link);
        }
        let report = read_report(r)?;
        Ok(Self {
            vertices,
            polygons,
            links,
            bounds_min,
            bounds_max,
            detail,
            report,
        })
    }
}

/// FNV-1a over bytes, to recognise the geometry saved tiles came from.
pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
