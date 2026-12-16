//! Complete metal/roughness material contract imported from glTF 2.0 material data.
//!
//! The struct mirrors the core material model plus the clear-coat, sheen, transmission,
//! index-of-refraction, emissive-strength and texture-transform extensions. `sample` is the CPU
//! reference for what the GPU material stage must produce at one surface point.
use crate::{MipChain, MipFilter, TextureColorSpace, TextureData, TextureError};
use std::sync::Arc;

/// Texture-coordinate addressing outside `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WrapMode {
    #[default]
    Repeat,
    ClampToEdge,
    MirroredRepeat,
}

/// Texel reconstruction filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FilterMode {
    Nearest,
    #[default]
    Linear,
}

/// Sampler state from a glTF sampler, with defaults for omitted fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SamplerDesc {
    pub wrap_s: WrapMode,
    pub wrap_t: WrapMode,
    pub mag_filter: FilterMode,
    pub min_filter: FilterMode,
    /// `None` when the minification filter does not use mip levels.
    pub mipmap_filter: Option<FilterMode>,
}

impl Default for SamplerDesc {
    fn default() -> Self {
        Self {
            wrap_s: WrapMode::Repeat,
            wrap_t: WrapMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: Some(FilterMode::Linear),
        }
    }
}

/// UV transform applied before sampling: `scale`, then `rotation` (radians), then `offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureTransform {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: [f32; 2],
}

impl Default for TextureTransform {
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            rotation: 0.0,
            scale: [1.0; 2],
        }
    }
}

impl TextureTransform {
    pub fn apply(&self, uv: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.rotation.sin_cos();
        let x = uv[0] * self.scale[0];
        let y = uv[1] * self.scale[1];
        [
            c * x - s * y + self.offset[0],
            s * x + c * y + self.offset[1],
        ]
    }

    /// Row-major 2x3 affine matrix `[a, b, tx, c, d, ty]` for shader upload.
    pub fn matrix(&self) -> [f32; 6] {
        let (s, c) = self.rotation.sin_cos();
        [
            c * self.scale[0],
            -s * self.scale[1],
            self.offset[0],
            s * self.scale[0],
            c * self.scale[1],
            self.offset[1],
        ]
    }
}

/// Which data a texture slot holds; this decides colour space and mip filtering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureRole {
    /// sRGB colour: base colour, emissive, sheen colour.
    Color,
    /// Linear scalar data in specific channels: metal/rough, occlusion, coat, transmission.
    Data,
    /// Tangent-space normal.
    Normal,
}

impl TextureRole {
    pub fn color_space(self) -> TextureColorSpace {
        match self {
            Self::Color => TextureColorSpace::Srgb,
            Self::Data | Self::Normal => TextureColorSpace::Linear,
        }
    }

    pub fn mip_filter(self) -> MipFilter {
        match self {
            Self::Normal => MipFilter::Normal,
            Self::Color | Self::Data => MipFilter::Color,
        }
    }
}

/// One bound texture with its coordinate set, sampler and optional UV transform.
#[derive(Clone, Debug)]
pub struct MaterialTexture {
    pub texture: Arc<TextureData>,
    /// 0 for `TEXCOORD_0`, 1 for `TEXCOORD_1`.
    pub texcoord: u32,
    pub sampler: SamplerDesc,
    pub transform: TextureTransform,
}

impl MaterialTexture {
    pub fn new(texture: Arc<TextureData>) -> Self {
        Self {
            texture,
            texcoord: 0,
            sampler: SamplerDesc::default(),
            transform: TextureTransform::default(),
        }
    }

    /// Full mip pyramid for upload, filtered according to `role`.
    pub fn mip_chain(&self, role: TextureRole) -> Result<MipChain, TextureError> {
        if self.texture.color_space() != role.color_space() {
            return Err(TextureError::InvalidMaterial);
        }
        MipChain::generate(&self.texture, role.mip_filter())
    }

