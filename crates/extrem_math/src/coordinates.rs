//! Exact global addressing. Physics and graphics only see a rebased local Vec3.
use crate::Vec3;
/// Millimetre coordinates. The application is responsible for a common origin per snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldPoint(pub [i64; 3]);

impl WorldPoint {
    pub const CELL_MM: i64 = 256_000;
    pub const LOCAL_LIMIT_MM: i64 = 4_096_000;
    pub fn cell(self) -> [i64; 3] {
        self.0.map(|x| x.div_euclid(Self::CELL_MM))
    }
    pub fn offset_mm(self) -> [u32; 3] {
        self.0.map(|x| x.rem_euclid(Self::CELL_MM) as u32)
    }
    pub fn translated(self, mm: [i64; 3]) -> Option<Self> {
        let mut v = self.0;
        for (x, d) in v.iter_mut().zip(mm) {
            *x = x.checked_add(d)?;
        }
        Some(Self(v))
    }
    /// Reject too-distant points rather than silently dropping local millimetres.
    pub fn relative_to(self, origin: Self) -> Option<Vec3> {
        let mut local = [0.; 3];
        for ((out, x), o) in local.iter_mut().zip(self.0).zip(origin.0) {
            let d = x.checked_sub(o)?;
            if !(-Self::LOCAL_LIMIT_MM..=Self::LOCAL_LIMIT_MM).contains(&d) {
                return None;
            }
            *out = d as f32 / 1000.;
        }
        Some(Vec3::new(local[0], local[1], local[2]))
    }
    pub fn to_le_bytes(self) -> [u8; 24] {
        let mut dst = [0; 24];
        for (out, x) in dst.chunks_exact_mut(8).zip(self.0) {
            out.copy_from_slice(&x.to_le_bytes());
        }
        dst
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_boundary_and_overflow() {
        let v = WorldPoint([-1, -256000, 256001]);
        assert_eq!(v.cell(), [-1, -1, 1]);
        assert_eq!(v.offset_mm(), [255999, 0, 1]);
        assert_eq!(v.to_le_bytes()[..8], [255; 8]);
        let max = WorldPoint([i64::MAX; 3]);
        assert!(max.translated([0, 1, 0]).is_none());
        assert_eq!(max.relative_to(WorldPoint([i64::MIN; 3])), None);
    }
    #[test]
    fn rebase_before_float_conversion() {
        let a = WorldPoint([7_000_000_000_000_000_000; 3]);
        let b = a.translated([1, -1, 4096000]).unwrap();
        assert_eq!(b.relative_to(a), Some(Vec3::new(0.001, -0.001, 4096.)));
        assert!(b.translated([0, 0, 1]).unwrap().relative_to(a).is_none());
    }
}
