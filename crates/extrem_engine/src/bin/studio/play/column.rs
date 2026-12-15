//! Upwind transport along the flame. One update per 120 Hz physics tick.
//! The rows store lateral drift, remaining heat and an advected fluctuation.
use extrem_math::Vec3;
#[derive(Clone, Default)]
pub(super) struct Column(pub [[f32; 4]; 16]);
impl Column {
    pub fn step(&mut self, wind: Vec3, heat: f32, water: bool, t: f32) {
        if water {
            self.0.fill([0.; 4]);
            return;
        }
        let sway = (t * 14.1).sin() * 0.49 + (t * 22.3).sin() * 0.34 + (t * 37.7).sin() * 0.17;
        let rate = 0.19 + heat * 0.17;
        // Descending order reads only the previous state of each upstream cell.
        for i in (1..16).rev() {
            let [x, z, q, p] = self.0[i - 1];
            let h = i as f32 / 15.;
            let drag = 0.0105 * h.sqrt();
            let input = [
                x * 0.93 + drag * wind.x.clamp(-8., 8.) + p * 0.027,
                z * 0.93 + drag * wind.z.clamp(-8., 8.) + 0.013 * (p * 3. + t * 7. - h * 5.).sin(),
                q * (1. - 0.022 * h),
                p,
            ];
            for (dst, src) in self.0[i].iter_mut().zip(input) {
                *dst += rate * (src - *dst);
            }
        }
        self.0[0] = [0., 0., heat, sway];
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gust_travels_up_and_submersion_clears_the_entire_column() {
        let mut a = Column::default();
        let mut b = Column::default();
        for i in 0..500 {
            a.step(Vec3::X * 6., 1., false, i as f32 / 120.);
            b.step(Vec3::X * -6., 1., false, i as f32 / 120.);
            if i == 4 {
                assert!(a.0[2][2] > 0.);
                assert_eq!(a.0[15][2], 0.);
            }
        }
        assert!(a.0[15][0] > 0. && b.0[15][0] < 0.);
        a.step(Vec3::ZERO, 0., true, 5.);
        assert_eq!(a.0, [[0.; 4]; 16]);
    }
    #[test]
    fn finite_after_extreme_wind_and_cools_from_below() {
        let mut a = Column::default();
        for i in 0..1000 {
            a.step(Vec3::ONE * 50., 1., false, i as f32 / 120.);
        }
        assert!(a.0.iter().flatten().all(|v| v.abs() <= 1.));
        a.step(Vec3::ZERO, 0., false, 9.);
        assert_eq!(a.0[0][2], 0.);
        assert!(a.0[15][2] > 0.4);
    }
}
