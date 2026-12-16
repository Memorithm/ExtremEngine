//! Body measurements estimated from a front-view silhouette.
//!
//! A single front view constrains widths and heights only. Landmarks are found
//! from the row profile of the mask (narrowest neck row, leg split, extreme arm
//! points) and every measure is clamped to a plausible human range expressed as
//! a fraction of body height, so a noisy silhouette still yields a usable body.
//! Depths are derived from widths with fixed body ratios.

use crate::CharacterError;
use crate::segment::Mask;
use extrem_math::Vec3;

/// Pixel-to-world mapping. World units are metres, +Y up, feet at `y = 0`,
/// the character faces +Z and its left side is +X (the image's right side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageFrame {
    pub image_width: u32,
    pub image_height: u32,
    /// Column of the body's vertical axis, in pixels.
    pub center_x: f32,
    /// Row of the sole of the feet, in pixels.
    pub ground_row: f32,
    /// Metres per pixel.
    pub scale: f32,
}

impl ImageFrame {
    pub fn world_x(&self, column: f32) -> f32 {
        (column - self.center_x) * self.scale
    }

    pub fn world_y(&self, row: f32) -> f32 {
        (self.ground_row - row) * self.scale
    }

    /// Normalised texture coordinate of a world point projected on the image.
    pub fn uv(&self, point: Vec3) -> [f32; 2] {
        let column = point.x / self.scale + self.center_x;
        let row = self.ground_row - point.y / self.scale;
        [
            (column / self.image_width as f32).clamp(0.0, 1.0),
            (row / self.image_height as f32).clamp(0.0, 1.0),
        ]
    }
}

/// Measurements of a standing character, in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyMeasurements {
    pub frame: ImageFrame,
    pub height: f32,
    pub head_top_y: f32,
    pub neck_y: f32,
    pub shoulder_y: f32,
    pub chest_y: f32,
    pub waist_y: f32,
    pub hip_y: f32,
    pub crotch_y: f32,
    pub knee_y: f32,
    pub ankle_y: f32,
    pub head_half_width: f32,
    pub neck_half_width: f32,
    pub shoulder_half_width: f32,
    pub chest_half_width: f32,
    pub waist_half_width: f32,
    pub hip_half_width: f32,
    pub arm_radius: f32,
    pub thigh_radius: f32,
    pub calf_radius: f32,
    /// Joint targets of the character's left limbs, in the image plane.
    pub left: LimbPoints,
    /// Joint targets of the character's right limbs, in the image plane.
    pub right: LimbPoints,
    /// Front and back of the body by height, from a side view when given.
    pub depth: Option<crate::views::DepthProfile>,
}

/// Arm and leg joint targets of one side, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimbPoints {
    pub shoulder: Vec3,
    pub elbow: Vec3,
    pub wrist: Vec3,
    pub hand_tip: Vec3,
    pub hip: Vec3,
    pub knee: Vec3,
    pub ankle: Vec3,
}

/// Optional 2D joint positions in image pixels (column, row), for example
/// clicked by an artist or produced by a pose estimator. Each point given
/// replaces the one estimated from the silhouette.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LimbKeypoints {
    pub shoulder: Option<[f32; 2]>,
    pub elbow: Option<[f32; 2]>,
    pub wrist: Option<[f32; 2]>,
    pub hip: Option<[f32; 2]>,
    pub knee: Option<[f32; 2]>,
    pub ankle: Option<[f32; 2]>,
}

/// Keypoints of the character's own left and right sides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keypoints {
    pub left: LimbKeypoints,
    pub right: LimbKeypoints,
}

impl BodyMeasurements {
    /// Limb targets for `side` (+1 left, -1 right).
    pub fn limb(&self, side: f32) -> &LimbPoints {
        if side > 0.0 { &self.left } else { &self.right }
    }

    pub fn shoulder(&self, side: f32) -> Vec3 {
        self.limb(side).shoulder
    }

    pub fn hand_tip(&self, side: f32) -> Vec3 {
        self.limb(side).hand_tip
    }