    /// Bilinear or nearest level-zero sample, decoded to linear `[0, 1]` RGBA.
    pub fn sample(&self, uv0: [f32; 2], uv1: [f32; 2]) -> Result<[f32; 4], TextureError> {
        let uv = self
            .transform
            .apply(if self.texcoord == 1 { uv1 } else { uv0 });
        if !uv.iter().all(|v| v.is_finite()) {
            return Err(TextureError::InvalidUv);
        }
        let t = &self.texture;
        let (w, h) = (t.width() as i64, t.height() as i64);
        let fetch = |x: i64, y: i64| -> [f32; 4] {
            let x = wrap(x, w, self.sampler.wrap_s);
            let y = wrap(y, h, self.sampler.wrap_t);
            let i = ((y * w + x) * 4) as usize;
            let b = &t.rgba8()[i..i + 4];
            let mut out = [0.0; 4];
            for c in 0..4 {
                let v = f32::from(b[c]) / 255.0;
                out[c] = if c < 3 && t.color_space() == TextureColorSpace::Srgb {
                    srgb_to_linear(v)
                } else {
                    v
                };
            }
            out
        };
        let x = uv[0] * w as f32 - 0.5;
        let y = uv[1] * h as f32 - 0.5;
        if self.sampler.mag_filter == FilterMode::Nearest {
            return Ok(fetch((x + 0.5).floor() as i64, (y + 0.5).floor() as i64));
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (
            fetch(x0, y0),
            fetch(x0 + 1, y0),
            fetch(x0, y0 + 1),
            fetch(x0 + 1, y0 + 1),
        );
        Ok(std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = c[i] + (d[i] - c[i]) * fx;
            top + (bottom - top) * fy
        }))
    }
}

fn wrap(i: i64, n: i64, mode: WrapMode) -> i64 {
    match mode {
        WrapMode::ClampToEdge => i.clamp(0, n - 1),
        WrapMode::Repeat => i.rem_euclid(n),
        WrapMode::MirroredRepeat => {
            let period = i.rem_euclid(2 * n);
            if period < n {
                period
            } else {
                2 * n - 1 - period
            }
        }
    }
}

pub(crate) fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// How coverage is derived from base-colour alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}

/// Clear-coat layer over the base material.
#[derive(Clone, Debug, Default)]
pub struct Clearcoat {
    pub factor: f32,
    /// Red channel scales `factor`.
    pub texture: Option<MaterialTexture>,
    pub roughness_factor: f32,
    /// Green channel scales `roughness_factor`.
    pub roughness_texture: Option<MaterialTexture>,
    pub normal_texture: Option<MaterialTexture>,
    pub normal_scale: f32,
}

/// Retro-reflective fibre layer for cloth.
#[derive(Clone, Debug, Default)]
pub struct Sheen {
    pub color_factor: [f32; 3],
    /// RGB scales `color_factor` (sRGB).
    pub color_texture: Option<MaterialTexture>,
    pub roughness_factor: f32,
    /// Alpha channel scales `roughness_factor`.
    pub roughness_texture: Option<MaterialTexture>,
}

/// Thin-surface specular transmission.
#[derive(Clone, Debug, Default)]
pub struct Transmission {
    pub factor: f32,
    /// Red channel scales `factor`.
    pub texture: Option<MaterialTexture>,
}

/// glTF metal/roughness material with its supported extensions.
#[derive(Clone, Debug)]
pub struct GltfMaterial {
    pub name: Option<String>,
    pub base_color_factor: [f32; 4],
    pub base_color_texture: Option<MaterialTexture>,
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    /// Blue channel scales metal, green channel scales roughness.
    pub metallic_roughness_texture: Option<MaterialTexture>,
    pub normal_texture: Option<MaterialTexture>,
    pub normal_scale: f32,
    /// Red channel is ambient occlusion.
    pub occlusion_texture: Option<MaterialTexture>,
    pub occlusion_strength: f32,
    pub emissive_factor: [f32; 3],
    pub emissive_texture: Option<MaterialTexture>,
    pub emissive_strength: f32,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
    pub ior: f32,
    pub clearcoat: Option<Clearcoat>,
    pub sheen: Option<Sheen>,
    pub transmission: Option<Transmission>,
}

impl Default for GltfMaterial {
    fn default() -> Self {
        Self {
            name: None,
            base_color_factor: [1.0; 4],
            base_color_texture: None,
            metallic_factor: 1.0,
            roughness_factor: 1.0,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive_factor: [0.0; 3],
            emissive_texture: None,
            emissive_strength: 1.0,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            ior: 1.5,
            clearcoat: None,
            sheen: None,
            transmission: None,
        }
    }
}

