//! Executed checks for imported materials on a real adapter.
//!
//! 1. `pbr.wgsl` against the CPU reference in `brdf.rs` for a grid of layered surfaces.
//! 2. The GPU material stage (mip-mapped textures, glTF samplers, transforms, UV sets) against
//!    `GltfMaterial::sample`, plus every uploaded mip level against the CPU mip chain.
//! 3. A rendered row of spheres (textured, metal, coated paint, velvet, glass) written as PPM,
//!    with pixel controls on the image.
//! 4. Vertex colours: RGB darkens the base colour and alpha fades a blended layer drawn over
//!    the same opaque quad.
//!
//! Usage: `cargo run -p extrem_gpu --example pbr_qualification -- [out.ppm]`
use extrem_gpu::brdf::{AmbientLight, ShadingFrame, evaluate_ambient, evaluate_direct};
use extrem_gpu::{
    AlphaMode, Clearcoat, GltfMaterial, GpuContext, GpuMaterial, MaterialTexture, MipChain,
    PbrLutTexture, SamplerDesc, Sheen, SurfaceSample, TextureColorSpace, TextureData, TextureRole,
    TextureTransform, Transmission, WrapMode, material_bind_group_layout, material_shader_source,
};
use extrem_gpu::{
    GeometryPlane, ImportedDraw, MeshData, MeshDraw, MeshLight, MeshRenderer, MeshVertex,
    TexturedGeometry,
};
use std::error::Error;
use std::sync::{Arc, mpsc};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ENV: AmbientLight = AmbientLight {
    irradiance: [0.6, 0.7, 0.9],
    specular: [1.0, 0.9, 0.8],
    clearcoat_specular: [1.2, 1.2, 1.2],
    transmitted: [0.3, 0.5, 0.2],
};

const CHECK_WGSL: &str = r#"
@group(1) @binding(0) var<storage, read> cases: array<vec4f>;
@group(1) @binding(1) var<storage, read_write> results: array<vec4f>;
@group(1) @binding(2) var lut: texture_2d<f32>;
@group(1) @binding(3) var lut_s: sampler;

@compute @workgroup_size(64)
fn brdf_cases(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i * 6u + 5u >= arrayLength(&cases) { return; }
    let c0 = cases[i * 6u];
    let c1 = cases[i * 6u + 1u];
    let c2 = cases[i * 6u + 2u];
    let c3 = cases[i * 6u + 3u];
    let c4 = cases[i * 6u + 4u];
    let c5 = cases[i * 6u + 5u];
    var s: PbrSurface;
    s.base_color = c0.xyz; s.metallic = c0.w;
    s.roughness = c1.x; s.ior = c1.y; s.clearcoat = c1.z; s.clearcoat_roughness = c1.w;
    s.sheen_color = c2.xyz; s.sheen_roughness = c2.w;
    s.transmission = c3.x; s.occlusion = c3.y; s.alpha = 1.0; s.emissive = vec3f(0.0);
    let n_v = c3.z;
    let f = PbrFrame(vec3f(0.0, 0.0, 1.0), c5.xyz, vec3f(sqrt(1.0 - n_v * n_v), 0.0, n_v));
    let env = PbrAmbient(vec3f(0.6, 0.7, 0.9), vec3f(1.0, 0.9, 0.8), vec3f(1.2), vec3f(0.3, 0.5, 0.2));
    results[i * 2u] = vec4f(pbr_direct(lut, lut_s, s, f, c4.xyz, vec3f(1.0)), 0.0);
    results[i * 2u + 1u] = vec4f(pbr_ambient(lut, lut_s, s, f, env), 0.0);
}

@compute @workgroup_size(64)
fn material_cases(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= arrayLength(&cases) { return; }
    let c = cases[i];
    let m = pbr_material_surface_level(c.xy, c.zw, 0.0);
    let s = m.surface;
    results[i * 5u] = vec4f(s.base_color, s.alpha);
    results[i * 5u + 1u] = vec4f(s.metallic, s.roughness, s.occlusion, s.transmission);
    results[i * 5u + 2u] = vec4f(s.emissive, s.clearcoat);
    results[i * 5u + 3u] = vec4f(m.normal, s.clearcoat_roughness);
    results[i * 5u + 4u] = vec4f(s.sheen_color, s.sheen_roughness);
}

@compute @workgroup_size(64)
fn mip_cases(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= arrayLength(&cases) { return; }
    let c = vec4i(cases[i]);
    if c.w == 0 {
        results[i] = textureLoad(pbr_t0, c.xy, c.z);
    } else {
        results[i] = textureLoad(pbr_t2, c.xy, c.z);
    }
}
"#;

fn main() -> Result<()> {
    let out = std::env::args().nth(1);
    let context = GpuContext::headless()?;
    println!("adapter={}", context.adapter_name());
    brdf_parity(&context)?;
    let material = textured_material();
    material_parity(&context, &material)?;
    render(&context, out.as_deref())?;
    drop(context);
    scene(out.as_deref())?;
    transparency(out.as_deref())?;
    vertex_fade()?;
    println!("PASS pbr qualification");
    Ok(())
}

fn rgba(
    width: u32,
    height: u32,
    space: TextureColorSpace,
    f: impl Fn(u32, u32) -> [u8; 4],
) -> Arc<TextureData> {
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&f(x, y));
        }
    }
    TextureData::new_rgba8(width, height, bytes, space).expect("valid procedural texture")
}

