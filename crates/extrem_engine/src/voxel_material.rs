//! Shows voxel terrain blocks with physically based materials.
//!
//! [`VoxelMaterials`] says which [`GltfMaterial`] covers a triangle: a material chosen
//! for the mesh surface (blocky per-face materials) wins, then one chosen for the voxel
//! type of the triangle, then the fallback. [`voxel_material_draws`] splits a block mesh
//! into one textured geometry per material. Texture coordinates are projected from world
//! space along the axis closest to each triangle normal, so a texture tiles seamlessly
//! across faces of the same orientation and across blocks; vertices shared by triangles
//! projected along different axes are duplicated. [`VoxelMaterialSync`] keeps the draws
//! of every visible block in step with terrain updates and hands the whole list to
//! `MeshRenderer::set_imported_draws`.
//!
//! Where the vertices of one triangle carry voxel types with different materials (smooth
//! terrain), the triangle keeps its own material and each other material is laid over it
//! as a blended copy whose vertex alpha is 1 at the vertices of that material and 0
//! elsewhere: the shader interpolates the weight, so materials fade into each other
//! instead of meeting at a hard edge. Vertex colours also carry the ambient occlusion
//! baked by the blocky mesher.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use extrem_gpu::{
    AlphaMode, GltfMaterial, ImportedDraw, TextureError, TexturedGeometry, generate_tangents,
};
use extrem_voxel::lod::{LodKey, LodUpdate, VoxelLodTerrain};
use extrem_voxel::{TerrainUpdate, VoxelGenerator, VoxelMesh, VoxelTerrain};

use crate::{MeshData, MeshError, MeshVertex};

/// Material choice for voxel meshes.
#[derive(Clone, Debug)]
pub struct VoxelMaterials {
    /// Materials by mesh surface id (blocky model face materials).
    pub by_surface: HashMap<u32, Arc<GltfMaterial>>,
    /// Materials by voxel type, used when the surface has no material of its own.
    pub by_type: HashMap<u16, Arc<GltfMaterial>>,
    /// Material of every other triangle.
    pub fallback: Arc<GltfMaterial>,
    /// World distance covered by one repetition of a texture. Must be finite and positive.
    pub tile_size: f32,
    /// Fade between materials that meet inside a triangle.
    pub blend: bool,
}

impl VoxelMaterials {
    /// Every triangle uses `fallback`, one texture repetition per world unit.
    pub fn new(fallback: Arc<GltfMaterial>) -> Self {
        Self {
            by_surface: HashMap::new(),
            by_type: HashMap::new(),
            fallback,
            tile_size: 1.0,
            blend: true,
        }
    }

    /// Material for a voxel type.
    pub fn with_type(mut self, voxel_type: u16, material: Arc<GltfMaterial>) -> Self {
        self.by_type.insert(voxel_type, material);
        self
    }

    /// Material for a mesh surface id.
    pub fn with_surface(mut self, surface: u32, material: Arc<GltfMaterial>) -> Self {
        self.by_surface.insert(surface, material);
        self
    }

    fn resolve(&self, surface: u32, voxel_type: u16) -> &Arc<GltfMaterial> {
        self.by_surface
            .get(&surface)
            .or_else(|| self.by_type.get(&voxel_type))
            .unwrap_or(&self.fallback)
    }
}

/// Failures while building material draws.
#[derive(Debug)]
pub enum VoxelMaterialError {
    /// `tile_size` is not finite and positive.
    InvalidTileSize,
    Mesh(MeshError),
    Texture(TextureError),
}

impl std::fmt::Display for VoxelMaterialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidTileSize => write!(f, "voxel material tile size must be positive"),
            Self::Mesh(error) => write!(f, "voxel material mesh: {error:?}"),
            Self::Texture(error) => write!(f, "voxel material texture: {error:?}"),
        }
    }
}

impl std::error::Error for VoxelMaterialError {}

/// Blended copies of materials used for fades, kept so that every block shares one copy
/// (the renderer keeps one resident material per distinct `Arc`).
#[derive(Debug, Default)]
pub struct FadeLayers {
    /// Address of the source material -> (source, blended copy). Holding the source keeps
    /// its address from being reused while the entry exists.
    layers: HashMap<usize, (Arc<GltfMaterial>, Arc<GltfMaterial>)>,
}

