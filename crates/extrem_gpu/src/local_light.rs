//! Photometric local lights and their view-cluster binning.
//!
//! Local lights complement the directional sun: point, spot and two area
//! emitters (sphere and one-sided rectangle). Power is given in photometric
//! units and converted once to the quantity the shader integrates:
//!
//! | Kind | Stored quantity | From luminous flux Φ (lm) |
//! | --- | --- | --- |
//! | point | intensity I (cd) | I = Φ / 4π |
//! | spot | peak intensity I (cd) | I = Φ / (2π (1 − cos θ_outer)) |
//! | sphere | intensity I (cd) | I = Φ / 4π (luminance Φ / (4π² r²)) |
//! | rectangle | luminance L (cd/m²) | L = Φ / (π w h) |
//!
//! Illuminance at a receiver is in lux; the outgoing radiance in cd/m² is
//! multiplied by the photographic exposure derived from EV100, the same
//! pre-exposure the physical sky applies, so lamps, sun and sky share one
//! scale. Every light is limited to a finite `range` by a smooth window
//! `(1 − (d / range)⁴)²` so that it can be binned.
//!
//! Binning divides the main camera's view volume into a fixed grid of
//! clusters ([`CLUSTER_GRID`]): screen tiles crossed with depth slices that
//! are exponential in view depth. A light is listed in every cluster whose
//! bounding box its bounding volume touches. Shading looks up the cluster of
//! the shaded point; points outside the clustered volume (other cameras,
//! beyond the far slice) and saturated clusters fall back to testing every
//! light, so binning never changes the shaded result. [`bin_reference`] is
//! the CPU reference of the GPU binning pass.
use crate::MeshError;
use std::f32::consts::PI;

/// Maximum number of local lights in one frame.
pub const MAX_LOCAL_LIGHTS: usize = 1024;
/// Screen tiles across, down, and depth slices.
pub const CLUSTER_GRID: [u32; 3] = [16, 9, 24];
/// Number of clusters in the grid.
pub const CLUSTER_COUNT: usize = (CLUSTER_GRID[0] * CLUSTER_GRID[1] * CLUSTER_GRID[2]) as usize;
/// Light indices stored per cluster. A cluster touched by more lights keeps
/// its true count and is shaded by testing every light.
pub const MAX_LIGHTS_PER_CLUSTER: usize = 128;
/// Bytes of one packed light: five `vec4<f32>`.
pub const PACKED_LIGHT_BYTES: usize = 80;
/// Largest accepted luminous flux of one light, in lumens.
pub const MAX_LUMENS: f32 = 1.0e7;
/// Largest accepted light range, in metres.
pub const MAX_RANGE: f32 = 1.0e4;

/// Colour of the emitted light. Either form is normalised to unit luminance,
/// so the colour never changes the photometric power.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightColor {
    /// Linear sRGB primaries, any non-negative scale.
    Linear([f32; 3]),
    /// Correlated colour temperature of a blackbody, 1000 K to 15000 K.
    Kelvin(f32),
}

/// Photometric power of a light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightPower {
    /// Total luminous flux in lumens.
    Lumens(f32),
    /// Luminous intensity in candela along the peak direction (the spot axis
    /// or the rectangle normal).
    Candela(f32),
}

/// Shape and orientation of a local light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocalLightKind {
    /// Isotropic point.
    Point,
    /// Cone around `axis`. Half-angles in radians, `0 ≤ inner < outer ≤ π/2`.
    Spot {
        axis: [f32; 3],
        inner: f32,
        outer: f32,
    },
    /// Uniformly emitting sphere of `radius` metres.
    Sphere { radius: f32 },
    /// One-sided Lambertian rectangle centred on the light position, spanned
    /// by `right` × `width` and `up` × `height`, emitting towards
    /// `right × up`. `up` is made orthogonal to `right`.
    Rect {
        right: [f32; 3],
        up: [f32; 3],
        width: f32,
        height: f32,
    },
}

