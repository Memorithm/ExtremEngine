//! Cube-based meshing driven by a library of block models.
//!
//! Each voxel type indexes a [`BlockyModel`]. Cube faces touching another face of the
//! same transparency class are culled, and ambient occlusion from the three voxels
//! around each face corner is baked into vertex colours.

use crate::buffer::VoxelBuffer;
use crate::map::MESH_PAD_MIN;
use crate::mesh::VoxelMesh;
use crate::{AIR, VoxelError};

/// Face order used by per-face materials: -X, +X, -Y, +Y, -Z, +Z.
pub const FACE_NORMALS: [[i32; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

/// Brightness applied for 0 to 3 occluding neighbours around a face corner.
const AO_CURVE: [f32; 4] = [0.45, 0.65, 0.82, 1.0];

/// Shape of a block model.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockyGeometry {
    /// Nothing is drawn and nothing is solid.
    Empty,
    /// A full unit cube with culled faces.
    Cube,
    /// Arbitrary triangles inside the unit cube (slabs, plants...). Never culled and
    /// never culls neighbours.
    Custom {
        /// Triangle list, counter-clockwise from outside, in `[0, 1]³`.
        triangles: Vec<[[f32; 3]; 3]>,
        material: u32,
    },
}

/// One entry of the block library.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockyModel {
    pub name: String,
    pub geometry: BlockyGeometry,
    /// 0 is opaque. Faces between two models of the same class are culled; an opaque
    /// face is hidden by any neighbour of its own class only.
    pub transparency: u8,
    /// Material of each face, in [`FACE_NORMALS`] order.
    pub face_materials: [u32; 6],
    /// Linear RGBA multiplied with ambient occlusion.
    pub color: [f32; 4],
    /// Whether collision and solidity queries treat this model as matter.
    pub collidable: bool,
}

impl BlockyModel {
    /// Empty space.
    pub fn air() -> Self {
        Self {
            name: "air".to_owned(),
            geometry: BlockyGeometry::Empty,
            transparency: 0,
            face_materials: [0; 6],
            color: [1.0; 4],
            collidable: false,
        }
    }

    /// An opaque cube using one material on every face.
    pub fn cube(name: &str, material: u32, color: [f32; 4]) -> Self {
        Self {
            name: name.to_owned(),
            geometry: BlockyGeometry::Cube,
            transparency: 0,
            face_materials: [material; 6],
            color,
            collidable: true,
        }
    }

    fn is_cube(&self) -> bool {
        matches!(self.geometry, BlockyGeometry::Cube)
    }

    fn occludes_light(&self) -> bool {
        self.is_cube() && self.transparency == 0
    }
}

/// Block models indexed by voxel type. Index [`AIR`] is always empty space.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockyLibrary {
    models: Vec<BlockyModel>,
    air: BlockyModel,
}

impl Default for BlockyLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockyLibrary {
    /// A library holding only air.
    pub fn new() -> Self {
        Self {
            models: vec![BlockyModel::air()],
            air: BlockyModel::air(),
        }
    }

    /// Appends a model and returns its voxel type.
    pub fn add(&mut self, model: BlockyModel) -> Result<u16, VoxelError> {
        let id = u16::try_from(self.models.len())
            .map_err(|_| VoxelError::InvalidSettings("too many block models"))?;
        let non_finite = match &model.geometry {
            BlockyGeometry::Custom { triangles, .. } => {
                triangles.iter().flatten().flatten().any(|v| !v.is_finite())
            }
            _ => false,
        };
        if non_finite {
            return Err(VoxelError::NonFinite);
        }
        self.models.push(model);
        Ok(id)
    }

    /// Model for a voxel type. Unknown types resolve to air, so foreign data never
    /// produces geometry the library does not describe.
    pub fn model(&self, voxel_type: u16) -> &BlockyModel {
        self.models
            .get(usize::from(voxel_type))
            .unwrap_or(&self.air)
    }

    /// Number of models, air included.
    pub fn len(&self) -> usize {
        self.models.len()
    }

    /// Always false: air is always present.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// True when a voxel type is collidable.
    pub fn is_solid(&self, voxel_type: u16) -> bool {
        voxel_type != AIR && self.model(voxel_type).collidable
    }

    fn face_visible(&self, own: &BlockyModel, neighbour: &BlockyModel) -> bool {
        if !neighbour.is_cube() {
            return true;
        }
        neighbour.transparency != own.transparency && neighbour.transparency != 0
    }
}

