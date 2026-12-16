//! Bounded CPU mip-chain generation for material textures.
//!
//! Each level is an area-weighted reduction of the previous one, so odd extents keep every
//! source texel's contribution. Colour data is filtered in linear light; normal maps are filtered
//! as unit vectors and renormalised. Level zero is the source payload, unchanged.
use crate::{TextureColorSpace, TextureData, TextureError};

/// How texel values are combined when a level is reduced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MipFilter {
    /// RGB in the texture's colour space (decoded to linear light before averaging), alpha linear.
    Color,
    /// Tangent-space normal in RGB (`[0, 1]` encoding of `[-1, 1]`), renormalised per texel.
    Normal,
}

/// One level of a mip chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

/// Full mip pyramid down to a 1x1 level.
#[derive(Clone, Debug)]
pub struct MipChain {
    levels: Vec<MipLevel>,
    color_space: TextureColorSpace,
    filter: MipFilter,
}

/// Number of levels in a complete chain for the given extent.
pub fn mip_level_count(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

impl MipChain {
    /// Builds the full pyramid. Total memory is bounded by 4/3 of the validated source payload.
    pub fn generate(texture: &TextureData, filter: MipFilter) -> Result<Self, TextureError> {
        let count = mip_level_count(texture.width(), texture.height()) as usize;
        let mut levels = Vec::new();
        levels
            .try_reserve_exact(count)
            .map_err(|_| TextureError::Capacity)?;
        levels.push(MipLevel {
            width: texture.width(),
            height: texture.height(),
            rgba8: texture.rgba8().to_vec(),
        });
        let srgb = texture.color_space() == TextureColorSpace::Srgb && filter == MipFilter::Color;
        let decode = decode_table(srgb);
        while levels.len() < count {
            let previous = levels.last().ok_or(TextureError::Capacity)?;
            levels.push(reduce(previous, filter, srgb, &decode)?);
        }
        Ok(Self {
            levels,
            color_space: texture.color_space(),
            filter,
        })
    }

    pub fn levels(&self) -> &[MipLevel] {
        &self.levels
    }

    pub fn color_space(&self) -> TextureColorSpace {
        self.color_space
    }

    pub fn filter(&self) -> MipFilter {
        self.filter
    }

    /// Exact payload of every level, excluding allocator and driver overhead.
    pub fn payload_bytes(&self) -> usize {
        self.levels.iter().map(|level| level.rgba8.len()).sum()
    }
}

fn decode_table(srgb: bool) -> [f32; 256] {
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if !srgb {
            v
        } else if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn encode(value: f32, srgb: bool) -> u8 {
    let v = value.clamp(0.0, 1.0);
    let e = if !srgb {
        v
    } else if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (e * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8
}

/// Source taps `(index, weight)` covering destination texel `d` when `src` shrinks to `dst`.
fn footprint(d: u32, src: u32, dst: u32) -> Vec<(usize, f32)> {
    let scale = src as f64 / dst as f64;
    let start = d as f64 * scale;
    let end = (d as f64 + 1.0) * scale;
    let mut taps = Vec::with_capacity(4);
    let mut i = start.floor() as u32;
    while (i as f64) < end && i < src {
        let overlap = (end.min(i as f64 + 1.0) - start.max(i as f64)).max(0.0);
        if overlap > 0.0 {
            taps.push((i as usize, (overlap / scale) as f32));
        }
        i += 1;
    }
    taps
}

fn reduce(
    source: &MipLevel,
    filter: MipFilter,
    srgb: bool,
    decode: &[f32; 256],
) -> Result<MipLevel, TextureError> {
    let width = (source.width / 2).max(1);
    let height = (source.height / 2).max(1);
    let xs: Vec<_> = (0..width)
        .map(|x| footprint(x, source.width, width))
        .collect();
    let ys: Vec<_> = (0..height)
        .map(|y| footprint(y, source.height, height))
        .collect();
    let mut rgba8 = Vec::new();
    rgba8
        .try_reserve_exact(width as usize * height as usize * 4)
        .map_err(|_| TextureError::Capacity)?;
    let stride = source.width as usize * 4;
    for row in &ys {
        for column in &xs {
            let mut sum = [0.0f32; 4];
            for &(y, wy) in row {
                for &(x, wx) in column {
                    let texel = &source.rgba8[y * stride + x * 4..][..4];
                    let w = wx * wy;
                    for c in 0..3 {
                        sum[c] += w * match filter {
                            MipFilter::Color => decode[texel[c] as usize],
                            MipFilter::Normal => f32::from(texel[c]) / 255.0 * 2.0 - 1.0,
                        };
                    }
                    sum[3] += w * f32::from(texel[3]) / 255.0;
                }
            }
            match filter {
                MipFilter::Color => {
                    for value in &sum[..3] {
                        rgba8.push(encode(*value, srgb));
                    }
                }
                MipFilter::Normal => {
                    let length = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
                    let n = if length > 1e-6 {
                        [sum[0] / length, sum[1] / length, sum[2] / length]
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                    for value in n {
                        rgba8.push(encode(value * 0.5 + 0.5, false));
                    }
                }
            }
            rgba8.push(encode(sum[3], false));
        }
    }
    Ok(MipLevel {
        width,
        height,
        rgba8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(width: u32, height: u32, rgba: Vec<u8>, space: TextureColorSpace) -> MipChain {
        let t = TextureData::new_rgba8(width, height, rgba, space).unwrap();
        MipChain::generate(&t, MipFilter::Color).unwrap()
    }

    #[test]
    fn level_counts_follow_the_largest_axis() {
        assert_eq!(mip_level_count(1, 1), 1);
        assert_eq!(mip_level_count(2, 1), 2);
        assert_eq!(mip_level_count(5, 3), 3);
        assert_eq!(mip_level_count(4096, 16), 13);
        let chain = texture(5, 3, vec![255; 60], TextureColorSpace::Linear);
        let extents: Vec<_> = chain
            .levels()
            .iter()
            .map(|level| (level.width, level.height))
            .collect();
        assert_eq!(extents, [(5, 3), (2, 1), (1, 1)]);
        assert_eq!(chain.payload_bytes(), 60 + 8 + 4);
    }

    #[test]
    fn srgb_checker_averages_in_linear_light() {
        // Black and white texels average to 0.5 linear, which encodes to sRGB 188, not 128.
        let rgba = vec![
            0, 0, 0, 255, 255, 255, 255, 255, //
            255, 255, 255, 255, 0, 0, 0, 255,
        ];
        let srgb = texture(2, 2, rgba.clone(), TextureColorSpace::Srgb);
        assert_eq!(srgb.levels()[1].rgba8, [188, 188, 188, 255]);
        let linear = texture(2, 2, rgba, TextureColorSpace::Linear);
        assert_eq!(linear.levels()[1].rgba8, [128, 128, 128, 255]);
    }

    #[test]
    fn odd_extents_keep_every_texel_weight() {
        // Three linear texels 0, 255, 0 reduce to one texel weighted 1/3 each.
        let rgba = [0u8, 255, 0].iter().flat_map(|&v| [v, v, v, 255]).collect();
        let chain = texture(3, 1, rgba, TextureColorSpace::Linear);
        assert_eq!(chain.levels()[1].rgba8, [85, 85, 85, 255]);
    }

    #[test]
    fn normal_levels_stay_unit_length() {
        // +X and +Z normals average to a renormalised 45 degree normal.
        let rgba = vec![255, 128, 128, 255, 128, 128, 255, 255];
        let t = TextureData::new_rgba8(2, 1, rgba, TextureColorSpace::Linear).unwrap();
        let chain = MipChain::generate(&t, MipFilter::Normal).unwrap();
        let n: Vec<f32> = chain.levels()[1].rgba8[..3]
            .iter()
            .map(|&v| f32::from(v) / 255.0 * 2.0 - 1.0)
            .collect();
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((length - 1.0).abs() < 0.02, "{length}");
        assert!((n[0] - n[2]).abs() < 0.02);
    }
}
