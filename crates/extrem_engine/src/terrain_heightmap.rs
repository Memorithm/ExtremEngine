//! Opt-in GPU heightmap drawing of a [`Terrain`].
//!
//! [`TerrainHeightmap`] turns the terrain into one [`HeightmapTile`] per region (heights with
//! an apron for normals, shaded colours, hole mask) and the level-of-detail selection into
//! [`HeightmapPatch`]es, for [`extrem_gpu::MeshRenderer::set_heightmap`]. Patch meshes are not
//! built on the CPU at all; a brush edit re-uploads the tiles of the touched regions only.
//!
//! This is an alternative to [`crate::TerrainRenderer`], not a complement: draw a terrain
//! through one of them. The mesh path keeps the full forward shading (shadows, sky, weather);
//! the heightmap path shades with the sun and ambient fill only.

use std::collections::HashMap;
use std::sync::Arc;

use extrem_gpu::{HeightmapLayer, HeightmapPatch, HeightmapTile};
use extrem_math::Vec3;
use extrem_terrain::{LodSettings, RegionCoord, Terrain, TerrainPalette, VertexRect};

use crate::TerrainRenderError;

/// Counters of one [`TerrainHeightmap::layer`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainHeightmapStats {
    pub tiles: usize,
    /// Tiles rebuilt this call because their region or a neighbour changed.
    pub rebuilt_tiles: usize,
    pub patches: usize,
}

struct CachedTile {
    dependencies: Vec<Option<u64>>,
    tile: Arc<HeightmapTile>,
}

/// Builds heightmap layers for the GPU, caching tiles between calls.
pub struct TerrainHeightmap {
    pub settings: LodSettings,
    pub palette: TerrainPalette,
    /// Depth of the crack-hiding skirts, in world units.
    pub skirt_depth: f32,
    tiles: HashMap<RegionCoord, CachedTile>,
    /// Terrain revision at the end of the last successful call.
    synced_revision: Option<u64>,
}

impl Default for TerrainHeightmap {
    fn default() -> Self {
        Self::new(LodSettings::default(), TerrainPalette::default())
    }
}

impl TerrainHeightmap {
    pub fn new(settings: LodSettings, palette: TerrainPalette) -> Self {
        Self {
            settings,
            palette,
            skirt_depth: 2.0,
            tiles: HashMap::new(),
            synced_revision: None,
        }
    }

    /// Drops every cached tile, for example after changing the palette.
    pub fn invalidate(&mut self) {
        self.tiles.clear();
        self.synced_revision = None;
    }

