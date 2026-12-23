//! Required pixel qualification of temporal anti-aliasing and reconstruction.
//!
//! A white slanted square on black is drawn in clip space through a developed
//! renderer with fixed exposure, so every pixel's coverage of the square is
//! known analytically. Read-back display values are converted back to
//! coverage through the CPU development reference and compared with the
//! exact coverage. The checks cover: unchanged images when the resolve is
//! off or switched off again; the pass plan; edge error against the aliased
//! image; object motion and camera motion reprojected without trails (and
//! the trail left when the motion is withheld); reconstruction from half and
//! three-quarter internal resolution against the plain upscaled image;
//! history kept across render scale changes; history reset; sharpening; and
//! fail-closed errors. A missing adapter is an error.
use extrem_gpu::{
    FramePass, MeshData, MeshDraw, MeshError, MeshLight, MeshRenderer, MeshVertex, Metering,
    Particle, ParticleKind, PostProcess, TemporalSettings, Weather,
};
use std::process::ExitCode;
use std::sync::Arc;

const W: u32 = 128;
const H: u32 = 96;
const FRAMES: usize = 48;

type Mat = [f32; 16];

fn translation(x: f32, y: f32) -> Mat {
    [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, 0., 1.]
}

fn development() -> PostProcess {
    PostProcess {
        metering: Metering::Manual { stops: 0.0 },
        glow: 0.0,
        dither: false,
        ..PostProcess::default()
    }
}

fn settings() -> TemporalSettings {
    TemporalSettings {
        sharpness: 0.0,
        phases: 16,
        ..TemporalSettings::default()
    }
}

/// Corners of the slanted square in clip space, counter-clockwise.
fn corners() -> [[f32; 2]; 4] {
    let (s, c) = 0.3f32.sin_cos();
    let h = 0.45;
    [[-h, -h], [h, -h], [h, h], [-h, h]].map(|[x, y]| [x * c - y * s, (x * s + y * c) * 1.2])
}

fn square() -> Arc<MeshData> {
    let vertices = corners().map(|[x, y]| MeshVertex {
        position: [x, y, 0.5],
        color: [1.0; 3],
    });
    MeshData::new(vertices.to_vec(), vec![0, 1, 2, 0, 2, 3]).expect("valid square")
}

fn light() -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 0.0, 1.0],
        color: [1.0; 3],
        intensity: 0.6,
        ambient: 0.0,
        specular_intensity: 0.0,
    }
}

/// Exact coverage of every output pixel by the square shifted by `offset`
/// clip units, from 16 x 16 samples per pixel.
fn coverage(offset: [f32; 2]) -> Vec<f32> {
    let points = corners().map(|[x, y]| {
        [
            (x + offset[0] + 1.0) * 0.5 * W as f32,
            (1.0 - (y + offset[1])) * 0.5 * H as f32,
        ]
    });
    let inside = |p: [f32; 2]| {
        (0..4).all(|i| {
            let a = points[i];
            let b = points[(i + 1) % 4];
            // Pixel Y points down, so the winding flips sign.
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) <= 0.0
        })
    };
    let n = 16;
    let mut out = Vec::with_capacity((W * H) as usize);
    for y in 0..H {
        for x in 0..W {
            let mut hits = 0;
            for sy in 0..n {
                for sx in 0..n {
                    let p = [
                        x as f32 + (sx as f32 + 0.5) / n as f32,
                        y as f32 + (sy as f32 + 0.5) / n as f32,
                    ];
                    hits += usize::from(inside(p));
                }
            }
            out.push(hits as f32 / (n * n) as f32);
        }
    }
    out
}

/// Converts display bytes back to coverage of a surface of radiance `full`.
struct Decoder {
    table: Vec<u8>,
}

impl Decoder {
    fn new(full: f32) -> Self {
        let post = development();
        let table = (0..=1024)
            .map(|i| {
                let c = i as f32 / 1024.0;
                (post.develop_reference([c * full; 3], 1.0)[1] * 255.0).round() as u8
            })
            .collect();
        Self { table }
    }

    fn coverage(&self, code: u8) -> f32 {
        let lo = self.table.iter().position(|&t| t >= code).unwrap_or(1024);
        let hi = self.table.iter().rposition(|&t| t <= code).unwrap_or(0);
        if lo > hi {
            return lo as f32 / 1024.0;
        }
        (lo + hi) as f32 / 2048.0
    }

