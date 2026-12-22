//! Validated primary texture coordinates coupled to immutable mesh geometry.
use crate::{MeshData, TextureError};
use std::sync::Arc;

/// Immutable mesh plus one UV0 coordinate per vertex.
///
/// UV values may lie outside `[0, 1]`: the current texture contract samples with clamp addressing.
/// Only finite values are accepted so malformed coordinates cannot reach shader interpolation.
#[derive(Debug)]
pub struct TexturedGeometry {
    mesh: Arc<MeshData>,
    uv0: Vec<[f32; 2]>,
    uv1: Option<Vec<[f32; 2]>>,
    tangents: Option<Vec<[f32; 4]>>,
    colors: Option<Vec<[f32; 4]>>,
}

impl TexturedGeometry {
    /// Couples validated mesh geometry with a finite UV0 channel of identical vertex count.
    ///
    /// # Examples
    /// ```
    /// use extrem_gpu::{MeshData, MeshVertex, TexturedGeometry};
    /// let mesh = MeshData::new(
    ///     vec![
    ///         MeshVertex { position: [0.0, 0.0, 0.0], color: [1.0; 3] },
    ///         MeshVertex { position: [1.0, 0.0, 0.0], color: [1.0; 3] },
    ///         MeshVertex { position: [0.0, 1.0, 0.0], color: [1.0; 3] },
    ///     ],
    ///     vec![0, 1, 2],
    /// )?;
    /// let textured = TexturedGeometry::new(
    ///     mesh,
    ///     vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
    /// )?;
    /// assert_eq!(textured.uv0()[1], [1.0, 0.0]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new(mesh: Arc<MeshData>, uv0: Vec<[f32; 2]>) -> Result<Arc<Self>, TextureError> {
        if uv0.len() != mesh.vertices().len()
            || !uv0
                .iter()
                .flatten()
                .all(|coordinate| coordinate.is_finite())
        {
            return Err(TextureError::InvalidUv);
        }
        Ok(Arc::new(Self {
            mesh,
            uv0,
            uv1: None,
            tangents: None,
            colors: None,
        }))
    }

    /// Couples geometry with UV0 plus an optional second UV set and optional tangent frames.
    ///
    /// Tangents are `[x, y, z, w]` with unit `xyz` and handedness `w = ±1`.
    pub fn with_channels(
        mesh: Arc<MeshData>,
        uv0: Vec<[f32; 2]>,
        uv1: Option<Vec<[f32; 2]>>,
        tangents: Option<Vec<[f32; 4]>>,
    ) -> Result<Arc<Self>, TextureError> {
        Self::with_vertex_colors(mesh, uv0, uv1, tangents, None)
    }

    /// Like [`Self::with_channels`], plus an optional linear RGBA multiplier per vertex.
    ///
    /// The imported shading multiplies the material's base colour by RGB and its alpha by A,
    /// so a blended material fades with the interpolated vertex alpha. Every component must
    /// lie in `[0, 1]`.
    pub fn with_vertex_colors(
        mesh: Arc<MeshData>,
        uv0: Vec<[f32; 2]>,
        uv1: Option<Vec<[f32; 2]>>,
        tangents: Option<Vec<[f32; 4]>>,
        colors: Option<Vec<[f32; 4]>>,
    ) -> Result<Arc<Self>, TextureError> {
        let count = mesh.vertices().len();
        let finite =
            |uv: &Vec<[f32; 2]>| uv.len() == count && uv.iter().flatten().all(|c| c.is_finite());
        if !finite(&uv0) || uv1.as_ref().is_some_and(|uv| !finite(uv)) {
            return Err(TextureError::InvalidUv);
        }
        if let Some(tangents) = &tangents {
            let valid = |t: &[f32; 4]| {
                let length = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
                (length - 1.0).abs() < 1e-3 && (t[3] == 1.0 || t[3] == -1.0)
            };
            if tangents.len() != count || !tangents.iter().all(valid) {
                return Err(TextureError::InvalidUv);
            }
        }
        if let Some(colors) = &colors {
            if colors.len() != count || !colors.iter().flatten().all(|c| (0.0..=1.0).contains(c)) {
                return Err(TextureError::InvalidUv);
            }
        }
        Ok(Arc::new(Self {
            mesh,
            uv0,
            uv1,
            tangents,
            colors,
        }))
    }

    /// Second texture-coordinate set, when the asset provides one.
    pub fn uv1(&self) -> Option<&[[f32; 2]]> {
        self.uv1.as_deref()
    }

    /// Per-vertex tangent frames, imported or generated for normal-mapped materials.
    pub fn tangents(&self) -> Option<&[[f32; 4]]> {
        self.tangents.as_deref()
    }

    /// Per-vertex linear RGBA multiplier, when one was given.
    pub fn colors(&self) -> Option<&[[f32; 4]]> {
        self.colors.as_deref()
    }

    pub fn mesh(&self) -> &Arc<MeshData> {
        &self.mesh
    }

    pub fn uv0(&self) -> &[[f32; 2]] {
        &self.uv0
    }

    /// Exact CPU/GPU candidate payload for UV0 alone, excluding allocator/driver overhead.
    pub fn uv_payload_bytes(&self) -> usize {
        self.uv0.len() * std::mem::size_of::<[f32; 2]>()
    }

    /// Geometry plus UV, tangent and colour payload bytes; excludes material/texture and allocator/driver
    /// overhead.
    pub fn payload_bytes(&self) -> usize {
        self.mesh.payload_bytes()
            + self.uv_payload_bytes()
            + self.uv1.as_ref().map_or(0, |uv| uv.len() * 8)
            + self.tangents.as_ref().map_or(0, |t| t.len() * 16)
            + self.colors.as_ref().map_or(0, |c| c.len() * 16)
    }
}

