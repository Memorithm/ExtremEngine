#![allow(clippy::needless_range_loop)]
use super::reference::*;
use super::*;

fn noon() -> PhysicalSky {
    let s = (60f32).to_radians();
    PhysicalSky::earth([0.0, s.sin(), s.cos()])
}

fn rel(a: f32, b: f32) -> f32 {
    (a - b).abs() / b.abs().max(1e-6)
}

#[test]
fn clear_air_transmittance_matches_optical_depth() {
    let m = AtmosphereModel::earth();
    let r = m.bottom_radius_km;
    let t = transmittance_direct(&m, r, 1.0, 400);
    // Vertical optical depth: σ·H for the exponential layers plus the
    // triangular ozone layer of area σ·half width.
    for c in 0..3 {
        let tau = m.rayleigh_scattering[c] * m.rayleigh_scale_height_km
            + (m.mie_scattering + m.mie_absorption) * m.mie_scale_height_km
            + m.ozone_absorption[c] * m.ozone_half_width_km;
        assert!(
            rel(t[c], (-tau).exp()) < 2e-3,
            "{c}: {} vs {}",
            t[c],
            (-tau).exp()
        );
    }
    assert!(
        t[2] < t[1] && t[1] < t[0],
        "blue is extinguished first: {t:?}"
    );
    // Grazing sunlight is reddened far more strongly.
    let low = transmittance_direct(&m, r + 0.002, 0.02, 400);
    assert!(low[0] > 4.0 * low[2], "{low:?}");
}

#[test]
fn phase_functions_are_normalised() {
    let n = 20_000;
    let (mut r, mut mie) = (0.0, 0.0);
    for i in 0..n {
        let c = -1.0 + 2.0 * (i as f32 + 0.5) / n as f32;
        r += rayleigh_phase(c) * 2.0 * std::f32::consts::PI * 2.0 / n as f32;
        mie += mie_phase(0.8, c) * 2.0 * std::f32::consts::PI * 2.0 / n as f32;
    }
    assert!(rel(r, 1.0) < 1e-3 && rel(mie, 1.0) < 2e-2, "{r} {mie}");
}

#[test]
fn table_parameterisations_round_trip() {
    let m = AtmosphereModel::earth();
    for &(r, mu) in &[(6360.5, 0.3), (6400.0, -0.1), (6459.0, 0.95)] {
        let uv = transmittance_uv(&m, TRANSMITTANCE_SIZE, r, mu);
        let direct = transmittance_direct(&m, r, mu, 200);
        let tables = Tables::new(&m);
        let lut = tables.transmittance.sample(uv);
        for c in 0..3 {
            assert!(
                (lut[c] - direct[c]).abs() < 4e-3,
                "{r} {mu}: {lut:?} {direct:?}"
            );
        }
    }
    let r = 6360.2;
    for &(e, a) in &[(-0.4f32, 0.3f32), (0.0, 1.0), (0.01, 2.0), (1.2, 3.0)] {
        let uv = view_uv(&m, VIEW_SIZE, r, e, a);
        let (e2, a2) = view_angles(&m, VIEW_SIZE, r, uv);
        assert!(
            (e - e2).abs() < 1e-4 && (a - a2).abs() < 1e-4,
            "{e} {a} {e2} {a2}"
        );
    }
}

#[test]
fn clear_sky_colour_and_photometry() {
    let sky = noon();
    let tables = Tables::coarse(&sky.model);
    let r = sky.eye_radius_km(0.0);
    let mu = sky.sun_direction[1];
    let zenith = tables.radiance(r, mu, 1.5, 3.0, sky.sun_illuminance_lux, 32);
    let horizon = tables.radiance(r, mu, 0.02, 3.0, sky.sun_illuminance_lux, 32);
    assert!(zenith[2] > 1.5 * zenith[0], "zenith is blue: {zenith:?}");
    assert!(
        horizon[2] / horizon[0] < zenith[2] / zenith[0],
        "the horizon is paler than the zenith: {horizon:?} {zenith:?}"
    );
    // Daylight sky luminance spans a few thousand cd/m².
    let l = luminance(zenith);
    assert!((1_000.0..12_000.0).contains(&l), "{l}");

    let state = sky.evaluate(0.0).unwrap();
    let direct = luminance(state.direct_illuminance);
    let diffuse = luminance(state.sky_illuminance);
    assert!((70_000.0..105_000.0).contains(&direct), "{direct}");
    assert!((8_000.0..30_000.0).contains(&diffuse), "{diffuse}");
    // Bright sunlight meters close to the sunny-day rule of EV100 15.
    assert!((14.5..16.5).contains(&state.ev100), "{}", state.ev100);
    let light = state.light(&sky, crate::MeshLight::default());
    light.validate().unwrap();
    // Mid-grey ground under sun and sky lands near 18 % after exposure.
    let grey = 0.18 * (direct + diffuse) / std::f32::consts::PI * state.exposure;
    assert!((0.08..0.2).contains(&grey), "{grey}");
}

#[test]
fn sunset_and_night_follow_the_sun() {
    let mut sky = noon();
    let low = (2f32).to_radians();
    sky.sun_direction = [0.0, low.sin(), low.cos()];
    let state = sky.evaluate(0.0).unwrap();
    let t = state.sun_transmittance;
    assert!(t[0] > 2.0 * t[2], "{t:?}");
    let noon_ev = noon().evaluate(0.0).unwrap().ev100;
    assert!(state.ev100 < noon_ev - 2.0);
    sky.sun_direction = [0.0, -0.3f32.sin(), 0.3f32.cos()];
    let night = sky.evaluate(0.0).unwrap();
    assert_eq!(night.sun_transmittance, [0.0; 3]);
    assert_eq!(luminance(night.direct_illuminance), 0.0);
    assert_eq!(night.ev100, *EV100_RANGE.start());
}

