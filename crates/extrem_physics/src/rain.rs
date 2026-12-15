//! Fixed-size top-down surface water model. Terrain heights are in metres,
//! film depths in millimetres. One update covers six 120 Hz physics steps.
//! Each column retains only its highest receiving surface.
pub const SIDE: usize = 128;
const COUNT: usize = SIDE * SIDE;
pub const INTERVAL: u64 = 6;
const DT: f32 = INTERVAL as f32 * crate::environment::STEP;

/// Total changes summed over equal-area cells, in millimetres. Multiply by
/// the area of one cell in m² to obtain litres.
#[derive(Debug, Default, PartialEq)]
pub struct Balance {
    pub rain: f64,
    pub evaporation: f64,
    pub overflow: f64,
}

#[derive(Clone)]
pub struct RainFilm {
    origin: [f32; 2],
    cell: f32,
    top: Vec<f32>,
    depth: Vec<f32>,
    delta: Vec<f32>,
    impacts: Vec<u8>,
}

impl RainFilm {
    /// Square domain. Each rectangle is [min_x, min_z, max_x, max_z, top_y].
    /// The implicit ground is at zero. Geometry is static for this session.
    pub fn new(origin: [f32; 2], span: f32, roofs: &[[f32; 5]]) -> Option<Self> {
        if !(1.0..=1024.).contains(&span)
            || origin.iter().any(|x| !x.is_finite() || x.abs() > 4096.)
            || roofs.len() > 512
            || roofs.iter().any(|r| {
                r.iter().any(|n| !n.is_finite()) || r[0] > r[2] || r[1] > r[3] || r[4].abs() > 255.
            })
        {
            return None;
        }
        let cell = span / SIDE as f32;
        let mut top = vec![0.0f32; COUNT];
        for &[x0, z0, x1, z1, y] in roofs {
            let begin = |d: f32| (d / cell - 0.5).ceil().clamp(0., SIDE as f32) as usize;
            let end = |d: f32| ((d / cell - 0.5).floor() + 1.).clamp(0., SIDE as f32) as usize;
            let left = begin(x0 - origin[0]);
            let right = end(x1 - origin[0]);
            for z in begin(z0 - origin[1])..end(z1 - origin[1]) {
                for h in &mut top[z * SIDE + left..z * SIDE + right] {
                    *h = h.max(y);
                }
            }
        }
        Some(Self {
            origin,
            cell,
            top,
            depth: vec![0.; COUNT],
            delta: vec![0.; COUNT],
            impacts: vec![0; COUNT],
        })
    }

    /// World XZ at the lower corner and metres per texel.
    pub fn mapping(&self) -> [f32; 3] {
        [self.origin[0], self.origin[1], self.cell]
    }

    fn index(&self, x: f32, z: f32) -> Option<usize> {
        let grid = |p: f32, o: f32| {
            let q = (p - o) / self.cell;
            (0.0..SIDE as f32).contains(&q).then_some(q as usize)
        };
        Some(grid(x, self.origin[0])? + SIDE * grid(z, self.origin[1])?)
    }

    /// Dry beneath a roof. Moving objects above the roof do not own a cell.
    pub fn sample(&self, [x, y, z]: [f32; 3]) -> Option<f32> {
        let i = self.index(x, z)?;
        y.is_finite()
            .then_some(if (self.top[i] - y).abs() <= 0.012 {
                self.depth[i]
            } else {
                0.
            })
    }

    /// A visible drop records ripple age only. Rain mass comes exclusively
    /// from the uniform source, independent of the particle count.
    pub fn impact(&mut self, [x, y, z]: [f32; 3]) {
        if let Some(i) = self.index(x, z) {
            if (self.top[i] - y).abs() <= 0.012 {
                self.impacts[i] = 255;
            }
        }
    }

    /// Symmetric edge flux, evaluated once per edge from the old state.
    /// No cell can donate over half its depth in one iteration. Boundaries
    /// are closed. Excess beyond the 1 mm storage capacity leaves the domain.
    pub fn advance(&mut self, rain: f32, wind: f32) -> Option<Balance> {
        self.advance_with_drying(rain, wind, 1.)
    }
    /// Multiplier for accelerated drying during a drought.
    pub fn advance_with_drying(&mut self, rain: f32, wind: f32, factor: f32) -> Option<Balance> {
        if !(0.0..=10.).contains(&factor)
            || !(0.0..=1.0).contains(&rain)
            || !(-50.0..=50.0).contains(&wind)
        {
            return None;
        }
        let incoming = 0.38 * rain * DT;
        let drying = (0.022 + 0.008 * wind.abs()) * DT * factor;
        let mut b = Balance {
            rain: f64::from(incoming) * COUNT as f64,
            ..Balance::default()
        };
        self.delta.fill(0.);
        for i in 0..COUNT {
            let mut edge = |j: usize| {
                let diff = (self.top[i] - self.top[j]) * 1000. + (self.depth[i] - self.depth[j]);
                let flow = 0.125 * diff.clamp(-self.depth[j], self.depth[i]);
                self.delta[i] -= flow;
                self.delta[j] += flow;
            };
            if i % SIDE + 1 < SIDE {
                edge(i + 1);
            }
            if i + SIDE < COUNT {
                edge(i + SIDE);
            }
        }
        for i in 0..COUNT {
            let d = self.depth[i] + self.delta[i] + incoming;
            let lost = d.min(drying);
            b.evaporation += f64::from(lost);
            b.overflow += f64::from((d - lost - 1.).max(0.));
            self.depth[i] = (d - lost).clamp(0., 1.);
            self.impacts[i] = self.impacts[i].saturating_sub(32);
        }
        Some(b)
    }