/// One local light. `range` (metres) bounds its influence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalLight {
    pub kind: LocalLightKind,
    pub position: [f32; 3],
    pub range: f32,
    pub color: LightColor,
    pub power: LightPower,
    /// Casts shadows through the local shadow atlas when set. The value is
    /// a stable identity, unique within the frame, that keeps the light's
    /// atlas tiles from one frame to the next. Spots and rectangles use one
    /// view, points and spheres six cube faces.
    pub shadow: Option<u16>,
}

impl LocalLight {
    /// Point light of `lumens` with a neutral white colour.
    pub fn point(position: [f32; 3], lumens: f32, range: f32) -> Self {
        Self {
            kind: LocalLightKind::Point,
            position,
            range,
            color: LightColor::Linear([1.0; 3]),
            power: LightPower::Lumens(lumens),
            shadow: None,
        }
    }

    /// Rejects non-finite values, degenerate shapes and out-of-contract power.
    pub fn validate(&self) -> Result<(), MeshError> {
        let finite3 = |v: [f32; 3]| v.iter().all(|c| c.is_finite());
        let valid_range = self.range > 0.0 && self.range <= MAX_RANGE;
        if !(finite3(self.position) && valid_range) {
            return Err(MeshError::InvalidLight);
        }
        match self.color {
            LightColor::Linear(c) => {
                if !finite3(c) || c.iter().any(|v| *v < 0.0) || luminance(c) <= 1e-6 {
                    return Err(MeshError::InvalidLight);
                }
            }
            LightColor::Kelvin(k) => {
                if !(1000.0..=15000.0).contains(&k) {
                    return Err(MeshError::InvalidLight);
                }
            }
        }
        let value = match self.power {
            LightPower::Lumens(v) | LightPower::Candela(v) => v,
        };
        if !(value.is_finite() && (0.0..=MAX_LUMENS).contains(&value)) {
            return Err(MeshError::InvalidLight);
        }
        match self.kind {
            LocalLightKind::Point => {}
            LocalLightKind::Spot { axis, inner, outer } => {
                let norm = length(axis);
                let valid_axis = finite3(axis) && norm.is_finite() && norm >= 1e-6;
                let valid_cone = inner >= 0.0 && inner < outer && outer <= PI / 2.0;
                if !(valid_axis && valid_cone) {
                    return Err(MeshError::InvalidLight);
                }
            }
            LocalLightKind::Sphere { radius } => {
                if !(radius > 0.0 && radius < self.range) {
                    return Err(MeshError::InvalidLight);
                }
            }
            LocalLightKind::Rect {
                right,
                up,
                width,
                height,
            } => {
                let r = normalize(right);
                let ortho = sub(up, scale(r, dot(up, r)));
                if !finite3(right)
                    || !finite3(up)
                    || length(right) < 1e-6
                    || length(ortho) < 1e-3 * length(up).max(1e-6)
                    || !(width > 0.0 && height > 0.0)
                    || 0.5 * (width * width + height * height).sqrt() >= self.range
                {
                    return Err(MeshError::InvalidLight);
                }
            }
        }
        let shadow_cone = match self.kind {
            LocalLightKind::Spot { outer, .. } => (0.01..=1.45).contains(&outer),
            _ => true,
        };
        if self.shadow.is_some() && !(self.range >= 0.05 && shadow_cone) {
            return Err(MeshError::InvalidLight);
        }
        Ok(())
    }

    /// Linear sRGB colour with unit luminance.
    pub fn chromaticity(&self) -> [f32; 3] {
        let c = match self.color {
            LightColor::Linear(c) => c,
            LightColor::Kelvin(k) => blackbody_rgb(k),
        };
        let y = luminance(c).max(1e-12);
        c.map(|v| v / y)
    }

    /// Intensity in candela along the peak direction, or luminance in cd/m²
    /// for a rectangle.
    pub fn photometric_scale(&self) -> f32 {
        let candela = match (self.power, self.kind) {
            (LightPower::Candela(i), _) => i,
            (LightPower::Lumens(f), LocalLightKind::Spot { outer, .. }) => {
                f / (2.0 * PI * (1.0 - outer.cos()))
            }
            (LightPower::Lumens(f), LocalLightKind::Rect { .. }) => f / PI,
            (LightPower::Lumens(f), _) => f / (4.0 * PI),
        };
        match self.kind {
            // A Lambertian rectangle has I_n = L · A.
            LocalLightKind::Rect { width, height, .. } => candela / (width * height),
            _ => candela,
        }
    }

