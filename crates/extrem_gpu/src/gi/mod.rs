//! Global illumination by a grid of irradiance probes.
//!
//! Each probe stores the light arriving around it as nine convolved
//! spherical-harmonic coefficients, and an octahedral map of the distance to
//! the surrounding surfaces. Shading interpolates the eight nearest probes
//! and rejects those that cannot see the surface, so light does not pass
//! through walls. Probes are refreshed a few per frame by rasterising the
//! scene around them; the captured surfaces are themselves lit by the grid,
//! which adds one more diffuse bounce at every refresh.
use crate::MeshError;

pub(crate) mod gpu;
#[cfg(test)]
mod tests;

/// Largest number of probes in one grid.
pub const MAX_IRRADIANCE_PROBES: u32 = 8192;
/// Largest number of probes refreshed by one frame.
pub const MAX_PROBES_PER_FRAME: u32 = 64;

/// Opt-in configuration for [`crate::MeshRenderer::set_irradiance_probes`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrradianceProbes {
    /// World position of the first probe (minimum corner of the grid).
    pub origin: [f32; 3],
    /// Distance between neighbouring probes along each axis, in metres.
    /// Walls thinner than about a third of it may need a finer grid.
    pub spacing: [f32; 3],
    /// Probes along each axis, at least 2.
    pub counts: [u32; 3],
    /// Probes refreshed by each frame while the grid is unsettled.
    pub probes_per_frame: u32,
    /// Share of the previous light kept by a refresh, `0..=0.95`. Higher
    /// values turn abrupt light changes into longer transitions.
    pub hysteresis: f32,
    /// Multiplies the light received from the grid (1 is physical).
    pub intensity: f32,
}

impl IrradianceProbes {
    /// Grid with the given step covering a box, extended by up to half a
    /// step on every side so that surfaces on its faces are surrounded.
    pub fn covering(min: [f32; 3], max: [f32; 3], spacing: f32) -> Result<Self, MeshError> {
        if !(spacing.is_finite() && spacing > 0.0) {
            return Err(MeshError::InvalidLight);
        }
        let cells: [f32; 3] =
            std::array::from_fn(|c| ((max[c] - min[c]) / spacing + 0.5).ceil().max(1.0));
        if cells.iter().any(|c| !(1.0..=4096.0).contains(c)) {
            return Err(MeshError::InvalidLight);
        }
        let grid = Self {
            origin: std::array::from_fn(|c| 0.5 * (min[c] + max[c] - cells[c] * spacing)),
            spacing: [spacing; 3],
            counts: cells.map(|c| c as u32 + 1),
            probes_per_frame: 16,
            hysteresis: 0.3,
            intensity: 1.0,
        };
        grid.validate()?;
        Ok(grid)
    }

    pub fn probe_count(&self) -> u32 {
        self.counts
            .iter()
            .fold(1u32, |total, &n| total.saturating_mul(n))
    }

    pub fn validate(&self) -> Result<(), MeshError> {
        if self
            .origin
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 1.0e6)
            || self.spacing.iter().any(|v| !(0.05..=100.0).contains(v))
            || self.counts.iter().any(|&n| n < 2)
            || !(1..=MAX_PROBES_PER_FRAME).contains(&self.probes_per_frame)
            || !(0.0..=0.95).contains(&self.hysteresis)
            || !(0.0..=1.0e4).contains(&self.intensity)
        {
            return Err(MeshError::InvalidLight);
        }
        if self.probe_count() > MAX_IRRADIANCE_PROBES {
            return Err(MeshError::Capacity);
        }
        Ok(())
    }

    fn min_spacing(&self) -> f32 {
        self.spacing.iter().copied().fold(f32::INFINITY, f32::min)
    }

    /// Hit distances are measured up to this range.
    fn range(&self) -> f32 {
        1.5 * self.spacing.iter().map(|s| s * s).sum::<f32>().sqrt()
    }

    fn same_lattice(&self, other: &Self) -> bool {
        self.origin == other.origin && self.spacing == other.spacing && self.counts == other.counts
    }
}

/// State of one probe, read back by
/// [`crate::MeshRenderer::read_irradiance_probes`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrradianceProbe {
    /// Capture position, after displacement out of nearby geometry.
    pub position: [f32; 3],
    pub state: ProbeState,
    /// Convolved radiance harmonics: evaluated along a normal, the radiance
    /// a white Lambert surface facing it reflects.
    pub harmonics: [[f32; 3]; 9],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeState {
    /// Not captured yet.
    Pending,
    /// Contributes to shading.
    Lit,
    /// Inside a solid; ignored by shading.
    Buried,
}

/// A pass over the grid that changes no probe by more than this share of its
/// light is the last one. At albedo 0.9 the missing bounces then hold less
/// than two percent.
const SETTLED_CHANGE: f32 = 0.002;
/// Passes after a change during which probes may still be displaced.
const MOVABLE_PASSES: u32 = 4;
/// Passes after which a grid that never quietens is left as it is.
const MAX_PASSES: u32 = 256;

/// Probes to refresh by one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Batch {
    pub probes: Vec<u32>,
    /// Probes may move away from geometry.
    pub movable: bool,
    /// The scene changed: earlier measurements of change are void.
    pub restarted: bool,
    /// This batch completes a pass over the grid.
    pub completes: bool,
}

/// Spreads refreshes over the grid, pass after pass, until the light
/// measured on the GPU stops changing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Schedule {
    cursor: u32,
    /// Probes refreshed in the current pass, and passes completed.
    done: u32,
    passes: u32,
    signature: Option<u64>,
    /// Identifies the scene state that a reported change belongs to.
    epoch: u64,
    settled: bool,
}

impl Schedule {
    /// Next batch. Empty once settled.
    pub fn next(&mut self, grid: &IrradianceProbes, signature: u64) -> Batch {
        let count = grid.probe_count();
        let restarted = self.signature != Some(signature);
        if restarted {
            self.signature = Some(signature);
            self.epoch += 1;
            (self.done, self.passes, self.settled) = (0, 0, false);
        }
        if self.settled {
            return Batch::default();
        }
        let stride = u64::from(spreading_stride(count));
        let size = grid.probes_per_frame.min(count - self.done);
        let probes = (0..size)
            .map(|_| {
                let index = (u64::from(self.cursor) * stride % u64::from(count)) as u32;
                self.cursor = (self.cursor + 1) % count;
                index
            })
            .collect();
        let movable = self.passes < MOVABLE_PASSES;
        self.done += size;
        let completes = self.done == count;
        if completes {
            self.done = 0;
            self.passes += 1;
            self.settled = self.passes >= MAX_PASSES;
        }
        Batch {
            probes,
            movable,
            restarted,
            completes,
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Largest relative change over at least one whole pass of `epoch`.
    pub fn report(&mut self, epoch: u64, change: f32) {
        if epoch == self.epoch && self.passes > MOVABLE_PASSES && change <= SETTLED_CHANGE {
            self.settled = true;
        }
    }

    pub fn settled(&self) -> bool {
        self.signature.is_some() && self.settled
    }

    /// Forces a complete refresh at the next frame.
    pub fn restart(&mut self) {
        self.signature = None;
        self.settled = false;
    }
}

/// Step near the golden section of `count` and coprime with it, so that
/// successive refreshes are far apart and every probe is visited once a pass.
fn spreading_stride(count: u32) -> u32 {
    let gcd = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let start = ((f64::from(count) * 0.618_034) as u32).max(1);
    (start..=start + count)
        .find(|&s| gcd(s, count) == 1)
        .unwrap_or(1)
}