/// Brick-like test material with every core slot and non-power-of-two extents.
fn textured_material() -> GltfMaterial {
    let bricks = |x: u32, y: u32| {
        let row = y / 12;
        y % 12 < 2 || (x + if row.is_multiple_of(2) { 0 } else { 12 }) % 24 < 2
    };
    let albedo = rgba(96, 60, TextureColorSpace::Srgb, |x, y| {
        if bricks(x, y) {
            [200, 196, 188, 255]
        } else {
            let n = ((x * 7 + y * 13) % 17) as u8;
            [150 + n, 60 + n / 2, 40, 255]
        }
    });
    let orm = rgba(48, 30, TextureColorSpace::Linear, |x, y| {
        if bricks(x * 2, y * 2) {
            [120, 250, 0, 255]
        } else {
            [255, 170, 10, 255]
        }
    });
    let normal = rgba(96, 60, TextureColorSpace::Linear, |x, y| {
        let edge = (y % 12) as i32 - 6;
        if bricks(x, y) {
            [128, (128 - edge * 6) as u8, 230, 255]
        } else {
            [128, 128, 255, 255]
        }
    });
    let mut base = MaterialTexture::new(albedo);
    base.transform = TextureTransform {
        offset: [0.1, 0.0],
        rotation: 0.0,
        scale: [3.0, 2.0],
    };
    let mut orm_texture = MaterialTexture::new(orm);
    orm_texture.transform = base.transform;
    orm_texture.sampler = SamplerDesc {
        wrap_s: WrapMode::MirroredRepeat,
        ..SamplerDesc::default()
    };
    let mut occlusion = orm_texture.clone();
    occlusion.texcoord = 1;
    let mut normal_texture = MaterialTexture::new(normal);
    normal_texture.transform = base.transform;
    GltfMaterial {
        base_color_texture: Some(base),
        metallic_roughness_texture: Some(orm_texture),
        occlusion_texture: Some(occlusion),
        normal_texture: Some(normal_texture),
        metallic_factor: 1.0,
        roughness_factor: 1.0,
        occlusion_strength: 0.9,
        ..GltfMaterial::default()
    }
}

fn readback(context: &GpuContext, buffer: &wgpu::Buffer, size: u64) -> Result<Vec<f32>> {
    let device = context.device();
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Qualification readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    let submission = context.queue().submit(Some(encoder.finish()));
    let (sender, receiver) = mpsc::sync_channel(1);
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = sender.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(Duration::from_secs(60)),
    })?;
    receiver.recv_timeout(Duration::from_secs(60))??;
    let mapped = staging.slice(..).get_mapped_range()?;
    let values = mapped
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    drop(mapped);
    staging.unmap();
    Ok(values)
}

fn storage(device: &wgpu::Device, data: &[f32], writable: bool) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
    if writable {
        usage |= wgpu::BufferUsages::COPY_DST;
    }
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Qualification storage"),
        contents: &bytes,
        usage,
    })
}

/// Runs one entry point of the check shader with the given material and case table.
fn dispatch(
    context: &GpuContext,
    material: &GltfMaterial,
    entry: &str,
    cases: &[f32],
    results: usize,
    invocations: u32,
) -> Result<Vec<f32>> {
    let device = context.device();
    let material_layout = material_bind_group_layout(device);
    let gpu_material = GpuMaterial::upload(device, context.queue(), &material_layout, material)?;
    let lut = PbrLutTexture::create(device, context.queue());
    let storage_entry = |binding, read_only| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let io_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Qualification IO"),
        entries: &[
            storage_entry(0, true),
            storage_entry(1, false),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let source = format!("{}\n{CHECK_WGSL}", material_shader_source(0, false));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Material qualification"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Material qualification"),
        bind_group_layouts: &[Some(&material_layout), Some(&io_layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    let input = storage(device, cases, false);
    let output = storage(device, &vec![0.0; results], true);
    let io = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Qualification IO"),
        layout: &io_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&lut.view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&lut.sampler),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &gpu_material.bind_group, &[]);
        pass.set_bind_group(1, &io, &[]);
        pass.dispatch_workgroups(invocations.div_ceil(64), 1, 1);
    }
    context.queue().submit(Some(encoder.finish()));
    readback(context, &output, (results * 4) as u64)
}

fn close(label: &str, gpu: &[f32], cpu: &[f32], abs: f32, rel: f32) -> Result<f32> {
    let mut worst = 0.0f32;
    for (g, c) in gpu.iter().zip(cpu) {
        let error = (g - c).abs();
        if !g.is_finite() || error > abs + rel * c.abs() {
            return Err(format!("{label}: gpu {gpu:?} cpu {cpu:?}").into());
        }
        worst = worst.max(error);
    }
    Ok(worst)
}

