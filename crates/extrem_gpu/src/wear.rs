//! Fixed-size scene-space surface history. Each entry occupies two vec4s.
use crate::MeshError;

pub(crate) const MAX_MARKS: usize = 48;
const CONTACTS: usize = 40;
pub(crate) const WEAR_BYTES: usize = 16 + 32 * (MAX_MARKS + CONTACTS);
/// Transient receiver-space accents, independent of irreversible marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ContactKind {
    Shadow,
    Sole,
    WetSole,
    Snow,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceContact {
    pub center: [f32; 3],
    pub half: [f32; 2],
    pub axis: [f32; 2],
    pub strength: f32,
    pub kind: ContactKind,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceMark {
    pub center: [f32; 3],
    pub radius: f32,
    pub strength: f32,
    /// Scuff, dent, fracture, soot, water, sand, stripped bark or tree combustion (first slot).
    pub kind: u8,
}

pub(crate) fn encode(marks: &[SurfaceMark]) -> Result<[u8; WEAR_BYTES], MeshError> {
    scene(marks, &[])
}
pub(crate) fn scene(
    marks: &[SurfaceMark],
    contacts: &[SurfaceContact],
) -> Result<[u8; WEAR_BYTES], MeshError> {
    if marks.len() > MAX_MARKS || contacts.len() > CONTACTS {
        return Err(MeshError::Capacity);
    }
    let mut buffer = [0; WEAR_BYTES];
    buffer[..4].copy_from_slice(&(marks.len() as u32).to_le_bytes());
    for (slot, (out, m)) in buffer[16..].chunks_exact_mut(32).zip(marks).enumerate() {
        if m.kind > 7
            || (m.kind == 7 && (slot != 0 || !(0.5..=12.).contains(&m.radius)))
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
    buffer[4..8].copy_from_slice(&(contacts.len() as u32).to_le_bytes());
    for (out, c) in buffer[16 + 32 * marks.len()..]
        .chunks_exact_mut(32)
        .zip(contacts)
    {
        let [a, b] = c.axis;
        if !c.center.iter().all(|n| n.abs() <= 1e5)
            || !c.half.iter().all(|n| (0.001..=100.).contains(n))
            || !(0.999..=1.001).contains(&(a * a + b * b))
            || !(0.0..=1.0).contains(&c.strength)
        {
            return Err(MeshError::InvalidColor);
        }
        // Store type explicitly in strength's integer range (strength is <=1).
        let tag = c.kind as u8 as f32 * 2. + c.strength;
        for (part, v) in out.chunks_exact_mut(4).zip(
            c.center
                .into_iter()
                .chain([c.half[0], c.half[1], a, b, tag]),
        ) {
            part.copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oriented_contacts_are_checked_before_upload() {
        let c = SurfaceContact {
            center: [1., 2., 3.],
            half: [0.1, 0.2],
            axis: [0., -1.],
            strength: 0.7,
            kind: ContactKind::WetSole,
        };
        let m = SurfaceMark {
            center: [0.; 3],
            radius: 0.5,
            strength: 1.,
            kind: 2,
        };
        let b = scene(&[m; MAX_MARKS], &[c; CONTACTS]).unwrap();
        assert_eq!(b[4], CONTACTS as u8);
        assert_eq!(b[b.len() - 4..], 4.7f32.to_le_bytes());
        assert!(scene(&[], &[c; CONTACTS + 1]).is_err());
        assert!(
            scene(
                &[],
                &[SurfaceContact {
                    axis: [f32::NAN, 0.],
                    ..c
                }]
            )
            .is_err()
        );
        assert!(
            scene(
                &[],
                &[SurfaceContact {
                    half: [-0.1, 1.],
                    ..c
                }]
            )
            .is_err()
        );
    }
    #[test]
    fn marks_are_bounded_and_aligned() {
        let m = SurfaceMark {
            center: [1., 2., 3.],
            radius: 0.3,
            strength: 1.,
            kind: 2,
        };
        let tree = SurfaceMark {
            kind: 7,
            radius: 4.8,
            ..m
        };
        assert!(encode(&[tree, m]).is_ok());
        assert!(encode(&[m, tree]).is_err());
        let all = encode(&[m; MAX_MARKS]).unwrap();
        assert_eq!(&all[16 + 32 + 20..16 + 32 + 24], &2f32.to_le_bytes());
        assert_eq!(all[0], MAX_MARKS as u8);
        assert!(encode(&[m; MAX_MARKS + 1]).is_err());
        for bad in [
            SurfaceMark { radius: 0., ..m },
            SurfaceMark { kind: 8, ..m },
            SurfaceMark {
                strength: f32::NAN,
                ..m
            },
            SurfaceMark { kind: 7, ..m },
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
