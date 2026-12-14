//! Saturating fixed-point transport on one cache-aligned row. No heap, I/O or global state.
#![no_std]
#![deny(unsafe_code)]
pub const N: usize = 32;
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line(pub [u16; N]);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Portable,
    Native,
}

#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_feature = "sse2",
    not(miri)
))]
#[allow(unsafe_code)]
mod sse2;

impl Backend {
    pub const fn name(self) -> &'static str {
        if matches!(self, Self::Native)
            && cfg!(all(
                target_os = "linux",
                target_arch = "x86_64",
                target_feature = "sse2",
                not(miri)
            ))
        {
            "sse2"
        } else {
            "rust"
        }
    }
    /// Two equal outgoing fluxes. Keep the rounding residue at the source.
    /// Missing neighbours are cold. Saturate after supply and again after removal.
    #[inline]
    pub fn transport(self, old: &Line, supply: &Line, loss: &Line) -> Line {
        #[cfg(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_feature = "sse2",
            not(miri)
        ))]
        if matches!(self, Self::Native) {
            return sse2::transport(old, supply, loss);
        }
        // Split endpoints so LLVM can also vectorize the reference interior.
        let cell = |i: usize, l: u16, r: u16| {
            let v = old.0[i];
            // max(63 + 62 * 1023 + 2 * 1023) = 65535.
            let mixed = v - 2 * (v >> 6) + (l >> 6) + (r >> 6);
            mixed.saturating_add(supply.0[i]).saturating_sub(loss.0[i])
        };
        let mut y = Line::default();
        y.0[0] = cell(0, 0, old.0[1]);
        for i in 1..N - 1 {
            y.0[i] = cell(i, old.0[i - 1], old.0[i + 1]);
        }
        y.0[N - 1] = cell(N - 1, old.0[N - 2], 0);
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alignment_and_boundaries() {
        assert_eq!((size_of::<Line>(), align_of::<Line>()), (64, 64));
        let z = Line::default();
        for i in 0..N {
            let mut x = z;
            x.0[i] = 65535;
            let y = Backend::Native.transport(&x, &z, &z);
            for (j, value) in y.0.into_iter().enumerate() {
                assert_eq!(
                    value,
                    match i.abs_diff(j) {
                        0 => 63489,
                        1 => 1023,
                        _ => 0,
                    }
                );
            }
        }
        let m = Line([u16::MAX; N]);
        assert_eq!(Backend::Native.transport(&m, &m, &m), z);
    }
    #[test]
    fn exact_boundary_loss_without_sources() {
        for seed in 1..101 {
            let v = Line(core::array::from_fn(|i| (seed * 997 + i * 12345) as u16));
            let sum = |x: Line| x.0.into_iter().map(u32::from).sum::<u32>();
            let z = Line::default();
            let residual = sum(v) - u32::from(v.0[0] >> 6) - u32::from(v.0[N - 1] >> 6);
            for mode in [Backend::Portable, Backend::Native] {
                assert_eq!(sum(mode.transport(&v, &z, &z)), residual);
            }
        }
    }
    #[test]
    fn every_level_and_cross_lane_random_data() {
        let mut state = 0x5F18_2852u32;
        let mut random = || {
            Line(core::array::from_fn(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 16) as u16
            }))
        };
        for k in 0..4096 {
            let mut x = random();
            for j in 0..16 {
                x.0[2 * j] = (k * 16 + j) as u16;
            }
            let a = random();
            let b = random();
            assert_eq!(
                Backend::Native.transport(&x, &a, &b),
                Backend::Portable.transport(&x, &a, &b)
            );
        }
    }
}