fn brdf_parity(context: &GpuContext) -> Result<()> {
    let mut cases = Vec::new();
    let mut surfaces = Vec::new();
    let colors = [[0.9, 0.5, 0.2], [0.04, 0.3, 0.8], [1.0, 1.0, 1.0]];
    for (ci, color) in colors.iter().enumerate() {
        for &metallic in &[0.0f32, 1.0] {
            for &roughness in &[0.05f32, 0.35, 0.8, 1.0] {
                for (li, light) in [[0.3f32, 0.2, 0.93], [-0.7, 0.1, 0.7], [0.1, 0.0, -0.99]]
                    .iter()
                    .enumerate()
                {
                    let n_v = [0.95f32, 0.4, 0.12][(li + ci) % 3];
                    let layered = (ci + li) % 3;
                    let s = SurfaceSample {
                        base_color: *color,
                        metallic,
                        roughness,
                        ior: [1.5, 1.33, 2.0][li],
                        clearcoat: if layered == 0 { 0.8 } else { 0.0 },
                        clearcoat_roughness: 0.1,
                        sheen_color: if layered == 1 {
                            [0.8, 0.6, 0.9]
                        } else {
                            [0.0; 3]
                        },
                        sheen_roughness: 0.5,
                        transmission: if layered == 2 { 0.7 } else { 0.0 },
                        occlusion: 0.85,
                        ..SurfaceSample::default()
                    };
                    let l = normalize(*light);
                    let coat = normalize([0.1, 0.05, 1.0]);
                    cases.extend_from_slice(&[
                        s.base_color[0],
                        s.base_color[1],
                        s.base_color[2],
                        s.metallic,
                        s.roughness,
                        s.ior,
                        s.clearcoat,
                        s.clearcoat_roughness,
                        s.sheen_color[0],
                        s.sheen_color[1],
                        s.sheen_color[2],
                        s.sheen_roughness,
                        s.transmission,
                        s.occlusion,
                        n_v,
                        0.0,
                        l[0],
                        l[1],
                        l[2],
                        0.0,
                        coat[0],
                        coat[1],
                        coat[2],
                        0.0,
                    ]);
                    surfaces.push((s, n_v, l, coat));
                }
            }
        }
    }
    let count = surfaces.len();
    let gpu = dispatch(
        context,
        &GltfMaterial::default(),
        "brdf_cases",
        &cases,
        count * 8,
        count as u32,
    )?;
    let (mut worst_direct, mut worst_ambient) = (0.0f32, 0.0f32);
    for (i, (s, n_v, l, coat)) in surfaces.iter().enumerate() {
        let frame = ShadingFrame {
            normal: [0.0, 0.0, 1.0],
            clearcoat_normal: *coat,
            view: [(1.0 - n_v * n_v).sqrt(), 0.0, *n_v],
        };
        let direct = evaluate_direct(s, &frame, *l, [1.0; 3]);
        let ambient = evaluate_ambient(s, &frame, &ENV);
        // The GPU table is half precision; allow its quantisation on top of f32 differences.
        worst_direct = worst_direct.max(close(
            &format!("direct {i}"),
            &gpu[i * 8..i * 8 + 3],
            &direct,
            2e-3,
            2e-2,
        )?);
        worst_ambient = worst_ambient.max(close(
            &format!("ambient {i}"),
            &gpu[i * 8 + 4..i * 8 + 7],
            &ambient,
            2e-3,
            1e-2,
        )?);
    }
    println!(
        "brdf parity: {count} layered surfaces, worst |gpu-cpu| direct {worst_direct:.2e} ambient {worst_ambient:.2e}"
    );
    Ok(())
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / l)
}

fn material_parity(context: &GpuContext, material: &GltfMaterial) -> Result<()> {
    let mut cases = Vec::new();
    let mut uvs = Vec::new();
    for i in 0..48 {
        let t = i as f32 / 47.0;
        let uv0 = [t * 1.7 - 0.3, (t * 7.3).fract()];
        let uv1 = [(t * 3.1).fract(), 1.0 - t];
        cases.extend_from_slice(&[uv0[0], uv0[1], uv1[0], uv1[1]]);
        uvs.push((uv0, uv1));
    }
    let gpu = dispatch(
        context,
        material,
        "material_cases",
        &cases,
        uvs.len() * 20,
        uvs.len() as u32,
    )?;
    let mut worst = 0.0f32;
    for (i, (uv0, uv1)) in uvs.iter().enumerate() {
        let s = material.sample(*uv0, *uv1)?;
        let g = &gpu[i * 20..i * 20 + 20];
        let cpu = [
            s.base_color[0],
            s.base_color[1],
            s.base_color[2],
            s.alpha,
            s.metallic,
            s.roughness,
            s.occlusion,
            s.transmission,
            s.emissive[0],
            s.emissive[1],
            s.emissive[2],
            s.clearcoat,
            s.normal[0],
            s.normal[1],
            s.normal[2],
            s.clearcoat_roughness,
            s.sheen_color[0],
            s.sheen_color[1],
            s.sheen_color[2],
            s.sheen_roughness,
        ];
        // Hardware bilinear weights are quantised; 8-bit texels bound the difference.
        worst = worst.max(close(
            &format!("material uv {uv0:?}"),
            g,
            &cpu,
            1.5e-2,
            0.0,
        )?);
    }
    println!(
        "material parity: {} samples (transforms, mirrored wrap, UV1), worst {worst:.2e}",
        uvs.len()
    );

    let mut cases = Vec::new();
    let mut expected = Vec::new();
    for (slot, texture, role) in [
        (
            0.0,
            material.base_color_texture.as_ref(),
            TextureRole::Color,
        ),
        (1.0, material.normal_texture.as_ref(), TextureRole::Normal),
    ] {
        let chain: MipChain = texture.ok_or("slot")?.mip_chain(role)?;
        for (level, mip) in chain.levels().iter().enumerate() {
            for (x, y) in [
                (0, 0),
                (mip.width - 1, mip.height - 1),
                (mip.width / 2, mip.height / 3),
            ] {
                cases.extend_from_slice(&[x as f32, y as f32, level as f32, slot]);
                let i = ((y * mip.width + x) * 4) as usize;
                let texel = &mip.rgba8[i..i + 4];
                expected.push(std::array::from_fn::<f32, 4, _>(|c| {
                    let v = f32::from(texel[c]) / 255.0;
                    if c < 3 && role == TextureRole::Color {
                        if v <= 0.04045 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        }
                    } else {
                        v
                    }
                }));
            }
        }
    }
    let gpu = dispatch(
        context,
        material,
        "mip_cases",
        &cases,
        expected.len() * 4,
        expected.len() as u32,
    )?;
    for (i, e) in expected.iter().enumerate() {
        close(
            &format!("mip texel {i}"),
            &gpu[i * 4..i * 4 + 4],
            e,
            2e-3,
            0.0,
        )?;
    }
    println!(
        "mip residency: {} texels across every level of two textures match the CPU chain",
        expected.len()
    );
    Ok(())
}

const RENDER_WGSL: &str = r#"
@group(1) @binding(0) var lut: texture_2d<f32>;
@group(1) @binding(1) var lut_s: sampler;