/// Largest accepted `emissive_strength`; physically based scenes stay far below it.
pub const MAX_EMISSIVE_STRENGTH: f32 = 1.0e5;

/// Material inputs resolved at one surface point, all linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub base_color: [f32; 3],
    pub alpha: f32,
    pub metallic: f32,
    /// Perceptual roughness in `[0, 1]`.
    pub roughness: f32,
    pub occlusion: f32,
    pub emissive: [f32; 3],
    /// Tangent-space shading normal (unit, +Z is the geometric normal).
    pub normal: [f32; 3],
    pub ior: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub clearcoat_normal: [f32; 3],
    pub sheen_color: [f32; 3],
    pub sheen_roughness: f32,
    pub transmission: f32,
}

impl Default for SurfaceSample {
    fn default() -> Self {
        Self {
            base_color: [1.0; 3],
            alpha: 1.0,
            metallic: 0.0,
            roughness: 0.5,
            occlusion: 1.0,
            emissive: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.0,
            clearcoat_normal: [0.0, 0.0, 1.0],
            sheen_color: [0.0; 3],
            sheen_roughness: 0.0,
            transmission: 0.0,
        }
    }
}

fn unit(range: f32) -> bool {
    range.is_finite() && (0.0..=1.0).contains(&range)
}

fn decode_normal(texel: [f32; 4], scale: f32) -> [f32; 3] {
    let x = (texel[0] * 2.0 - 1.0) * scale;
    let y = (texel[1] * 2.0 - 1.0) * scale;
    let z = texel[2] * 2.0 - 1.0;
    let length = (x * x + y * y + z * z).sqrt();
    if length > 1e-6 && length.is_finite() {
        [x / length, y / length, z / length]
    } else {
        [0.0, 0.0, 1.0]
    }
}

