use super::*;
use crate::{MeshLight, MeshRenderer};

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Mean transmittance of the shadow map of `layer` under a high sun.
fn mean_shadow(r: &mut MeshRenderer, layer: CloudLayer) -> f32 {
    r.set_volumetrics(Some(Volumetrics {
        clouds: Some(layer),
        ..Volumetrics::default()
    }))
    .expect("layer");
    let light = MeshLight {
        direction_to_light: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 0.0,
        ambient: 0.0,
        specular_intensity: 0.0,
    };
    r.render_lit(Some(IDENTITY), [0.0; 3], light, &[])
        .expect("frame");
    let map = r.cloud_shadow_map().expect("map");
    map.iter().sum::<f32>() / map.len() as f32
}

#[test]
fn coverage_is_the_shaded_fraction_of_the_ground() {
    // Needs an adapter, like every pixel check of this crate.
    let Ok(mut r) = MeshRenderer::headless(16, 16) else {
        return;
    };
    r.set_physical_sky(Some(PhysicalSky::earth([0.0, 1.0, 0.0])))
        .expect("sky");
    let wide = CloudLayer {
        shadow_extent_m: 40_000.0,
        ..CloudLayer::default()
    };
    let flat = CloudLayer {
        cumuliform: 0.0,
        ..wide
    };
    let smooth = CloudLayer {
        detail: 0.0,
        ..wide
    };
    let thin = CloudLayer {
        thickness_m: 500.0,
        ..wide
    };
    for (layer, tolerance) in [(wide, 0.03), (flat, 0.08), (smooth, 0.08), (thin, 0.08)] {
        for coverage in [0.1, 0.3, 0.5, 0.7, 0.9, 1.0] {
            let layer = CloudLayer { coverage, ..layer };
            let shaded = 1.0 - mean_shadow(&mut r, layer);
            assert!((shaded - coverage).abs() < tolerance, "{layer:?}: {shaded}");
        }
    }
}

#[test]
fn settings_reject_values_outside_their_ranges() {
    assert!(HeightFog::default().validate().is_ok());
    assert!(CloudLayer::default().validate().is_ok());
    let fog = HeightFog::default();
    for bad in [
        HeightFog {
            visibility_m: 0.0,
            ..fog
        },
        HeightFog {
            visibility_m: f32::NAN,
            ..fog
        },
        HeightFog {
            falloff_m: 0.01,
            ..fog
        },
        HeightFog {
            albedo: [0.5, 1.1, 0.5],
            ..fog
        },
        HeightFog {
            anisotropy: 1.0,
            ..fog
        },
        HeightFog {
            ambient: -0.1,
            ..fog
        },
        HeightFog {
            wind: [f32::INFINITY, 0.0],
            ..fog
        },
        HeightFog {
            grid: [256, 256, 256],
            ..fog
        },
        HeightFog {
            grid: [2, 90, 64],
            ..fog
        },
        HeightFog { samples: 0, ..fog },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    let layer = CloudLayer::default();
    for bad in [
        CloudLayer {
            coverage: 1.01,
            ..layer
        },
        CloudLayer {
            thickness_m: 0.0,
            ..layer
        },
        CloudLayer {
            extinction: f32::NAN,
            ..layer
        },
        CloudLayer {
            view_steps: 1000,
            ..layer
        },
        CloudLayer {
            resolution_divisor: 0,
            ..layer
        },
        CloudLayer {
            environment_period_s: -1.0,
            ..layer
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    let media = Volumetrics {
        time_s: -1.0,
        ..Volumetrics::default()
    };
    assert!(media.validate().is_err());
}

#[test]
fn closed_form_depth_matches_numeric_integration() {
    let fog = HeightFog {
        visibility_m: 200.0,
        base_m: 3.0,
        falloff_m: 12.0,
        ..HeightFog::default()
    };
    let density = |h: f64| (-(h - 3.0).max(0.0) / 12.0).exp() * 3.912 / 200.0;
    for (a, b) in [
        ([0.0, 1.0, 0.0], [80.0, 40.0, 10.0]),
        ([0.0, 25.0, 0.0], [5.0, -4.0, 90.0]),
        ([0.0, 8.0, 0.0], [120.0, 8.0, 0.0]),
        ([0.0, 60.0, 0.0], [1.0, 20.0, 0.0]),
    ] {
        let d: [f64; 3] = std::array::from_fn(|i| f64::from(b[i] - a[i]));
        let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        let n = 20_000;
        let sum: f64 = (0..n)
            .map(|i| density(f64::from(a[1]) + d[1] * (f64::from(i) + 0.5) / f64::from(n)))
            .sum();
        let expected = sum * length / f64::from(n);
        let depth = f64::from(fog.optical_depth(a, b));
        assert!((depth / expected - 1.0).abs() < 2e-3, "{depth} {expected}");
    }
    // Straight up, the light crosses everything above the point.
    let up = fog.light_depth(8.0, 1.0);
    let column = fog.optical_depth([0.0, 8.0, 0.0], [0.0, 400.0, 0.0]);
    assert!((up - column).abs() < 1e-4);
    let uniform = HeightFog {
        falloff_m: 0.0,
        ..fog
    };
    assert_eq!(uniform.light_depth(0.0, 0.5), 0.0);
}

#[test]
fn compute_shaders_validate() {
    use wgpu::naga;
    let fog = [crate::mesh_shader::FORWARD, gpu::FOG_SHADER_TAIL].concat();
    for source in [fog.as_str(), gpu::CLOUD_SHADER] {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }
}

#[test]
fn a_closing_deck_dims_and_diffuses_the_light() {
    let sky = PhysicalSky::earth([0.0, 0.8, 0.6]);
    let clear = SkyState {
        sun_transmittance: [0.8; 3],
        direct_illuminance: [80_000.0; 3],
        sky_illuminance: [15_000.0; 3],
        ev100: 15.0,
        exposure: 1.0,
    };
    let under = |coverage, y| {
        let layer = CloudLayer {
            coverage,
            ..CloudLayer::default()
        };
        clear.under_clouds(&sky, &layer, y)
    };
    assert_eq!(under(0.0, 0.0).sky_illuminance, clear.sky_illuminance);
    let closed = under(1.0, 0.0);
    assert_eq!(closed.direct_illuminance, [0.0; 3]);
    assert!(closed.sky_illuminance[0] > 1_000.0 && closed.sky_illuminance[0] < 40_000.0);
    assert!(closed.ev100 < under(0.5, 0.0).ev100);
    assert_eq!(under(1.0, 9_000.0), clear);
}

#[test]
fn an_empty_block_disables_every_medium() {
    let inputs = FrameInputs {
        camera: IDENTITY,
        eye: [0.0; 3],
        extent: (16, 16),
        light: ([0.0, 1.0, 0.0], [1.0; 3]),
        sky: [0.2; 3],
        under: [0.2; 3],
        metres_per_unit: 1.0,
        origin_altitude_m: 0.0,
        planet_radius_m: 6.36e6,
        physical: false,
    };
    let row = |media: &Volumetrics, i: usize| media.uniform(&inputs)[BLOCK + 4 * i + 3];
    let none = Volumetrics::default();
    assert_eq!(
        (row(&none, 2), row(&none, 3), row(&none, 14)),
        (0.0, 0.0, 0.0)
    );
    // Clouds need the physical sky; fog does not.
    let both = Volumetrics {
        fog: Some(HeightFog::default()),
        clouds: Some(CloudLayer::default()),
        time_s: 0.0,
    };
    assert_eq!((row(&both, 2), row(&both, 3)), (1.0, 0.0));
}