struct Out { @builtin(position) position: vec4f, @location(0) @interpolate(flat) sphere: u32 }

@vertex
fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) sphere: u32) -> Out {
    let p = vec2f(f32((v << 1u) & 2u), f32(v & 2u)) * 2.0 - 1.0;
    return Out(vec4f(p, 0.0, 1.0), sphere);
}

const SIZE = vec2f(1000.0, 260.0);
const SUN = vec3f(0.48, 0.62, 0.62);

fn sky(d: vec3f) -> vec3f {
    let up = clamp(d.y, -1.0, 1.0);
    let horizon = vec3f(0.85, 0.88, 0.92);
    let zenith = vec3f(0.25, 0.45, 0.85);
    let ground = vec3f(0.22, 0.2, 0.18);
    var c = select(mix(horizon, ground, min(-up * 4.0, 1.0)), mix(horizon, zenith, sqrt(max(up, 0.0))), up >= 0.0);
    c += vec3f(40.0, 36.0, 30.0) * pow(max(dot(d, normalize(SUN)), 0.0), 2000.0);
    return c;
}

fn tonemap(c: vec3f) -> vec3f {
    let x = c * 0.8;
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs(in: Out) -> @location(0) vec4f {
    let px = vec2f(in.position.x, in.position.y);
    let ray = normalize(vec3f((px.x - SIZE.x * 0.5) / SIZE.y, (SIZE.y * 0.5 - px.y) / SIZE.y, -1.6));
    let center = vec3f((f32(in.sphere) - 2.0) * 1.05, 0.0, -2.2);
    let radius = 0.43;
    let oc = -center;
    let b = dot(oc, ray);
    let disc = b * b - (dot(oc, oc) - radius * radius);
    // The texture lookups run in uniform control flow; misses fall back to the sky below.
    let t = -b - sqrt(max(disc, 0.0));
    let p = ray * t;
    let n = normalize(p - center);
    let u = atan2(n.z, n.x) / 6.2831853 + 0.5;
    let v = acos(clamp(n.y, -1.0, 1.0)) / 3.1415927;
    let m = pbr_material_surface(vec2f(u, v), vec2f(u, v));
    if disc < 0.0 {
        return vec4f(tonemap(sky(ray)), 1.0);
    }
    let tangent = vec4f(normalize(vec3f(-n.z, 0.0, n.x)), 1.0);
    let shading = pbr_perturb(n, tangent, m.normal);
    let coat = pbr_perturb(n, tangent, m.clearcoat_normal);
    let view = -ray;
    let frame = PbrFrame(shading, coat, view);
    let s = m.surface;
    let r = reflect(ray, shading);
    let blur = s.roughness * s.roughness;
    let env = PbrAmbient(
        mix(sky(shading), vec3f(0.55, 0.6, 0.65), 0.6),
        mix(sky(r), mix(sky(shading), vec3f(0.55, 0.6, 0.65), 0.5), blur),
        sky(reflect(ray, coat)),
        sky(refract(ray, shading, 1.0 / max(s.ior, 1.0))) * s.base_color,
    );
    var c = pbr_ambient(lut, lut_s, s, frame, env);
    c += pbr_direct(lut, lut_s, s, frame, normalize(SUN), vec3f(3.2, 3.0, 2.7));
    return vec4f(tonemap(c), 1.0);
}
"#;

fn render(context: &GpuContext, out: Option<&str>) -> Result<()> {
    let (width, height) = (1000u32, 260u32);
    let device = context.device();
    let queue = context.queue();
    let material_layout = material_bind_group_layout(device);
    let lut = PbrLutTexture::create(device, queue);
    let lut_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Albedo table"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let lut_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Albedo table"),
        layout: &lut_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&lut.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&lut.sampler),
            },
        ],
    });
    let materials = [
        textured_material(),
        GltfMaterial {
            base_color_factor: [1.0, 0.77, 0.34, 1.0],
            metallic_factor: 1.0,
            roughness_factor: 0.35,
            ..GltfMaterial::default()
        },
        GltfMaterial {
            base_color_factor: [0.55, 0.02, 0.03, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            clearcoat: Some(Clearcoat {
                factor: 1.0,
                roughness_factor: 0.03,
                normal_scale: 1.0,
                ..Clearcoat::default()
            }),
            ..GltfMaterial::default()
        },
        GltfMaterial {
            base_color_factor: [0.03, 0.03, 0.12, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.9,
            sheen: Some(Sheen {
                color_factor: [0.55, 0.5, 0.95],
                roughness_factor: 0.35,
                ..Sheen::default()
            }),
            ..GltfMaterial::default()
        },
        GltfMaterial {
            base_color_factor: [0.92, 1.0, 0.95, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.04,
            transmission: Some(Transmission {
                factor: 1.0,
                texture: None,
            }),
            ..GltfMaterial::default()
        },
    ];
    let gpu_materials = materials
        .iter()
        .map(|m| GpuMaterial::upload(device, queue, &material_layout, m))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let source = format!("{}\n{RENDER_WGSL}", material_shader_source(0, true));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Material spheres"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Material spheres"),
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&material_layout), Some(&lut_layout)],
                immediate_size: 0,
            }),
        ),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Material spheres"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Material spheres"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(1, &lut_group, &[]);
        let column = width / 5;
        for (i, material) in gpu_materials.iter().enumerate() {
            pass.set_scissor_rect(column * i as u32, 0, column, height);
            pass.set_bind_group(0, &material.bind_group, &[]);
            pass.draw(0..3, i as u32..i as u32 + 1);
        }
    }
    let padded = (width * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Material spheres readback"),
        size: u64::from(padded * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let submission = queue.submit(Some(encoder.finish()));
    let (sender, receiver) = mpsc::sync_channel(1);
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = sender.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(Duration::from_secs(120)),
    })?;
    receiver.recv_timeout(Duration::from_secs(120))??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for row in mapped.chunks_exact(padded as usize) {
        for px in row[..(width * 4) as usize].chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
    }
    drop(mapped);
    buffer.unmap();
    let pixel = |x: u32, y: u32| {
        let i = ((y * width + x) * 3) as usize;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    // Sphere centres project to x = 500 + (i - 2) * 1.05 * 1.6 * 260 / 2.2, y = 130.
    let centre = |i: i32| (500.0 + (i - 2) as f32 * 1.05 * 1.6 * 260.0 / 2.2) as u32;
    let region = |i: i32| {
        let cx = centre(i);
        let mut values = Vec::new();
        for y in 110..150 {
            for x in cx - 14..cx + 14 {
                values.push(pixel(x, y));
            }
        }
        values
    };
    let mean = |values: &[[u8; 3]]| -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        for v in values {
            for c in 0..3 {
                sum[c] += f32::from(v[c]);
            }
        }
        sum.map(|s| s / values.len() as f32)
    };
    let bricks = region(0);
    let spread = bricks.iter().map(|p| i32::from(p[0])).max().unwrap_or(0)
        - bricks.iter().map(|p| i32::from(p[0])).min().unwrap_or(0);
    let gold = mean(&region(1));
    let paint = mean(&region(2));
    let velvet = mean(&region(3));
    let glass = mean(&region(4));
    println!(
        "pixels: textured red spread {spread}, gold {gold:?}, paint {paint:?}, velvet {velvet:?}, glass {glass:?}"
    );
    let mut failures = Vec::new();
    if spread < 40 {
        failures.push("textured sphere shows no brick detail");
    }
    if !(gold[0] > gold[2] * 1.2 && gold[1] > gold[2] * 1.1) {
        failures.push("gold is not a warm metal");
    }
    if paint[0] <= paint[1] * 2.0 {
        failures.push("coated paint lost its red base");
    }
    if velvet[2] <= velvet[0] {
        failures.push("velvet sheen is not tinted blue");
    }
    if !(glass[2] > 60.0 && glass[1] > 60.0) {
        failures.push("glass does not transmit the sky");
    }
    let highlight = (0..height)
        .flat_map(|y| (centre(2) - 50..centre(2) + 50).map(move |x| (x, y)))
        .map(|(x, y)| pixel(x, y))
        .filter(|p| p.iter().all(|c| *c > 240))
        .count();
    println!("clear-coat highlight pixels: {highlight}");
    if highlight == 0 {
        failures.push("clear coat shows no sun highlight");
    }
    if let Some(path) = out {
        let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
        file.extend_from_slice(&rgb);
        std::fs::write(path, file)?;
        println!("wrote {path}");
    }
    if !failures.is_empty() {
        return Err(failures.join("; ").into());
    }
    Ok(())
}

