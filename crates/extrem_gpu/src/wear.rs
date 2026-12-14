//! Fixed-size scene-space surface history. Each entry occupies two vec4s.
use crate::MeshError;

pub(crate) const MAX_MARKS: usize = 48;
pub(crate) const WEAR_BYTES: usize = 16 + 32 * MAX_MARKS;

#[derive(Clone, Copy, Debug)]
pub struct SurfaceMark {
    pub center: [f32; 3],
    pub radius: f32,
    pub strength: f32,
    /// Scuff, dent, fracture, soot, water or sand.
    pub kind: u8,
}

pub(crate) fn encode(marks: &[SurfaceMark]) -> Result<[u8; WEAR_BYTES], MeshError> {
    if marks.len() > MAX_MARKS {
        return Err(MeshError::Capacity);
    }
    let mut buffer = [0; WEAR_BYTES];
    buffer[..4].copy_from_slice(&(marks.len() as u32).to_le_bytes());
    for (out, m) in buffer[16..].chunks_exact_mut(32).zip(marks) {
        if m.kind > 5
            || !(0.0..=1.).contains(&m.strength)
            || !(0.001..=50.).contains(&m.radius)
            || !m.center.iter().all(|v| v.abs() <= 1e5)
        {
            return Err(MeshError::InvalidColor);
        }
        let [x, y, z] = m.center;
        for (t, v) in out
            .chunks_exact_mut(4)
            .zip([x, y, z, m.radius, m.strength, m.kind as f32])
        {
            t.copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marks_are_bounded_and_aligned() {
        let m = SurfaceMark {
            center: [1., 2., 3.],
            radius: 0.3,
            strength: 1.,
            kind: 2,
        };
        let all = encode(&[m; MAX_MARKS]).unwrap();
        assert_eq!(&all[16 + 32 + 20..16 + 32 + 24], &2f32.to_le_bytes());
        assert_eq!(all[0], MAX_MARKS as u8);
        assert!(encode(&[m; MAX_MARKS + 1]).is_err());
        for bad in [
            SurfaceMark { radius: 0., ..m },
            SurfaceMark {
                strength: f32::NAN,
                ..m
            },
            SurfaceMark { kind: 6, ..m },
            SurfaceMark {
                center: [f32::INFINITY; 3],
                ..m
            },
        ] {
            assert!(encode(&[bad]).is_err());
        }
        assert_eq!(encode(&[]).unwrap(), [0; WEAR_BYTES]);
    }
}
