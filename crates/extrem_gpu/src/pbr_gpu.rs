//! GPU residency for glTF materials: mip-mapped texture uploads, glTF samplers, packed factors
//! and the directional-albedo table used by `pbr.wgsl`.
//!
//! The material bind group has a fixed layout so every pass that shades imported surfaces can
//! share it: binding 0 is the factor uniform, then one texture and one sampler per slot in
//! `SLOTS` order. Absent slots are bound to a 1x1 neutral texture and flagged as absent.
use crate::brdf::{LUT_SIZE, PbrLut};
use crate::{
    AlphaMode, FilterMode, GltfMaterial, MaterialTexture, MeshError, SamplerDesc, TextureRole,
    WrapMode,
};

/// Texture slots in binding order. Binding `1 + 2 i` is the texture, `2 + 2 i` its sampler.
pub const SLOTS: [(&str, TextureRole); 11] = [
    ("baseColor", TextureRole::Color),
    ("metallicRoughness", TextureRole::Data),
    ("normal", TextureRole::Normal),
    ("occlusion", TextureRole::Data),
    ("emissive", TextureRole::Color),
    ("clearcoat", TextureRole::Data),
    ("clearcoatRoughness", TextureRole::Data),
    ("clearcoatNormal", TextureRole::Normal),
    ("sheenColor", TextureRole::Color),
    ("sheenRoughness", TextureRole::Data),
    ("transmission", TextureRole::Data),
];

/// Byte size of the packed factor uniform (`PbrMaterialUniform` in WGSL).
pub const MATERIAL_UNIFORM_BYTES: usize = 6 * 16 + 3 * 16 + 22 * 16;

const MATERIAL_WGSL: &str = r#"
struct PbrMaterialUniform {
    base_color: vec4f,
    emissive: vec4f, // rgb factor, strength
    factors: vec4f, // metallic, roughness, normal scale, occlusion strength
    layers: vec4f, // ior, clearcoat, clearcoat roughness, clearcoat normal scale
    sheen: vec4f, // rgb, roughness
    extra: vec4f, // transmission, alpha mode (0 opaque, 1 mask, 2 blend), cutoff, double sided
    texcoords: array<vec4u, 3>, // slot i set at [i / 4][i % 4]; [2].w is the presence mask
    transforms: array<vec4f, 22>, // per slot rows (a, b, tx) and (c, d, ty)
}

@group(PBR_GROUP) @binding(0) var<uniform> pbr_material: PbrMaterialUniform;
@group(PBR_GROUP) @binding(1) var pbr_t0: texture_2d<f32>;
@group(PBR_GROUP) @binding(2) var pbr_s0: sampler;
@group(PBR_GROUP) @binding(3) var pbr_t1: texture_2d<f32>;
@group(PBR_GROUP) @binding(4) var pbr_s1: sampler;
@group(PBR_GROUP) @binding(5) var pbr_t2: texture_2d<f32>;
@group(PBR_GROUP) @binding(6) var pbr_s2: sampler;
@group(PBR_GROUP) @binding(7) var pbr_t3: texture_2d<f32>;
@group(PBR_GROUP) @binding(8) var pbr_s3: sampler;
@group(PBR_GROUP) @binding(9) var pbr_t4: texture_2d<f32>;
@group(PBR_GROUP) @binding(10) var pbr_s4: sampler;
@group(PBR_GROUP) @binding(11) var pbr_t5: texture_2d<f32>;
@group(PBR_GROUP) @binding(12) var pbr_s5: sampler;
@group(PBR_GROUP) @binding(13) var pbr_t6: texture_2d<f32>;
@group(PBR_GROUP) @binding(14) var pbr_s6: sampler;
@group(PBR_GROUP) @binding(15) var pbr_t7: texture_2d<f32>;
@group(PBR_GROUP) @binding(16) var pbr_s7: sampler;
@group(PBR_GROUP) @binding(17) var pbr_t8: texture_2d<f32>;
@group(PBR_GROUP) @binding(18) var pbr_s8: sampler;
@group(PBR_GROUP) @binding(19) var pbr_t9: texture_2d<f32>;
@group(PBR_GROUP) @binding(20) var pbr_s9: sampler;
@group(PBR_GROUP) @binding(21) var pbr_t10: texture_2d<f32>;
@group(PBR_GROUP) @binding(22) var pbr_s10: sampler;