    fn image(&self, rgba: &[u8]) -> Vec<f32> {
        rgba.chunks_exact(4).map(|p| self.coverage(p[1])).collect()
    }
}

/// Radiance of the square's interior, found from the developed value of a
/// fully covered pixel without the resolve.
fn interior_radiance(code: u8) -> f32 {
    let post = development();
    let (mut lo, mut hi) = (0.0f32, 64.0f32);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if post.develop_reference([mid; 3], 1.0)[1] * 255.0 < f32::from(code) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

struct Error {
    /// Mean absolute coverage error over partly covered pixels.
    edge: f32,
    /// Largest coverage seen more than two pixels outside the square.
    outside: f32,
    /// Largest coverage deficit more than two pixels inside the square.
    inside: f32,
}

fn near(truth: &[f32], x: i32, y: i32, test: impl Fn(f32) -> bool) -> bool {
    (-2..=2).any(|dy| {
        (-2..=2).any(|dx| {
            let (px, py) = (x + dx, y + dy);
            px >= 0
                && py >= 0
                && px < W as i32
                && py < H as i32
                && test(truth[(py * W as i32 + px) as usize])
        })
    })
}

fn measure(estimate: &[f32], truth: &[f32]) -> Error {
    let (mut sum, mut count, mut outside, mut inside) = (0.0, 0, 0.0f32, 0.0f32);
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            let i = (y * W as i32 + x) as usize;
            let any_in = near(truth, x, y, |c| c > 0.0);
            let any_out = near(truth, x, y, |c| c < 1.0);
            let e = estimate[i];
            if truth[i] > 0.0 && truth[i] < 1.0 {
                sum += (e - truth[i]).abs();
                count += 1;
            }
            match (any_in, any_out) {
                (false, _) => outside = outside.max(e),
                (true, false) => inside = inside.max(1.0 - e),
                (true, true) => {}
            }
        }
    }
    Error {
        edge: sum / count.max(1) as f32,
        outside,
        inside,
    }
}

struct Fixture {
    renderer: MeshRenderer,
}

impl Fixture {
    fn new() -> Result<Self, String> {
        let mut renderer =
            MeshRenderer::headless_developed(W, H, development()).map_err(|e| e.to_string())?;
        renderer
            .set_background([0.0; 3])
            .map_err(|e| e.to_string())?;
        Ok(Self { renderer })
    }

    /// Draws the square moved by `object` clip units, seen by a camera moved
    /// by `camera` clip units. `previous_object` describes the motion.
    fn frame(
        &mut self,
        camera: [f32; 2],
        object: [f32; 2],
        previous_object: Option<[f32; 2]>,
    ) -> Result<Vec<u8>, String> {
        let draw = MeshDraw {
            mesh: square(),
            model: translation(object[0], object[1]),
            color: [1.0; 4],
            shininess: 0.0,
        };
        let previous: Vec<Mat> = previous_object
            .map(|p| translation(p[0], p[1]))
            .into_iter()
            .collect();
        self.renderer
            .render_with_motion(
                Some(translation(-camera[0], -camera[1])),
                [0.0; 3],
                light(),
                &[draw],
                &[],
                &previous,
            )
            .map_err(|e| e.to_string())?;
        self.renderer.read_rgba().map_err(|e| e.to_string())
    }

    fn still(&mut self, frames: usize) -> Result<Vec<u8>, String> {
        let mut image = Vec::new();
        for _ in 0..frames {
            image = self.frame([0.0; 2], [0.0; 2], Some([0.0; 2]))?;
        }
        Ok(image)
    }

    fn temporal(&mut self, settings: TemporalSettings) -> Result<(), String> {
        self.renderer
            .set_temporal(Some(settings))
            .map_err(|e| e.to_string())
    }
}

fn check(ok: bool, message: String) -> Result<(), String> {
    if ok {
        println!("PASS {message}");
        Ok(())
    } else {
        Err(format!("FAIL {message}"))
    }
}

/// Clip units per output pixel along X and Y.
fn pixel() -> [f32; 2] {
    [2.0 / W as f32, 2.0 / H as f32]
}