    /// How the shadow atlas projects this light.
    pub(crate) fn shadow_kind(&self) -> crate::LocalShadowKind {
        match self.kind {
            LocalLightKind::Spot { axis, outer, .. } => crate::LocalShadowKind::Spot {
                direction: normalize(axis),
                outer,
            },
            // A one-sided rectangle lights a hemisphere around its normal.
            LocalLightKind::Rect { right, up, .. } => {
                let r = normalize(right);
                let u = normalize(sub(up, scale(r, dot(up, r))));
                crate::LocalShadowKind::Spot {
                    direction: cross(r, u),
                    outer: 1.45,
                }
            }
            LocalLightKind::Point | LocalLightKind::Sphere { .. } => crate::LocalShadowKind::Point,
        }
    }

    /// Five `vec4<f32>` in the layout read by the binning and shading shaders.
    pub fn packed(&self) -> [f32; 20] {
        self.packed_with_shadow(None)
    }

    /// Packed light whose first shadow view in the atlas is `first_view`.
    pub(crate) fn packed_with_shadow(&self, first_view: Option<u32>) -> [f32; 20] {
        let c = self.chromaticity().map(|v| v * self.photometric_scale());
        let p = self.position;
        let shadow = first_view.map_or(-1.0, |v| v as f32);
        let (kind, axis, a, right, b, up) = match self.kind {
            LocalLightKind::Point => (0.0, [0.0; 3], 0.0, [0.0; 3], 0.0, [0.0; 3]),
            LocalLightKind::Spot { axis, inner, outer } => (
                1.0,
                normalize(axis),
                outer.cos(),
                [0.0; 3],
                inner.cos(),
                [0.0; 3],
            ),
            LocalLightKind::Sphere { radius } => (2.0, [0.0; 3], radius, [0.0; 3], 0.0, [0.0; 3]),
            LocalLightKind::Rect {
                right,
                up,
                width,
                height,
            } => {
                let r = normalize(right);
                let u = normalize(sub(up, scale(r, dot(up, r))));
                (3.0, cross(r, u), 0.5 * width, r, 0.5 * height, u)
            }
        };
        [
            p[0], p[1], p[2], self.range, c[0], c[1], c[2], kind, axis[0], axis[1], axis[2], a,
            right[0], right[1], right[2], b, up[0], up[1], up[2], shadow,
        ]
    }
}

/// Local lights of a frame with their photographic exposure.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalLights {
    pub lights: Vec<LocalLight>,
    /// Exposure value at ISO 100 used when the physical sky is off. With the
    /// physical sky on, the sky's exposure is used so all lights share it.
    pub ev100: f32,
    /// View-depth range of the clustered volume, metres from the eye, for
    /// perspective cameras. Points outside it are shaded without clusters.
    pub depth: [f32; 2],
}

impl Default for LocalLights {
    fn default() -> Self {
        Self {
            lights: Vec::new(),
            ev100: 7.0,
            depth: [0.1, 200.0],
        }
    }
}

impl LocalLights {
    pub fn validate(&self) -> Result<(), MeshError> {
        if self.lights.len() > MAX_LOCAL_LIGHTS {
            return Err(MeshError::Capacity);
        }
        let [near, far] = self.depth;
        let valid_depth = near > 0.0 && near.is_finite() && far > near * 1.01 && far.is_finite();
        if !(crate::sky::EV100_RANGE.contains(&self.ev100) && valid_depth) {
            return Err(MeshError::InvalidLight);
        }
        let mut ids = std::collections::HashSet::new();
        if !self
            .lights
            .iter()
            .filter_map(|l| l.shadow)
            .all(|id| ids.insert(id))
        {
            return Err(MeshError::InvalidLight);
        }
        self.lights.iter().try_for_each(LocalLight::validate)
    }
}