/// UV sphere with seam duplication: positions, UV0 (top-left origin) and indices.
fn sphere(rings: u32, segments: u32) -> Result<Arc<TexturedGeometry>> {
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let theta = v * std::f32::consts::PI;
        for k in 0..=segments {
            let u = k as f32 / segments as f32;
            let phi = u * std::f32::consts::TAU;
            let n = [
                theta.sin() * phi.cos(),
                theta.cos(),
                -theta.sin() * phi.sin(),
            ];
            vertices.push(MeshVertex {
                position: n,
                color: [1.0; 3],
            });
            normals.push(n);
            uvs.push([u, v]);
        }
    }
    let mut indices = Vec::new();
    let row = segments + 1;
    for r in 0..rings {
        for k in 0..segments {
            let a = r * row + k;
            let b = a + row;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let mesh = MeshData::new_with_normals(vertices, normals, indices)?;
    Ok(TexturedGeometry::new(mesh, uvs)?)
}

fn multiply(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    std::array::from_fn(|i| {
        let (col, row) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum()
    })
}

fn camera(eye: [f32; 3], aspect: f32) -> [f32; 16] {
    // Looking down -Z from `eye`; right-handed, depth in [0, 1].
    let (near, far, f) = (0.1f32, 50.0f32, 1.0 / (0.45f32).tan());
    let projection = [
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
        far / (near - far),
        -1.0,
        0.0,
        0.0,
        near * far / (near - far),
        0.0,
    ];
    let view = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -eye[0], -eye[1], -eye[2], 1.0,
    ];
    multiply(&projection, &view)
}

fn translate(x: f32, y: f32, z: f32, scale: f32) -> [f32; 16] {
    [
        scale, 0.0, 0.0, 0.0, 0.0, scale, 0.0, 0.0, 0.0, 0.0, scale, 0.0, x, y, z, 1.0,
    ]
}