/// Meshes the block held in `padded` (block voxels offset by [`MESH_PAD_MIN`], as
/// returned by [`crate::VoxelMap::padded_block`]). Positions are block-local, multiplied
/// by `voxel_scale` world units per voxel.
pub fn mesh_blocky(
    padded: &VoxelBuffer,
    block_size: i32,
    library: &BlockyLibrary,
    voxel_scale: f32,
) -> VoxelMesh {
    let mut mesh = VoxelMesh::default();
    let size = padded.size().map(|axis| axis as i32);
    if size
        .iter()
        .any(|&axis| axis < block_size + MESH_PAD_MIN + 1)
    {
        return mesh;
    }
    if padded.is_empty_air() {
        return mesh;
    }
    let type_at = |p: [i32; 3]| padded.voxel_type(p).unwrap_or(AIR);
    let occludes = |p: [i32; 3]| library.model(type_at(p)).occludes_light();
    for z in 0..block_size {
        for y in 0..block_size {
            for x in 0..block_size {
                let p = [x + MESH_PAD_MIN, y + MESH_PAD_MIN, z + MESH_PAD_MIN];
                let voxel_type = type_at(p);
                if voxel_type == AIR {
                    continue;
                }
                let model = library.model(voxel_type);
                let base = [x as f32, y as f32, z as f32];
                match &model.geometry {
                    BlockyGeometry::Empty => {}
                    BlockyGeometry::Custom {
                        triangles,
                        material,
                    } => {
                        let surface = mesh.surfaces.entry(*material).or_default();
                        for tri in triangles {
                            let normal = triangle_normal(tri);
                            for corner in tri {
                                let position = [
                                    (base[0] + corner[0]) * voxel_scale,
                                    (base[1] + corner[1]) * voxel_scale,
                                    (base[2] + corner[2]) * voxel_scale,
                                ];
                                let index =
                                    surface.push_vertex(position, normal, model.color, voxel_type);
                                surface.indices.push(index);
                            }
                        }
                    }
                    BlockyGeometry::Cube => {
                        for (face, normal) in FACE_NORMALS.iter().enumerate() {
                            let neighbour = [p[0] + normal[0], p[1] + normal[1], p[2] + normal[2]];
                            if !library.face_visible(model, library.model(type_at(neighbour))) {
                                continue;
                            }
                            let corners = face_corners(face);
                            let axis = face / 2;
                            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                            let mut ao = [3usize; 4];
                            for (k, corner) in corners.iter().enumerate() {
                                let su = if corner[u] == 0 { -1 } else { 1 };
                                let sv = if corner[v] == 0 { -1 } else { 1 };
                                let mut side1 = neighbour;
                                side1[u] += su;
                                let mut side2 = neighbour;
                                side2[v] += sv;
                                let mut diagonal = side1;
                                diagonal[v] += sv;
                                let (a, b, c) =
                                    (occludes(side1), occludes(side2), occludes(diagonal));
                                ao[k] = if a && b {
                                    0
                                } else {
                                    3 - usize::from(a) - usize::from(b) - usize::from(c)
                                };
                            }
                            let surface =
                                mesh.surfaces.entry(model.face_materials[face]).or_default();
                            let normal_f = normal.map(|n| n as f32);
                            let mut indices = [0u32; 4];
                            for (k, corner) in corners.iter().enumerate() {
                                let position = [
                                    (base[0] + corner[0] as f32) * voxel_scale,
                                    (base[1] + corner[1] as f32) * voxel_scale,
                                    (base[2] + corner[2] as f32) * voxel_scale,
                                ];
                                let shade = AO_CURVE[ao[k]];
                                let color = [
                                    model.color[0] * shade,
                                    model.color[1] * shade,
                                    model.color[2] * shade,
                                    model.color[3],
                                ];
                                indices[k] =
                                    surface.push_vertex(position, normal_f, color, voxel_type);
                            }
                            // Split along the brighter diagonal to avoid anisotropic shading.
                            if ao[0] + ao[2] < ao[1] + ao[3] {
                                surface.indices.extend([
                                    indices[1], indices[2], indices[3], indices[1], indices[3],
                                    indices[0],
                                ]);
                            } else {
                                surface.indices.extend([
                                    indices[0], indices[1], indices[2], indices[0], indices[2],
                                    indices[3],
                                ]);
                            }
                        }
                    }
                }
            }
        }
    }
    mesh.surfaces
        .retain(|_, surface| !surface.indices.is_empty());
    mesh
}