    /// Replace estimated joints by the keypoints given. Rejects points that
    /// are not finite or lie outside the image.
    pub fn apply_keypoints(&mut self, keypoints: &Keypoints) -> Result<(), CharacterError> {
        let frame = self.frame;
        let to_world = |p: Option<[f32; 2]>| -> Result<Option<Vec3>, CharacterError> {
            let Some([column, row]) = p else {
                return Ok(None);
            };
            if !column.is_finite()
                || !row.is_finite()
                || column < 0.0
                || row < 0.0
                || column > frame.image_width as f32
                || row > frame.image_height as f32
            {
                return Err(CharacterError::InvalidOption("keypoint outside the image"));
            }
            Ok(Some(Vec3::new(
                frame.world_x(column),
                frame.world_y(row),
                0.0,
            )))
        };
        for (limb, kp) in [
            (&mut self.left, &keypoints.left),
            (&mut self.right, &keypoints.right),
        ] {
            let old_wrist = limb.wrist;
            let old_hand = limb.hand_tip - limb.wrist;
            if let Some(p) = to_world(kp.shoulder)? {
                limb.shoulder = p;
            }
            if let Some(p) = to_world(kp.elbow)? {
                limb.elbow = p;
            }
            if let Some(p) = to_world(kp.wrist)? {
                limb.wrist = p;
            }
            if limb.wrist != old_wrist || kp.elbow.is_some() {
                let forearm = limb.wrist - limb.elbow;
                let dir = if forearm.length() > 1e-6 {
                    forearm.normalized()
                } else {
                    old_hand.normalized()
                };
                limb.hand_tip = limb.wrist + dir * old_hand.length();
            }
            let old_hip = limb.hip;
            let old_ankle = limb.ankle;
            if let Some(p) = to_world(kp.hip)? {
                limb.hip = p;
            }
            if let Some(p) = to_world(kp.ankle)? {
                limb.ankle = p;
            }
            match to_world(kp.knee)? {
                Some(p) => limb.knee = p,
                None if limb.hip != old_hip || limb.ankle != old_ankle => {
                    limb.knee = straight_knee(limb.hip, limb.ankle, self.knee_y);
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// Knee on the straight hip-to-ankle line, at the measured knee height when
/// it lies between them.
fn straight_knee(hip: Vec3, ankle: Vec3, knee_y: f32) -> Vec3 {
    let span = hip.y - ankle.y;
    let t = if span.abs() > 1e-6 {
        ((hip.y - knee_y) / span).clamp(0.2, 0.8)
    } else {
        0.5
    };
    hip.lerp(ankle, t)
}

/// Point at `fraction` of the arc length of `path`.
fn along_path(path: &[Vec3], fraction: f32) -> Vec3 {
    let total: f32 = path.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let mut remaining = total * fraction;
    for w in path.windows(2) {
        let len = (w[1] - w[0]).length();
        if remaining <= len && len > 0.0 {
            return w[0].lerp(w[1], remaining / len);
        }
        remaining -= len;
    }
    path[path.len() - 1]
}

const SHOULDER_INSET: f32 = 0.024;
const SHOULDER_DROP: f32 = 0.018;

type Run = (i64, i64);

struct Rows {
    runs: Vec<Vec<Run>>,
    top: i64,
    bottom: i64,
}

impl Rows {
    fn new(mask: &Mask) -> Option<Self> {
        let mut runs = Vec::with_capacity(mask.height() as usize);
        let (mut top, mut bottom) = (None, 0);
        for y in 0..i64::from(mask.height()) {
            let mut row: Vec<Run> = Vec::new();
            let mut x = 0;
            while x < i64::from(mask.width()) {
                if mask.get(x, y) {
                    let start = x;
                    while mask.get(x + 1, y) || (mask.get(x + 2, y) && !mask.get(x + 1, y)) {
                        x += 1;
                    }
                    row.push((start, x));
                }
                x += 1;
            }
            if !row.is_empty() {
                top.get_or_insert(y);
                bottom = y;
            }
            runs.push(row);
        }
        Some(Self {
            runs,
            top: top?,
            bottom,
        })
    }

    fn row(&self, y: f32) -> &[Run] {
        let y = (y.round() as i64).clamp(self.top, self.bottom);
        &self.runs[y as usize]
    }

    /// Width of the run containing (or nearest to) column `cx`.
    fn center_width(&self, y: f32, cx: f32) -> f32 {
        self.row(y)
            .iter()
            .min_by(|a, b| {
                run_distance(**a, cx)
                    .partial_cmp(&run_distance(**b, cx))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map_or(0.0, |(s, e)| (e - s + 1) as f32)
    }

    /// The legs are apart: the axis column is empty with body on both sides.
    fn split(&self, y: f32, cx: f32) -> bool {
        let row = self.row(y);
        !row.iter().any(|&(s, e)| s as f32 <= cx && cx <= e as f32)
            && row.iter().any(|&(_, e)| (e as f32) < cx)
            && row.iter().any(|&(s, _)| s as f32 > cx)
    }
}

fn run_distance((s, e): Run, cx: f32) -> f32 {
    if cx < s as f32 {
        s as f32 - cx
    } else if cx > e as f32 {
        cx - e as f32
    } else {
        0.0
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Estimate body measurements from a silhouette, scaled to `height` metres.
pub fn measure_silhouette(mask: &Mask, height: f32) -> Result<BodyMeasurements, CharacterError> {
    if !height.is_finite() || height <= 0.0 {
        return Err(CharacterError::InvalidOption("height must be positive"));
    }
    let rows = Rows::new(mask).ok_or(CharacterError::NoForeground)?;
    let (top, bottom) = (rows.top as f32, rows.bottom as f32);
    let h = bottom - top + 1.0;
    if h < 32.0 {
        return Err(CharacterError::SilhouetteTooSmall);
    }
    let at = |fraction: f32| top + fraction * h;

    // Body axis: horizontal centre of the head region.
    let (mut sum, mut count) = (0.0, 0.0);
    for y in rows.top..=(at(0.08) as i64) {
        for &(s, e) in &rows.runs[y as usize] {
            let n = (e - s + 1) as f32;
            sum += (s + e) as f32 * 0.5 * n;
            count += n;
        }
    }
    let cx = sum / count.max(1.0);

    // Leg split, scanning upward from just above the feet.
    let mut crotch = at(0.48);
    let mut y = at(0.90);
    if rows.split(y, cx) {
        while y > at(0.40) && rows.split(y - 1.0, cx) {
            y -= 1.0;
        }
        crotch = y.clamp(at(0.42), at(0.58));
    }

    // Neck: narrowest axis row between chin and shoulders.
    let mut neck = at(0.14);
    let mut neck_width = f32::MAX;
    let mut y = at(0.09);
    while y <= at(0.22) {
        let width = rows.center_width(y, cx);
        if width > 0.0 && width < neck_width {
            neck_width = width;
            neck = y;
        }
        y += 1.0;
    }

    let span = crotch - neck;
    let shoulder = neck + 0.105 * span;
    let chest = neck + 0.37 * span;
    let waist = neck + 0.63 * span;
    let hip = neck + 0.895 * span;
    let knee = crotch + 0.417 * (bottom - crotch);
    let ankle = crotch + 0.917 * (bottom - crotch);

    let half = |y: f32| rows.center_width(y, cx) * 0.5 / h;
    let mut head = 0.0f32;
    let mut y = top;
    while y < neck {
        head = head.max(half(y));
        y += 1.0;
    }
    let head_half = head.clamp(0.04, 0.075);
    let neck_half = (neck_width * 0.5 / h).clamp(0.025, 0.05);
    let chest_half = half(chest).clamp(0.07, 0.13);
    let waist_half = half(waist).clamp(0.055, chest_half.max(0.06));
    let hip_half = half(hip).clamp(0.07, 0.13);
    let raw_shoulder = half(shoulder + 0.02 * h);
    let shoulder_half = if raw_shoulder > 0.17 {
        chest_half * 1.15
    } else {
        raw_shoulder
    }
    .clamp(chest_half, 0.15);

    // Torso half-width at an image row, used to exclude the trunk when
    // searching for the arms.
    let torso_half_px = |y: f32| -> f32 {
        let f = if y <= shoulder {
            shoulder_half
        } else if y <= hip {
            lerp(shoulder_half, hip_half, (y - shoulder) / (hip - shoulder))
        } else {
            hip_half
        };
        f * h
    };

    let scale = height / h;
    let frame = ImageFrame {
        image_width: mask.width(),
        image_height: mask.height(),
        center_x: cx,
        ground_row: bottom + 0.5,
        scale,
    };
    let world = |column: f32, row: f32| Vec3::new(frame.world_x(column), frame.world_y(row), 0.0);

    let shoulder_y = frame.world_y(shoulder);
    let arm_radius_default = 0.03 * height;
    let mut arms = [(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO); 2];
    let mut arm_radius = 0.0f32;
    for (slot, side) in [(0usize, 1.0f32), (1, -1.0)] {
        let shoulder_joint = Vec3::new(
            side * (shoulder_half - SHOULDER_INSET) * height,
            shoulder_y - SHOULDER_DROP * height,
            0.0,
        );
        let mut best: Option<(f32, f32, f32)> = None;
        let mut arm_pixels: Vec<Vec3> = Vec::new();
        for y in rows.top..=((crotch + 0.1 * h) as i64) {
            let yf = y as f32;
            for &(s, e) in &rows.runs[y as usize] {
                for x in s..=e {
                    let dx = (x as f32 + 0.5 - cx) * side;
                    let outside = if yf < shoulder {
                        dx > shoulder_half * h * 1.05
                    } else if yf <= hip {
                        dx > torso_half_px(yf) * 1.05
                    } else {
                        dx > hip_half * h * 1.25
                    };
                    if !outside {
                        continue;
                    }
                    let point = world(x as f32 + 0.5, yf);
                    arm_pixels.push(point);
                    let d = (point - shoulder_joint).length();
                    if best.is_none_or(|(b, _, _)| d > b) {
                        best = Some((d, x as f32 + 0.5, yf));
                    }
                }
            }
        }
        let fallback = shoulder_joint
            + Vec3::new(side * 0.08 * height, -0.43 * height, 0.0).normalized() * 0.44 * height;
        let tip = match best {
            Some((d, x, y)) if d > 0.25 * height => {
                let raw = world(x, y);
                let dir = (raw - shoulder_joint).normalized();
                shoulder_joint + dir * d.clamp(0.32 * height, 0.5 * height)
            }
            _ => fallback,
        };

        // Centre line of the visible arm: mean offset from the straight
        // shoulder-to-fingertip line in bins along it. A bent arm bends the
        // line; the elbow and wrist sit at fixed fractions of its length.
        let reach = tip - shoulder_joint;
        let length = reach.length().max(1e-6);
        let dir = reach / length;
        let perp = Vec3::new(-dir.y, dir.x, 0.0);
        const BINS: usize = 12;
        let mut sums = [(0.0f32, 0usize); BINS];
        for p in &arm_pixels {
            let rel = *p - shoulder_joint;
            let t = rel.dot(dir) / length;
            if (0.0..1.0).contains(&t) {
                let bin = ((t * BINS as f32) as usize).min(BINS - 1);
                sums[bin].0 += rel.dot(perp);
                sums[bin].1 += 1;
            }
        }
        let mut path = vec![shoulder_joint];
        let min_pixels = ((0.01 * h) * (0.01 * h)).max(3.0) as usize;
        for (bin, (sum, n)) in sums.iter().enumerate().take(BINS - 1) {
            if *n >= min_pixels {
                let t = (bin as f32 + 0.5) / BINS as f32;
                let offset = (sum / *n as f32).clamp(-0.12 * height, 0.12 * height);
                path.push(shoulder_joint + dir * (t * length) + perp * offset);
            }
        }
        path.push(tip);
        let elbow = along_path(&path, 0.42);
        let wrist = along_path(&path, 0.77);
        arms[slot] = (shoulder_joint, elbow, wrist, tip);

        // Arm thickness across the upper arm, perpendicular to it.
        let dir = (elbow - shoulder_joint).normalized();
        let perp = Vec3::new(-dir.y, dir.x, 0.0);
        let mid = shoulder_joint.lerp(elbow, 0.5);
        let mut width = 0.0;
        for sign in [1.0f32, -1.0] {
            let mut step = 0.0;
            loop {
                let p = mid + perp * (sign * step);
                let column = p.x / scale + cx;
                let row = frame.ground_row - p.y / scale;
                if !mask.get(column.floor() as i64, row.floor() as i64) || step > 0.1 * height {
                    break;
                }
                step += scale;
            }
            width += step;
        }
        let radius = if width > 0.0 {
            (width * 0.5).clamp(0.018 * height, 0.045 * height)
        } else {
            arm_radius_default
        };
        arm_radius = arm_radius.max(radius);
    }

    // Legs: feet positions and thickness from each side of the axis.
    let side_runs = |y: f32, side: f32| -> Vec<Run> {
        rows.row(y)
            .iter()
            .copied()
            .filter(|&(s, e)| ((s + e) as f32 * 0.5 - cx) * side > 0.0)
            .collect()
    };
    let mut feet = [0.0f32; 2];
    for (slot, side) in [(0usize, 1.0f32), (1, -1.0)] {
        let (mut sum, mut n) = (0.0, 0.0);
        let mut y = bottom - 0.03 * h;
        while y <= bottom {
            for (s, e) in side_runs(y, side) {
                let w = (e - s + 1) as f32;
                sum += (s + e) as f32 * 0.5 * w;
                n += w;
            }
            y += 1.0;
        }
        let x = if n > 0.0 {
            sum / n
        } else {
            cx + side * 0.06 * h
        };
        feet[slot] = (frame.world_x(x + 0.5).abs() / height).clamp(0.035, 0.2) * side * height;
    }
    let leg_width = |y: f32| {
        [1.0f32, -1.0]
            .iter()
            .filter_map(|&side| {
                side_runs(y, side)
                    .iter()
                    .min_by(|a, b| {
                        run_distance(**a, cx)
                            .partial_cmp(&run_distance(**b, cx))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(s, e)| (e - s + 1) as f32 / h)
            })
            .fold(0.0f32, f32::max)
    };
    let thigh = if rows.split(crotch + 0.05 * h, cx) {
        leg_width(crotch + 0.05 * h) * 0.5
    } else {
        hip_half * 0.5
    };
    let calf = if rows.split(knee + 0.1 * h, cx) {
        leg_width(knee + 0.1 * h) * 0.5
    } else {
        0.04
    };

    let hip_y_world = frame.world_y(hip);
    let knee_y_world = frame.world_y(knee);
    let ankle_y_world = frame.world_y(ankle);
    let limb_points = |slot: usize, side: f32| {
        let (shoulder, elbow, wrist, hand_tip) = arms[slot];
        let hip = Vec3::new(side * hip_half * height * 0.55, hip_y_world, 0.0);
        let ankle = Vec3::new(feet[slot], ankle_y_world, 0.0);
        LimbPoints {
            shoulder,
            elbow,
            wrist,
            hand_tip,
            hip,
            knee: straight_knee(hip, ankle, knee_y_world),
            ankle,
        }
    };
    Ok(BodyMeasurements {
        frame,
        height,
        head_top_y: frame.world_y(top - 0.5),
        neck_y: frame.world_y(neck),
        shoulder_y,
        chest_y: frame.world_y(chest),
        waist_y: frame.world_y(waist),
        hip_y: frame.world_y(hip),
        crotch_y: frame.world_y(crotch),
        knee_y: frame.world_y(knee),
        ankle_y: frame.world_y(ankle),
        head_half_width: head_half * height,
        neck_half_width: neck_half * height,
        shoulder_half_width: shoulder_half * height,
        chest_half_width: chest_half * height,
        waist_half_width: waist_half * height,
        hip_half_width: hip_half * height,
        arm_radius,
        thigh_radius: thigh.clamp(0.035, 0.08) * height,
        calf_radius: calf.clamp(0.025, 0.06) * height,
        left: limb_points(0, 1.0),
        right: limb_points(1, -1.0),
        depth: None,
    })
}