impl FadeLayers {
    /// Blended copy of `material`; a material that already blends is used as is.
    pub fn layer(&mut self, material: &Arc<GltfMaterial>) -> Arc<GltfMaterial> {
        if material.alpha_mode == AlphaMode::Blend {
            return Arc::clone(material);
        }
        let entry = self
            .layers
            .entry(Arc::as_ptr(material) as usize)
            .or_insert_with(|| {
                // An opaque source ignores its alpha: keep the factor at 1 so that the
                // layer's coverage is the vertex weight alone.
                let mut base_color_factor = material.base_color_factor;
                if material.alpha_mode == AlphaMode::Opaque {
                    base_color_factor[3] = 1.0;
                }
                let copy = GltfMaterial {
                    alpha_mode: AlphaMode::Blend,
                    base_color_factor,
                    ..(**material).clone()
                };
                (Arc::clone(material), Arc::new(copy))
            });
        Arc::clone(&entry.1)
    }

    /// Number of blended copies.
    pub fn len(&self) -> usize {
        self.layers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn clear(&mut self) {
        self.layers.clear();
    }
}

/// Geometry of one material inside one block.
#[derive(Default)]
struct Group {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    /// (surface, source vertex, projection axis) -> output vertex.
    remap: HashMap<(u32, u32, u8), u32>,
}

/// Projection axis 0..6: -X, +X, -Y, +Y, -Z, +Z, chosen from the dominant component.
fn projection_axis(n: [f32; 3]) -> u8 {
    let a = n.map(f32::abs);
    let axis = if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    };
    axis * 2 + u8::from(n[axis as usize] >= 0.0)
}