    /// Selects patches around `camera` and returns the layer to draw, with statistics.
    pub fn layer(
        &mut self,
        terrain: &Terrain,
        camera: Vec3,
    ) -> Result<(HeightmapLayer, TerrainHeightmapStats), TerrainRenderError> {
        let patches = terrain.select_patches(camera, &self.settings)?;
        let size = terrain.config().region_size();
        let apron = size / self.settings.patch_cells;
        self.tiles.retain(|coord, _| terrain.has_region(*coord));

        let mut stats = TerrainHeightmapStats::default();
        let mut layer = HeightmapLayer {
            tiles: Vec::new(),
            patches: Vec::with_capacity(patches.len()),
            cells: self.settings.patch_cells,
            skirt_depth: self.skirt_depth,
        };
        // Rectangles edited since the last call: a tile whose neighbourhood changed is still
        // fresh when no edit reaches the samples it holds.
        let changes = self
            .synced_revision
            .and_then(|revision| terrain.changes_since(revision));
        let mut indices: HashMap<RegionCoord, usize> = HashMap::new();
        for patch in patches {
            let index = match indices.get(&patch.region) {
                Some(&index) => index,
                None => {
                    let dependencies = neighbourhood(terrain, patch.region);
                    let read = tile_rect(patch.region, size, apron);
                    let fresh = match self.tiles.get_mut(&patch.region) {
                        // A tile built for a smaller apron cannot serve coarser patches.
                        Some(cached) if cached.tile.apron() != apron => None,
                        Some(cached) if cached.dependencies == dependencies => {
                            Some(Arc::clone(&cached.tile))
                        }
                        Some(cached)
                            if changes.as_ref().is_some_and(|changes| {
                                !changes.iter().any(|rect| rect.intersects(&read))
                            }) =>
                        {
                            cached.dependencies = dependencies.clone();
                            Some(Arc::clone(&cached.tile))
                        }
                        _ => None,
                    };
                    let tile = match fresh {
                        Some(tile) => tile,
                        None => {
                            let tile =
                                Arc::new(build_tile(terrain, &self.palette, patch.region, apron)?);
                            stats.rebuilt_tiles += 1;
                            self.tiles.insert(
                                patch.region,
                                CachedTile {
                                    dependencies,
                                    tile: Arc::clone(&tile),
                                },
                            );
                            tile
                        }
                    };
                    layer.tiles.push(tile);
                    indices.insert(patch.region, layer.tiles.len() - 1);
                    layer.tiles.len() - 1
                }
            };
            let (rx, rz) = region_origin(patch.region, size);
            let local = |value: i64, origin: i64| {
                u32::try_from(value - origin)
                    .map_err(|_| TerrainRenderError::Mesh(extrem_gpu::MeshError::IndexOutOfBounds))
            };
            layer.patches.push(HeightmapPatch {
                tile: index,
                origin: [local(patch.origin.0, rx)?, local(patch.origin.1, rz)?],
                stride: patch.stride,
            });
        }
        stats.tiles = layer.tiles.len();
        stats.patches = layer.patches.len();
        layer.validate()?;
        self.synced_revision = Some(terrain.revision());
        Ok((layer, stats))
    }
}

fn region_origin(coord: RegionCoord, size: u32) -> (i64, i64) {
    (
        i64::from(coord.x) * i64::from(size),
        i64::from(coord.z) * i64::from(size),
    )
}

/// Vertices a tile holds: the region, its far edge and the apron.
fn tile_rect(coord: RegionCoord, size: u32, apron: u32) -> VertexRect {
    let (x, z) = region_origin(coord, size);
    let (size, apron) = (i64::from(size), i64::from(apron));
    VertexRect::new((x - apron, z - apron), (x + size + apron, z + size + apron))
}

/// Revisions of the region and its eight neighbours, whose vertices the tile's far edge,
/// apron and normals read.
fn neighbourhood(terrain: &Terrain, coord: RegionCoord) -> Vec<Option<u64>> {
    let mut out = Vec::with_capacity(9);
    for dz in -1..=1 {
        for dx in -1..=1 {
            let neighbour =
                RegionCoord::new(coord.x.saturating_add(dx), coord.z.saturating_add(dz));
            out.push(terrain.region_revision(neighbour));
        }
    }
    out
}

/// Linear `[0, 1]` to an 8-bit sRGB code, through a 4096-entry table.
fn linear_to_srgb(value: f32) -> u8 {
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..4096)
            .map(|i| {
                let c = i as f32 / 4095.0;
                let encoded = if c <= 0.003_130_8 {
                    c * 12.92
                } else {
                    1.055 * c.powf(1.0 / 2.4) - 0.055
                };
                (encoded * 255.0).round() as u8
            })
            .collect()
    });
    table[(value.clamp(0.0, 1.0) * 4095.0).round() as usize]
}

/// The region and its eight neighbours, for constant-time vertex lookups around it.
struct Neighbourhood<'a> {
    origin: (i64, i64),
    size: i64,
    regions: [Option<&'a extrem_terrain::Region>; 9],
}

impl<'a> Neighbourhood<'a> {
    fn new(terrain: &'a Terrain, coord: RegionCoord) -> Self {
        let size = i64::from(terrain.config().region_size());
        let regions = std::array::from_fn(|i| {
            let (dx, dz) = (i as i32 % 3 - 1, i as i32 / 3 - 1);
            terrain.region(RegionCoord::new(
                coord.x.saturating_add(dx),
                coord.z.saturating_add(dz),
            ))
        });
        Self {
            origin: region_origin(coord, size as u32),
            size,
            regions,
        }
    }