impl GltfMaterial {
    /// Every texture slot with the role that decides its upload format and mip filter.
    pub fn texture_slots(&self) -> Vec<(&'static str, &MaterialTexture, TextureRole)> {
        use TextureRole::{Color, Data, Normal};
        let coat = self.clearcoat.as_ref();
        let sheen = self.sheen.as_ref();
        let candidates: [(&'static str, Option<&MaterialTexture>, TextureRole); 11] = [
            ("baseColor", self.base_color_texture.as_ref(), Color),
            (
                "metallicRoughness",
                self.metallic_roughness_texture.as_ref(),
                Data,
            ),
            ("normal", self.normal_texture.as_ref(), Normal),
            ("occlusion", self.occlusion_texture.as_ref(), Data),
            ("emissive", self.emissive_texture.as_ref(), Color),
            ("clearcoat", coat.and_then(|c| c.texture.as_ref()), Data),
            (
                "clearcoatRoughness",
                coat.and_then(|c| c.roughness_texture.as_ref()),
                Data,
            ),
            (
                "clearcoatNormal",
                coat.and_then(|c| c.normal_texture.as_ref()),
                Normal,
            ),
            (
                "sheenColor",
                sheen.and_then(|s| s.color_texture.as_ref()),
                Color,
            ),
            (
                "sheenRoughness",
                sheen.and_then(|s| s.roughness_texture.as_ref()),
                Data,
            ),
            (
                "transmission",
                self.transmission.as_ref().and_then(|t| t.texture.as_ref()),
                Data,
            ),
        ];
        candidates
            .into_iter()
            .filter_map(|(name, texture, role)| texture.map(|t| (name, t, role)))
            .collect()
    }

    /// Fail-closed range checks for every factor, and colour space checks for every texture.
    pub fn validate(&self) -> Result<(), TextureError> {
        let bad = TextureError::InvalidMaterial;
        let mut ok = self.base_color_factor.iter().all(|v| unit(*v))
            && unit(self.metallic_factor)
            && unit(self.roughness_factor)
            && unit(self.occlusion_strength)
            && self.emissive_factor.iter().all(|v| unit(*v))
            && self.normal_scale.is_finite()
            && self.normal_scale.abs() <= 16.0
            && self.emissive_strength.is_finite()
            && (0.0..=MAX_EMISSIVE_STRENGTH).contains(&self.emissive_strength)
            && self.ior.is_finite()
            && (self.ior == 0.0 || (1.0..=4.0).contains(&self.ior));
        if let AlphaMode::Mask { cutoff } = self.alpha_mode {
            ok &= cutoff.is_finite() && cutoff >= 0.0;
        }
        if let Some(coat) = &self.clearcoat {
            ok &= unit(coat.factor)
                && unit(coat.roughness_factor)
                && coat.normal_scale.is_finite()
                && coat.normal_scale.abs() <= 16.0;
        }
        if let Some(sheen) = &self.sheen {
            ok &= sheen.color_factor.iter().all(|v| unit(*v)) && unit(sheen.roughness_factor);
        }
        if let Some(transmission) = &self.transmission {
            ok &= unit(transmission.factor);
        }
        if !ok {
            return Err(bad);
        }
        for (_, texture, role) in self.texture_slots() {
            if texture.texture.color_space() != role.color_space() || texture.texcoord > 1 {
                return Err(bad);
            }
            let t = &texture.transform;
            if !t
                .offset
                .iter()
                .chain(&t.scale)
                .chain([&t.rotation])
                .all(|v| v.is_finite())
            {
                return Err(bad);
            }
        }
        Ok(())
    }

    /// CPU reference of the material stage at one point with both texture-coordinate sets.
    pub fn sample(&self, uv0: [f32; 2], uv1: [f32; 2]) -> Result<SurfaceSample, TextureError> {
        self.validate()?;
        let read = |slot: &Option<MaterialTexture>| -> Result<[f32; 4], TextureError> {
            slot.as_ref().map_or(Ok([1.0; 4]), |t| t.sample(uv0, uv1))
        };
        let base = read(&self.base_color_texture)?;
        let mr = read(&self.metallic_roughness_texture)?;
        let ao = read(&self.occlusion_texture)?;
        let emissive = read(&self.emissive_texture)?;
        let normal = match &self.normal_texture {
            Some(t) => decode_normal(t.sample(uv0, uv1)?, self.normal_scale),
            None => [0.0, 0.0, 1.0],
        };
        let mut sample = SurfaceSample {
            base_color: std::array::from_fn(|i| self.base_color_factor[i] * base[i]),
            alpha: self.base_color_factor[3] * base[3],
            metallic: self.metallic_factor * mr[2],
            roughness: self.roughness_factor * mr[1],
            occlusion: 1.0 + self.occlusion_strength * (ao[0] - 1.0),
            emissive: std::array::from_fn(|i| {
                self.emissive_factor[i] * emissive[i] * self.emissive_strength
            }),
            normal,
            ior: self.ior,
            ..SurfaceSample::default()
        };
        if let Some(coat) = &self.clearcoat {
            sample.clearcoat = coat.factor * read(&coat.texture)?[0];
            sample.clearcoat_roughness = coat.roughness_factor * read(&coat.roughness_texture)?[1];
            sample.clearcoat_normal = match &coat.normal_texture {
                Some(t) => decode_normal(t.sample(uv0, uv1)?, coat.normal_scale),
                None => [0.0, 0.0, 1.0],
            };
        }
        if let Some(sheen) = &self.sheen {
            let color = read(&sheen.color_texture)?;
            sample.sheen_color = std::array::from_fn(|i| sheen.color_factor[i] * color[i]);
            sample.sheen_roughness = sheen.roughness_factor * read(&sheen.roughness_texture)?[3];
        }
        if let Some(transmission) = &self.transmission {
            sample.transmission = transmission.factor * read(&transmission.texture)?[0];
        }
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(rgba: Vec<u8>, w: u32, h: u32, space: TextureColorSpace) -> MaterialTexture {
        MaterialTexture::new(TextureData::new_rgba8(w, h, rgba, space).unwrap())
    }

    #[test]
    fn channels_follow_the_material_contract() {
        let material = GltfMaterial {
            base_color_factor: [0.5, 1.0, 1.0, 1.0],
            base_color_texture: Some(texture(
                vec![255, 188, 0, 128],
                1,
                1,
                TextureColorSpace::Srgb,
            )),
            metallic_roughness_texture: Some(texture(
                vec![0, 51, 204, 0],
                1,
                1,
                TextureColorSpace::Linear,
            )),
            occlusion_texture: Some(texture(
                vec![0, 255, 255, 255],
                1,
                1,
                TextureColorSpace::Linear,
            )),
            occlusion_strength: 0.25,
            emissive_factor: [1.0, 0.0, 0.0],
            emissive_strength: 4.0,
            ..GltfMaterial::default()
        };
        let s = material.sample([0.3, 0.7], [0.0; 2]).unwrap();
        assert!((s.base_color[0] - 0.5).abs() < 1e-6);
        assert!((s.base_color[1] - 0.5029).abs() < 1e-3);
        assert!((s.alpha - 128.0 / 255.0).abs() < 1e-6);
        assert!((s.roughness - 0.2).abs() < 1e-6);
        assert!((s.metallic - 0.8).abs() < 1e-6);
        assert!((s.occlusion - 0.75).abs() < 1e-6);
        assert_eq!(s.emissive, [4.0, 0.0, 0.0]);
    }

    #[test]
    fn wrap_modes_and_bilinear_filter() {
        let mut t = texture(
            vec![0, 0, 0, 255, 255, 255, 255, 255],
            2,
            1,
            TextureColorSpace::Linear,
        );
        // Halfway between texel centres.
        assert!((t.sample([0.5, 0.5], [0.0; 2]).unwrap()[0] - 0.5).abs() < 1e-6);
        // Repeat blends the last texel with the first across the seam.
        assert!((t.sample([1.0, 0.5], [0.0; 2]).unwrap()[0] - 0.5).abs() < 1e-6);
        t.sampler.wrap_s = WrapMode::ClampToEdge;
        assert!((t.sample([1.0, 0.5], [0.0; 2]).unwrap()[0] - 1.0).abs() < 1e-6);
        t.sampler.wrap_s = WrapMode::MirroredRepeat;
        assert!((t.sample([1.0, 0.5], [0.0; 2]).unwrap()[0] - 1.0).abs() < 1e-6);
        t.sampler.mag_filter = FilterMode::Nearest;
        t.texcoord = 1;
        assert_eq!(t.sample([0.9, 0.0], [0.1, 0.0]).unwrap()[0], 0.0);
        t.transform.offset = [0.5, 0.0];
        assert_eq!(t.sample([0.9, 0.0], [0.1, 0.0]).unwrap()[0], 1.0);
    }

    #[test]
    fn normal_scale_and_extension_layers() {
        let material = GltfMaterial {
            normal_texture: Some(texture(
                vec![255, 128, 255, 255],
                1,
                1,
                TextureColorSpace::Linear,
            )),
            normal_scale: 0.0,
            clearcoat: Some(Clearcoat {
                factor: 1.0,
                roughness_factor: 0.1,
                normal_scale: 1.0,
                ..Clearcoat::default()
            }),
            sheen: Some(Sheen {
                color_factor: [0.9, 0.1, 0.1],
                roughness_factor: 0.6,
                ..Sheen::default()
            }),
            transmission: Some(Transmission {
                factor: 0.7,
                texture: None,
            }),
            ..GltfMaterial::default()
        };
        let s = material.sample([0.0; 2], [0.0; 2]).unwrap();
        assert_eq!(s.normal, [0.0, 0.0, 1.0]);
        assert_eq!(s.clearcoat, 1.0);
        assert!((s.clearcoat_roughness - 0.1).abs() < 1e-6);
        assert_eq!(s.sheen_color, [0.9, 0.1, 0.1]);
        assert!((s.transmission - 0.7).abs() < 1e-6);
    }

    #[test]
    fn invalid_factors_and_colour_spaces_are_rejected() {
        let mut m = GltfMaterial {
            roughness_factor: 1.5,
            ..GltfMaterial::default()
        };
        assert!(m.validate().is_err());
        m.roughness_factor = 1.0;
        m.base_color_texture = Some(texture(vec![0; 4], 1, 1, TextureColorSpace::Linear));
        assert_eq!(m.validate(), Err(TextureError::InvalidMaterial));
        m.base_color_texture = None;
        m.ior = 0.5;
        assert!(m.validate().is_err());
        m.ior = 1.0;
        m.emissive_strength = f32::NAN;
        assert!(m.validate().is_err());
    }
}