    /// Local surface absorption after the global rain step. Returns water removed
    /// in cell-mm so callers can account for this additional sink separately.
    pub fn drain_patch(&mut self, center: [f32; 2], half: [f32; 2], amount: f32) -> Option<f32> {
        if !center.iter().all(|v| v.is_finite())
            || !half.iter().all(|v| (0.01..=10.).contains(v))
            || !(0.0..=1.).contains(&amount)
        {
            return None;
        }
        let mut removed = 0.;
        for (i, h) in self.depth.iter_mut().enumerate() {
            let x = (self.origin[0] + (i % SIDE) as f32 * self.cell + self.cell * 0.5 - center[0])
                / half[0];
            let z = (self.origin[1] + (i / SIDE) as f32 * self.cell + self.cell * 0.5 - center[1])
                / half[1];
            let loss = h.min(amount * (1. - x * x - z * z).max(0.));
            *h -= loss;
            removed += loss;
        }
        Some(removed)
    }
    /// RG = unsigned big-endian height in 1/128 m increments, B = film
    /// depth (0..1 mm), A = remaining impact amplitude (0..1).
    pub fn encode(&self, dst: &mut Vec<u8>) {
        dst.clear();
        dst.reserve(COUNT * 4);
        for i in 0..COUNT {
            let [hi, lo] = ((self.top[i] * 128.).round() as u16).to_be_bytes();
            dst.extend_from_slice(&[
                hi,
                lo,
                (self.depth[i] * 255.).round() as u8,
                self.impacts[i],
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drainage_only_removes_local_water() {
        let mut film = RainFilm::new([-4., -4.], 8., &[]).unwrap();
        film.advance(1., 0.).unwrap();
        let outside = film.sample([2., 0., 0.]);
        assert!(film.drain_patch([0., 0.], [1., 0.6], 1.).unwrap() > 0.);
        assert_eq!(film.sample([0., 0., 0.]), Some(0.));
        assert_eq!(film.sample([2., 0., 0.]), outside);
    }
    fn terrace() -> RainFilm {
        RainFilm::new(
            [-8., -8.],
            16.,
            &[[-6., -6., 6., 6., 0.3], [-1., -1., 1., 1., 3.]],
        )
        .unwrap()
    }
    #[test]
    fn roofs_are_dry_below_and_edges_drain_downhill() {
        let mut f = terrace();
        for _ in 0..20 {
            f.advance(1., 0.).unwrap();
        }
        assert_eq!(f.sample([0., 0.3, 0.]), Some(0.));
        let middle = f.sample([0., 3., 0.]).unwrap();
        let edge = f.sample([0.99, 3., 0.]).unwrap();
        let drip = f.sample([1.01, 0.3, 0.]).unwrap();
        assert!(edge < middle && middle < drip && edge > 0.);
        assert!(f.sample([4., 0.3, 0.]).unwrap() > 0.3);
        assert!(f.sample([8., 0., 0.]).is_none());
        assert!(f.sample([f32::NAN, 0., 0.]).is_none());
    }
    #[test]
    fn mass_budget_includes_saturation_and_evaporation() {
        let mut f = terrace();
        let mut budget = 0.;
        let mut spills = 0.;
        for _ in 0..80 {
            let b = f.advance(1., -3.).unwrap();
            budget += b.rain - b.overflow - b.evaporation;
            spills += b.overflow;
        }
        assert!(spills > 0.);
        let stored = f.depth.iter().map(|&x| f64::from(x)).sum::<f64>();
        assert!((stored - budget).abs() < 0.05, "{stored} vs {budget}");
        for _ in 0..64 {
            f.advance(0., 50.).unwrap();
        }
        assert!(f.depth.iter().all(|&x| x == 0.));
    }
    #[test]
    fn encoding_tracks_only_exposed_hits_and_rejects_bad_input() {
        let mut f = terrace();
        let mut bytes = Vec::new();
        let at = f.index(0., 0.).unwrap() * 4;
        f.impact([0., 0.3, 0.]);
        f.encode(&mut bytes);
        assert_eq!(bytes.len(), COUNT * 4);
        assert_eq!(bytes[at..at + 4], [1, 128, 0, 0]);
        f.impact([0., 3., 0.]);
        assert!(f.advance(f32::NAN, 0.).is_none());
        assert!(f.advance(0., f32::INFINITY).is_none());
        f.encode(&mut bytes);
        assert_eq!(bytes[at..at + 4], [1, 128, 0, 255]);
        for _ in 0..8 {
            f.advance(0., 0.).unwrap();
        }
        f.encode(&mut bytes);
        assert_eq!(bytes[at + 3], 0);
        assert!(RainFilm::new([0.; 2], 1., &[[0., 0., -1., 0., 1.]]).is_none());
        assert!(RainFilm::new([f32::NAN; 2], 16., &[]).is_none());
    }
}
