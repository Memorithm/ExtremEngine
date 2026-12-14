//! Main-view depth export for the workshop camera.
use super::{App, Camera, HEIGHT, Projection, Result, WIDTH};

fn millimetres(z: f32, near: f64, far: f64) -> u16 {
    if z == 1.0 {
        return 0;
    }
    let distance = near * far / (near + (1.0 - f64::from(z)) * (far - near));
    (distance * 1000.0).round().clamp(1.0, 65535.0) as u16
}

pub(super) fn encode(app: &App) -> Result<Vec<u8>> {
    let world = app.engine.world();
    let (id, _) = extrem_engine::select_camera(world, WIDTH as f32 / HEIGHT as f32)
        .ok_or("missing depth camera")?;
    let camera = world.get::<Camera>(id).ok_or("missing camera")?;
    let Projection::Perspective { near, far, .. } = camera.projection else {
        return Err("depth export requires perspective".into());
    };
    if !(near > 0.0 && far > near && far.is_finite()) {
        return Err("invalid depth limits".into());
    }
    let samples = app.engine.renderer().gpu().read_depth()?;
    if samples.len() != (WIDTH * HEIGHT) as usize {
        return Err("unexpected depth extent".into());
    }
    let mut image = format!("P5\n{WIDTH} {HEIGHT}\n65535\n").into_bytes();
    image.reserve_exact(samples.len() * 2);
    for z in samples {
        if !(0.0..=1.0).contains(&z) {
            return Err("invalid depth sample".into());
        }
        let mm = millimetres(z, f64::from(near), f64::from(far));
        image.extend_from_slice(&mm.to_be_bytes());
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_math::{Mat4, Vec3};

    #[test]
    fn inverse_matches_camera_projection_and_reserves_background() {
        let projection = Mat4::perspective(0.8, 1.6, 0.045, 900.);
        for mm in [100_u16, 500, 1000, 4200, 10000] {
            let point = Vec3::new(0.1, 0., -f32::from(mm) / 1000.);
            let z = projection.transform_point3(point).z;
            assert!(millimetres(z, 0.045, 900.).abs_diff(mm) <= 1);
        }
        assert_eq!(millimetres(0., 0.045, 900.), 45);
        assert_eq!(millimetres(0.99999, 0.045, 900.), u16::MAX);
        assert_eq!(millimetres(1., 0.045, 900.), 0);
    }
}
