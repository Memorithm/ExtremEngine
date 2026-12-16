use super::*;

fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let f = 1.0 / (fov_y / 2.0).tan();
    let range = far - near;
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        -far / range,
        -1.0,
        0.0,
        0.0,
        -far * near / range,
        0.0,
    ]
}

#[test]
fn point_light_follows_the_inverse_square_law_in_lux() {
    // 1000 lm isotropic: I = 79.577 cd, E = I / d² on a facing surface.
    let light = LocalLight::point([0.0, 3.0, 0.0], 1000.0, 1000.0);
    light.validate().unwrap();
    let e = illuminance(&light, [0.0; 3], [0.0, 1.0, 0.0]);
    let expected = 1000.0 / (4.0 * PI) / 9.0;
    for c in e {
        assert!((c - expected).abs() < 1e-3 * expected, "{c} vs {expected}");
    }
    // Lambert cosine at 60 degrees off the normal.
    let tilted = illuminance(&light, [0.0; 3], [3f32.sqrt() / 2.0, 0.5, 0.0]);
    assert!((tilted[1] - expected * 0.5).abs() < 1e-3 * expected);
}

#[test]
fn spot_concentrates_flux_inside_its_cone() {
    let outer = 30f32.to_radians();
    let spot = LocalLight {
        kind: LocalLightKind::Spot {
            axis: [0.0, -1.0, 0.0],
            inner: 20f32.to_radians(),
            outer,
        },
        ..LocalLight::point([0.0, 2.0, 0.0], 800.0, 100.0)
    };
    spot.validate().unwrap();
    let peak = 800.0 / (2.0 * PI * (1.0 - outer.cos()));
    assert!((spot.photometric_scale() - peak).abs() < 1e-3 * peak);
    let below = illuminance(&spot, [0.0; 3], [0.0, 1.0, 0.0])[1];
    assert!((below - peak / 4.0 * window(2.0, 100.0)).abs() < 1e-3 * below);
    // 40 degrees off axis is outside the cone.
    let outside = illuminance(
        &spot,
        [2.0 * 40f32.to_radians().tan(), 0.0, 0.0],
        [0.0, 1.0, 0.0],
    );
    assert_eq!(outside, [0.0; 3]);
    // Candela power is taken as given.
    let fixed = LocalLight {
        power: LightPower::Candela(500.0),
        ..spot
    };
    assert_eq!(fixed.photometric_scale(), 500.0);
}

#[test]
fn sphere_light_matches_a_point_light_outside_its_radius() {
    let sphere = LocalLight {
        kind: LocalLightKind::Sphere { radius: 0.2 },
        ..LocalLight::point([0.0, 2.0, 0.0], 1200.0, 500.0)
    };
    let point = LocalLight::point([0.0, 2.0, 0.0], 1200.0, 500.0);
    assert_eq!(
        illuminance(&sphere, [0.5, 0.0, 0.0], [0.0, 1.0, 0.0]),
        illuminance(&point, [0.5, 0.0, 0.0], [0.0, 1.0, 0.0])
    );
}

#[test]
fn rectangle_irradiance_matches_numerical_integration() {
    let (w, h) = (1.2f32, 0.6f32);
    let rect = LocalLight {
        kind: LocalLightKind::Rect {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            width: w,
            height: h,
        },
        ..LocalLight::point([0.3, 1.5, -0.2], 2000.0, 1.0e4)
    };
    rect.validate().unwrap();
    // right × up = (0,-1,0): emits downwards.
    let luminance = rect.photometric_scale();
    assert!((luminance - 2000.0 / (PI * w * h)).abs() < 1e-2);
    for (point, normal) in [
        ([0.0f32, 0.0, 0.0], [0.0f32, 1.0, 0.0]),
        ([1.0, 0.2, 0.5], normalize([0.3, 1.0, 0.1])),
    ] {
        let got = illuminance(&rect, point, normal)[1];
        let n = 400;
        let mut sum = 0.0f64;
        for a in 0..n {
            for b in 0..n {
                let x = 0.3 + w * ((a as f32 + 0.5) / n as f32 - 0.5);
                let z = -0.2 + h * ((b as f32 + 0.5) / n as f32 - 0.5);
                let q = [x, 1.5, z];
                let to = sub(q, point);
                let d2 = dot(to, to);
                let l = normalize(to);
                let cos_r = dot(normal, l).max(0.0);
                let cos_e = l[1].max(0.0);
                sum += f64::from(cos_r * cos_e / d2);
            }
        }
        let expected = luminance * (sum as f32) * (w * h) / (n * n) as f32;
        let expected = expected * window(length(sub(rect.position, point)), rect.range);
        assert!(
            (got - expected).abs() < 2e-3 * expected,
            "{got} vs {expected}"
        );
    }
    // One-sided: nothing behind the emitter.
    assert_eq!(
        illuminance(&rect, [0.0, 3.0, 0.0], [0.0, -1.0, 0.0]),
        [0.0; 3]
    );
}

#[test]
fn colours_keep_unit_luminance() {
    for k in [1000.0, 2700.0, 4000.0, 6500.0, 15000.0] {
        let c = blackbody_rgb(k);
        assert!((luminance(c) - 1.0).abs() < 1e-5, "{k}: {c:?}");
    }
    let warm = blackbody_rgb(2700.0);
    assert!(warm[0] > warm[1] && warm[1] > warm[2], "{warm:?}");
    let d65 = blackbody_rgb(6504.0);
    assert!(d65.iter().all(|c| (c - 1.0).abs() < 0.12), "{d65:?}");
    let tinted = LocalLight {
        color: LightColor::Linear([2.0, 0.0, 0.0]),
        ..LocalLight::point([0.0; 3], 100.0, 10.0)
    };
    assert!((luminance(tinted.chromaticity()) - 1.0).abs() < 1e-6);
}