/// Unit-cube corners of a face, counter-clockwise seen from outside.
fn face_corners(face: usize) -> [[i32; 3]; 4] {
    let axis = face / 2;
    let positive = face % 2 == 1;
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let uv: [[i32; 2]; 4] = if positive {
        [[0, 0], [1, 0], [1, 1], [0, 1]]
    } else {
        [[0, 0], [0, 1], [1, 1], [1, 0]]
    };
    uv.map(|[cu, cv]| {
        let mut corner = [0; 3];
        corner[axis] = i32::from(positive);
        corner[u] = cu;
        corner[v] = cv;
        corner
    })
}

fn triangle_normal(tri: &[[f32; 3]; 3]) -> [f32; 3] {
    let e1 = [
        tri[1][0] - tri[0][0],
        tri[1][1] - tri[0][1],
        tri[1][2] - tri[0][2],
    ];
    let e2 = [
        tri[2][0] - tri[0][0],
        tri[2][1] - tri[0][1],
        tri[2][2] - tri[0][2],
    ];
    let n = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 {
        n.map(|c| c / len)
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn padded(block: i32) -> VoxelBuffer {
        VoxelBuffer::new([(block + MESH_PAD_MIN + crate::map::MESH_PAD_MAX) as u32; 3]).unwrap()
    }

    fn library() -> (BlockyLibrary, u16, u16) {
        let mut library = BlockyLibrary::new();
        let stone = library
            .add(BlockyModel::cube("stone", 0, [1.0; 4]))
            .unwrap();
        let mut glass = BlockyModel::cube("glass", 1, [1.0; 4]);
        glass.transparency = 1;
        let glass = library.add(glass).unwrap();
        (library, stone, glass)
    }

    #[test]
    fn single_cube_has_six_outward_faces() {
        let (library, stone, _) = library();
        let mut buffer = padded(4);
        buffer.set_type([2, 2, 2], stone).unwrap();
        let mesh = mesh_blocky(&buffer, 4, &library, 1.0);
        assert_eq!(mesh.triangle_count(), 12);
        let surface = &mesh.surfaces[&0];
        for tri in surface.indices.chunks_exact(3) {
            let p: Vec<[f32; 3]> = tri.iter().map(|&i| surface.positions[i as usize]).collect();
            let n = triangle_normal(&[p[0], p[1], p[2]]);
            let expected = surface.normals[tri[0] as usize];
            let dot: f32 = (0..3).map(|i| n[i] * expected[i]).sum();
            assert!(dot > 0.99, "triangle wound inward: {n:?} vs {expected:?}");
        }
        // Lone cube: no occlusion.
        assert!(surface.colors.iter().all(|c| c[0] == 1.0));
    }

    #[test]
    fn shared_faces_are_culled_and_glass_shows_stone() {
        let (library, stone, glass) = library();
        let mut buffer = padded(4);
        buffer.set_type([2, 2, 2], stone).unwrap();
        buffer.set_type([3, 2, 2], stone).unwrap();
        assert_eq!(mesh_blocky(&buffer, 4, &library, 1.0).triangle_count(), 20);
        buffer.set_type([3, 2, 2], glass).unwrap();
        let mesh = mesh_blocky(&buffer, 4, &library, 1.0);
        // Stone keeps its face toward the glass; glass hides its face toward the stone.
        assert_eq!(mesh.surfaces[&0].triangle_count(), 12);
        assert_eq!(mesh.surfaces[&1].triangle_count(), 10);
    }

    #[test]
    fn padding_voxels_cull_but_are_not_meshed() {
        let (library, stone, _) = library();
        let mut buffer = padded(4);
        buffer.set_type([1, 2, 2], stone).unwrap(); // padding, belongs to the neighbour
        buffer.set_type([2, 2, 2], stone).unwrap();
        assert_eq!(mesh_blocky(&buffer, 4, &library, 1.0).triangle_count(), 10);
    }

    #[test]
    fn corners_next_to_walls_are_darkened() {
        let (library, stone, _) = library();
        let mut buffer = padded(4);
        for x in 2..5 {
            for z in 2..5 {
                buffer.set_type([x, 2, z], stone).unwrap();
            }
        }
        buffer.set_type([4, 3, 3], stone).unwrap();
        let mesh = mesh_blocky(&buffer, 4, &library, 1.0);
        let surface = &mesh.surfaces[&0];
        assert!(surface.colors.iter().any(|c| c[0] < 1.0));
        assert!(surface.colors.iter().any(|c| c[0] == 1.0));
    }

    #[test]
    fn unknown_types_are_air() {
        let (library, _, _) = library();
        let mut buffer = padded(4);
        buffer.set_type([2, 2, 2], 999).unwrap();
        assert!(mesh_blocky(&buffer, 4, &library, 1.0).is_empty());
        assert!(!library.is_solid(999));
    }
}
