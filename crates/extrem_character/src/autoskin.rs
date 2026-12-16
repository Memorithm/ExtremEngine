//! Automatic skin weights for an arbitrary mesh placed around a rig.
//!
//! Every bone is the segment from a joint to its tip. A vertex takes the four
//! nearest bones, weighted by inverse fourth power of distance, so a mesh
//! made elsewhere can be bound to a generated skeleton.

use crate::rig::CharacterRig;
use extrem_math::Vec3;

fn segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (a + ab * t - p).length()
}

/// Joints and normalised weights for each position.
pub fn bone_distance_weights(
    rig: &CharacterRig,
    positions: &[[f32; 3]],
) -> (Vec<[u16; 4]>, Vec<[f32; 4]>) {
    let bones: Vec<(Vec3, Vec3)> = rig
        .world_positions
        .iter()
        .zip(&rig.bone_tips)
        .map(|(a, b)| (*a, *b))
        .collect();
    let mut joints = Vec::with_capacity(positions.len());
    let mut weights = Vec::with_capacity(positions.len());
    for p in positions {
        let p = Vec3::new(p[0], p[1], p[2]);
        let mut best = [(f32::MAX, 0usize); 4];
        for (index, (a, b)) in bones.iter().enumerate() {
            let d = segment_distance(p, *a, *b);
            if d < best[3].0 {
                best[3] = (d, index);
                best.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
            }
        }
        let raw = best.map(|(d, _)| {
            if d == f32::MAX {
                0.0
            } else {
                1.0 / (d * d + 1e-6).powi(2)
            }
        });
        let total: f32 = raw.iter().sum();
        let mut w = raw.map(|x| x / total);
        // Drop negligible influences and renormalise.
        for x in &mut w {
            if *x < 0.01 {
                *x = 0.0;
            }
        }
        let total: f32 = w.iter().sum();
        let w = w.map(|x| x / total);
        let j = [0, 1, 2, 3].map(|i| if w[i] > 0.0 { best[i].1 as u16 } else { 0 });
        joints.push(j);
        weights.push(w);
    }
    (joints, weights)
}