fn pbr_slot_uv(slot: u32, uv0: vec2f, uv1: vec2f) -> vec2f {
    let uv_set = pbr_material.texcoords[slot / 4u][slot % 4u];
    let uv = select(uv0, uv1, uv_set == 1u);
    let r0 = pbr_material.transforms[slot * 2u];
    let r1 = pbr_material.transforms[slot * 2u + 1u];
    return vec2f(dot(r0.xy, uv) + r0.z, dot(r1.xy, uv) + r1.z);
}

fn pbr_has(slot: u32) -> bool {
    return (pbr_material.texcoords[2].w & (1u << slot)) != 0u;
}

struct PbrMaterialSample {
    surface: PbrSurface,
    normal: vec3f, // tangent space
    clearcoat_normal: vec3f, // tangent space
}

fn PBR_FN(uv0: vec2f, uv1: vec2f PBR_LOD_PARAM) -> PbrMaterialSample {
    let m = pbr_material;
    let base = PBR_SAMPLE(pbr_t0, pbr_s0, pbr_slot_uv(0u, uv0, uv1));
    let mr = PBR_SAMPLE(pbr_t1, pbr_s1, pbr_slot_uv(1u, uv0, uv1));
    let nt = PBR_SAMPLE(pbr_t2, pbr_s2, pbr_slot_uv(2u, uv0, uv1));
    let ao = PBR_SAMPLE(pbr_t3, pbr_s3, pbr_slot_uv(3u, uv0, uv1));
    let em = PBR_SAMPLE(pbr_t4, pbr_s4, pbr_slot_uv(4u, uv0, uv1));
    let cc = PBR_SAMPLE(pbr_t5, pbr_s5, pbr_slot_uv(5u, uv0, uv1));
    let ccr = PBR_SAMPLE(pbr_t6, pbr_s6, pbr_slot_uv(6u, uv0, uv1));
    let ccn = PBR_SAMPLE(pbr_t7, pbr_s7, pbr_slot_uv(7u, uv0, uv1));
    let sc = PBR_SAMPLE(pbr_t8, pbr_s8, pbr_slot_uv(8u, uv0, uv1));
    let sr = PBR_SAMPLE(pbr_t9, pbr_s9, pbr_slot_uv(9u, uv0, uv1));
    let tr = PBR_SAMPLE(pbr_t10, pbr_s10, pbr_slot_uv(10u, uv0, uv1));
    var s: PbrSurface;
    s.base_color = m.base_color.rgb * base.rgb;
    s.alpha = m.base_color.a * base.a;
    s.metallic = m.factors.x * mr.b;
    s.roughness = m.factors.y * mr.g;
    s.occlusion = 1.0 + m.factors.w * (ao.r - 1.0);
    s.emissive = m.emissive.rgb * em.rgb * m.emissive.w;
    s.ior = m.layers.x;
    s.clearcoat = m.layers.y * cc.r;
    s.clearcoat_roughness = m.layers.z * ccr.g;
    s.sheen_color = m.sheen.rgb * sc.rgb;
    s.sheen_roughness = m.sheen.w * sr.a;
    s.transmission = m.extra.x * tr.r;
    let n = select(vec3f(0.0, 0.0, 1.0), pbr_decode_normal(nt, m.factors.z), pbr_has(2u));
    let cn = select(vec3f(0.0, 0.0, 1.0), pbr_decode_normal(ccn, m.layers.w), pbr_has(7u));
    return PbrMaterialSample(s, n, cn);
}
"#;

/// WGSL for `pbr.wgsl` plus the material bindings at `group`.
///
/// With `implicit_lod` the sampling function is `pbr_material_surface(uv0, uv1)` and uses
/// screen-space derivatives (fragment stages only). Otherwise it is
/// `pbr_material_surface_level(uv0, uv1, lod)` with an explicit level of detail.
pub fn material_shader_source(group: u32, implicit_lod: bool) -> String {
    let material = MATERIAL_WGSL.replace("PBR_GROUP", &group.to_string());
    let material = if implicit_lod {
        material
            .replace("PBR_FN", "pbr_material_surface")
            .replace(" PBR_LOD_PARAM", "")
            .replace("PBR_SAMPLE(pbr_t", "textureSample(pbr_t")
    } else {
        material
            .replace("PBR_FN", "pbr_material_surface_level")
            .replace(" PBR_LOD_PARAM", ", lod: f32")
            .replace("PBR_SAMPLE(pbr_t", "pbr_sample_level(lod, pbr_t")
            + "\nfn pbr_sample_level(lod: f32, t: texture_2d<f32>, s: sampler, uv: vec2f) -> vec4f {\n    return textureSampleLevel(t, s, uv, lod);\n}\n"
    };
    format!("{}\n{material}", include_str!("pbr.wgsl"))
}

