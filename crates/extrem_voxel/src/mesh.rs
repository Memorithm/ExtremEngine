//! Renderer-independent mesh output.

use std::collections::BTreeMap;

/// Triangles of one material. Triangles are counter-clockwise when seen from outside
/// the matter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshSurface {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA. Blocky meshes bake ambient occlusion into RGB.
    pub colors: Vec<[f32; 4]>,
    /// Voxel type that produced each vertex, for shader-side material blending.
    pub voxel_types: Vec<u16>,
    pub indices: Vec<u32>,
}

impl MeshSurface {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub(crate) fn push_vertex(
        &mut self,
        position: [f32; 3],
        normal: [f32; 3],
        color: [f32; 4],
        voxel_type: u16,
    ) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        self.normals.push(normal);
        self.colors.push(color);
        self.voxel_types.push(voxel_type);
        index
    }
}

/// Geometry of one block, in block-local world units, one surface per material.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelMesh {
    pub surfaces: BTreeMap<u32, MeshSurface>,
}

impl VoxelMesh {
    /// True when no triangle was produced.
    pub fn is_empty(&self) -> bool {
        self.surfaces
            .values()
            .all(|surface| surface.indices.is_empty())
    }

    /// Total triangles over all surfaces.
    pub fn triangle_count(&self) -> usize {
        self.surfaces
            .values()
            .map(MeshSurface::triangle_count)
            .sum()
    }

    /// Positions and triangles for a collision shape, keeping only triangles whose three
    /// vertices come from voxel types accepted by `keep` (for instance collidable block
    /// models). Positions stay block-local.
    pub fn collision_triangles(
        &self,
        keep: impl Fn(u16) -> bool,
    ) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        let mut triangles = Vec::new();
        for surface in self.surfaces.values() {
            let base = positions.len() as u32;
            positions.extend_from_slice(&surface.positions);
            for tri in surface.indices.chunks_exact(3) {
                if tri.iter().all(|&i| keep(surface.voxel_types[i as usize])) {
                    triangles.push([tri[0] + base, tri[1] + base, tri[2] + base]);
                }
            }
        }
        (positions, triangles)
    }

    /// Appends every triangle, translated by `offset`, to a soup.
    pub fn append_to(&self, offset: [f32; 3], soup: &mut TriangleSoup) {
        for surface in self.surfaces.values() {
            let base = soup.positions.len() as u32;
            soup.positions.extend(
                surface
                    .positions
                    .iter()
                    .map(|p| [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]]),
            );
            soup.indices
                .extend(surface.indices.iter().map(|i| i + base));
        }
    }
}

/// Material-free indexed triangles in world units, for navigation and collision
/// builders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriangleSoup {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl TriangleSoup {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Iterates triangles as position triples.
    pub fn triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        self.indices.chunks_exact(3).map(|tri| {
            [
                self.positions[tri[0] as usize],
                self.positions[tri[1] as usize],
                self.positions[tri[2] as usize],
            ]
        })
    }
}