/// Imported surfaces inside a real frame: opt-in, depth-tested against regular draws and
/// written to the geometry prepass.
fn scene(out: Option<&str>) -> Result<()> {
    let (width, height) = (320u32, 200u32);
    let mut renderer = MeshRenderer::headless(width, height)?;
    let view = camera([0.0, 0.0, 4.0], width as f32 / height as f32);
    let light = MeshLight {
        direction_to_light: normalize([0.4, 0.7, 0.6]),
        color: [1.0, 0.96, 0.9],
        intensity: 1.1,
        ambient: 0.35,
        specular_intensity: 0.0,
    };
    let cube = sphere(6, 8)?;
    let blocker = MeshDraw {
        mesh: Arc::clone(cube.mesh()),
        model: translate(1.6, 0.0, 1.0, 0.35),
        color: [0.2, 0.8, 0.3, 1.0],
        shininess: 0.0,
    };
    let legacy = [blocker];
    renderer.render_lit(Some(view), [0.0, 0.0, 4.0], light, &legacy)?;
    let baseline = renderer.read_rgba()?;

    let ball = sphere(48, 96)?;
    let material = Arc::new(textured_material());
    let draws = [
        ImportedDraw {
            geometry: Arc::clone(&ball),
            material: Arc::clone(&material),
            model: translate(-0.9, 0.0, 0.0, 1.0),
        },
        ImportedDraw {
            geometry: Arc::clone(&ball),
            material: Arc::new(GltfMaterial {
                base_color_factor: [1.0, 0.77, 0.34, 1.0],
                metallic_factor: 1.0,
                roughness_factor: 0.3,
                ..GltfMaterial::default()
            }),
            // Partly behind the regular sphere, which must stay in front.
            model: translate(1.3, 0.0, 0.0, 0.8),
        },
    ];
    renderer.set_geometry_buffers(true)?;
    renderer.set_imported_draws(&draws)?;
    renderer.render_lit(Some(view), [0.0, 0.0, 4.0], light, &legacy)?;
    let image = renderer.read_rgba()?;
    let px = |img: &[u8], x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]]
    };
    let mut failures = Vec::new();
    // Screen position of a world point.
    let project = |p: [f32; 3]| {
        let c: [f32; 4] = std::array::from_fn(|r| {
            (0..3).map(|k| view[k * 4 + r] * p[k]).sum::<f32>() + view[12 + r]
        });
        (
            ((c[0] / c[3] * 0.5 + 0.5) * width as f32) as u32,
            ((0.5 - c[1] / c[3] * 0.5) * height as f32) as u32,
        )
    };
    let (bx, by) = project([-0.9, 0.0, 1.0]);
    let (gx, gy) = project([1.3, 0.3, 0.8]);
    let (ox, oy) = project([1.6, 0.0, 1.35]);
    let mut reds = Vec::new();
    for y in by - 20..by + 20 {
        for x in bx - 20..bx + 20 {
            reds.push(i32::from(px(&image, x, y)[0]));
        }
    }
    let spread = reds.iter().max().unwrap_or(&0) - reds.iter().min().unwrap_or(&0);
    // Away from the sun highlight, on the lower left of the metal sphere.
    let (wx, wy) = project([0.9, -0.32, 0.62]);
    let gold = px(&image, wx, wy);
    let front = px(&image, ox, oy);
    println!(
        "scene: textured spread {spread}, gold {gold:?}, regular sphere in front {front:?} (was {:?})",
        px(&baseline, ox, oy)
    );
    if spread < 30 {
        failures.push("imported textured sphere shows no texture detail");
    }
    if u16::from(gold[0]) <= u16::from(gold[2]) + 30 {
        failures.push("imported gold is not warm");
    }
    if front != px(&baseline, ox, oy) {
        failures.push("imported surface drew over a nearer regular draw");
    }
    let normal = renderer.read_geometry(GeometryPlane::Normal)?;
    let albedo = renderer.read_geometry(GeometryPlane::Albedo)?;
    let at = |plane: &[f32], x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [plane[i], plane[i + 1], plane[i + 2], plane[i + 3]]
    };
    let g_normal = at(&normal, gx, gy);
    let g_albedo = at(&albedo, gx, gy);
    println!("geometry planes at gold: normal+rough {g_normal:?}, albedo+metal {g_albedo:?}");
    let length = (g_normal[0].powi(2) + g_normal[1].powi(2) + g_normal[2].powi(2)).sqrt();
    if (length - 1.0).abs() > 0.02 || (g_normal[3] - 0.3).abs() > 0.01 {
        failures.push("imported normal/roughness plane is wrong");
    }
    if (g_albedo[0] - 1.0).abs() > 0.01 || (g_albedo[2] - 0.34).abs() > 0.01 || g_albedo[3] < 0.99 {
        failures.push("imported albedo/metal plane is wrong");
    }
    if let Some(path) = out {
        let path = path.replace(".ppm", "-scene.ppm");
        let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
        for p in image.chunks_exact(4) {
            file.extend_from_slice(&p[..3]);
        }
        std::fs::write(&path, file)?;
        println!("wrote {path}");
    }
    // Removing every imported draw restores the regular image exactly.
    renderer.set_imported_draws(&[])?;
    renderer.set_geometry_buffers(false)?;
    renderer.render_lit(Some(view), [0.0, 0.0, 4.0], light, &legacy)?;
    if renderer.read_rgba()? != baseline {
        failures.push("frame without imported draws differs from the baseline");
    }
    if !failures.is_empty() {
        return Err(failures.join("; ").into());
    }
    println!("scene: imported surfaces are opt-in, depth-tested and in the geometry planes");
    Ok(())
}