/// Unit-luminance linear sRGB colour of a blackbody at `kelvin`, from a
/// rational approximation of the Planckian locus in the CIE 1960 UCS.
pub fn blackbody_rgb(kelvin: f32) -> [f32; 3] {
    let t = f64::from(kelvin.clamp(1000.0, 15000.0));
    let u = (0.860_117_757 + 1.541_182_54e-4 * t + 1.286_412_12e-7 * t * t)
        / (1.0 + 8.424_202_35e-4 * t + 7.081_451_63e-7 * t * t);
    let v = (0.317_398_726 + 4.228_062_45e-5 * t + 4.204_816_91e-8 * t * t)
        / (1.0 - 2.897_418_16e-5 * t + 1.614_560_53e-7 * t * t);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / d, 2.0 * v / d);
    let (cx, cz) = (x / y, (1.0 - x - y) / y);
    let rgb = [
        3.240_454_2 * cx - 1.537_138_5 - 0.498_531_4 * cz,
        -0.969_266 * cx + 1.876_010_8 + 0.041_556 * cz,
        0.055_643_4 * cx - 0.204_025_9 + 1.057_225_2 * cz,
    ]
    .map(|c| c.max(0.0) as f32);
    let y = luminance(rgb).max(1e-12);
    rgb.map(|c| c / y)
}

/// Photographic exposure of the frame's local lights.
pub(crate) fn exposure(lights: &LocalLights, sky_exposure: Option<f32>) -> f32 {
    sky_exposure.unwrap_or_else(|| crate::sky::exposure_from_ev100(lights.ev100))
}

// ---------------------------------------------------------------------------
// Cluster geometry, shared by the CPU reference and the GPU upload.

/// Affine depth metric `m(p) = a·p + b` and slicing of one camera.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClusterFrame {
    pub view_projection: [f32; 16],
    /// `a.xyz`, `b`.
    pub metric: [f32; 4],
    /// Near and far metric values; ortho flag (linear slices in [0, 1]).
    pub near: f32,
    pub far: f32,
    pub ortho: bool,
    /// Ray origin and direction through every tile corner, row-major
    /// `(nx + 1) × (ny + 1)`, top row first. `None` disables clusters.
    pub rays: Option<Vec<([f32; 3], [f32; 3])>>,
}

pub(crate) const CORNERS: usize = ((CLUSTER_GRID[0] + 1) * (CLUSTER_GRID[1] + 1)) as usize;

impl ClusterFrame {
    pub fn new(vp: [f32; 16], depth: [f32; 2]) -> Self {
        let row = |r: usize| [vp[r], vp[4 + r], vp[8 + r], vp[12 + r]];
        let w = row(3);
        let ortho = length([w[0], w[1], w[2]]) < 1e-9;
        let (metric, near, far) = if ortho {
            (row(2), 0.0, 1.0)
        } else {
            (w, depth[0], depth[1])
        };
        let rays = invert(vp).and_then(|inv| {
            let mut rays = Vec::with_capacity(CORNERS);
            for j in 0..=CLUSTER_GRID[1] {
                for i in 0..=CLUSTER_GRID[0] {
                    let x = -1.0 + 2.0 * i as f32 / CLUSTER_GRID[0] as f32;
                    let y = 1.0 - 2.0 * j as f32 / CLUSTER_GRID[1] as f32;
                    let a = unproject(&inv, [x, y, 0.25])?;
                    let b = unproject(&inv, [x, y, 0.75])?;
                    let d = sub(b, a);
                    let slope = dot([metric[0], metric[1], metric[2]], d);
                    if slope.abs() < 1e-12 || !slope.is_finite() {
                        return None;
                    }
                    rays.push((a, d));
                }
            }
            Some(rays)
        });
        Self {
            view_projection: vp,
            metric,
            near,
            far,
            ortho,
            rays,
        }
    }

    fn slice_bound(&self, k: u32) -> f32 {
        let t = k as f32 / CLUSTER_GRID[2] as f32;
        if self.ortho {
            self.near + (self.far - self.near) * t
        } else {
            self.near * (self.far / self.near).powf(t)
        }
    }