fn run() -> Result<(), String> {
    let mut plain = Fixture::new()?;
    println!("adapter={}", plain.renderer.adapter_description());
    let aliased = plain.still(1)?;
    let centre = ((H / 2 * W + W / 2) * 4 + 1) as usize;
    let radiance = interior_radiance(aliased[centre]);
    let decoder = Decoder::new(radiance);
    let truth = coverage([0.0; 2]);
    let baseline = measure(&decoder.image(&aliased), &truth);
    check(
        baseline.edge > 0.15 && baseline.outside < 0.01 && baseline.inside < 0.01,
        format!(
            "aliased reference: interior code {} radiance {radiance:.4}, edge error {:.4}, outside {:.4}, inside deficit {:.4}",
            aliased[centre], baseline.edge, baseline.outside, baseline.inside
        ),
    )?;

    // Off, then on, then off again: the image returns bit for bit.
    let mut toggled = Fixture::new()?;
    let before = toggled.still(1)?;
    toggled.temporal(settings())?;
    let resolved = toggled.still(FRAMES)?;
    let passes = toggled.renderer.last_frame_passes().to_vec();
    toggled
        .renderer
        .set_temporal(None)
        .map_err(|e| e.to_string())?;
    let after = toggled.still(1)?;
    check(
        before == aliased && after == aliased,
        "resolve off leaves the developed image bit-identical, before and after use".into(),
    )?;
    check(
        passes
            == [
                FramePass::GeometryPrepass,
                FramePass::Opaque,
                FramePass::TemporalResolve,
                FramePass::Lens,
            ],
        format!("plan {passes:?}"),
    )?;

    let still = measure(&decoder.image(&resolved), &truth);
    check(
        still.edge < 0.45 * baseline.edge
            && still.edge < 0.09
            && still.outside < 0.08
            && still.inside < 0.08,
        format!(
            "static edges: error {:.4} vs aliased {:.4}, far outside {:.3}, far inside deficit {:.3}",
            still.edge, baseline.edge, still.outside, still.inside
        ),
    )?;

    // Object motion of 1.3 px per frame to the right, 0.4 px down.
    let step = [1.3 * pixel()[0], -0.4 * pixel()[1]];
    let at = |i: usize| [step[0] * i as f32 - 0.3, step[1] * i as f32 + 0.1];
    let mut moving = Fixture::new()?;
    moving.temporal(settings())?;
    let mut image = Vec::new();
    for i in 0..FRAMES {
        let previous = if i == 0 { at(0) } else { at(i - 1) };
        image = moving.frame([0.0; 2], at(i), Some(previous))?;
    }
    let moved_truth = coverage(at(FRAMES - 1));
    let moved = measure(&decoder.image(&image), &moved_truth);
    let mut blind = Fixture::new()?;
    blind.temporal(settings())?;
    for i in 0..FRAMES {
        // No previous models: every draw claims to be static.
        image = blind.frame([0.0; 2], at(i), None)?;
    }
    let unaware = measure(&decoder.image(&image), &moved_truth);
    check(
        moved.edge < 0.7 * baseline.edge && moved.outside < 0.1 && moved.inside < 0.1,
        format!(
            "object motion: error {:.4}, trail {:.3}, interior deficit {:.3}",
            moved.edge, moved.outside, moved.inside
        ),
    )?;
    check(
        unaware.edge > moved.edge,
        format!(
            "withheld object motion degrades edges: {:.4} > {:.4} (trail {:.3})",
            unaware.edge, moved.edge, unaware.outside
        ),
    )?;

    // Camera pan of 0.9 px per frame to the left, the square at rest.
    let pan = |i: usize| [-0.9 * pixel()[0] * i as f32, 0.6 * pixel()[1] * i as f32];
    let mut panning = Fixture::new()?;
    panning.temporal(settings())?;
    for i in 0..FRAMES {
        image = panning.frame(pan(i), [0.0; 2], Some([0.0; 2]))?;
    }
    let p = pan(FRAMES - 1);
    let panned = measure(&decoder.image(&image), &coverage([-p[0], -p[1]]));
    check(
        panned.edge < 0.75 * baseline.edge && panned.outside < 0.1 && panned.inside < 0.1,
        format!(
            "camera motion: error {:.4}, trail {:.3}, interior deficit {:.3}",
            panned.edge, panned.outside, panned.inside
        ),
    )?;

    // Reconstruction from reduced internal resolutions.
    for scale in [0.75f32, 0.5] {
        let (rw, rh) = (
            (W as f32 * scale).floor() as u32,
            (H as f32 * scale).floor() as u32,
        );
        let mut low =
            MeshRenderer::headless_developed(rw, rh, development()).map_err(|e| e.to_string())?;
        low.set_background([0.0; 3]).map_err(|e| e.to_string())?;
        let draw = MeshDraw {
            mesh: square(),
            model: translation(0.0, 0.0),
            color: [1.0; 4],
            shininess: 0.0,
        };
        low.render_lit(Some(translation(0.0, 0.0)), [0.0; 3], light(), &[draw])
            .map_err(|e| e.to_string())?;
        let small = decoder.image(&low.read_rgba().map_err(|e| e.to_string())?);
        // Plain upscale: each output pixel takes the internal pixel under its centre.
        let upscaled: Vec<f32> = (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| {
                let sx = (((x as f32 + 0.5) * rw as f32 / W as f32) as u32).min(rw - 1);
                let sy = (((y as f32 + 0.5) * rh as f32 / H as f32) as u32).min(rh - 1);
                small[(sy * rw + sx) as usize]
            })
            .collect();
        let naive = measure(&upscaled, &truth);
        let mut scaled = Fixture::new()?;
        scaled.temporal(TemporalSettings {
            render_scale: scale,
            ..settings()
        })?;
        let image = scaled.still(FRAMES)?;
        let extent = scaled.renderer.render_extent();
        let rebuilt = measure(&decoder.image(&image), &truth);
        check(
            extent == (rw, rh)
                && rebuilt.edge < 0.6 * naive.edge
                && rebuilt.outside < 0.1
                && rebuilt.inside < 0.1,
            format!(
                "internal {rw}x{rh} ({scale}): error {:.4} vs plain upscale {:.4}, outside {:.3}, inside deficit {:.3}",
                rebuilt.edge, naive.edge, rebuilt.outside, rebuilt.inside
            ),
        )?;
        let depth = scaled.renderer.read_depth();
        check(
            depth == Err(MeshError::ReadbackUnavailable),
            format!("no output depth at {scale}: {:?}", depth.err()),
        )?;
    }

    // A dynamic resolution controller lowers then restores the scale.
    let mut dynamic = Fixture::new()?;
    dynamic.temporal(settings())?;
    dynamic.still(FRAMES)?;
    let mut worst = 0.0f32;
    for (frame, scale) in [0.9f32, 0.8, 0.7, 0.6, 0.5, 0.6, 0.8, 1.0]
        .into_iter()
        .enumerate()
    {
        dynamic.temporal(TemporalSettings {
            render_scale: scale,
            ..settings()
        })?;
        let image = dynamic.still(1)?;
        let e = measure(&decoder.image(&image), &truth);
        worst = worst.max(e.edge);
        if e.outside > 0.1 || e.inside > 0.1 {
            return Err(format!(
                "FAIL scale change {frame} ({scale}) leaks: outside {:.3}, inside {:.3}",
                e.outside, e.inside
            ));
        }
    }
    check(
        worst < 0.6 * baseline.edge,
        format!("history kept across eight scale changes: worst edge error {worst:.4}"),
    )?;

    // The same controller while the camera pans: camera history survives
    // each new internal extent, so the retained image stays aligned.
    let mut moving_scale = Fixture::new()?;
    moving_scale.temporal(settings())?;
    let scales = [0.9f32, 0.8, 0.7, 0.6, 0.5, 0.6, 0.8, 1.0];
    let mut worst_moving = 0.0f32;
    for i in 0..FRAMES + scales.len() {
        if i >= FRAMES {
            moving_scale.temporal(TemporalSettings {
                render_scale: scales[i - FRAMES],
                ..settings()
            })?;
        }
        let image = moving_scale.frame(pan(i), [0.0; 2], Some([0.0; 2]))?;
        if i >= FRAMES {
            let p = pan(i);
            let e = measure(&decoder.image(&image), &coverage([-p[0], -p[1]]));
            worst_moving = worst_moving.max(e.edge);
            if e.outside > 0.1 || e.inside > 0.1 {
                return Err(format!(
                    "FAIL panning scale change {} leaks: outside {:.3}, inside {:.3}",
                    i - FRAMES,
                    e.outside,
                    e.inside
                ));
            }
        }
    }
    check(
        worst_moving < 0.85 * baseline.edge,
        format!("camera motion across eight scale changes: worst edge error {worst_moving:.4}"),
    )?;

    // A jump with a reset leaves nothing of the previous position.
    let mut cut = Fixture::new()?;
    cut.temporal(settings())?;
    cut.still(FRAMES)?;
    cut.renderer.reset_temporal_history();
    let jump = [0.3, 0.0];
    let image = cut.frame([0.0; 2], jump, Some(jump))?;
    let after_cut = measure(&decoder.image(&image), &coverage(jump));
    check(
        after_cut.outside < 0.01 && after_cut.inside < 0.01,
        format!(
            "reset: first frame after a cut keeps no trail ({:.3}) and a full interior (deficit {:.3})",
            after_cut.outside, after_cut.inside
        ),
    )?;

    // Sharpening raises the edge slope and leaves flat areas alone.
    let mut sharp = Fixture::new()?;
    sharp.temporal(TemporalSettings {
        sharpness: 1.0,
        ..settings()
    })?;
    let crisp = sharp.still(FRAMES)?;
    let slope = |image: &[u8]| -> u32 {
        image
            .chunks_exact(4)
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| u32::from(w[0][1].abs_diff(w[1][1])))
            .sum()
    };
    let flat_same = [(W / 2, H / 2), (2, 2), (W - 3, H - 3)]
        .iter()
        .all(|&(x, y)| {
            let i = ((y * W + x) * 4 + 1) as usize;
            crisp[i].abs_diff(resolved[i]) <= 1
        });
    check(
        slope(&crisp) > slope(&resolved) && flat_same,
        format!(
            "sharpening: horizontal variation {} > {}, flat areas unchanged",
            slope(&crisp),
            slope(&resolved)
        ),
    )?;

    // A fast snowflake has no motion vectors: the reactivity mask keeps it at
    // full strength where it is and leaves no trail where it was.
    let ember = |i: usize| Particle {
        position: [-0.9 + 0.05 * i as f32, 0.78, 0.4],
        radius: 0.08,
        kind: ParticleKind::Snow,
        age: 0.3,
        phase: 0.5,
        opacity: 1.0,
    };
    let calm = Weather {
        seconds: 1.0,
        rain: 0.0,
        wind: 0.0,
        flame: [0.0; 3],
        intensity: 0.0,
    };
    let mut sparks = Fixture::new()?;
    sparks.temporal(settings())?;
    let mut reference = Fixture::new()?;
    let (mut lit, mut plain_lit) = (Vec::new(), Vec::new());
    for i in 0..FRAMES / 2 {
        for f in [&mut sparks, &mut reference] {
            f.renderer
                .set_weather(Some(calm), &[], &[ember(i)])
                .map_err(|e| e.to_string())?;
        }
        lit = sparks.frame([0.0; 2], [0.0; 2], Some([0.0; 2]))?;
        plain_lit = reference.frame([0.0; 2], [0.0; 2], Some([0.0; 2]))?;
    }
    let green = |image: &[u8], i: usize| u32::from(image[i * 4 + 1]);
    let region: Vec<usize> = (0..(W * H) as usize)
        .filter(|&i| truth[i] == 0.0 && green(&plain_lit, i) > 24)
        .collect();
    let kept: u32 = region.iter().map(|&i| green(&lit, i)).sum();
    let wanted: u32 = region.iter().map(|&i| green(&plain_lit, i)).sum();
    let fidelity = kept as f32 / wanted.max(1) as f32;
    // Far from the square and from the ember's current footprint.
    let trail = (0..H as i32)
        .flat_map(|y| (0..W as i32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            !near(&truth, x, y, |c| c > 0.0)
                && !(-3..=3).any(|dy| {
                    (-3..=3).any(|dx| {
                        let (px, py) = (x + dx, y + dy);
                        px >= 0
                            && py >= 0
                            && px < W as i32
                            && py < H as i32
                            && green(&plain_lit, (py * W as i32 + px) as usize) > 0
                    })
                })
        })
        .map(|(x, y)| green(&lit, (y * W as i32 + x) as usize))
        .max()
        .unwrap_or(0);
    check(
        !region.is_empty() && fidelity > 0.8 && trail <= 2,
        format!(
            "moving particle: {} px kept at {:.0} % of the plain image, trail code {trail}",
            region.len(),
            100.0 * fidelity
        ),
    )?;

    // Errors fail closed.
    let mut direct = MeshRenderer::headless(W, H).map_err(|e| e.to_string())?;
    let refused = direct.set_temporal(Some(settings()));
    let mut developed = Fixture::new()?;
    let invalid = developed.renderer.set_temporal(Some(TemporalSettings {
        render_scale: 0.25,
        ..settings()
    }));
    check(
        refused == Err(MeshError::InvalidColor)
            && invalid == Err(MeshError::InvalidColor)
            && developed.renderer.temporal().is_none()
            && developed.renderer.last_jitter() == [0.0, 0.0],
        "direct renderers and invalid settings are refused".into(),
    )?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("temporal qualification passed");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
