use super::*;
use crate::brdf::{ShadingFrame, evaluate_ambient};
use crate::{GpuContext, SurfaceSample};

fn close(a: Rgb, b: Rgb, tol: f32) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol * (1.0 + b[i].abs()))
}

/// Smooth sky-like environment: bright zenith, warm horizon, dark ground.
fn gradient(d: Rgb) -> Rgb {
    let up = d[1];
    if up >= 0.0 {
        [0.4 + 0.6 * up, 0.6 + 0.6 * up, 1.0 + 1.2 * up]
    } else {
        [0.25 + 0.05 * d[0], 0.2, 0.15]
    }
}

#[test]
fn faces_and_coordinates_round_trip() {
    for face in 0..FACE_COUNT {
        for &(u, v) in &[(0.5, 0.5), (0.1, 0.8), (0.93, 0.07)] {
            let d = cube_direction(face, u, v);
            let (f, uu, vv) = cube_face_uv(d);
            assert_eq!(f, face);
            assert!((uu - u).abs() < 1e-5 && (vv - v).abs() < 1e-5);
        }
    }
}

#[test]
fn texel_solid_angles_cover_the_sphere() {
    for size in [1, 4, 32] {
        let mut sum = 0.0f64;
        for y in 0..size {
            for x in 0..size {
                sum += f64::from(texel_solid_angle(size, x, y));
            }
        }
        assert!(
            (sum * 6.0 - 4.0 * std::f64::consts::PI).abs() < 1e-4,
            "{size}"
        );
    }
}

#[test]
fn face_matrices_project_cube_directions_onto_face_coordinates() {
    let p = [1.0, -2.0, 0.5];
    for face in 0..FACE_COUNT {
        let m = cube_face_view_projection(face, p, 0.1, 100.0);
        for &(u, v) in &[(0.5, 0.5), (0.2, 0.7), (0.9, 0.1)] {
            let d = cube_direction(face, u, v);
            let q = add(p, scale(d, 3.0));
            let clip: [f32; 4] = std::array::from_fn(|r| {
                (0..4)
                    .map(|c| m[c * 4 + r] * [q[0], q[1], q[2], 1.0][c])
                    .sum()
            });
            let (x, y, z) = (clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]);
            assert!(clip[3] > 0.0);
            assert!((x - (2.0 * u - 1.0)).abs() < 1e-4, "face {face} x {x}");
            assert!((y - (1.0 - 2.0 * v)).abs() < 1e-4, "face {face} y {y}");
            assert!((0.0..1.0).contains(&z));
        }
    }
}

#[test]
fn uniform_environment_passes_the_furnace() {
    let cube = EnvironmentCube::uniform(16, [0.7, 1.1, 2.0]).unwrap();
    let baked = BakedEnvironment::bake_with(&cube, 5, 64);
    for n in [[0.0, 1.0, 0.0], [0.6, -0.8, 0.0], [0.0, 0.0, -1.0]] {
        assert!(close(baked.irradiance.irradiance(n), [0.7, 1.1, 2.0], 1e-4));
        for r in [0.0, 0.3, 1.0] {
            assert!(close(baked.specular.sample(n, r), [0.7, 1.1, 2.0], 1e-4));
        }
    }
    // A white Lambert surface under unit radiance reflects exactly one.
    let reference = EnvironmentReference {
        distant: BakedEnvironment::bake_with(
            &EnvironmentCube::uniform(8, [1.0; 3]).unwrap(),
            4,
            32,
        ),
        probes: Vec::new(),
        intensity: 1.0,
    };
    let frame = ShadingFrame {
        normal: [0.0, 1.0, 0.0],
        clearcoat_normal: [0.0, 1.0, 0.0],
        view: normalize([0.3, 1.0, 0.0]),
    };
    let s = SurfaceSample {
        base_color: [1.0; 3],
        roughness: 0.6,
        ior: 1.0,
        ..SurfaceSample::default()
    };
    let env = reference.ambient([0.0; 3], &frame, s.roughness, 0.1);
    let out = evaluate_ambient(&s, &frame, &env);
    assert!(close(out, [1.0; 3], 2e-3), "{out:?}");
}

