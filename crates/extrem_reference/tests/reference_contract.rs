use extrem_math::Vec3;
use extrem_reference::{
    Bvh, Camera, DisplayImage, ImageError, LinearImage, Material, Object, Ray, RenderSettings,
    Scene, SceneError, Shape, Sky, Sun, compare, delta_e_map, render, render_converged, scenes,
};
use std::sync::Arc;

fn camera(position: [f32; 3], target: [f32; 3]) -> Camera {
    Camera {
        position,
        target,
        up: [0.0, 1.0, 0.0],
        fov_y: 0.5,
    }
}

fn no_sun() -> Sun {
    Sun {
        direction_to_light: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 0.0,
    }
}

fn settings(width: u32, height: u32, spp: u32) -> RenderSettings {
    RenderSettings {
        threads: Some(2),
        ..RenderSettings::new(width, height, spp)
    }
}

#[test]
fn white_furnace_sphere_reflects_the_uniform_sky() {
    // A convex white diffuse sphere under a uniform sky cannot be brighter
    // than the sky, and loses only the small specular-layer energy.
    let scene = Scene {
        name: "furnace".into(),
        camera: camera([0.0, 0.0, 4.0], [0.0, 0.0, 0.0]),
        sun: no_sun(),
        sky: Sky { radiance: [0.5; 3] },
        objects: vec![Object::new(
            Arc::new(Shape::sphere(1.0, 64, 32)),
            [0.0; 3],
            Material::dielectric([1.0; 3], 1.0),
        )],
    };
    let image = render(&scene, &settings(24, 24, 256)).unwrap();
    for p in &image.pixels {
        for &c in p {
            assert!((0.45..=0.52).contains(&c), "pixel {c}");
        }
    }
    let mean = image.mean();
    assert!((0.48..=0.501).contains(&mean[0]), "mean {mean:?}");
}

#[test]
fn sun_irradiance_follows_the_lambert_contract() {
    // Sun overhead with intensity π: a diffuse albedo ρ reflects about ρ.
    let scene = Scene {
        name: "sun".into(),
        camera: camera([0.0, 3.0, 0.5], [0.0, 0.0, 0.0]),
        sun: Sun {
            direction_to_light: [0.0, 1.0, 0.0],
            color: [1.0; 3],
            intensity: std::f32::consts::PI,
        },
        sky: Sky { radiance: [0.0; 3] },
        objects: vec![Object::new(
            Arc::new(Shape::cuboid([20.0, 0.2, 20.0])),
            [0.0, -0.1, 0.0],
            Material::dielectric([0.5; 3], 1.0),
        )],
    };
    let image = render(&scene, &settings(16, 16, 8)).unwrap();
    let mean = image.mean();
    for c in mean {
        assert!((0.46..=0.52).contains(&c), "mean {mean:?}");
    }
}

#[test]
fn occluder_casts_a_sun_shadow() {
    // Overhead sun, black sky, a plate floating above the ground; the camera
    // sits between them looking down at the shadow and the lit ground around it.
    let scene = Scene {
        name: "shadow".into(),
        camera: Camera {
            position: [0.0, 1.5, 0.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 0.0, -1.0],
            fov_y: 1.2,
        },
        sun: Sun {
            direction_to_light: [0.0, 1.0, 0.0],
            color: [1.0; 3],
            intensity: std::f32::consts::PI,
        },
        sky: Sky { radiance: [0.0; 3] },
        objects: vec![
            Object::new(
                Arc::new(Shape::cuboid([20.0, 0.2, 20.0])),
                [0.0, -0.1, 0.0],
                Material::dielectric([0.5; 3], 1.0),
            ),
            Object::new(
                Arc::new(Shape::cuboid([1.0, 0.1, 1.0])),
                [0.0, 2.0, 0.0],
                Material::dielectric([0.5; 3], 1.0),
            ),
        ],
    };
    let image = render(&scene, &settings(33, 33, 16)).unwrap();
    let centre = image.pixels[16 * 33 + 16];
    let corner = image.pixels[0];
    assert!(centre[0] < 0.05, "shadow {centre:?}");
    assert!(corner[0] > 0.4, "open ground {corner:?}");
}

#[test]
fn image_is_identical_for_any_thread_count_and_seed_dependent() {
    let scene = scenes::alcove();
    let one = render(
        &scene,
        &RenderSettings {
            threads: Some(1),
            ..RenderSettings::new(40, 24, 4)
        },
    )
    .unwrap();
    let three = render(
        &scene,
        &RenderSettings {
            threads: Some(3),
            ..RenderSettings::new(40, 24, 4)
        },
    )
    .unwrap();
    assert_eq!(one, three);
    let reseeded = render(
        &scene,
        &RenderSettings {
            seed: 7,
            threads: Some(3),
            ..RenderSettings::new(40, 24, 4)
        },
    )
    .unwrap();
    assert_ne!(one, reseeded);
    assert!(
        one.pixels
            .iter()
            .flatten()
            .all(|c| c.is_finite() && *c >= 0.0)
    );
}