/// Blended and transmissive imported surfaces: back-to-front order independent of the list,
/// screen-space refraction of the opaque scene, and no trace in the geometry planes.
fn transparency(out: Option<&str>) -> Result<()> {
    let (width, height) = (320u32, 200u32);
    let mut renderer = MeshRenderer::headless(width, height)?;
    let eye = [0.0, 0.0, 4.0];
    let view = camera(eye, width as f32 / height as f32);
    let light = MeshLight {
        direction_to_light: normalize([0.3, 0.8, 0.5]),
        color: [1.0, 0.97, 0.92],
        intensity: 1.0,
        ambient: 0.45,
        specular_intensity: 0.0,
    };
    let project = |p: [f32; 3]| {
        let c: [f32; 4] = std::array::from_fn(|r| {
            (0..3).map(|k| view[k * 4 + r] * p[k]).sum::<f32>() + view[12 + r]
        });
        (
            ((c[0] / c[3] * 0.5 + 0.5) * width as f32) as u32,
            ((0.5 - c[1] / c[3] * 0.5) * height as f32) as u32,
        )
    };
    let px = |img: &[u8], (x, y): (u32, u32)| {
        let i = ((y * width + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]]
    };
    let ball = sphere(48, 96)?;
    let mut failures = Vec::new();

    // Blend: a red sphere in front of a green one, both half covered, in either list order.
    let tinted = |color: [f32; 3], x: f32, z: f32| ImportedDraw {
        geometry: Arc::clone(&ball),
        material: Arc::new(GltfMaterial {
            base_color_factor: [color[0], color[1], color[2], 0.5],
            metallic_factor: 0.0,
            roughness_factor: 0.6,
            alpha_mode: AlphaMode::Blend,
            ..GltfMaterial::default()
        }),
        model: translate(x, 0.0, z, 0.5),
    };
    let near = tinted([0.9, 0.05, 0.05], -0.25, 1.2);
    let far = tinted([0.05, 0.9, 0.05], 0.25, 0.2);
    renderer.render_lit(Some(view), eye, light, &[])?;
    let empty = renderer.read_rgba()?;
    renderer.set_imported_draws(&[near.clone(), far.clone()])?;
    renderer.render_lit(Some(view), eye, light, &[])?;
    let near_first = renderer.read_rgba()?;
    renderer.set_imported_draws(&[far, near])?;
    renderer.render_lit(Some(view), eye, light, &[])?;
    let far_first = renderer.read_rgba()?;
    let overlap = project([0.0, 0.0, 1.2]);
    let red_only = project([-0.6, 0.0, 1.2]);
    let o = px(&near_first, overlap);
    let r = px(&near_first, red_only);
    let behind = px(&empty, red_only);
    println!(
        "transparency: blend overlap {o:?}, red alone {r:?}, background {behind:?}, \
         list order changes the frame: {}",
        near_first != far_first
    );
    if near_first != far_first {
        failures.push("blended frame depends on the draw list order");
    }
    if o[0] <= o[1] {
        failures.push("nearer blended surface does not dominate the overlap");
    }
    let green_over_blue = |p: [u8; 3]| i32::from(p[1]) - i32::from(p[2]);
    if green_over_blue(o) < green_over_blue(r) + 8 {
        failures.push("farther blended surface is not visible through the nearer one");
    }
    if r == behind || r[0] <= r[2] {
        failures.push("blended surface does not tint the background");
    }
    if r[2] < behind[2] / 4 {
        failures.push("half-covered surface hides the background");
    }

    // Transmission: a clear glass sphere in front of two coloured regular spheres.
    renderer.set_imported_draws(&[])?;
    let backdrop = sphere(24, 48)?;
    let regular = |x: f32, color: [f32; 4]| MeshDraw {
        mesh: Arc::clone(backdrop.mesh()),
        model: translate(x, 0.0, -1.5, 0.9),
        color,
        shininess: 0.0,
    };
    let legacy = [
        regular(-1.0, [0.85, 0.15, 0.1, 1.0]),
        regular(1.0, [0.1, 0.25, 0.85, 1.0]),
    ];
    renderer.set_geometry_buffers(true)?;
    renderer.render_lit(Some(view), eye, light, &legacy)?;
    let baseline = renderer.read_rgba()?;
    let baseline_albedo = renderer.read_geometry(GeometryPlane::Albedo)?;
    let glass = |ior: f32| ImportedDraw {
        geometry: Arc::clone(&ball),
        material: Arc::new(GltfMaterial {
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.05,
            ior,
            transmission: Some(Transmission {
                factor: 1.0,
                texture: None,
            }),
            ..GltfMaterial::default()
        }),
        model: translate(0.0, 0.0, 1.0, 0.9),
    };
    let (cx, cy) = project([0.0, 0.0, 1.0]);
    let (ex, _) = project([0.9, 0.0, 1.0]);
    let radius = (ex - cx) as f32 * 0.8;
    let class = |p: [u8; 3]| {
        let (red, blue) = (i32::from(p[0]), i32::from(p[2]));
        if red > blue + 20 {
            1
        } else if blue > red + 20 {
            2
        } else {
            0
        }
    };
    // Share of backdrop pixels inside the glass that changed colour class or strongly
    // changed value, and the light kept relative to the bare backdrop.
    let compare = |image: &[u8]| {
        let (mut inside, mut moved, mut lit_now, mut lit_before) = (0u32, 0u32, 0u64, 0u64);
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = (x as f32 - cx as f32, y as f32 - cy as f32);
                if dx * dx + dy * dy > radius * radius {
                    continue;
                }
                inside += 1;
                let (a, b) = (px(&baseline, (x, y)), px(image, (x, y)));
                let change: i32 = (0..3)
                    .map(|k| (i32::from(a[k]) - i32::from(b[k])).abs())
                    .sum();
                moved += u32::from(class(a) != class(b) || change > 90);
                lit_now += b.iter().map(|&v| u64::from(v)).sum::<u64>();
                lit_before += a.iter().map(|&v| u64::from(v)).sum::<u64>();
            }
        }
        (
            moved as f32 / inside.max(1) as f32,
            lit_now as f32 / lit_before.max(1) as f32,
        )
    };
    // Index of refraction 1 bends nothing: the control for what refraction moves.
    renderer.set_imported_draws(&[glass(1.0)])?;
    renderer.render_lit(Some(view), eye, light, &legacy)?;
    let (straight_share, _) = compare(&renderer.read_rgba()?);
    renderer.set_imported_draws(&[glass(1.5)])?;
    renderer.render_lit(Some(view), eye, light, &legacy)?;
    let image = renderer.read_rgba()?;
    let albedo = renderer.read_geometry(GeometryPlane::Albedo)?;
    let (moved_share, transmitted) = compare(&image);
    let i = ((cy * width + cx) * 4) as usize;
    let plane_kept = albedo[i..i + 4] == baseline_albedo[i..i + 4];
    println!(
        "transparency: glass (ior 1.5) moves {:.1}% of the backdrop pixels against {:.1}% at \
         ior 1, keeps {:.0}% of its light, geometry planes untouched: {plane_kept}",
        moved_share * 100.0,
        straight_share * 100.0,
        transmitted * 100.0
    );
    if moved_share < straight_share * 2.0 + 0.03 {
        failures.push("glass does not refract the scene behind it");
    }
    if !(0.5..=1.6).contains(&transmitted) {
        failures.push("glass does not let the scene through");
    }
    if !plane_kept {
        failures.push("transparent surface wrote the geometry planes");
    }
    if let Some(path) = out {
        let path = path.replace(".ppm", "-glass.ppm");
        let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
        for p in image.chunks_exact(4) {
            file.extend_from_slice(&p[..3]);
        }
        std::fs::write(&path, file)?;
        println!("wrote {path}");
    }
    renderer.set_imported_draws(&[])?;
    renderer.render_lit(Some(view), eye, light, &legacy)?;
    if renderer.read_rgba()? != baseline {
        failures.push("frame without transparent draws differs from the baseline");
    }
    if !failures.is_empty() {
        return Err(failures.join("; ").into());
    }
    println!("transparency: sorted blend, screen-space refraction, opaque planes kept");
    Ok(())
}