    /// Axis-aligned world bounds of cluster `(i, j, k)`, slightly inflated.
    pub fn bounds(&self, i: u32, j: u32, k: u32) -> Option<([f32; 3], [f32; 3])> {
        let rays = self.rays.as_ref()?;
        let a = [self.metric[0], self.metric[1], self.metric[2]];
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for m in [self.slice_bound(k), self.slice_bound(k + 1)] {
            for (di, dj) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (o, d) = rays[((j + dj) * (CLUSTER_GRID[0] + 1) + i + di) as usize];
                let t = (m - dot(a, o) - self.metric[3]) / dot(a, d);
                let p = add(o, scale(d, t));
                for c in 0..3 {
                    lo[c] = lo[c].min(p[c]);
                    hi[c] = hi[c].max(p[c]);
                }
            }
        }
        let pad = 1e-4 * (0..3).map(|c| hi[c] - lo[c]).fold(0.0, f32::max) + 1e-5;
        Some((lo.map(|v| v - pad), hi.map(|v| v + pad)))
    }
}

/// Whether a packed light may reach any point of the box.
pub(crate) fn touches(light: &[f32; 20], lo: [f32; 3], hi: [f32; 3]) -> bool {
    let p = [light[0], light[1], light[2]];
    let range = light[3];
    let mut d2 = 0.0;
    for c in 0..3 {
        let e = (lo[c] - p[c]).max(0.0) + (p[c] - hi[c]).max(0.0);
        d2 += e * e;
    }
    if d2 > range * range {
        return false;
    }
    if light[7] == 1.0 {
        // Cone against the box's bounding sphere.
        let centre = scale(add(lo, hi), 0.5);
        let radius = 0.5 * length(sub(hi, lo));
        let axis = [light[8], light[9], light[10]];
        let cos_outer = light[11];
        let sin_outer = (1.0 - cos_outer * cos_outer).max(0.0).sqrt();
        let v = sub(centre, p);
        let along = dot(v, axis);
        let across = (dot(v, v) - along * along).max(0.0).sqrt();
        let closest = cos_outer * across - along * sin_outer;
        if closest > radius || along < -radius {
            return false;
        }
    }
    true
}

/// CPU reference of the GPU binning pass: per-cluster true counts and the
/// first [`MAX_LIGHTS_PER_CLUSTER`] light indices in ascending order.
pub fn bin_reference(
    view_projection: [f32; 16],
    lights: &LocalLights,
) -> Option<(Vec<u32>, Vec<Vec<u32>>)> {
    let frame = ClusterFrame::new(view_projection, lights.depth);
    frame.rays.as_ref()?;
    let packed: Vec<[f32; 20]> = lights.lights.iter().map(LocalLight::packed).collect();
    let mut counts = vec![0u32; CLUSTER_COUNT];
    let mut lists = vec![Vec::new(); CLUSTER_COUNT];
    for k in 0..CLUSTER_GRID[2] {
        for j in 0..CLUSTER_GRID[1] {
            for i in 0..CLUSTER_GRID[0] {
                let index = cluster_index(i, j, k);
                let (lo, hi) = frame.bounds(i, j, k)?;
                for (n, light) in packed.iter().enumerate() {
                    if touches(light, lo, hi) {
                        counts[index] += 1;
                        if lists[index].len() < MAX_LIGHTS_PER_CLUSTER {
                            lists[index].push(n as u32);
                        }
                    }
                }
            }
        }
    }
    Some((counts, lists))
}

pub(crate) fn cluster_index(i: u32, j: u32, k: u32) -> usize {
    ((k * CLUSTER_GRID[1] + j) * CLUSTER_GRID[0] + i) as usize
}

// ---------------------------------------------------------------------------
// CPU photometric reference.

fn window(distance: f32, range: f32) -> f32 {
    let r = distance / range;
    let w = (1.0 - r * r * r * r).clamp(0.0, 1.0);
    w * w
}

