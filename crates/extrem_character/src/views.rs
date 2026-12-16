//! Extra views of the character: a side view for true body depth and a back
//! view for the colours of the back.
//!
//! The side view is measured row by row: at each height the widest run of the
//! silhouette gives the front and back of the body. Depth is relative to the
//! middle of the hips, which is where the front-view rig puts `z = 0`. The
//! back view is measured like the front view; its picture is placed next to
//! the front picture in one texture, and every triangle takes its colours
//! from the picture it faces. Vertices on the seam are duplicated so that no
//! triangle straddles both halves.

use crate::mesh::SkinnedMesh;
use crate::segment::Mask;
use crate::silhouette::ImageFrame;
use crate::{CharacterError, RgbaImage};
use extrem_math::Vec3;
use std::collections::HashMap;

/// Body depth by height, from a side view.
#[derive(Clone, Debug, PartialEq)]
pub struct DepthProfile {
    /// `(y, z_front, z_back)` sorted by increasing `y`, in metres.
    samples: Vec<(f32, f32, f32)>,
}

impl DepthProfile {
    /// Front and back of the body at height `y`, when the view covers it.
    pub fn at(&self, y: f32) -> Option<(f32, f32)> {
        let s = &self.samples;
        if s.is_empty() || y < s[0].0 || y > s[s.len() - 1].0 {
            return None;
        }
        let i = s.partition_point(|p| p.0 < y);
        if i == 0 {
            return Some((s[0].1, s[0].2));
        }
        let (a, b) = (s[i - 1], s[i]);
        let t = if b.0 > a.0 {
            (y - a.0) / (b.0 - a.0)
        } else {
            0.0
        };
        Some((a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t))
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Measure a side-view silhouette scaled to `height` metres. `faces_right`
/// tells whether the character looks towards the right of the picture.
pub fn measure_side(
    mask: &Mask,
    height: f32,
    faces_right: bool,
) -> Result<DepthProfile, CharacterError> {
    let (w, h) = (i64::from(mask.width()), i64::from(mask.height()));
    let mut widest: Vec<Option<(i64, i64)>> = Vec::with_capacity(h as usize);
    for y in 0..h {
        let mut best: Option<(i64, i64)> = None;
        let mut x = 0;
        while x < w {
            if mask.get(x, y) {
                let start = x;
                while mask.get(x + 1, y) {
                    x += 1;
                }
                if best.is_none_or(|(s, e)| x - start > e - s) {
                    best = Some((start, x));
                }
            }
            x += 1;
        }
        widest.push(best);
    }
    let top = widest
        .iter()
        .position(Option::is_some)
        .ok_or(CharacterError::NoForeground)? as i64;
    let bottom = widest
        .iter()
        .rposition(Option::is_some)
        .ok_or(CharacterError::NoForeground)? as i64;
    let rows = (bottom - top + 1) as f32;
    if rows < 32.0 {
        return Err(CharacterError::SilhouetteTooSmall);
    }
    let scale = height / rows;
    // Axis: mean run centre over the hip rows.
    let (mut sum, mut n) = (0.0, 0.0);
    for y in (top + (0.45 * rows) as i64)..=(top + (0.52 * rows) as i64) {
        if let Some((s, e)) = widest[y as usize] {
            sum += (s + e) as f32 * 0.5 + 0.5;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return Err(CharacterError::NoForeground);
    }
    let axis = sum / n;
    let sign = if faces_right { 1.0 } else { -1.0 };
    let ground = bottom as f32 + 0.5;
    let mut samples = Vec::new();
    for y in (top..=bottom).rev() {
        if let Some((s, e)) = widest[y as usize] {
            let a = (s as f32 - axis) * scale * sign;
            let b = (e as f32 + 1.0 - axis) * scale * sign;
            let (front, back) = if a > b { (a, b) } else { (b, a) };
            samples.push(((ground - y as f32 - 0.5) * scale, front, back));
        }
    }
    Ok(DepthProfile { samples })
}

/// Picture of the front (left half) and the back (right half), both bled
/// and brought to the same size.
pub fn atlas(front: &RgbaImage, back: &RgbaImage) -> RgbaImage {
    let back = back.resized(front.width(), front.height());
    let (w, h) = (front.width(), front.height());
    let mut pixels = Vec::with_capacity((2 * w * h * 4) as usize);
    for y in 0..h {
        let row = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
        pixels.extend_from_slice(&front.pixels()[row.clone()]);
        pixels.extend_from_slice(&back.pixels()[row]);
    }
    RgbaImage::from_parts(2 * w, h, pixels)
}

/// Texture coordinates for an atlas from [`atlas`]: triangles facing +Z use
/// the front half, the others the back half, with seam vertices duplicated.
pub fn project_front_and_back(mesh: &mut SkinnedMesh, front: &ImageFrame, back: &ImageFrame) {
    let point = |i: u32| {
        let p = mesh.positions[i as usize];
        Vec3::new(p[0], p[1], p[2])
    };
    let facing: Vec<bool> = mesh
        .indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (point(t[0]), point(t[1]), point(t[2]));
            (b - a).cross(c - a).z >= 0.0
        })
        .collect();
    let mut remap: HashMap<(u32, bool), u32> = HashMap::new();
    let mut indices = mesh.indices.clone();
    for (tri, &facing_front) in indices.chunks_exact_mut(3).zip(&facing) {
        for index in tri.iter_mut() {
            let key = (*index, facing_front);
            let target = match remap.get(&key) {
                Some(t) => *t,
                None => {
                    // The first side to claim a vertex keeps it; the other
                    // side gets a copy.
                    let other = remap.contains_key(&(*index, !facing_front));
                    let t = if other {
                        mesh.duplicate_vertex(*index)
                    } else {
                        *index
                    };
                    remap.insert(key, t);
                    t
                }
            };
            *index = target;
        }
    }
    mesh.indices = indices;
    let mut side = vec![true; mesh.positions.len()];
    for ((_, facing_front), target) in &remap {
        side[*target as usize] = *facing_front;
    }
    for (i, uv) in mesh.uvs.iter_mut().enumerate() {
        let p = mesh.positions[i];
        let p = Vec3::new(p[0], p[1], p[2]);
        *uv = if side[i] {
            let [u, v] = front.uv(p);
            [u * 0.5, v]
        } else {
            let [u, v] = back.uv(Vec3::new(-p.x, p.y, p.z));
            [0.5 + u * 0.5, v]
        };
    }
}