#[test]
fn harmonics_reproduce_the_irradiance_of_a_linear_sky() {
    // L(d) = a + b·y has exact irradiance/π = a + (2/3) b·n_y.
    let cube = EnvironmentCube::from_fn(32, |d| [1.0 + 0.5 * d[1]; 3]).unwrap();
    let sh = SphericalHarmonics::project(&cube);
    for ny in [-1.0f32, -0.3, 0.0, 0.5, 1.0] {
        let n = [(1.0 - ny * ny).sqrt(), ny, 0.0];
        let e = sh.irradiance(n)[0];
        assert!((e - (1.0 + ny / 3.0)).abs() < 2e-3, "{ny}: {e}");
    }
}

#[test]
fn harmonics_match_a_brute_force_cosine_integral() {
    let cube = EnvironmentCube::from_fn(32, gradient).unwrap();
    let sh = SphericalHarmonics::project(&cube);
    for n in [
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        normalize([1.0, 0.2, 0.3]),
    ] {
        let mut e = [0.0f64; 3];
        for face in 0..FACE_COUNT {
            for y in 0..32 {
                for x in 0..32 {
                    let d = cube_direction(face, (x as f32 + 0.5) / 32.0, (y as f32 + 0.5) / 32.0);
                    let w = texel_solid_angle(32, x, y) * dot(d, n).max(0.0) / PI;
                    let c = cube.texel(face, x, y);
                    for (s, v) in e.iter_mut().zip(c) {
                        *s += f64::from(v * w);
                    }
                }
            }
        }
        let e = e.map(|v| v as f32);
        // Nine coefficients keep the cosine response within a few percent.
        assert!(
            close(sh.irradiance(n), e, 0.05),
            "{n:?}: {:?} vs {e:?}",
            sh.irradiance(n)
        );
    }
}

#[test]
fn prefiltering_blurs_without_creating_energy() {
    // A small, very bright patch: the estimator converges with enough samples.
    let cube =
        EnvironmentCube::from_fn(64, |d| if d[1] > 0.9 { [40.0; 3] } else { [0.5; 3] }).unwrap();
    let baked = PrefilteredCube::bake(&cube, 4, 2048);
    let mean = cube.mean()[0];
    let mut previous_peak = f32::INFINITY;
    for level in &baked.levels {
        let m = level.mean()[0];
        // Texel-centre quadrature of the blurred lobe on the coarsest grid.
        assert!((m - mean).abs() < 0.05 * mean, "mean {m} vs {mean}");
        let peak = level.texels().iter().map(|c| c[0]).fold(0.0, f32::max);
        assert!(peak <= previous_peak * 1.001);
        previous_peak = peak;
    }
    // The roughest level spreads the patch far from the zenith.
    let side = baked.levels[3].sample([1.0, 0.2, 0.0])[0];
    assert!(side > 0.6, "{side}");
}