#[test]
fn invalid_lights_are_rejected() {
    let ok = LocalLight::point([0.0; 3], 100.0, 10.0);
    let bad = [
        LocalLight { range: 0.0, ..ok },
        LocalLight {
            position: [f32::NAN, 0.0, 0.0],
            ..ok
        },
        LocalLight {
            power: LightPower::Lumens(-1.0),
            ..ok
        },
        LocalLight {
            color: LightColor::Kelvin(500.0),
            ..ok
        },
        LocalLight {
            kind: LocalLightKind::Spot {
                axis: [0.0, -1.0, 0.0],
                inner: 0.5,
                outer: 0.4,
            },
            ..ok
        },
        LocalLight {
            kind: LocalLightKind::Sphere { radius: 20.0 },
            ..ok
        },
        LocalLight {
            kind: LocalLightKind::Rect {
                right: [1.0, 0.0, 0.0],
                up: [1.0, 0.0, 0.0],
                width: 1.0,
                height: 1.0,
            },
            ..ok
        },
    ];
    for light in bad {
        assert!(light.validate().is_err(), "{light:?}");
    }
    let too_many = LocalLights {
        lights: vec![ok; MAX_LOCAL_LIGHTS + 1],
        ..LocalLights::default()
    };
    assert_eq!(too_many.validate(), Err(MeshError::Capacity));
}

/// Column-major product.
fn mul(a: [f32; 16], b: [f32; 16]) -> [f32; 16] {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

fn look_from(eye: [f32; 3]) -> [f32; 16] {
    // Camera at `eye`, looking along -Z.
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -eye[0], -eye[1], -eye[2], 1.0,
    ]
}

#[test]
fn every_lit_point_finds_its_light_in_its_cluster() {
    let vp = mul(
        perspective(1.0, 16.0 / 9.0, 0.1, 100.0),
        look_from([0.0, 1.0, 0.0]),
    );
    let mut lights = LocalLights::default();
    let mut seed = 12345u32;
    let mut rand = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for n in 0..300 {
        let p = [rand() * 40.0 - 20.0, rand() * 4.0, -rand() * 60.0];
        let mut light = LocalLight::point(p, 500.0, 1.0 + 4.0 * rand());
        if n % 3 == 1 {
            light.kind = LocalLightKind::Spot {
                axis: [rand() - 0.5, -1.0, rand() - 0.5],
                inner: 0.2,
                outer: 0.6,
            };
        }
        lights.lights.push(light);
    }
    lights.validate().unwrap();
    let (counts, lists) = bin_reference(vp, &lights).expect("clusters");
    let frame = ClusterFrame::new(vp, lights.depth);
    let mut checked = 0;
    for _ in 0..4000 {
        let p = [rand() * 40.0 - 20.0, rand() * 4.0, -0.2 - rand() * 60.0];
        let clip: Vec<f32> = (0..4)
            .map(|r| vp[r] * p[0] + vp[4 + r] * p[1] + vp[8 + r] * p[2] + vp[12 + r])
            .collect();
        let (x, y) = (clip[0] / clip[3], clip[1] / clip[3]);
        if clip[3] <= 0.0 || x.abs() >= 1.0 || y.abs() >= 1.0 {
            continue;
        }
        let i = ((x + 1.0) * 0.5 * CLUSTER_GRID[0] as f32) as u32;
        let j = ((1.0 - y) * 0.5 * CLUSTER_GRID[1] as f32) as u32;
        let m = clip[3];
        let k =
            ((m / frame.near).ln() / (frame.far / frame.near).ln() * CLUSTER_GRID[2] as f32) as u32;
        let index = cluster_index(i, j, k.min(CLUSTER_GRID[2] - 1));
        for (n, light) in lights.lights.iter().enumerate() {
            let e = illuminance(light, p, normalize(sub(light.position, p)));
            if e[1] > 0.0 && counts[index] as usize <= MAX_LIGHTS_PER_CLUSTER {
                assert!(
                    lists[index].contains(&(n as u32)),
                    "light {n} lights {p:?} but is missing from cluster {index}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 500, "{checked}");
    // Binning is selective: on average a cluster lists few of the lights.
    let total: u32 = counts.iter().sum();
    assert!(
        total < (CLUSTER_COUNT * lights.lights.len() / 20) as u32,
        "{total}"
    );
}

#[test]
fn orthographic_cameras_slice_linearly() {
    let ortho = [
        0.1, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0, 0.0, -0.01, 0.0, 0.0, 0.0, 0.5, 1.0,
    ];
    let frame = ClusterFrame::new(ortho, [0.1, 200.0]);
    assert!(frame.ortho && frame.rays.is_some());
    let lights = LocalLights {
        lights: vec![LocalLight::point([0.0, 0.0, 0.0], 100.0, 2.0)],
        ..LocalLights::default()
    };
    let (counts, _) = bin_reference(ortho, &lights).unwrap();
    assert!(counts.contains(&1));
    // A singular camera disables clusters instead of failing.
    assert!(bin_reference([0.0; 16], &lights).is_none());
}