/// Texture coordinates of a world position projected along `axis`. Seen from outside the
/// face, U grows to the right and V downwards, matching image rows.
fn project(p: [f32; 3], axis: u8) -> [f32; 2] {
    match axis {
        0 => [p[2], -p[1]],
        1 => [-p[2], -p[1]],
        2 => [p[0], -p[2]],
        3 => [p[0], p[2]],
        4 => [-p[0], -p[1]],
        _ => [p[0], -p[1]],
    }
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

/// Voxel type of a triangle: the type shared by at least two of its vertices, else the
/// first vertex's.
fn triangle_type(types: [u16; 3]) -> u16 {
    if types[1] == types[2] {
        types[1]
    } else {
        types[0]
    }
}

/// Splits a block mesh into one draw per material, plus one blended draw per material that
/// fades in over another. `origin` is the block's world origin (texture coordinates follow
/// world space so they continue across blocks); the draws are placed with a translation to
/// it. Empty meshes produce no draw. Use [`voxel_material_draws_with`] to share blended
/// copies between blocks.
pub fn voxel_material_draws(
    mesh: &VoxelMesh,
    materials: &VoxelMaterials,
    origin: [f32; 3],
) -> Result<Vec<ImportedDraw>, VoxelMaterialError> {
    voxel_material_draws_with(mesh, materials, origin, &mut FadeLayers::default())
}

/// [`voxel_material_draws`] taking blended copies from `layers`.
pub fn voxel_material_draws_with(
    mesh: &VoxelMesh,
    materials: &VoxelMaterials,
    origin: [f32; 3],
    layers: &mut FadeLayers,
) -> Result<Vec<ImportedDraw>, VoxelMaterialError> {
    let tile = materials.tile_size;
    if !(tile.is_finite() && tile > 0.0) {
        return Err(VoxelMaterialError::InvalidTileSize);
    }
    // Only the origin's position within one tile matters; dropping whole tiles keeps the
    // coordinates small far from the world origin.
    let shift = origin.map(|o| o.rem_euclid(tile));
    let mut order: Vec<Arc<GltfMaterial>> = Vec::new();
    let mut slot_of =
        |material: &Arc<GltfMaterial>| match order.iter().position(|m| Arc::ptr_eq(m, material)) {
            Some(slot) => slot,
            None => {
                order.push(Arc::clone(material));
                order.len() - 1
            }
        };
    // Key: (material slot, fade layer); opaque groups come before their layers.
    let mut groups: BTreeMap<(usize, bool), Group> = BTreeMap::new();
    for (&surface_id, surface) in &mesh.surfaces {
        for tri in surface.indices.chunks_exact(3) {
            let ids = [tri[0], tri[1], tri[2]];
            let types = ids.map(|i| surface.voxel_types[i as usize]);
            let corners = ids.map(|i| surface.positions[i as usize]);
            let mut normal = face_normal(corners[0], corners[1], corners[2]);
            if normal.iter().all(|c| *c == 0.0) {
                normal = surface.normals[ids[0] as usize];
            }
            let axis = projection_axis(normal);
            let base = materials.resolve(surface_id, triangle_type(types));
            let corner_materials = types.map(|t| materials.resolve(surface_id, t));
            let mut targets = vec![((slot_of(base), false), None)];
            if materials.blend {
                for m in &corner_materials {
                    let slot = slot_of(m);
                    let target = ((slot, true), Some(m));
                    if !Arc::ptr_eq(m, base) && !targets.iter().any(|t| t.0 == target.0) {
                        targets.push(target);
                    }
                }
            }
            for (key, layer) in targets {
                let group = groups.entry(key).or_default();
                for (k, &i) in ids.iter().enumerate() {
                    let next = group.positions.len() as u32;
                    let out = *group.remap.entry((surface_id, i, axis)).or_insert(next);
                    if out == next {
                        let p = surface.positions[i as usize];
                        let uv = project(
                            [
                                (p[0] + shift[0]) / tile,
                                (p[1] + shift[1]) / tile,
                                (p[2] + shift[2]) / tile,
                            ],
                            axis,
                        );
                        let shade = surface.colors[i as usize];
                        let weight = match layer {
                            Some(m) => f32::from(u8::from(Arc::ptr_eq(corner_materials[k], m))),
                            None => 1.0,
                        };
                        group.positions.push(p);
                        group.normals.push(surface.normals[i as usize]);
                        group.uvs.push(uv);
                        group.colors.push([
                            shade[0].clamp(0.0, 1.0),
                            shade[1].clamp(0.0, 1.0),
                            shade[2].clamp(0.0, 1.0),
                            weight,
                        ]);
                    }
                    group.indices.push(out);
                }
            }
        }
    }
    let model = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        origin[0], origin[1], origin[2], 1.0,
    ];
    let mut draws = Vec::with_capacity(groups.len());
    for ((slot, fade), group) in groups {
        let tangents =
            generate_tangents(&group.positions, &group.normals, &group.uvs, &group.indices)
                .map_err(VoxelMaterialError::Texture)?;
        let vertices = group
            .positions
            .iter()
            .map(|&position| MeshVertex {
                position,
                color: [1.0; 3],
            })
            .collect();
        let data = MeshData::new_with_normals(vertices, group.normals, group.indices)
            .map_err(VoxelMaterialError::Mesh)?;
        let geometry = TexturedGeometry::with_vertex_colors(
            data,
            group.uvs,
            None,
            Some(tangents),
            Some(group.colors),
        )
        .map_err(VoxelMaterialError::Texture)?;
        let material = if fade {
            layers.layer(&order[slot])
        } else {
            Arc::clone(&order[slot])
        };
        draws.push(ImportedDraw {
            geometry,
            material,
            model,
        });
    }
    Ok(draws)
}

/// Material draws mirroring the visible blocks of a voxel terrain.
pub struct VoxelMaterialSync {
    blocks: BTreeMap<LodKey, Vec<ImportedDraw>>,
    layers: FadeLayers,
    pub materials: VoxelMaterials,
}

impl VoxelMaterialSync {
    pub fn new(materials: VoxelMaterials) -> Self {
        Self {
            blocks: BTreeMap::new(),
            layers: FadeLayers::default(),
            materials,
        }
    }

    /// Draws of one block.
    pub fn block_draws(&self, key: LodKey) -> Option<&[ImportedDraw]> {
        self.blocks.get(&key).map(Vec::as_slice)
    }

    /// Every draw, in a stable block order so that a block keeps its place between frames
    /// while the set of blocks does not change.
    pub fn draws(&self) -> Vec<ImportedDraw> {
        self.blocks.values().flatten().cloned().collect()
    }