/// A camera-facing quad, optionally with one RGBA multiplier per corner (left pair, right pair).
fn quad(colors: Option<[[f32; 4]; 2]>) -> Result<Arc<TexturedGeometry>> {
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let vertices = corners
        .iter()
        .map(|c| MeshVertex {
            position: [c[0], c[1], 0.0],
            color: [1.0; 3],
        })
        .collect();
    let mesh =
        MeshData::new_with_normals(vertices, vec![[0.0, 0.0, 1.0]; 4], vec![0, 1, 2, 0, 2, 3])?;
    let uv = corners
        .iter()
        .map(|c| [c[0] * 0.5 + 0.5, 0.5 - c[1] * 0.5])
        .collect();
    let colors = colors.map(|[left, right]| vec![left, right, right, left]);
    Ok(TexturedGeometry::with_vertex_colors(
        mesh, uv, None, None, colors,
    )?)
}

fn vertex_fade() -> Result<()> {
    let (width, height) = (240u32, 120u32);
    let mut renderer = MeshRenderer::headless(width, height)?;
    let eye = [0.0, 0.0, 3.0];
    let view = camera(eye, width as f32 / height as f32);
    let light = MeshLight {
        direction_to_light: [0.0, 0.0, 1.0],
        color: [1.0; 3],
        intensity: 1.0,
        ambient: 0.4,
        specular_intensity: 0.0,
    };
    let flat = |color: [f32; 3], alpha_mode| {
        Arc::new(GltfMaterial {
            base_color_factor: [color[0], color[1], color[2], 1.0],
            metallic_factor: 0.0,
            roughness_factor: 1.0,
            alpha_mode,
            ..GltfMaterial::default()
        })
    };
    let red = flat([0.8, 0.1, 0.1], AlphaMode::Opaque);
    let blue = flat([0.1, 0.1, 0.8], AlphaMode::Blend);
    let identity = translate(0.0, 0.0, 0.0, 1.0);
    let draw = |geometry, material: &Arc<GltfMaterial>| ImportedDraw {
        geometry,
        material: Arc::clone(material),
        model: identity,
    };
    let px = |img: &[u8], x: u32| {
        let i = (((height / 2) * width + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]].map(i32::from)
    };
    // Screen column of a point on the quad's horizontal centre line.
    let column = |x: f32| {
        let c: [f32; 4] = std::array::from_fn(|r| view[r] * x + view[12 + r]);
        ((c[0] / c[3] * 0.5 + 0.5) * width as f32) as u32
    };
    let (left, middle, right) = (column(-0.7), column(0.0), column(0.7));
    let mut failures = Vec::new();

    renderer.set_imported_draws(&[draw(quad(None)?, &red)])?;
    renderer.render_lit(Some(view), eye, light, &[])?;
    let plain = renderer.read_rgba()?;
    renderer.set_imported_draws(&[draw(quad(Some([[0.5, 0.5, 0.5, 1.0]; 2]))?, &red)])?;
    renderer.render_lit(Some(view), eye, light, &[])?;
    let darkened = renderer.read_rgba()?;
    let (p, d) = (px(&plain, middle), px(&darkened, middle));
    println!("vertex colour: red {p:?}, at half colour {d:?}");
    if d[0] + 10 >= p[0] || d[0] <= d[2] {
        failures.push("vertex RGB does not scale the base colour");
    }

    let fade = quad(Some([[1.0, 1.0, 1.0, 0.0], [1.0; 4]]))?;
    renderer.set_imported_draws(&[draw(quad(None)?, &red), draw(fade, &blue)])?;
    renderer.render_lit(Some(view), eye, light, &[])?;
    let faded = renderer.read_rgba()?;
    let [l, m, r] = [left, middle, right].map(|x| px(&faded, x));
    println!("vertex fade: left {l:?}, middle {m:?}, right {r:?}");
    let blueness = |c: [i32; 3]| c[2] - c[0];
    if l[0] <= l[2] {
        failures.push("opaque material does not dominate where the layer alpha is low");
    }
    if r[2] <= r[0] {
        failures.push("blended layer does not dominate where its alpha is high");
    }
    if !(blueness(l) < blueness(m) && blueness(m) < blueness(r)) {
        failures.push("blend weight does not grow across the quad");
    }
    if failures.is_empty() {
        println!("vertex colours: base colour scaled, coplanar layer fades with alpha");
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}