/// Bind group layout shared by every pass that samples imported materials.
pub fn material_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let mut entries = vec![wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(MATERIAL_UNIFORM_BYTES as u64),
        },
        count: None,
    }];
    for slot in 0..SLOTS.len() as u32 {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 1 + 2 * slot,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 2 + 2 * slot,
            visibility,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Imported material"),
        entries: &entries,
    })
}

fn address(mode: WrapMode) -> wgpu::AddressMode {
    match mode {
        WrapMode::Repeat => wgpu::AddressMode::Repeat,
        WrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    }
}

fn filter(mode: FilterMode) -> wgpu::FilterMode {
    match mode {
        FilterMode::Nearest => wgpu::FilterMode::Nearest,
        FilterMode::Linear => wgpu::FilterMode::Linear,
    }
}

/// Sampler descriptor equivalent to a glTF sampler. Without a mip filter only level 0 is read.
pub fn sampler_descriptor(desc: &SamplerDesc) -> wgpu::SamplerDescriptor<'static> {
    wgpu::SamplerDescriptor {
        label: Some("Imported material sampler"),
        address_mode_u: address(desc.wrap_s),
        address_mode_v: address(desc.wrap_t),
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: filter(desc.mag_filter),
        min_filter: filter(desc.min_filter),
        mipmap_filter: match desc.mipmap_filter {
            Some(FilterMode::Linear) => wgpu::MipmapFilterMode::Linear,
            _ => wgpu::MipmapFilterMode::Nearest,
        },
        lod_min_clamp: 0.0,
        lod_max_clamp: if desc.mipmap_filter.is_some() {
            32.0
        } else {
            0.0
        },
        ..Default::default()
    }
}

fn format(role: TextureRole) -> wgpu::TextureFormat {
    match role {
        TextureRole::Color => wgpu::TextureFormat::Rgba8UnormSrgb,
        TextureRole::Data | TextureRole::Normal => wgpu::TextureFormat::Rgba8Unorm,
    }
}

/// Uploads every level of `texture`'s mip chain, filtered according to `role`.
pub fn upload_material_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &MaterialTexture,
    role: TextureRole,
) -> Result<wgpu::Texture, MeshError> {
    let chain = texture
        .mip_chain(role)
        .map_err(|_| MeshError::InvalidColor)?;
    let levels = chain.levels();
    let gpu = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Imported material texture"),
        size: wgpu::Extent3d {
            width: levels[0].width,
            height: levels[0].height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: format(role),
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    for (mip, level) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu,
                mip_level: mip as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &level.rgba8,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * level.width),
                rows_per_image: Some(level.height),
            },
            wgpu::Extent3d {
                width: level.width,
                height: level.height,
                depth_or_array_layers: 1,
            },
        );
    }
    Ok(gpu)
}