#[test]
fn exposure_and_inputs_fail_closed() {
    assert!(rel(exposure_from_ev100(0.0), 1.0 / 1.2) < 1e-6);
    assert!(rel(ev100_from_luminance(12.5 / 100.0 * 1024.0), 10.0) < 1e-5);
    let ok = noon();
    ok.validate().unwrap();
    let mut bad = vec![
        PhysicalSky {
            sun_direction: [0.0; 3],
            ..ok
        },
        PhysicalSky {
            sun_illuminance_lux: f32::NAN,
            ..ok
        },
        PhysicalSky {
            exposure: Exposure::Manual { ev100: 40.0 },
            ..ok
        },
        PhysicalSky {
            aerial_range_km: 0.0,
            ..ok
        },
        PhysicalSky {
            metres_per_unit: f32::INFINITY,
            ..ok
        },
    ];
    for f in [
        |m: &mut AtmosphereModel| m.top_radius_km = m.bottom_radius_km,
        |m: &mut AtmosphereModel| m.mie_anisotropy = 1.0,
        |m: &mut AtmosphereModel| m.rayleigh_scattering[1] = -1.0,
        |m: &mut AtmosphereModel| m.ground_albedo[0] = f32::NAN,
        |m: &mut AtmosphereModel| m.mie_scale_height_km = 0.0,
    ] {
        let mut s = ok;
        f(&mut s.model);
        bad.push(s);
    }
    for s in bad {
        assert!(s.validate().is_err(), "{s:?}");
        assert!(s.evaluate(0.0).is_err());
    }
    assert!(ok.evaluate(f32::NAN).is_err());
}

// --- GPU tables against the CPU reference -------------------------------

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (bits >> 10) & 0x1f;
    let frac = (bits & 0x3ff) as f32;
    sign * match exp {
        0 => frac * (-24f32).exp2(),
        31 => f32::INFINITY,
        e => (1.0 + frac / 1024.0) * (e as f32 - 15.0).exp2(),
    }
}

fn read(ctx: &crate::GpuContext, texture: &wgpu::Texture) -> Vec<[f32; 4]> {
    let size = texture.size();
    let row = (size.width * 8).div_ceil(256) * 256;
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * size.height * size.depth_or_array_layers) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    ctx.queue().submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let data = slice.get_mapped_range().unwrap();
    let mut out = Vec::new();
    for z in 0..size.depth_or_array_layers {
        for y in 0..size.height {
            let start = ((z * size.height + y) * row) as usize;
            for x in 0..size.width as usize {
                let p = &data[start + x * 8..start + x * 8 + 8];
                out.push(std::array::from_fn(|i| {
                    half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]]))
                }));
            }
        }
    }
    out
}

fn close(gpu: f32, cpu: f32, what: &str) {
    // Half-float storage keeps about three significant digits.
    assert!(
        (gpu - cpu).abs() <= 0.03 * cpu.abs() + 2e-4,
        "{what}: gpu {gpu} cpu {cpu}"
    );
}

#[test]
fn gpu_tables_match_the_cpu_reference() {
    let Ok(ctx) = crate::GpuContext::headless() else {
        eprintln!("no GPU adapter: skipping the table comparison");
        return;
    };
    let mut sky = noon();
    let low = (8f32).to_radians();
    sky.sun_direction = [0.6 * low.cos(), low.sin(), 0.8 * low.cos()];
    sky.exposure = Exposure::Manual { ev100: 14.0 };
    let state = sky.evaluate(0.0).unwrap();
    let mut tables = gpu::SkyTables::new(ctx.device());
    tables.update(ctx.device(), ctx.queue(), state.uniforms(&sky, 0.0));
    let cpu = Tables::new(&sky.model);
    let transmittance = read(&ctx, &tables.transmittance);
    for (i, (g, c)) in transmittance
        .iter()
        .zip(&cpu.transmittance.texels)
        .enumerate()
    {
        for ch in 0..3 {
            close(g[ch], c[ch], &format!("transmittance texel {i}"));
        }
    }
    let scatter = read(&ctx, &tables.scatter);
    for (i, (g, c)) in scatter.iter().zip(&cpu.scatter.texels).enumerate() {
        for ch in 0..3 {
            close(g[ch], c[ch], &format!("scatter texel {i}"));
        }
    }
    let r = sky.eye_radius_km(0.0);
    let mu = sky.sun_direction[1];
    let e = sky.sun_illuminance_lux * state.exposure;
    let view = read(&ctx, &tables.view_texture);
    for y in (0..VIEW_SIZE[1]).step_by(7) {
        for x in (0..VIEW_SIZE[0]).step_by(11) {
            let c = cpu.view_texel(r, mu, e, x, y);
            let g = view[y * VIEW_SIZE[0] + x];
            for ch in 0..3 {
                close(g[ch], c[ch], &format!("view texel {x},{y}"));
            }
        }
    }
    let aerial = read(&ctx, &tables.aerial_texture);
    let [w, h, d] = AERIAL_SIZE;
    for z in (0..d).step_by(5) {
        for y in (0..h).step_by(3) {
            for x in (0..w).step_by(5) {
                let c = cpu.aerial_texel(r, mu, e, sky.aerial_range_km, x, y, z);
                let g = aerial[(z * h + y) * w + x];
                for ch in 0..4 {
                    close(g[ch], c[ch], &format!("aerial texel {x},{y},{z}"));
                }
            }
        }
    }
}