#[test]
fn hierarchy_matches_exhaustive_intersection() {
    let scene = scenes::terrasse();
    let bvh = Bvh::build(&scene);
    assert_eq!(bvh.triangle_count(), scene.triangle_count());
    let mut state = 12345u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.0
    };
    let mut hits = 0;
    for _ in 0..3000 {
        let origin = Vec3::new(next() * 8.0 - 4.0, next() * 3.0, next() * 8.0 - 4.0);
        let direction =
            Vec3::new(next() * 2.0 - 1.0, next() * 2.0 - 1.0, next() * 2.0 - 1.0).normalized();
        let ray = Ray { origin, direction };
        let fast = bvh.intersect(&ray, f32::INFINITY);
        let slow = bvh.intersect_exhaustive(&ray, f32::INFINITY);
        match (fast, slow) {
            (Some(a), Some(b)) => {
                hits += 1;
                assert!((a.t - b.t).abs() <= 1e-5 * b.t.max(1.0), "{a:?} {b:?}");
                assert!(bvh.occluded(&ray, b.t * 1.001));
                assert!(!bvh.occluded(&ray, b.t * 0.999));
            }
            (None, None) => assert!(!bvh.occluded(&ray, f32::INFINITY)),
            other => panic!("mismatch {other:?}"),
        }
    }
    assert!(hits > 1000, "only {hits} hits");
}

#[test]
fn shapes_wind_counter_clockwise_around_their_normals() {
    for shape in [Shape::cuboid([1.0, 2.0, 3.0]), Shape::sphere(1.0, 16, 8)] {
        assert!(shape.is_valid());
        for tri in shape.indices.chunks_exact(3) {
            let p = [tri[0], tri[1], tri[2]].map(|i| {
                let v = shape.positions[i as usize];
                Vec3::new(v[0], v[1], v[2])
            });
            let n = shape.normals[tri[0] as usize];
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            assert!(face.dot(Vec3::new(n[0], n[1], n[2])) > 0.0);
            let centre = (p[0] + p[1] + p[2]) * (1.0 / 3.0);
            assert!(face.dot(centre) > 0.0, "inward face");
        }
    }
}

#[test]
fn camera_projection_matches_the_traced_image_plane() {
    let scene = scenes::terrasse();
    let cam = scene.camera;
    let vp = cam.view_projection(16.0 / 9.0, 0.05, 100.0);
    let centre = vp.transform_point3(Vec3::new(cam.target[0], cam.target[1], cam.target[2]));
    assert!(centre.x.abs() < 1e-5 && centre.y.abs() < 1e-5);
    assert!((0.0..1.0).contains(&centre.z));
    // A point along the top-right image corner ray lands on NDC (1, 1).
    let (r, u, f) = cam.basis();
    let t = (cam.fov_y * 0.5).tan();
    let corner = Vec3::new(cam.position[0], cam.position[1], cam.position[2])
        + (f + r * (t * 16.0 / 9.0) + u * t) * 3.0;
    let ndc = vp.transform_point3(corner);
    assert!(
        (ndc.x - 1.0).abs() < 1e-4 && (ndc.y - 1.0).abs() < 1e-4,
        "{ndc:?}"
    );
}

#[test]
fn reference_noise_estimate_shrinks_with_samples() {
    let scene = scenes::terrasse();
    let coarse = render_converged(&scene, &settings(48, 27, 4)).unwrap();
    let fine = render_converged(&scene, &settings(48, 27, 64)).unwrap();
    assert!(coarse.display_noise > 2.5 * fine.display_noise);
    assert!(fine.display_noise > 0.0);
}