    /// Region and local index of the vertex at `(x, z)` relative to the centre region.
    fn locate(&self, x: i64, z: i64) -> Option<(&'a extrem_terrain::Region, usize)> {
        let (rx, rz) = (x.div_euclid(self.size), z.div_euclid(self.size));
        if !(-1..=1).contains(&rx) || !(-1..=1).contains(&rz) {
            return None;
        }
        let region = self.regions[((rz + 1) * 3 + rx + 1) as usize]?;
        let (lx, lz) = (x.rem_euclid(self.size), z.rem_euclid(self.size));
        Some((region, (lz * self.size + lx) as usize))
    }

    fn height(&self, x: i64, z: i64) -> Option<f32> {
        self.locate(x, z).map(|(region, i)| region.heights()[i])
    }
}

/// One tile per region: `(size + 1)²` samples (the far edge comes from the neighbours) with
/// an apron of `apron` samples. Samples outside existing regions repeat the nearest sample of
/// the region itself; quads with a missing corner become holes, as in the CPU mesher.
fn build_tile(
    terrain: &Terrain,
    palette: &TerrainPalette,
    coord: RegionCoord,
    apron: u32,
) -> Result<HeightmapTile, TerrainRenderError> {
    let config = terrain.config();
    let size = i64::from(config.region_size());
    let spacing = config.vertex_spacing();
    let around = Neighbourhood::new(terrain, coord);
    let last = size - 1;
    let height = |x: i64, z: i64| {
        around
            .height(x, z)
            .or_else(|| around.height(x.clamp(0, last), z.clamp(0, last)))
            .unwrap_or(0.0)
    };

    let a = i64::from(apron);
    let side = size + 1 + 2 * a;
    let mut heights = Vec::with_capacity((side * side) as usize);
    for z in -a..side - a {
        for x in -a..side - a {
            heights.push(height(x, z));
        }
    }
    let at = |x: i64, z: i64| heights[((z + a) * side + x + a) as usize];

    let samples = size + 1;
    let mut colors = Vec::with_capacity((samples * samples) as usize);
    for z in 0..samples {
        for x in 0..samples {
            let found = around
                .locate(x, z)
                .or_else(|| around.locate(x.min(last), z.min(last)));
            let color = match found {
                Some((region, i)) => {
                    let normal = Vec3::new(
                        at(x - 1, z) - at(x + 1, z),
                        2.0 * spacing,
                        at(x, z - 1) - at(x, z + 1),
                    )
                    .normalized();
                    let rgb = palette.shade(region.control()[i], region.colors()[i], normal);
                    [
                        linear_to_srgb(rgb[0]),
                        linear_to_srgb(rgb[1]),
                        linear_to_srgb(rgb[2]),
                        255,
                    ]
                }
                None => [0, 0, 0, 255],
            };
            colors.push(color);
        }
    }

    let mut holes = Vec::with_capacity((size * size) as usize);
    for z in 0..size {
        for x in 0..size {
            let corners = [(x + 1, z), (x, z + 1), (x + 1, z + 1)];
            let open = around
                .locate(x, z)
                .is_none_or(|(region, i)| region.control()[i].is_hole())
                || corners
                    .iter()
                    .any(|&(cx, cz)| around.locate(cx, cz).is_none());
            holes.push(u8::from(open));
        }
    }

    let (ox, oz) = around.origin;
    Ok(HeightmapTile::new(
        [ox as f32 * spacing, oz as f32 * spacing],
        spacing,
        size as u32,
        apron,
        heights,
        colors,
        holes,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_terrain::{Brush, BrushOp, TerrainConfig};

    fn terrain() -> Terrain {
        let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
        terrain.add_region(RegionCoord::new(0, 0)).unwrap();
        terrain.add_region(RegionCoord::new(1, 0)).unwrap();
        terrain.add_region(RegionCoord::new(5, 5)).unwrap();
        terrain
    }

    fn settings() -> LodSettings {
        LodSettings {
            patch_cells: 16,
            detail_distance: 1.5,
            max_patches: 64,
        }
    }

    #[test]
    fn layers_cover_the_selection_and_reuse_unchanged_tiles() {
        let mut terrain = terrain();
        let mut heightmap = TerrainHeightmap::new(settings(), TerrainPalette::default());
        let camera = Vec3::new(32.0, 5.0, 32.0);
        let (layer, stats) = heightmap.layer(&terrain, camera).unwrap();
        let selected = terrain.select_patches(camera, &settings()).unwrap();
        assert_eq!(stats.patches, selected.len());
        assert_eq!(stats.tiles, 3);
        assert_eq!(stats.rebuilt_tiles, 3);
        assert_eq!(layer.tiles[0].apron(), 4);
        for (patch, drawn) in selected.iter().zip(&layer.patches) {
            let tile = &layer.tiles[drawn.tile];
            let origin = tile.origin();
            assert_eq!(
                [
                    origin[0] + drawn.origin[0] as f32,
                    origin[1] + drawn.origin[1] as f32
                ],
                [patch.origin.0 as f32, patch.origin.1 as f32]
            );
            assert_eq!(drawn.stride, patch.stride);
        }

        let (again, stats) = heightmap.layer(&terrain, camera).unwrap();
        assert_eq!(stats.rebuilt_tiles, 0);
        assert!(Arc::ptr_eq(&again.tiles[0], &layer.tiles[0]));

        // Smaller patches mean coarser strides and a wider apron: tiles are rebuilt.
        heightmap.settings.patch_cells = 8;
        let (wider, stats) = heightmap.layer(&terrain, camera).unwrap();
        assert_eq!(stats.rebuilt_tiles, 3);
        assert_eq!(wider.tiles[0].apron(), 8);
        heightmap.settings = settings();
        heightmap.layer(&terrain, camera).unwrap();

        // An edit in the middle of region (0, 0) rebuilds that tile only.
        terrain
            .apply_brush([30.0, 30.0], &Brush::default(), BrushOp::Raise)
            .unwrap();
        let (_, stats) = heightmap.layer(&terrain, camera).unwrap();
        assert_eq!(stats.rebuilt_tiles, 1);
        // Near the shared border, the neighbour's far edge and apron are rebuilt too.
        terrain
            .apply_brush([62.0, 30.0], &Brush::default(), BrushOp::Raise)
            .unwrap();
        let (_, stats) = heightmap.layer(&terrain, camera).unwrap();
        assert_eq!(stats.rebuilt_tiles, 2);
    }

    #[test]
    fn tiles_read_neighbours_and_open_quads_without_data() {
        let mut terrain = terrain();
        terrain.set_vertex_height(70, 3, 2.5).unwrap();
        terrain.set_vertex_height(62, 3, -1.5).unwrap();
        let tile = build_tile(
            &terrain,
            &TerrainPalette::default(),
            RegionCoord::new(1, 0),
            2,
        )
        .unwrap();
        let side = 64 + 1 + 4;
        let at = |x: usize, z: usize| tile.heights()[(z + 2) * side + x + 2];
        assert_eq!(at(6, 3), 2.5);
        // The apron reads region (0, 0): local -2 is global 62.
        assert_eq!(tile.heights()[(3 + 2) * side], -1.5);
        // Regions (2, 0) and (1, 1) are missing: the last column and row of quads are open,
        // the rest is solid.
        for z in 0..64 {
            assert_eq!(tile.holes()[z * 64 + 63], 1);
            assert_eq!(tile.holes()[63 * 64 + z], 1);
        }
        for z in 0..63 {
            assert!(tile.holes()[z * 64..z * 64 + 63].iter().all(|h| *h == 0));
        }
        assert_eq!(tile.colors().len(), 65 * 65);
    }
}