/// Illuminance in lux, per linear sRGB channel, received at `point` by a
/// surface of unit `normal`. The shader evaluates the same expressions.
pub fn illuminance(light: &LocalLight, point: [f32; 3], normal: [f32; 3]) -> [f32; 3] {
    let packed = light.packed();
    let c = [packed[4], packed[5], packed[6]];
    let to = sub(light.position, point);
    let d = length(to);
    let n = normalize(normal);
    let w = window(d, light.range);
    let e = match light.kind {
        LocalLightKind::Rect { .. } => {
            let axis = [packed[8], packed[9], packed[10]];
            let right = scale([packed[12], packed[13], packed[14]], packed[11]);
            let up = scale([packed[16], packed[17], packed[18]], packed[15]);
            if dot(axis, scale(to, -1.0)) <= 0.0 {
                0.0
            } else {
                rect_form_factor(light.position, right, up, point, n) * w
            }
        }
        _ => {
            let radius = match light.kind {
                LocalLightKind::Sphere { radius } => radius,
                _ => 0.0,
            };
            let dist = d.max(radius).max(1e-4);
            let l = scale(to, 1.0 / d.max(1e-9));
            let mut angular = 1.0;
            if let LocalLightKind::Spot { .. } = light.kind {
                let axis = [packed[8], packed[9], packed[10]];
                let t = ((dot(scale(l, -1.0), axis) - packed[11]) / (packed[15] - packed[11]))
                    .clamp(0.0, 1.0);
                angular = t * t;
            }
            dot(n, l).max(0.0) * angular * w / (dist * dist)
        }
    };
    c.map(|v| v * e)
}

/// Vector form factor of a rectangle (projected solid angle over π times π),
/// clamped at the receiver's horizon: E = L · result.
fn rect_form_factor(
    centre: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    point: [f32; 3],
    n: [f32; 3],
) -> f32 {
    let corners = [
        add(centre, add(scale(right, -1.0), scale(up, -1.0))),
        add(centre, sub(right, up)),
        add(centre, add(right, up)),
        add(centre, sub(up, right)),
    ]
    .map(|q| normalize(sub(q, point)));
    let mut f = [0.0; 3];
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let theta = dot(a, b).clamp(-1.0, 1.0).acos();
        f = add(f, scale(normalize(cross(a, b)), theta));
    }
    let f = scale(f, 0.5);
    let toward = dot(f, sub(centre, point)).signum();
    (dot(f, n) * toward).max(0.0)
}

// ---------------------------------------------------------------------------
// Small vector helpers.

pub(crate) fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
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
fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
fn normalize(a: [f32; 3]) -> [f32; 3] {
    scale(a, 1.0 / length(a).max(1e-20))
}

fn unproject(inv: &[f64; 16], ndc: [f32; 3]) -> Option<[f32; 3]> {
    let v = [f64::from(ndc[0]), f64::from(ndc[1]), f64::from(ndc[2]), 1.0];
    let mut out = [0.0f64; 4];
    for (r, o) in out.iter_mut().enumerate() {
        *o = (0..4).map(|c| inv[c * 4 + r] * v[c]).sum();
    }
    if out[3].abs() < 1e-12 {
        return None;
    }
    let p = [out[0] / out[3], out[1] / out[3], out[2] / out[3]].map(|x| x as f32);
    p.iter().all(|x| x.is_finite()).then_some(p)
}

/// Inverse of a column-major 4×4 matrix in double precision.
fn invert(m: [f32; 16]) -> Option<[f64; 16]> {
    let a: [f64; 16] = m.map(f64::from);
    let at = |r: usize, c: usize| a[c * 4 + r];
    let mut aug = [[0.0f64; 8]; 4];
    for (r, row) in aug.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().take(4).enumerate() {
            *cell = at(r, c);
        }
        row[4 + r] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| aug[x][col].abs().total_cmp(&aug[y][col].abs()))?;
        if aug[pivot][col].abs() < 1e-14 {
            return None;
        }
        aug.swap(col, pivot);
        let p = aug[col][col];
        for v in aug[col].iter_mut() {
            *v /= p;
        }
        for r in 0..4 {
            if r != col {
                let f = aug[r][col];
                let pivot_row = aug[col];
                for (v, pv) in aug[r].iter_mut().zip(pivot_row) {
                    *v -= f * pv;
                }
            }
        }
    }
    let mut out = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = aug[r][4 + c];
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "local_light_tests.rs"]
mod tests;
