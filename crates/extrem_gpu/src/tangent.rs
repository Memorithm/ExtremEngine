//! Per-vertex tangent frames for tangent-space normal maps.
//!
//! Tangents are `[x, y, z, w]`: a unit vector orthogonal to the vertex normal, plus the
//! handedness `w = ±1` so that the bitangent is `cross(normal, tangent.xyz) * w`. This is the
//! convention stored in glTF `TANGENT` accessors and consumed by `pbr.wgsl`.
use crate::TextureError;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let length = dot(v, v).sqrt();
    (length > 1e-12 && length.is_finite()).then(|| v.map(|c| c / length))
}

/// Any unit vector orthogonal to `n`, used where texture coordinates are degenerate.
fn orthogonal(n: [f32; 3]) -> [f32; 3] {
    let axis = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    normalize(sub(axis, n.map(|c| c * dot(axis, n)))).unwrap_or([1.0, 0.0, 0.0])
}

/// Generates tangents from triangle UV gradients, accumulated per vertex then orthogonalised.
///
/// Every output is finite, unit-length, orthogonal to its normal and carries `w = ±1`, including
/// vertices whose UVs are degenerate (they receive an arbitrary orthogonal tangent).
///
/// # Examples
/// ```
/// use extrem_gpu::generate_tangents;
/// let tangents = generate_tangents(
///     &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
///     &[[0.0, 0.0, 1.0]; 3],
///     &[[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]],
///     &[0, 1, 2],
/// )?;
/// assert_eq!(tangents[0], [1.0, 0.0, 0.0, 1.0]);
/// # Ok::<(), extrem_gpu::TextureError>(())
/// ```
pub fn generate_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Result<Vec<[f32; 4]>, TextureError> {
    let count = positions.len();
    if normals.len() != count || uvs.len() != count || !indices.len().is_multiple_of(3) {
        return Err(TextureError::InvalidUv);
    }
    let mut tan = vec![[0.0f32; 3]; count];
    let mut bit = vec![[0.0f32; 3]; count];
    for triangle in indices.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| i as usize);
        if a >= count || b >= count || c >= count {
            return Err(TextureError::InvalidUv);
        }
        let e1 = sub(positions[b], positions[a]);
        let e2 = sub(positions[c], positions[a]);
        let (du1, dv1) = (uvs[b][0] - uvs[a][0], uvs[b][1] - uvs[a][1]);
        let (du2, dv2) = (uvs[c][0] - uvs[a][0], uvs[c][1] - uvs[a][1]);
        let det = du1 * dv2 - du2 * dv1;
        if !det.is_finite() || det.abs() < 1e-20 {
            continue;
        }
        // Texture V grows downwards in glTF, so the bitangent follows -dP/dv.
        let r = 1.0 / det;
        let t: [f32; 3] = std::array::from_fn(|i| (e1[i] * dv2 - e2[i] * dv1) * r);
        let s: [f32; 3] = std::array::from_fn(|i| (e2[i] * du1 - e1[i] * du2) * r);
        if !t.iter().chain(&s).all(|v| v.is_finite()) {
            continue;
        }
        for v in [a, b, c] {
            for i in 0..3 {
                tan[v][i] += t[i];
                bit[v][i] += s[i];
            }
        }
    }
    let mut out = Vec::with_capacity(count);
    for v in 0..count {
        let n = normalize(normals[v]).ok_or(TextureError::InvalidUv)?;
        let projected = sub(tan[v], n.map(|c| c * dot(n, tan[v])));
        let t = normalize(projected).unwrap_or_else(|| orthogonal(n));
        // dP/dv points along -bitangent in the top-left UV convention.
        let w = if dot(cross(n, t), bit[v]) > 0.0 {
            -1.0
        } else {
            1.0
        };
        out.push([t[0], t[1], t[2], w]);
    }
    Ok(out)
}

/// Validates imported tangents: finite, non-zero xyz and `w = ±1`. XYZ is renormalised.
pub fn validate_tangents(tangents: &mut [[f32; 4]]) -> Result<(), TextureError> {
    for t in tangents {
        let xyz = normalize([t[0], t[1], t[2]]).ok_or(TextureError::InvalidUv)?;
        if t[3] != 1.0 && t[3] != -1.0 {
            return Err(TextureError::InvalidUv);
        }
        t[..3].copy_from_slice(&xyz);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrored_uvs_flip_handedness_and_frames_stay_orthonormal() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let normals = [[0.0, 0.0, 1.0]; 3];
        let plain = generate_tangents(
            &positions,
            &normals,
            &[[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]],
            &[0, 1, 2],
        )
        .unwrap();
        let mirrored = generate_tangents(
            &positions,
            &normals,
            &[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            &[0, 1, 2],
        )
        .unwrap();
        assert_eq!(plain[1], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(mirrored[1], [1.0, 0.0, 0.0, -1.0]);
    }

    #[test]
    fn degenerate_uvs_still_produce_a_valid_frame() {
        let normals = [[0.0, 1.0, 0.0]; 3];
        let t = generate_tangents(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            &normals,
            &[[0.5, 0.5]; 3],
            &[0, 1, 2],
        )
        .unwrap();
        for tangent in t {
            let xyz = [tangent[0], tangent[1], tangent[2]];
            assert!((dot(xyz, xyz) - 1.0).abs() < 1e-5);
            assert!(dot(xyz, normals[0]).abs() < 1e-5);
            assert!(tangent[3].abs() == 1.0);
        }
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert!(generate_tangents(&[[0.0; 3]], &[], &[], &[]).is_err());
        assert!(
            generate_tangents(&[[0.0; 3]], &[[0.0, 0.0, 1.0]], &[[0.0; 2]], &[0, 0, 1]).is_err()
        );
        let mut bad = [[1.0, 0.0, 0.0, 0.5]];
        assert!(validate_tangents(&mut bad).is_err());
        let mut ok = [[2.0, 0.0, 0.0, -1.0]];
        validate_tangents(&mut ok).unwrap();
        assert_eq!(ok[0], [1.0, 0.0, 0.0, -1.0]);
    }
}