#[test]
fn parallax_points_the_lookup_at_the_hit_on_the_box() {
    let probe = ReflectionProbe {
        position: [0.0, 1.0, 0.0],
        box_min: [-2.0, 0.0, -2.0],
        box_max: [2.0, 3.0, 2.0],
        blend_distance: 0.5,
    };
    probe.validate().unwrap();
    // From (1, 1, 0) looking along +X, the wall is hit at (2, 1, 0): seen
    // from the capture position, that is still +X.
    let d = probe.parallax_direction([1.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
    assert!(close(d, [1.0, 0.0, 0.0], 1e-5));
    // Looking up from the same point hits the ceiling at (1, 3, 0).
    let d = probe.parallax_direction([1.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
    assert!(close(d, normalize([1.0, 2.0, 0.0]), 1e-5));
    // Outside the box the direction is left alone, and the weight fades.
    assert_eq!(
        probe.parallax_direction([5.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
        [0.0, 1.0, 0.0]
    );
    assert_eq!(probe.weight([5.0, 1.0, 0.0]), 0.0);
    assert!((probe.weight([1.75, 1.0, 0.0]) - 0.5).abs() < 1e-5);
    assert_eq!(probe.weight([0.0, 1.0, 0.0]), 1.0);
    let w = blend_weights(&[probe, probe], [1.75, 1.0, 0.0]);
    assert!(close([w[0], w[1], w[2]], [0.25, 0.5, 0.25], 1e-5));
    assert!(
        ReflectionProbe {
            position: [9.0, 0.0, 0.0],
            ..probe
        }
        .validate()
        .is_err()
    );
}

#[test]
fn invalid_cubes_and_configurations_are_rejected() {
    assert!(EnvironmentCube::new(3, vec![[0.0; 3]; 54]).is_err());
    assert!(EnvironmentCube::new(2, vec![[0.0; 3]; 23]).is_err());
    assert!(EnvironmentCube::new(1, vec![[f32::NAN, 0.0, 0.0]; 6]).is_err());
    assert!(EnvironmentCube::new(1, vec![[-1.0, 0.0, 0.0]; 6]).is_err());
    let cube = Arc::new(EnvironmentCube::uniform(1, [1.0; 3]).unwrap());
    let probe = ReflectionProbe {
        position: [0.0; 3],
        box_min: [-1.0; 3],
        box_max: [1.0; 3],
        blend_distance: 0.0,
    };
    let mut lighting = EnvironmentLighting::new(EnvironmentSource::Cube(cube.clone()));
    lighting.probes = vec![(probe, cube); MAX_REFLECTION_PROBES + 1];
    assert_eq!(lighting.validate(), Err(MeshError::Capacity));
    lighting.probes.truncate(1);
    lighting.intensity = f32::NAN;
    assert!(lighting.validate().is_err());
}

#[test]
fn half_conversion_rounds_to_nearest() {
    for v in [
        0.0f32, 1.0, 0.1, 2.5, 1.0e-6, 6.0e-5, 1000.5, 65_000.0, 1.0e9,
    ] {
        let back = crate::geometry::half_to_f32(f32_to_half(v));
        let expected = v.min(65_504.0);
        assert!(
            (back - expected).abs() <= expected * 1e-3 + 6.0e-8,
            "{v} -> {back}"
        );
    }
}

#[test]
fn gpu_bake_matches_the_cpu_reference() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the environment bake comparison");
        return;
    };
    let mut baker = EnvironmentBaker::new(context).unwrap();
    // Hardware cube addressing agrees with `cube_direction` on every face.
    let axes = EnvironmentCube::from_fn(CUBE_SIZE, |d| d.map(|c| 1.0 + c)).unwrap();
    let mirror = baker.bake(&axes).unwrap().specular.levels.remove(0);
    for (a, b) in mirror.texels().iter().zip(axes.texels()) {
        assert!(close(*a, *b, 2e-3), "{a:?} vs {b:?}");
    }
    let cube = EnvironmentCube::from_fn(CUBE_SIZE, gradient).unwrap();
    let gpu = baker.bake(&cube).unwrap();
    let cpu = BakedEnvironment::bake(&cube).unwrap();
    // The production recipe keeps the mean radiance of a sky-like environment.
    let mean = cube.mean();
    for level in &cpu.specular.levels {
        assert!(
            close(level.mean(), mean, 0.02),
            "{:?} vs {mean:?}",
            level.mean()
        );
    }
    for (k, (g, c)) in gpu
        .irradiance
        .coefficients
        .iter()
        .zip(&cpu.irradiance.coefficients)
        .enumerate()
    {
        assert!(
            (0..3).all(|i| (g[i] - c[i]).abs() < 2e-3 + 2e-3 * c[i].abs()),
            "{k}: {g:?} {c:?}"
        );
    }
    for (level, (g, c)) in gpu
        .specular
        .levels
        .iter()
        .zip(&cpu.specular.levels)
        .enumerate()
    {
        assert_eq!(g.size(), c.size());
        let mut worst = 0.0f32;
        for (a, b) in g.texels().iter().zip(c.texels()) {
            for (x, y) in a.iter().zip(b) {
                worst = worst.max((x - y).abs() / (0.05 + y));
            }
        }
        assert!(worst < 0.03, "level {level}: worst relative error {worst}");
    }
}