#[test]
fn invalid_scenes_and_settings_are_rejected() {
    let mut scene = scenes::terrasse();
    scene.objects[1].material.roughness = 0.0;
    assert_eq!(scene.validate(), Err(SceneError::Material(1)));
    let mut scene = scenes::terrasse();
    scene.sun.intensity = f32::NAN;
    assert_eq!(scene.validate(), Err(SceneError::Sun));
    let mut scene = scenes::terrasse();
    scene.camera.target = scene.camera.position;
    assert_eq!(scene.validate(), Err(SceneError::Camera));
    let mut scene = scenes::terrasse();
    scene.objects[0].model.data[0] = 0.0;
    scene.objects[0].model.data[5] = 0.0;
    assert_eq!(scene.validate(), Err(SceneError::Transform(0)));
    let mut scene = scenes::terrasse();
    Arc::make_mut(&mut scene.objects[2].shape)
        .indices
        .push(1_000_000);
    assert_eq!(scene.validate(), Err(SceneError::Shape(2)));
    let mut scene = scenes::terrasse();
    scene.objects.clear();
    assert_eq!(scene.validate(), Err(SceneError::Empty));
    assert!(render(&scenes::terrasse(), &RenderSettings::new(0, 10, 1)).is_err());
    assert!(render_converged(&scenes::terrasse(), &RenderSettings::new(8, 8, 1)).is_err());
    for scene in scenes::catalogue() {
        scene.validate().unwrap();
    }
}

fn solid(width: u32, height: u32, rgb: [u8; 3]) -> DisplayImage {
    DisplayImage {
        width,
        height,
        pixels: vec![rgb; (width * height) as usize],
    }
}

#[test]
fn metrics_have_their_reference_values() {
    let a = solid(32, 20, [120, 130, 140]);
    let same = compare(&a, &a).unwrap();
    assert_eq!(same.ssim, 1.0);
    assert_eq!(same.mean_delta_e, 0.0);
    assert!(same.psnr_db.is_infinite());

    let black_white = compare(&solid(8, 8, [0; 3]), &solid(8, 8, [255; 3])).unwrap();
    assert!((black_white.mean_delta_e - 100.0).abs() < 0.05);
    assert!((black_white.p95_delta_e - 100.0).abs() < 0.05);
    assert!(black_white.ssim < 0.01);
    assert!(black_white.psnr_db.abs() < 1e-3);

    // Structured noise reduces structural similarity but keeps colour close.
    let mut noisy = a.clone();
    for (i, p) in noisy.pixels.iter_mut().enumerate() {
        if i % 3 == 0 {
            *p = [135, 145, 155];
        }
    }
    let c = compare(&a, &noisy).unwrap();
    assert!(c.ssim < 0.999 && c.ssim > 0.5, "{c:?}");
    assert!(c.mean_delta_e < 5.0);

    assert!(matches!(
        compare(&a, &solid(31, 20, [0; 3])),
        Err(ImageError::Size)
    ));
    let map = delta_e_map(&solid(4, 4, [0; 3]), &solid(4, 4, [255; 3])).unwrap();
    assert_eq!(map.pixels[0], [255, 255, 255]);
    let map = delta_e_map(&a, &a).unwrap();
    assert_eq!(map.pixels[0], [0, 0, 0]);
}

#[test]
fn portable_images_round_trip_and_fail_closed() {
    let image = DisplayImage {
        width: 3,
        height: 2,
        pixels: vec![
            [1, 2, 3],
            [4, 5, 6],
            [7, 8, 9],
            [10, 11, 12],
            [13, 14, 15],
            [255, 0, 9],
        ],
    };
    let mut bytes = Vec::new();
    image.write_ppm(&mut bytes).unwrap();
    assert_eq!(DisplayImage::read_ppm(bytes.as_slice()).unwrap(), image);
    assert!(DisplayImage::read_ppm(&bytes[..bytes.len() - 1]).is_err());
    assert!(DisplayImage::read_ppm(&b"P3\n1 1\n255\n000"[..]).is_err());
    assert!(DisplayImage::read_ppm(&b"P6\n0 1\n255\n"[..]).is_err());
    assert!(DisplayImage::read_ppm(&b"P6\n1 1\n65535\n000000"[..]).is_err());
    let rgba = [1u8, 2, 3, 255, 4, 5, 6, 0];
    let from = DisplayImage::from_rgba(2, 1, &rgba).unwrap();
    assert_eq!(from.pixels, vec![[1, 2, 3], [4, 5, 6]]);
    assert!(DisplayImage::from_rgba(2, 2, &rgba).is_err());

    let linear = LinearImage {
        width: 2,
        height: 1,
        pixels: vec![[0.0, 0.5, 2.0], [1.0, 0.002, 0.2]],
    };
    let display = linear.to_display(1.0);
    assert_eq!(display.pixels[0], [0, 188, 255]);
    assert_eq!(display.pixels[1], [255, 7, 124]);
    let mut pfm = Vec::new();
    linear.write_pfm(&mut pfm).unwrap();
    assert!(pfm.starts_with(b"PF\n2 1\n-1.0\n"));
    assert_eq!(pfm.len(), 12 + 2 * 12);
}
