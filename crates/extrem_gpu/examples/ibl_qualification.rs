//! Executed checks for image-based lighting on a real adapter.
//!
//! 1. GPU bake (prefiltered levels, harmonics) against the CPU reference.
//! 2. GPU capture of the physical sky against the CPU sky-view capture.
//! 3. Rendered radiance of spheres lit only by an environment against
//!    `EnvironmentReference` + `brdf::evaluate_ambient`.
//! 4. A reflection probe captured by the renderer in a coloured room: the
//!    parallax-corrected reflection on a mirror sphere matches the CPU reference
//!    and differs from the uncorrected lookup.
//! 5. Disabling the mode restores the previous radiance bit for bit.
//! 6. Spheres under the physical sky with and without the mode, written as PPM.
//! 7. Imported glTF spheres (dielectric and metal) lit only by the environment
//!    against the same CPU reference, and their frame restored without it.
//!
//! Usage: `cargo run -p extrem_gpu --example ibl_qualification -- [out-dir]`
use extrem_gpu::brdf::{ShadingFrame, evaluate_ambient};
use extrem_gpu::ibl::{BakedEnvironment, EnvironmentReference, ReflectionProbe};
use extrem_gpu::{
    EnvironmentBaker, EnvironmentCube, EnvironmentLighting, EnvironmentSource, GltfMaterial,
    GpuContext, ImportedDraw, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex, PbrMaterial,
    PhysicalSky, PostProcess, SurfacePattern, SurfaceSample, TexturedGeometry,
};
use extrem_reference::Shape;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Rgb = [f32; 3];

const SIZE: u32 = 192;

