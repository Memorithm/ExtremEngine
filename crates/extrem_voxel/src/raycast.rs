//! Ray queries against cube and distance-field terrain, in voxel units.

use crate::map::VoxelMap;
use crate::{SDF_CLAMP, VoxelPos};
use extrem_math::Vec3;

/// A ray intersection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// Voxel that was hit.
    pub voxel: VoxelPos,
    /// Empty voxel crossed just before the hit, where a new block would be placed.
    pub previous: VoxelPos,
    /// Distance from the ray origin to the hit, in voxels.
    pub distance: f32,
    /// Hit point in voxel space.
    pub point: Vec3,
    /// Surface normal at the hit.
    pub normal: Vec3,
}

/// Steps voxel by voxel along a ray until `is_solid` accepts a loaded voxel's type.
/// Voxel `v` occupies the cube `[v, v + 1)`, as in blocky meshes. Stops at unloaded blocks.
pub fn raycast_blocky(
    map: &VoxelMap,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    is_solid: impl Fn(u16) -> bool,
) -> Option<RayHit> {
    if !origin.is_finite()
        || !direction.is_finite()
        || !max_distance.is_finite()
        || max_distance <= 0.0
    {
        return None;
    }
    let length = direction.length();
    if length <= 1e-12 {
        return None;
    }
    let dir = direction * (1.0 / length);
    let o = [origin.x, origin.y, origin.z];
    let d = [dir.x, dir.y, dir.z];
    let mut voxel = o.map(|c| c.floor() as i32);
    let mut previous = voxel;
    let mut step = [0i32; 3];
    let mut t_max = [f32::INFINITY; 3];
    let mut t_delta = [f32::INFINITY; 3];
    for axis in 0..3 {
        if d[axis] > 0.0 {
            step[axis] = 1;
            t_max[axis] = (voxel[axis] as f32 + 1.0 - o[axis]) / d[axis];
            t_delta[axis] = 1.0 / d[axis];
        } else if d[axis] < 0.0 {
            step[axis] = -1;
            t_max[axis] = (voxel[axis] as f32 - o[axis]) / d[axis];
            t_delta[axis] = -1.0 / d[axis];
        }
    }
    let mut t = 0.0f32;
    let mut normal = Vec3::ZERO;
    // Bounded by the number of cell boundaries crossed along the ray.
    let budget = (max_distance.ceil() as usize)
        .saturating_mul(3)
        .saturating_add(3);
    for _ in 0..budget {
        let voxel_type = map.voxel_type(voxel)?;
        if is_solid(voxel_type) {
            return Some(RayHit {
                voxel,
                previous,
                distance: t,
                point: origin + dir * t,
                normal,
            });
        }
        let axis = if t_max[0] < t_max[1] {
            if t_max[0] < t_max[2] { 0 } else { 2 }
        } else if t_max[1] < t_max[2] {
            1
        } else {
            2
        };
        t = t_max[axis];
        if t > max_distance {
            return None;
        }
        previous = voxel;
        voxel[axis] += step[axis];
        t_max[axis] += t_delta[axis];
        let mut n = [0.0; 3];
        n[axis] = -step[axis] as f32;
        normal = Vec3::new(n[0], n[1], n[2]);
    }
    None
}

/// Trilinear distance at a point in voxel space, or `None` when any of the eight
/// surrounding voxels is not loaded.
pub fn sample_sdf(map: &VoxelMap, point: Vec3) -> Option<f32> {
    let base = [point.x.floor(), point.y.floor(), point.z.floor()];
    let f = [point.x - base[0], point.y - base[1], point.z - base[2]];
    let b = base.map(|c| c as i32);
    let at = |dx: i32, dy: i32, dz: i32| map.sdf([b[0] + dx, b[1] + dy, b[2] + dz]);
    let lerp = |a: f32, c: f32, t: f32| a + (c - a) * t;
    let x00 = lerp(at(0, 0, 0)?, at(1, 0, 0)?, f[0]);
    let x10 = lerp(at(0, 1, 0)?, at(1, 1, 0)?, f[0]);
    let x01 = lerp(at(0, 0, 1)?, at(1, 0, 1)?, f[0]);
    let x11 = lerp(at(0, 1, 1)?, at(1, 1, 1)?, f[0]);
    Some(lerp(lerp(x00, x10, f[1]), lerp(x01, x11, f[1]), f[2]))
}