/// Packs the factor uniform exactly as `PbrMaterialUniform` expects it.
pub fn pack_material_uniform(m: &GltfMaterial) -> [u8; MATERIAL_UNIFORM_BYTES] {
    let coat = m.clearcoat.clone().unwrap_or_default();
    let sheen = m.sheen.clone().unwrap_or_default();
    let transmission = m.transmission.as_ref().map_or(0.0, |t| t.factor);
    let (mode, cutoff) = match m.alpha_mode {
        AlphaMode::Opaque => (0.0, 0.0),
        AlphaMode::Mask { cutoff } => (1.0, cutoff),
        AlphaMode::Blend => (2.0, 0.0),
    };
    let floats: [[f32; 4]; 6] = [
        m.base_color_factor,
        [
            m.emissive_factor[0],
            m.emissive_factor[1],
            m.emissive_factor[2],
            m.emissive_strength,
        ],
        [
            m.metallic_factor,
            m.roughness_factor,
            m.normal_scale,
            m.occlusion_strength,
        ],
        [m.ior, coat.factor, coat.roughness_factor, coat.normal_scale],
        [
            sheen.color_factor[0],
            sheen.color_factor[1],
            sheen.color_factor[2],
            sheen.roughness_factor,
        ],
        [
            transmission,
            mode,
            cutoff,
            f32::from(u8::from(m.double_sided)),
        ],
    ];
    let textures = slot_textures(m);
    let mut sets = [0u32; 12];
    let mut transforms = [[0.0f32; 4]; 22];
    for (i, texture) in textures.iter().enumerate() {
        let (set, matrix) = texture.map_or((0, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]), |t| {
            (t.texcoord, t.transform.matrix())
        });
        sets[i] = set;
        if texture.is_some() {
            sets[11] |= 1 << i;
        }
        transforms[2 * i] = [matrix[0], matrix[1], matrix[2], 0.0];
        transforms[2 * i + 1] = [matrix[3], matrix[4], matrix[5], 0.0];
    }
    let mut out = [0u8; MATERIAL_UNIFORM_BYTES];
    let mut words = floats
        .iter()
        .flatten()
        .map(|v| v.to_le_bytes())
        .chain(sets.iter().map(|v| v.to_le_bytes()))
        .chain(transforms.iter().flatten().map(|v| v.to_le_bytes()));
    for chunk in out.chunks_exact_mut(4) {
        chunk.copy_from_slice(&words.next().unwrap_or([0; 4]));
    }
    out
}

fn slot_textures(m: &GltfMaterial) -> [Option<&MaterialTexture>; 11] {
    let coat = m.clearcoat.as_ref();
    let sheen = m.sheen.as_ref();
    [
        m.base_color_texture.as_ref(),
        m.metallic_roughness_texture.as_ref(),
        m.normal_texture.as_ref(),
        m.occlusion_texture.as_ref(),
        m.emissive_texture.as_ref(),
        coat.and_then(|c| c.texture.as_ref()),
        coat.and_then(|c| c.roughness_texture.as_ref()),
        coat.and_then(|c| c.normal_texture.as_ref()),
        sheen.and_then(|s| s.color_texture.as_ref()),
        sheen.and_then(|s| s.roughness_texture.as_ref()),
        m.transmission.as_ref().and_then(|t| t.texture.as_ref()),
    ]
}

/// One material resident on the GPU.
pub struct GpuMaterial {
    pub bind_group: wgpu::BindGroup,
    pub uniform: wgpu::Buffer,
    pub textures: Vec<Option<wgpu::Texture>>,
}

impl GpuMaterial {
    /// Validates, uploads every texture with its full mip chain and builds the bind group.
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        material: &GltfMaterial,
    ) -> Result<Self, MeshError> {
        material.validate().map_err(|_| MeshError::InvalidColor)?;
        let neutral = |format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Neutral material texel"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                &[255; 4],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            texture
        };
        let mut textures = Vec::with_capacity(SLOTS.len());
        let mut views = Vec::with_capacity(SLOTS.len());
        let mut samplers = Vec::with_capacity(SLOTS.len());
        for (texture, (_, role)) in slot_textures(material).into_iter().zip(SLOTS) {
            match texture {
                Some(t) => {
                    let gpu = upload_material_texture(device, queue, t, role)?;
                    views.push(gpu.create_view(&Default::default()));
                    samplers.push(device.create_sampler(&sampler_descriptor(&t.sampler)));
                    textures.push(Some(gpu));
                }
                None => {
                    views.push(neutral(format(role)).create_view(&Default::default()));
                    samplers
                        .push(device.create_sampler(&sampler_descriptor(&SamplerDesc::default())));
                    textures.push(None);
                }
            }
        }
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Imported material factors"),
            size: MATERIAL_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform, 0, &pack_material_uniform(material));
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        for (slot, (view, sampler)) in views.iter().zip(&samplers).enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + 2 * slot as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + 2 * slot as u32,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
        }
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Imported material"),
            layout,
            entries: &entries,
        });
        Ok(Self {
            bind_group,
            uniform,
            textures,
        })
    }
}

/// IEEE half-precision encoding with round-to-nearest-even, for the albedo table upload.
pub(crate) fn f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x7f_ffff;
    if value.is_nan() {
        return sign | 0x7e00;
    }
    if exponent >= 31 {
        return sign | 0x7c00;
    }
    if exponent <= 0 {
        if exponent < -10 {
            return sign;
        }
        let m = (mantissa | 0x80_0000) >> (1 - exponent);
        let round = (m >> 12) & 1 == 1 && (m & 0x1fff) != 0x1000
            || (m >> 13) & 1 == 1 && (m & 0x1fff) == 0x1000;
        return sign | ((m >> 13) as u16 + u16::from(round));
    }
    let half = (exponent as u32) << 10 | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    let round = rest > 0x1000 || (rest == 0x1000 && half & 1 == 1);
    sign | (half + u32::from(round)) as u16
}