fn sub(a: Rgb, b: Rgb) -> Rgb {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Rgb, b: Rgb) -> Rgb {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(v: Rgb) -> Rgb {
    let l = dot(v, v).sqrt();
    v.map(|c| c / l)
}

/// Sky-like environment: bright zenith, pale horizon, dark ground.
fn gradient(d: Rgb) -> Rgb {
    let up = d[1];
    if up >= 0.0 {
        [0.4 + 0.6 * up, 0.6 + 0.6 * up, 1.0 + 1.2 * up]
    } else {
        // Continuous across the horizon, so lookups compare away from edges.
        let t = (-up / 0.3).min(1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let ground = [0.25 + 0.05 * d[0], 0.2, 0.15];
        std::array::from_fn(|i| [0.4, 0.6, 1.0][i] * (1.0 - t) + ground[i] * t)
    }
}

struct Camera {
    position: Rgb,
    right: Rgb,
    up: Rgb,
    forward: Rgb,
    tan: f32,
}

impl Camera {
    fn look(position: Rgb, target: Rgb, fov_y: f32) -> Self {
        let forward = normalize(sub(target, position));
        let right = normalize(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        Self {
            position,
            right,
            up,
            forward,
            tan: (fov_y * 0.5).tan(),
        }
    }

    fn matrix(&self) -> [f32; 16] {
        let (near, far) = (0.05f32, 200.0f32);
        let f = 1.0 / self.tan;
        let (a, b) = (far / (near - far), far * near / (near - far));
        let p = self.position;
        let back = self.forward.map(|c| -c);
        let rows = [
            self.right.map(|c| c * f),
            self.up.map(|c| c * f),
            back.map(|c| c * a),
            self.forward,
        ];
        let w = [
            -dot(self.right, p) * f,
            -dot(self.up, p) * f,
            -dot(back, p) * a + b,
            -dot(self.forward, p),
        ];
        std::array::from_fn(|i| {
            let (col, row) = (i / 4, i % 4);
            if col == 3 { w[row] } else { rows[row][col] }
        })
    }

    /// Ray through the centre of pixel `(x, y)`.
    fn ray(&self, x: u32, y: u32) -> Rgb {
        let sx = (2.0 * (x as f32 + 0.5) / SIZE as f32 - 1.0) * self.tan;
        let sy = (1.0 - 2.0 * (y as f32 + 0.5) / SIZE as f32) * self.tan;
        normalize([0, 1, 2].map(|i| self.forward[i] + self.right[i] * sx + self.up[i] * sy))
    }

    fn pixel(&self, p: Rgb) -> (u32, u32) {
        let d = sub(p, self.position);
        let z = dot(d, self.forward);
        let x = dot(d, self.right) / (z * self.tan);
        let y = dot(d, self.up) / (z * self.tan);
        (
            ((x + 1.0) * 0.5 * SIZE as f32) as u32,
            ((1.0 - y) * 0.5 * SIZE as f32) as u32,
        )
    }
}

fn translation(t: Rgb) -> [f32; 16] {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m[12..15].copy_from_slice(&t);
    m
}

fn mesh(shape: &Shape) -> Result<Arc<MeshData>> {
    let vertices = shape
        .positions
        .iter()
        .map(|&position| MeshVertex {
            position,
            color: [1.0; 3],
        })
        .collect();
    Ok(MeshData::new_with_normals(
        vertices,
        shape.normals.clone(),
        shape.indices.clone(),
    )?)
}

struct Ball {
    centre: Rgb,
    radius: f32,
    base: Rgb,
    metallic: f32,
    roughness: f32,
}

struct Scene {
    draws: Vec<MeshDraw>,
    materials: Vec<Option<PbrMaterial>>,
}

impl Scene {
    fn new() -> Self {
        Self {
            draws: Vec::new(),
            materials: Vec::new(),
        }
    }

    fn add(&mut self, mesh: Arc<MeshData>, at: Rgb, base: Rgb, metallic: f32, roughness: f32) {
        self.draws.push(MeshDraw {
            mesh,
            model: translation(at),
            color: [base[0], base[1], base[2], 1.0],
            shininess: 0.0,
        });
        self.materials.push(Some(PbrMaterial {
            roughness,
            metallic,
            repeat: 1.0,
            pattern: SurfacePattern::Plain,
        }));
    }

    fn ball(&mut self, sphere: &Arc<MeshData>, b: &Ball) {
        self.add(sphere.clone(), b.centre, b.base, b.metallic, b.roughness);
    }
}

fn dark() -> MeshLight {
    MeshLight {
        direction_to_light: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 0.0,
        ambient: 0.0,
        specular_intensity: 0.0,
    }
}

fn radiance_at(r: &[[f32; 4]], x: u32, y: u32) -> Rgb {
    let c = r[(y * SIZE + x) as usize];
    [c[0], c[1], c[2]]
}

fn relative(gpu: Rgb, cpu: Rgb) -> f32 {
    (0..3)
        .map(|i| (gpu[i] - cpu[i]).abs() / (0.02 + cpu[i].abs()))
        .fold(0.0, f32::max)
}

/// Compares rendered radiance with the CPU reference at pixels of each ball.
fn shading_parity(
    label: &str,
    radiance: &[[f32; 4]],
    camera: &Camera,
    balls: &[Ball],
    reference: &EnvironmentReference,
    limit: f32,
) -> Result<f32> {
    let mut worst = 0.0f32;
    for ball in balls {
        // Sphere centre and four points around it, at 55 % of the radius.
        let (cx, cy) = camera.pixel(ball.centre);
        let r = (ball.radius / dot(sub(ball.centre, camera.position), camera.forward) / camera.tan
            * 0.5
            * SIZE as f32
            * 0.55) as i32;
        for (dx, dy) in [(0, 0), (r, 0), (-r, 0), (0, r), (0, -r)] {
            let (x, y) = ((cx as i32 + dx) as u32, (cy as i32 + dy) as u32);
            let d = camera.ray(x, y);
            let oc = sub(camera.position, ball.centre);
            let b = dot(oc, d);
            let c = dot(oc, oc) - ball.radius * ball.radius;
            let t = -b - (b * b - c).max(0.0).sqrt();
            let p = [0, 1, 2].map(|i| camera.position[i] + d[i] * t);
            let n = normalize(sub(p, ball.centre));
            let frame = ShadingFrame {
                normal: n,
                clearcoat_normal: n,
                view: d.map(|c| -c),
            };
            let s = SurfaceSample {
                base_color: ball.base,
                metallic: ball.metallic,
                roughness: ball.roughness,
                ..SurfaceSample::default()
            };
            let env = reference.ambient(p, &frame, ball.roughness, 0.03);
            let cpu = evaluate_ambient(&s, &frame, &env);
            let gpu = radiance_at(radiance, x, y);
            let e = relative(gpu, cpu);
            if std::env::var_os("IBL_TRACE").is_some() {
                eprintln!("{label} ({x},{y}) n={n:?} gpu={gpu:?} cpu={cpu:?} e={e:.4}");
            }
            worst = worst.max(e);
            if e > limit {
                return Err(format!(
                    "{label}: pixel ({x},{y}) GPU {gpu:?} CPU {cpu:?} error {e:.4} > {limit}"
                )
                .into());
            }
        }
    }
    println!("{label}: worst relative radiance error {worst:.4} (limit {limit})");
    Ok(worst)
}

fn write_ppm(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let mut data = format!("P6\n{width} {height}\n255\n").into_bytes();
    for p in rgba.chunks_exact(4) {
        data.extend_from_slice(&p[..3]);
    }
    std::fs::write(path, data)?;
    Ok(())
}

fn manual() -> PostProcess {
    PostProcess {
        metering: extrem_gpu::Metering::Manual { stops: 0.0 },
        glow: 0.0,
        dither: false,
        ..PostProcess::default()
    }
}

fn bake_parity() -> Result<()> {
    let context = GpuContext::headless()?;
    let mut baker = EnvironmentBaker::new(context)?;
    println!("adapter={}", baker.adapter_description());
    let cube = EnvironmentCube::from_fn(extrem_gpu::ibl::CUBE_SIZE, gradient)?;
    let gpu = baker.bake(&cube)?;
    let cpu = BakedEnvironment::bake(&cube)?;
    let mut sh = 0.0f32;
    for (g, c) in gpu
        .irradiance
        .coefficients
        .iter()
        .zip(&cpu.irradiance.coefficients)
    {
        sh = sh.max((0..3).map(|i| (g[i] - c[i]).abs()).fold(0.0, f32::max));
    }
    println!("bake: harmonics max abs error {sh:.5}");
    if sh > 3e-3 {
        return Err("harmonics differ".into());
    }
    for (level, (g, c)) in gpu
        .specular
        .levels
        .iter()
        .zip(&cpu.specular.levels)
        .enumerate()
    {
        let errors: Vec<f32> = g
            .texels()
            .iter()
            .zip(c.texels())
            .map(|(a, b)| relative(*a, *b))
            .collect();
        let worst = errors.iter().copied().fold(0.0, f32::max);
        let mean = errors.iter().sum::<f32>() / errors.len() as f32;
        println!(
            "bake: level {level} ({}²) relative error mean {mean:.4} worst {worst:.4}",
            g.size()
        );
        // The CPU lookup clamps at face edges where the GPU filters across them.
        if worst > 0.05 || mean > 0.01 {
            return Err(format!("prefiltered level {level} differs").into());
        }
    }
    let mean = cube.mean();
    let rough = gpu.specular.levels.last().ok_or("no level")?.mean();
    println!("bake: mean radiance source {mean:?} roughest level {rough:?}");
    if relative(rough, mean) > 0.02 {
        return Err("roughest level does not keep the mean radiance".into());
    }

    let sky = PhysicalSky::earth(normalize([0.4, 0.5, 0.3]));
    let (captured, baked) = baker.bake_physical_sky(&sky, 1.6)?;
    let reference = EnvironmentCube::from_physical_sky(&sky, 1.6, extrem_gpu::ibl::CUBE_SIZE)?;
    let worst = captured
        .texels()
        .iter()
        .zip(reference.texels())
        .map(|(a, b)| relative(*a, *b))
        .fold(0.0, f32::max);
    let up = baked.irradiance.irradiance([0.0, 1.0, 0.0]);
    let down = baked.irradiance.irradiance([0.0, -1.0, 0.0]);
    println!(
        "sky capture: worst relative error {worst:.4}; sky irradiance/π up {up:?} down {down:?}"
    );
    // The sunlit ground can outshine the sky from below; the sky above stays blue.
    if worst > 0.05 || up[2] <= up[0] || down.iter().any(|c| *c <= 0.0) {
        return Err("physical sky capture differs or is implausible".into());
    }
    Ok(())
}

fn environment_scene(out: &Path) -> Result<()> {
    let sphere = mesh(&Shape::sphere(1.0, 256, 128))?;
    let balls = [
        Ball {
            centre: [-1.15, 0.0, 0.0],
            radius: 1.0,
            base: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.6,
        },
        // Plain metal draws carry a procedural brushed finish, so the exact
        // comparison uses a glossy dielectric.
        Ball {
            centre: [1.15, 0.0, 0.0],
            radius: 1.0,
            base: [0.2, 0.35, 0.8],
            metallic: 0.0,
            roughness: 0.15,
        },
    ];
    let mut scene = Scene::new();
    for b in &balls {
        scene.ball(&sphere, b);
    }
    let camera = Camera::look([0.0, 0.8, 5.5], [0.0, 0.0, 0.0], 0.75);
    let mut gpu = MeshRenderer::headless_developed(SIZE, SIZE, manual())?;
    let draw = |gpu: &mut MeshRenderer| -> Result<Vec<[f32; 4]>> {
        gpu.render_materials(
            Some(camera.matrix()),
            camera.position,
            dark(),
            &scene.draws,
            &scene.materials,
        )?;
        Ok(gpu.read_radiance()?)
    };
    let before = draw(&mut gpu)?;
    let cube = Arc::new(EnvironmentCube::from_fn(64, gradient)?);
    gpu.set_environment_lighting(Some(EnvironmentLighting::new(EnvironmentSource::Cube(
        cube.clone(),
    ))))?;
    let lit = draw(&mut gpu)?;
    let reference = EnvironmentReference {
        distant: BakedEnvironment::bake(&cube)?,
        probes: Vec::new(),
        intensity: 1.0,
    };
    shading_parity(
        "environment spheres",
        &lit,
        &camera,
        &balls,
        &reference,
        if std::env::var_os("IBL_TRACE").is_some() {
            9.0
        } else {
            0.05
        },
    )?;
    write_ppm(
        &out.join("ibl-environment.ppm"),
        SIZE,
        SIZE,
        &gpu.read_rgba()?,
    )?;
    gpu.set_environment_lighting(None)?;
    let after = draw(&mut gpu)?;
    let same = before
        .iter()
        .zip(&after)
        .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits));
    println!("off mode: radiance bit-identical before and after the mode = {same}");
    if !same || before.iter().zip(&lit).all(|(a, b)| a == b) {
        return Err("disabling the mode must restore the frame exactly".into());
    }
    Ok(())
}

fn probe_scene(out: &Path) -> Result<()> {
    let sphere = mesh(&Shape::sphere(1.0, 256, 128))?;
    let mut scene = Scene::new();
    // A 8 × 4 × 8 room of 0.2-thick walls: red +X, green -X, blue +Z.
    let walls: [(Rgb, Rgb, Rgb); 6] = [
        ([4.1, 2.0, 0.0], [0.2, 4.4, 8.4], [0.8, 0.08, 0.05]),
        ([-4.1, 2.0, 0.0], [0.2, 4.4, 8.4], [0.08, 0.7, 0.1]),
        ([0.0, 2.0, 4.1], [8.4, 4.4, 0.2], [0.07, 0.1, 0.8]),
        ([0.0, 2.0, -4.1], [8.4, 4.4, 0.2], [0.6, 0.6, 0.6]),
        ([0.0, -0.1, 0.0], [8.4, 0.2, 8.4], [0.5, 0.45, 0.4]),
        ([0.0, 4.1, 0.0], [8.4, 0.2, 8.4], [0.9, 0.9, 0.9]),
    ];
    for (at, size, colour) in walls {
        scene.add(mesh(&Shape::cuboid(size))?, at, colour, 0.0, 0.9);
    }
    let distant = Arc::new(EnvironmentCube::uniform(16, [0.6; 3])?);
    let mut capture = MeshRenderer::headless_developed(64, 64, manual())?;
    capture.set_environment_lighting(Some(EnvironmentLighting::new(EnvironmentSource::Cube(
        distant.clone(),
    ))))?;
    let probe = ReflectionProbe {
        position: [0.0, 1.5, 0.0],
        box_min: [-4.0, 0.0, -4.0],
        box_max: [4.0, 4.0, 4.0],
        blend_distance: 0.0,
    };
    let room = Arc::new(capture.capture_environment(
        probe.position,
        dark(),
        &scene.draws,
        &scene.materials,
    )?);
    let red = room.sample([1.0, 0.0, 0.0]);
    println!("probe capture: +X wall seen from the probe {red:?}");
    if red[0] < 3.0 * red[1] {
        return Err("captured probe does not see the red wall".into());
    }
    let ball = Ball {
        centre: [2.6, 1.0, -1.0],
        radius: 0.9,
        base: [0.95, 0.95, 0.95],
        metallic: 1.0,
        roughness: 0.08,
    };
    scene.ball(&sphere, &ball);
    let camera = Camera::look([-1.5, 1.6, 2.5], ball.centre, 0.8);
    let mut gpu = MeshRenderer::headless_developed(SIZE, SIZE, manual())?;
    let mut lighting = EnvironmentLighting::new(EnvironmentSource::Cube(distant.clone()));
    lighting.probes.push((probe, room.clone()));
    gpu.set_environment_lighting(Some(lighting))?;
    gpu.render_materials(
        Some(camera.matrix()),
        camera.position,
        dark(),
        &scene.draws,
        &scene.materials,
    )?;
    let radiance = gpu.read_radiance()?;
    write_ppm(
        &out.join("ibl-probe-room.ppm"),
        SIZE,
        SIZE,
        &gpu.read_rgba()?,
    )?;
    let baked_room = BakedEnvironment::bake(&room)?;
    let reference = EnvironmentReference {
        distant: BakedEnvironment::bake(&distant)?,
        probes: vec![(probe, baked_room.clone())],
        intensity: 1.0,
    };
    shading_parity(
        "probe mirror sphere",
        &radiance,
        &camera,
        std::slice::from_ref(&ball),
        &reference,
        0.12,
    )?;
    // Without parallax correction, the same probe is read as if infinitely far.
    let infinite = EnvironmentReference {
        distant: baked_room,
        probes: Vec::new(),
        intensity: 1.0,
    };
    let (cx, cy) = camera.pixel(ball.centre);
    let d = camera.ray(cx, cy);
    let oc = sub(camera.position, ball.centre);
    let b = dot(oc, d);
    let t = -b
        - (b * b - dot(oc, oc) + ball.radius * ball.radius)
            .max(0.0)
            .sqrt();
    let p = [0, 1, 2].map(|i| camera.position[i] + d[i] * t);
    let n = normalize(sub(p, ball.centre));
    let frame = ShadingFrame {
        normal: n,
        clearcoat_normal: n,
        view: d.map(|c| -c),
    };
    let corrected = reference.ambient(p, &frame, ball.roughness, 0.03).specular;
    let uncorrected = infinite.ambient(p, &frame, ball.roughness, 0.03).specular;
    let gpu_centre = radiance_at(&radiance, cx, cy);
    println!(
        "parallax: centre pixel GPU {gpu_centre:?}, corrected {corrected:?}, uncorrected {uncorrected:?}"
    );
    if relative(gpu_centre, corrected) >= relative(gpu_centre, uncorrected) {
        return Err("parallax correction does not bring the reflection closer".into());
    }
    Ok(())
}

fn sky_scene(out: &Path) -> Result<()> {
    let sphere = mesh(&Shape::sphere(1.0, 256, 128))?;
    let ground = mesh(&Shape::cuboid([40.0, 0.2, 40.0]))?;
    let mut scene = Scene::new();
    scene.add(ground, [0.0, -0.1, 0.0], [0.35, 0.33, 0.3], 0.0, 0.9);
    let balls = [
        ([-2.3, 1.0, 0.0], [0.8, 0.8, 0.8], 0.0, 0.7),
        ([0.0, 1.0, 0.0], [0.97, 0.96, 0.95], 1.0, 0.08),
        ([2.3, 1.0, 0.0], [1.0, 0.77, 0.34], 1.0, 0.35),
    ];
    for (at, base, metal, rough) in balls {
        scene.add(sphere.clone(), at, base, metal, rough);
    }
    let camera = Camera::look([0.0, 2.2, 7.5], [0.0, 0.9, 0.0], 0.7);
    let sky = PhysicalSky::earth(normalize([-0.5, 0.45, 0.6]));
    let mut gpu = MeshRenderer::headless_developed(SIZE * 2, SIZE, PostProcess::default())?;
    gpu.set_physical_sky(Some(sky))?;
    let frame = |gpu: &mut MeshRenderer| -> Result<(Vec<u8>, Vec<[f32; 4]>)> {
        let light = MeshLight {
            direction_to_light: sky.sun_direction,
            color: [1.0; 3],
            intensity: 1.0,
            ambient: 0.3,
            specular_intensity: 1.0,
        };
        let aspect = 2.0;
        let mut m = camera.matrix();
        m[0] /= aspect;
        m[4] /= aspect;
        m[8] /= aspect;
        m[12] /= aspect;
        // Let automatic metering settle.
        for _ in 0..6 {
            gpu.render_materials(
                Some(m),
                camera.position,
                light,
                &scene.draws,
                &scene.materials,
            )?;
        }
        Ok((gpu.read_rgba()?, gpu.read_radiance()?))
    };
    let (plain_rgba, plain) = frame(&mut gpu)?;
    gpu.set_environment_lighting(Some(EnvironmentLighting::new(
        EnvironmentSource::PhysicalSky,
    )))?;
    let (lit_rgba, lit) = frame(&mut gpu)?;
    let (w, h) = (SIZE * 2, SIZE);
    let mut both = Vec::with_capacity((w * h * 8) as usize);
    for y in 0..h as usize {
        let row = w as usize * 4;
        both.extend_from_slice(&plain_rgba[y * row..(y + 1) * row]);
        both.extend_from_slice(&lit_rgba[y * row..(y + 1) * row]);
    }
    write_ppm(&out.join("ibl-physical-sky.ppm"), w * 2, h, &both)?;
    // The mirror sphere's upper half reflects the blue sky with the mode on.
    let at = |r: &[[f32; 4]], x: f32, y: f32| {
        let c = r[(y as u32 * w + x as u32) as usize];
        [c[0], c[1], c[2]]
    };
    let mut m = camera.matrix();
    for i in [0, 4, 8, 12] {
        m[i] /= 2.0;
    }
    // A point on the upper front of the mirror sphere, facing the sky.
    let p = [0.0, 1.0 + 0.8, 0.6];
    let clip: [f32; 4] = std::array::from_fn(|r| {
        (0..4)
            .map(|c| m[c * 4 + r] * [p[0], p[1], p[2], 1.0][c])
            .sum()
    });
    let (mx, my) = (
        (clip[0] / clip[3] + 1.0) * 0.5 * w as f32,
        (1.0 - clip[1] / clip[3]) * 0.5 * h as f32,
    );
    let mirror_plain = at(&plain, mx, my);
    let mirror_lit = at(&lit, mx, my);
    println!("physical sky: mirror upper half without {mirror_plain:?} with {mirror_lit:?}");
    if mirror_lit[2] <= 1.05 * mirror_lit[0] {
        return Err("mirror sphere does not reflect the blue sky".into());
    }
    let changed = plain.iter().zip(&lit).filter(|(a, b)| a != b).count();
    println!(
        "physical sky: {changed} of {} pixels change with the mode",
        plain.len()
    );
    Ok(())
}

/// Imported glTF spheres take their ambient terms from the environment too.
/// Unlike regular draws they carry no procedural finish, so a metal is compared.
fn imported_scene(out: &Path) -> Result<()> {
    let shape = Shape::sphere(1.0, 256, 128);
    let uvs = shape
        .normals
        .iter()
        .map(|n| {
            [
                0.5 + n[2].atan2(n[0]) / std::f32::consts::TAU,
                0.5 - n[1] * 0.5,
            ]
        })
        .collect();
    let vertices = shape
        .positions
        .iter()
        .map(|&position| MeshVertex {
            position,
            color: [1.0; 3],
        })
        .collect();
    let surface =
        MeshData::new_with_normals(vertices, shape.normals.clone(), shape.indices.clone())?;
    let geometry = TexturedGeometry::new(surface, uvs)?;
    let balls = [
        Ball {
            centre: [-1.15, 0.0, 0.0],
            radius: 1.0,
            base: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.6,
        },
        Ball {
            centre: [1.15, 0.0, 0.0],
            radius: 1.0,
            base: [1.0, 0.77, 0.34],
            metallic: 1.0,
            roughness: 0.3,
        },
    ];
    let draws: Vec<ImportedDraw> = balls
        .iter()
        .map(|b| ImportedDraw {
            geometry: geometry.clone(),
            material: Arc::new(GltfMaterial {
                base_color_factor: [b.base[0], b.base[1], b.base[2], 1.0],
                metallic_factor: b.metallic,
                roughness_factor: b.roughness,
                ..GltfMaterial::default()
            }),
            model: translation(b.centre),
        })
        .collect();
    let camera = Camera::look([0.0, 0.8, 5.5], [0.0, 0.0, 0.0], 0.75);
    let mut gpu = MeshRenderer::headless_developed(SIZE, SIZE, manual())?;
    gpu.set_imported_draws(&draws)?;
    let draw = |gpu: &mut MeshRenderer| -> Result<Vec<[f32; 4]>> {
        gpu.render_materials(Some(camera.matrix()), camera.position, dark(), &[], &[])?;
        Ok(gpu.read_radiance()?)
    };
    let before = draw(&mut gpu)?;
    let cube = Arc::new(EnvironmentCube::from_fn(64, gradient)?);
    gpu.set_environment_lighting(Some(EnvironmentLighting::new(EnvironmentSource::Cube(
        cube.clone(),
    ))))?;
    let lit = draw(&mut gpu)?;
    let reference = EnvironmentReference {
        distant: BakedEnvironment::bake(&cube)?,
        probes: Vec::new(),
        intensity: 1.0,
    };
    shading_parity(
        "imported glTF spheres",
        &lit,
        &camera,
        &balls,
        &reference,
        if std::env::var_os("IBL_TRACE").is_some() {
            9.0
        } else {
            0.05
        },
    )?;
    write_ppm(&out.join("ibl-imported.ppm"), SIZE, SIZE, &gpu.read_rgba()?)?;
    gpu.set_environment_lighting(None)?;
    let after = draw(&mut gpu)?;
    let same = before
        .iter()
        .zip(&after)
        .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits));
    println!("imported off mode: radiance bit-identical before and after the mode = {same}");
    if !same || before.iter().zip(&lit).all(|(a, b)| a == b) {
        return Err("disabling the mode must restore the imported frame exactly".into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("ibl-evidence"), PathBuf::from);
    std::fs::create_dir_all(&out)?;
    bake_parity()?;
    environment_scene(&out)?;
    probe_scene(&out)?;
    sky_scene(&out)?;
    imported_scene(&out)?;
    println!("image-based lighting qualification passed");
    Ok(())
}