    /// Number of blocks with draws.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// True when no block is shown.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Drops every block; call after changing [`Self::materials`] and resynchronise.
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.layers.clear();
    }

    /// Blended copies shared by the blocks.
    pub fn fade_layers(&self) -> &FadeLayers {
        &self.layers
    }

    /// Applies a single-level terrain update.
    pub fn sync<G: VoxelGenerator>(
        &mut self,
        terrain: &VoxelTerrain<G>,
        update: &TerrainUpdate,
    ) -> Vec<(LodKey, VoxelMaterialError)> {
        for &block in update.mesh_removed.iter().chain(&update.unloaded) {
            self.blocks.remove(&(0, block));
        }
        let changed: Vec<_> = update
            .meshed
            .iter()
            .map(|&b| ((0, b), terrain.mesh(b), terrain.block_world_origin(b)))
            .collect();
        self.apply(changed)
    }

    /// Applies a level-of-detail update: every visible level is shown.
    pub fn sync_lod<G: VoxelGenerator>(
        &mut self,
        terrain: &VoxelLodTerrain<G>,
        update: &LodUpdate,
    ) -> Vec<(LodKey, VoxelMaterialError)> {
        let meshes: HashMap<LodKey, &VoxelMesh> = terrain.visible_meshes().collect();
        for key in &update.mesh_removed {
            if !meshes.contains_key(key) {
                self.blocks.remove(key);
            }
        }
        let changed: Vec<_> = update
            .meshed
            .iter()
            .map(|&key| {
                (
                    key,
                    meshes.get(&key).copied(),
                    terrain.block_world_origin(key),
                )
            })
            .collect();
        self.apply(changed)
    }

    fn apply(
        &mut self,
        changed: Vec<(LodKey, Option<&VoxelMesh>, [f32; 3])>,
    ) -> Vec<(LodKey, VoxelMaterialError)> {
        let mut errors = Vec::new();
        for (key, mesh, origin) in changed {
            let draws = match mesh.map(|mesh| {
                voxel_material_draws_with(mesh, &self.materials, origin, &mut self.layers)
            }) {
                Some(Ok(draws)) => draws,
                Some(Err(error)) => {
                    errors.push((key, error));
                    Vec::new()
                }
                None => Vec::new(),
            };
            if draws.is_empty() {
                self.blocks.remove(&key);
            } else {
                self.blocks.insert(key, draws);
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_voxel::generator::FlatGenerator;
    use extrem_voxel::{BlockyLibrary, BlockyModel, EditMode, MesherKind, TerrainSettings};

    fn material(name: &str) -> Arc<GltfMaterial> {
        Arc::new(GltfMaterial {
            name: Some(name.into()),
            ..GltfMaterial::default()
        })
    }

    fn terrain(mesher: MesherKind) -> (VoxelTerrain<FlatGenerator>, u16, u16) {
        let mut library = BlockyLibrary::new();
        let grass = library
            .add(BlockyModel::cube("grass", 1, [1.0; 4]))
            .unwrap();
        let rock = library.add(BlockyModel::cube("rock", 2, [1.0; 4])).unwrap();
        let settings = TerrainSettings {
            block_size_po2: 3,
            view_distance: 2,
            vertical_view_distance: 1,
            max_loads_per_update: 1000,
            max_meshes_per_update: 1000,
            mesher,
            worker_threads: 1,
            ..TerrainSettings::default()
        };
        let terrain = VoxelTerrain::new(
            settings,
            FlatGenerator {
                height: 4.0,
                voxel_type: grass,
            },
        )
        .unwrap()
        .with_library(library);
        (terrain, grass, rock)
    }

    #[test]
    fn projection_follows_world_space_and_tiles_across_blocks() {
        let (mut terrain, grass, _) = terrain(MesherKind::Blocky);
        let update = terrain.update(extrem_math::Vec3::ZERO);
        let mut sync = VoxelMaterialSync::new(VoxelMaterials {
            tile_size: 2.0,
            ..VoxelMaterials::new(material("ground")).with_type(grass, material("grass"))
        });
        assert!(sync.sync(&terrain, &update).is_empty());
        assert_eq!(sync.len(), terrain.meshed_blocks().count());
        for (key, draws) in &sync.blocks {
            let origin = terrain.block_world_origin(key.1);
            for draw in draws {
                assert_eq!(draw.material.name.as_deref(), Some("grass"));
                assert_eq!(draw.model[12..15], origin);
                let mesh = draw.geometry.mesh();
                for (vertex, uv) in mesh.vertices().iter().zip(draw.geometry.uv0()) {
                    // Top faces at y = 4 project X and Z: world coordinate / tile size,
                    // up to whole tiles.
                    if (vertex.position[1] - 4.0).abs() < 1e-6 {
                        let world_x = vertex.position[0] + origin[0];
                        let world_z = vertex.position[2] + origin[2];
                        let du = uv[0] - world_x / 2.0;
                        let dv = uv[1] - world_z / 2.0;
                        assert!((du - du.round()).abs() < 1e-5, "{uv:?} {world_x}");
                        assert!((dv - dv.round()).abs() < 1e-5, "{uv:?} {world_z}");
                    }
                }
                assert_eq!(
                    draw.geometry.tangents().map(<[_]>::len),
                    Some(mesh.vertices().len())
                );
            }
        }
        assert!(!sync.draws().is_empty());
    }

    #[test]
    fn surface_material_wins_over_type_and_types_split_draws() {
        let (mut terrain, grass, rock) = terrain(MesherKind::Blocky);
        terrain.update(extrem_math::Vec3::ZERO);
        terrain
            .tool()
            .aabb([0, 0, 0], [3, 3, 3], EditMode::Paint(rock));
        let update = terrain.update(extrem_math::Vec3::ZERO);
        let materials = VoxelMaterials::new(material("ground"))
            .with_type(grass, material("grass"))
            .with_type(rock, material("rock"));
        let mut sync = VoxelMaterialSync::new(materials.clone());
        assert!(sync.sync(&terrain, &update).is_empty());
        let names: std::collections::BTreeSet<_> = sync
            .draws()
            .iter()
            .filter_map(|d| d.material.name.clone())
            .collect();
        assert!(
            names.contains("grass") && names.contains("rock"),
            "{names:?}"
        );

        let mesh = terrain.mesh([0, 0, 0]).unwrap();
        let forced = materials.with_surface(2, material("painted"));
        let draws = voxel_material_draws(mesh, &forced, [0.0; 3]).unwrap();
        assert!(
            draws
                .iter()
                .any(|d| d.material.name.as_deref() == Some("painted"))
        );
        assert!(
            draws
                .iter()
                .all(|d| d.material.name.as_deref() != Some("rock"))
        );
        let triangles: usize = draws
            .iter()
            .map(|d| d.geometry.mesh().indices().len() / 3)
            .sum();
        assert_eq!(triangles, mesh.triangle_count());
    }

    #[test]
    fn smooth_meshes_duplicate_vertices_only_across_projection_axes() {
        let (mut terrain, grass, _) = terrain(MesherKind::Smooth);
        terrain.update(extrem_math::Vec3::ZERO);
        terrain
            .tool()
            .sphere(extrem_math::Vec3::new(4.0, 4.0, 4.0), 3.0, EditMode::Remove);
        let update = terrain.update(extrem_math::Vec3::ZERO);
        let mut sync = VoxelMaterialSync::new(
            VoxelMaterials::new(material("ground")).with_type(grass, material("grass")),
        );
        assert!(sync.sync(&terrain, &update).is_empty());
        let mesh = terrain.mesh([0, 0, 0]).unwrap();
        let draws = sync.block_draws((0, [0, 0, 0])).unwrap();
        let vertices: usize = draws
            .iter()
            .map(|d| d.geometry.mesh().vertices().len())
            .sum();
        let source: usize = mesh.surfaces.values().map(|s| s.positions.len()).sum();
        assert!(
            vertices >= source && vertices < source * 3,
            "{vertices} {source}"
        );
        assert!(
            draws
                .iter()
                .all(|d| d.geometry.uv0().iter().flatten().all(|c| c.is_finite()))
        );

        terrain
            .tool()
            .aabb([-8, -8, -8], [15, 15, 15], EditMode::Remove);
        let update = terrain.update(extrem_math::Vec3::ZERO);
        sync.sync(&terrain, &update);
        assert!(sync.block_draws((0, [0, 0, 0])).is_none());
    }

    #[test]
    fn invalid_tile_size_is_refused() {
        let materials = VoxelMaterials {
            tile_size: 0.0,
            ..VoxelMaterials::new(material("ground"))
        };
        assert!(matches!(
            voxel_material_draws(&VoxelMesh::default(), &materials, [0.0; 3]),
            Err(VoxelMaterialError::InvalidTileSize)
        ));
    }

    #[test]
    fn materials_meeting_inside_triangles_fade_through_shared_blended_layers() {
        let (mut terrain, grass, rock) = terrain(MesherKind::Smooth);
        terrain.update(extrem_math::Vec3::ZERO);
        terrain
            .tool()
            .aabb([-8, -8, -8], [0, 15, 15], EditMode::Paint(rock));
        let update = terrain.update(extrem_math::Vec3::ZERO);
        let grass_material = material("grass");
        let rock_material = material("rock");
        let materials = VoxelMaterials::new(material("ground"))
            .with_type(grass, Arc::clone(&grass_material))
            .with_type(rock, Arc::clone(&rock_material));
        let mut sync = VoxelMaterialSync::new(materials.clone());
        assert!(sync.sync(&terrain, &update).is_empty());
        let draws = sync.draws();
        let layers: Vec<_> = draws
            .iter()
            .filter(|d| d.material.alpha_mode == AlphaMode::Blend)
            .collect();
        assert!(!layers.is_empty());
        // One blended copy per faded material, shared by every block.
        assert!(sync.fade_layers().len() <= 2);
        for layer in &layers {
            let source = if layer.material.name.as_deref() == Some("grass") {
                &grass_material
            } else {
                &rock_material
            };
            assert_eq!(layer.material.base_color_factor, source.base_color_factor);
            assert!(
                layers
                    .iter()
                    .filter(|other| other.material.name == layer.material.name)
                    .all(|other| Arc::ptr_eq(&other.material, &layer.material))
            );
            let alphas: Vec<f32> = layer
                .geometry
                .colors()
                .unwrap()
                .iter()
                .map(|c| c[3])
                .collect();
            assert!(alphas.contains(&0.0) && alphas.contains(&1.0), "{alphas:?}");
        }
        for draw in draws
            .iter()
            .filter(|d| d.material.alpha_mode != AlphaMode::Blend)
        {
            assert!(draw.geometry.colors().unwrap().iter().all(|c| c[3] == 1.0));
        }

        let hard = VoxelMaterials {
            blend: false,
            ..materials
        };
        let mesh = terrain.mesh([0, 0, 0]).unwrap();
        let draws = voxel_material_draws(mesh, &hard, [0.0; 3]).unwrap();
        assert!(
            draws
                .iter()
                .all(|d| d.material.alpha_mode != AlphaMode::Blend)
        );
        let triangles: usize = draws
            .iter()
            .map(|d| d.geometry.mesh().indices().len() / 3)
            .sum();
        assert_eq!(triangles, mesh.triangle_count());
    }

    #[test]
    fn blocky_ambient_occlusion_reaches_vertex_colours() {
        let (mut terrain, grass, rock) = terrain(MesherKind::Blocky);
        terrain.update(extrem_math::Vec3::ZERO);
        // A step on the flat ground darkens the corners at its foot.
        terrain
            .tool()
            .aabb([2, 4, 2], [3, 4, 3], EditMode::Add(rock));
        let update = terrain.update(extrem_math::Vec3::ZERO);
        let mut sync = VoxelMaterialSync::new(
            VoxelMaterials::new(material("ground")).with_type(grass, material("grass")),
        );
        assert!(sync.sync(&terrain, &update).is_empty());
        let draws = sync.draws();
        assert!(
            draws
                .iter()
                .all(|d| d.material.alpha_mode != AlphaMode::Blend)
        );
        let colors: Vec<[f32; 4]> = draws
            .iter()
            .flat_map(|d| d.geometry.colors().unwrap().to_vec())
            .collect();
        assert!(colors.iter().any(|c| c[0] < 1.0));
        assert!(colors.iter().all(|c| c[3] == 1.0));
    }

    #[test]
    fn fade_layers_of_opaque_materials_ignore_their_alpha_factor() {
        let mut layers = FadeLayers::default();
        let opaque = Arc::new(GltfMaterial {
            base_color_factor: [0.4, 0.5, 0.6, 0.0],
            ..GltfMaterial::default()
        });
        let layer = layers.layer(&opaque);
        assert_eq!(layer.alpha_mode, AlphaMode::Blend);
        assert_eq!(layer.base_color_factor, [0.4, 0.5, 0.6, 1.0]);
        assert!(Arc::ptr_eq(&layer, &layers.layer(&opaque)));
        let masked = Arc::new(GltfMaterial {
            base_color_factor: [1.0, 1.0, 1.0, 0.5],
            alpha_mode: AlphaMode::Mask { cutoff: 0.3 },
            ..GltfMaterial::default()
        });
        assert_eq!(layers.layer(&masked).base_color_factor[3], 0.5);
        assert_eq!(layers.len(), 2);
    }
}