/// Gradient of the interpolated distance, normalized, or `None` when not loaded.
pub fn sdf_normal(map: &VoxelMap, point: Vec3) -> Option<Vec3> {
    let h = 0.5;
    let axis =
        |offset: Vec3| Some(sample_sdf(map, point + offset)? - sample_sdf(map, point - offset)?);
    let g = Vec3::new(axis(Vec3::X * h)?, axis(Vec3::Y * h)?, axis(Vec3::Z * h)?);
    Some(if g.length() > 1e-6 {
        g.normalized()
    } else {
        Vec3::Y
    })
}

/// Marches the interpolated distance field and refines the crossing by bisection.
pub fn raycast_sdf(
    map: &VoxelMap,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
) -> Option<RayHit> {
    if !origin.is_finite()
        || !direction.is_finite()
        || !max_distance.is_finite()
        || max_distance <= 0.0
    {
        return None;
    }
    let length = direction.length();
    if length <= 1e-12 {
        return None;
    }
    let dir = direction * (1.0 / length);
    let mut t = 0.0f32;
    let mut previous_t = 0.0f32;
    let mut value = sample_sdf(map, origin)?;
    if value < 0.0 {
        return None;
    }
    let budget = (max_distance * 4.0).ceil() as usize + 4;
    for _ in 0..budget {
        // Clamped distances under-estimate far surfaces; never step more than the clamp.
        let advance = value.clamp(0.25, SDF_CLAMP) * 0.9;
        previous_t = t;
        t += advance;
        if t > max_distance {
            return None;
        }
        value = sample_sdf(map, origin + dir * t)?;
        if value < 0.0 {
            break;
        }
    }
    if value >= 0.0 {
        return None;
    }
    let (mut lo, mut hi) = (previous_t, t);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if sample_sdf(map, origin + dir * mid)? < 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let point = origin + dir * hi;
    let before = origin + dir * lo;
    let round = |p: Vec3| [p.x.round() as i32, p.y.round() as i32, p.z.round() as i32];
    Some(RayHit {
        voxel: round(point),
        previous: round(before),
        distance: hi,
        point,
        normal: sdf_normal(map, point).unwrap_or(Vec3::Y),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoxelGenerator;
    use crate::buffer::VoxelBuffer;
    use crate::generator::FlatGenerator;

    fn flat_map(height: f32) -> VoxelMap {
        let mut map = VoxelMap::new(3).unwrap();
        let generator = FlatGenerator {
            height,
            voxel_type: 1,
        };
        for z in -1..=1 {
            for y in 0..=2 {
                for x in -1..=1 {
                    let mut buffer = VoxelBuffer::new([8; 3]).unwrap();
                    generator.generate(map.block_origin([x, y, z]), 0, &mut buffer);
                    map.insert_block([x, y, z], buffer).unwrap();
                }
            }
        }
        map
    }

    #[test]
    fn blocky_ray_hits_top_face() {
        let map = flat_map(8.0);
        let hit = raycast_blocky(
            &map,
            Vec3::new(0.2, 15.0, 0.1),
            Vec3::new(0.0, -1.0, 0.0),
            32.0,
            |t| t != 0,
        )
        .expect("hit");
        assert_eq!(hit.voxel, [0, 7, 0]);
        assert_eq!(hit.previous, [0, 8, 0]);
        assert_eq!(hit.normal, Vec3::Y);
        assert!((hit.distance - 7.0).abs() < 1e-4);
    }

    #[test]
    fn blocky_ray_misses_and_respects_range() {
        let map = flat_map(8.0);
        assert!(
            raycast_blocky(&map, Vec3::new(0.0, 15.0, 0.0), Vec3::Y, 32.0, |t| t != 0).is_none()
        );
        assert!(
            raycast_blocky(
                &map,
                Vec3::new(0.0, 15.0, 0.0),
                Vec3::new(0.0, -1.0, 0.0),
                3.0,
                |t| t != 0
            )
            .is_none()
        );
        assert!(raycast_blocky(&map, Vec3::ZERO, Vec3::ZERO, 3.0, |t| t != 0).is_none());
    }

    #[test]
    fn sdf_ray_finds_the_interpolated_surface() {
        let map = flat_map(7.3);
        let hit = raycast_sdf(
            &map,
            Vec3::new(1.0, 15.0, 2.0),
            Vec3::new(0.3, -1.0, 0.1),
            32.0,
        )
        .expect("hit");
        assert!((hit.point.y - 7.3).abs() < 1e-3, "{:?}", hit.point);
        assert!(hit.normal.y > 0.99);
        assert!((sample_sdf(&map, Vec3::new(0.5, 7.3, 0.5)).unwrap()).abs() < 1e-5);
    }
}
