//! Workshop close-up. Full-frame 36 mm gate, 38 mm lens at f/1.48.
//! Sample a disk with parallel cameras. A shift in the projection matrix
//! keeps the plane of focus registered without toe-in distortion.
use super::*;
const EYE: Vec3 = Vec3::new(4.51, 1.18, 3.39);
const AIM: Vec3 = Vec3::new(2.72, 1.22, 1.60);
const FOCUS: Vec3 = Vec3::new(3.09, 1.12, 2.02);
const LENS: f32 = 0.038;
const GATE: f32 = 0.036;
const RADIUS: f32 = LENS / (2. * 1.48);

pub fn angle() -> f32 {
    2. * (GATE * HEIGHT as f32 / (2. * LENS * WIDTH as f32)).atan()
}
pub fn camera([x, y]: [f32; 2]) -> Transform {
    let back = (EYE - AIM).normalized();
    let rotation = Quat::from_euler(-back.y.asin(), back.x.atan2(back.z), 0.);
    Transform {
        translation: EYE + rotation.rotate_vec3(Vec3::new(x, y, 0.)),
        rotation,
        scale: Vec3::ONE,
    }
}
pub fn sample(i: u32, count: u32) -> ([f32; 2], [f32; 2]) {
    if count == 1 {
        return ([0.; 2], [0.; 2]);
    }
    let radius = RADIUS * ((i as f32 + 0.5) / count as f32).sqrt();
    let (b, a) = (2.3999631 * i as f32).sin_cos();
    let aperture = [a * radius, b * radius];
    let focus = (FOCUS - EYE).dot((AIM - EYE).normalized());
    let scale = 2. * LENS / (GATE * focus);
    let jitter = |k: f32| ((i as f32 * k + 0.5).fract() - 0.5) * 2.;
    (
        aperture,
        [
            aperture[0] * scale + jitter(0.7548777) / WIDTH as f32,
            aperture[1] * scale * WIDTH as f32 / HEIGHT as f32 + jitter(0.5698403) / HEIGHT as f32,
        ],
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optical_axis_and_focus_are_stable() {
        let view = Camera {
            projection: Projection::Perspective {
                fov_y_radians: angle(),
                near: 0.045,
                far: 900.,
            },
            ..Camera::default()
        };
        let proj = |xy| view.view_projection(camera(xy), WIDTH as f32 / HEIGHT as f32);
        let center = proj([0.; 2]).transform_point3(AIM);
        assert!(center.x.abs() < 1e-5 && center.y.abs() < 1e-5);
        let original = proj([0.; 2]).transform_point3(FOCUS);
        for i in 0..64 {
            let (xy, offset) = sample(i, 64);
            assert!(xy[0].hypot(xy[1]) <= RADIUS);
            let d = proj(xy).transform_point3(FOCUS) - original;
            assert!((d.x + offset[0]).abs() * WIDTH as f32 <= 1.002);
            assert!((d.y + offset[1]).abs() * HEIGHT as f32 <= 1.002);
        }
    }
}