/// The shared directional-albedo table as a filterable `Rgba16Float` texture.
pub struct PbrLutTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl PbrLutTexture {
    pub fn create(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let size = LUT_SIZE as u32;
        let extent = wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Directional albedo table"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let bytes: Vec<u8> = PbrLut::shared()
            .texels()
            .iter()
            .flatten()
            .flat_map(|v| f16_bits(*v).to_le_bytes())
            .collect();
        queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * size),
                rows_per_image: Some(size),
            },
            extent,
        );
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Directional albedo sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            texture,
            view,
            sampler,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clearcoat, TextureColorSpace, TextureData, TextureTransform};

    #[test]
    fn half_precision_matches_reference_values() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.5), 0x3800);
        assert_eq!(f16_bits(65504.0), 0x7bff);
        assert_eq!(f16_bits(1e6), 0x7c00);
        assert_eq!(f16_bits(5.960_464_5e-8), 1);
        let third = f16_bits(1.0 / 3.0);
        assert_eq!(third, 0x3555);
    }

    #[test]
    fn uniform_layout_packs_factors_sets_presence_and_transforms() {
        let texture = TextureData::new_rgba8(1, 1, vec![0; 4], TextureColorSpace::Linear).unwrap();
        let mut normal = MaterialTexture::new(texture);
        normal.texcoord = 1;
        normal.transform = TextureTransform {
            offset: [0.25, 0.5],
            rotation: 0.0,
            scale: [2.0, 3.0],
        };
        let m = GltfMaterial {
            base_color_factor: [0.1, 0.2, 0.3, 0.4],
            normal_texture: Some(normal),
            clearcoat: Some(Clearcoat {
                factor: 0.7,
                ..Clearcoat::default()
            }),
            alpha_mode: AlphaMode::Mask { cutoff: 0.6 },
            ..GltfMaterial::default()
        };
        let bytes = pack_material_uniform(&m);
        let f = |i: usize| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        let u = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([f(0), f(3)], [0.1, 0.4]);
        assert_eq!(f(13), 0.7); // layers.y
        assert_eq!([f(21), f(22)], [1.0, 0.6]); // alpha mode, cutoff
        assert_eq!(u(24 + 2), 1); // normal slot uses TEXCOORD_1
        assert_eq!(u(24 + 11), 1 << 2); // presence mask
        let t = 36 + 2 * 2 * 4;
        assert_eq!(
            [f(t), f(t + 2), f(t + 4 + 1), f(t + 4 + 2)],
            [2.0, 0.25, 3.0, 0.5]
        );
    }

    #[test]
    fn material_source_has_both_sampling_variants() {
        let fragment = material_shader_source(2, true);
        assert!(fragment.contains("@group(2) @binding(22) var pbr_s10"));
        assert!(fragment.contains("fn pbr_material_surface(uv0: vec2f, uv1: vec2f)"));
        let compute = material_shader_source(0, false);
        assert!(
            compute.contains("fn pbr_material_surface_level(uv0: vec2f, uv1: vec2f, lod: f32)")
        );
        for placeholder in ["PBR_FN", "PBR_SAMPLE", "PBR_GROUP", "PBR_LOD_PARAM"] {
            assert!(!compute.contains(placeholder) && !fragment.contains(placeholder));
        }
    }

    #[test]
    fn both_shader_variants_validate() {
        use wgpu::naga;
        for (source, entry) in [
            (
                material_shader_source(0, false),
                "@compute @workgroup_size(1) fn main() { let s = pbr_material_surface_level(vec2f(0.0), vec2f(0.0), 0.0); _ = s; }",
            ),
            (
                material_shader_source(1, true),
                "@fragment fn main() -> @location(0) vec4f { let s = pbr_material_surface(vec2f(0.0), vec2f(0.0)); return vec4f(s.surface.base_color, 1.0); }",
            ),
        ] {
            let module = naga::front::wgsl::parse_str(&format!("{source}\n{entry}"))
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{e:?}"));
        }
    }
}