#[cfg(test)]
mod tests {
    use super::TexturedGeometry;
    use crate::{MeshData, MeshVertex, TextureError};
    use std::sync::Arc;

    fn triangle() -> Arc<MeshData> {
        MeshData::new(
            vec![
                MeshVertex {
                    position: [0.0, 0.0, 0.0],
                    color: [1.0; 3],
                },
                MeshVertex {
                    position: [1.0, 0.0, 0.0],
                    color: [1.0; 3],
                },
                MeshVertex {
                    position: [0.0, 1.0, 0.0],
                    color: [1.0; 3],
                },
            ],
            vec![0, 1, 2],
        )
        .unwrap()
    }

    #[test]
    fn accepts_finite_coordinates_and_preserves_mesh_identity() {
        let mesh = triangle();
        let textured = TexturedGeometry::new(
            Arc::clone(&mesh),
            vec![[-2.0, 3.0], [0.5, 0.25], [8.0, -4.0]],
        )
        .unwrap();
        assert!(Arc::ptr_eq(textured.mesh(), &mesh));
        assert_eq!(textured.uv0()[1], [0.5, 0.25]);
        assert_eq!(textured.uv_payload_bytes(), 24);
        assert_eq!(textured.payload_bytes(), mesh.payload_bytes() + 24);
    }

    #[test]
    fn rejects_missing_or_extra_coordinates() {
        let mesh = triangle();
        for uv0 in [vec![[0.0, 0.0]; 2], vec![[0.0, 0.0]; 4], Vec::new()] {
            assert!(matches!(
                TexturedGeometry::new(Arc::clone(&mesh), uv0),
                Err(TextureError::InvalidUv)
            ));
        }
    }

    #[test]
    fn rejects_each_nonfinite_coordinate_class() {
        let mesh = triangle();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for axis in 0..2 {
                let mut uv0 = vec![[0.0, 0.0]; 3];
                uv0[1][axis] = value;
                assert!(matches!(
                    TexturedGeometry::new(Arc::clone(&mesh), uv0),
                    Err(TextureError::InvalidUv)
                ));
            }
        }
    }

    #[test]
    fn vertex_colors_must_match_and_stay_in_unit_range() {
        let mesh = MeshData::new(
            vec![
                MeshVertex {
                    position: [0.0, 0.0, 0.0],
                    color: [1.0; 3],
                },
                MeshVertex {
                    position: [1.0, 0.0, 0.0],
                    color: [1.0; 3],
                },
                MeshVertex {
                    position: [0.0, 1.0, 0.0],
                    color: [1.0; 3],
                },
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        let uv = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let make = |colors| {
            TexturedGeometry::with_vertex_colors(Arc::clone(&mesh), uv.clone(), None, None, colors)
        };
        let plain = make(None).unwrap();
        assert_eq!(plain.colors(), None);
        let faded = make(Some(vec![[1.0, 1.0, 1.0, 0.0], [0.5; 4], [1.0; 4]])).unwrap();
        assert_eq!(faded.colors().unwrap()[0][3], 0.0);
        assert_eq!(faded.payload_bytes(), plain.payload_bytes() + 48);
        for bad in [
            vec![[1.0; 4]; 2],
            vec![[1.0; 4], [1.0; 4], [1.5, 1.0, 1.0, 1.0]],
            vec![[1.0; 4], [1.0; 4], [f32::NAN, 1.0, 1.0, 1.0]],
        ] {
            assert!(matches!(make(Some(bad)), Err(TextureError::InvalidUv)));
        }
    }
}
