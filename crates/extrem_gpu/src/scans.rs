//! Fixed CC0 ambientCG tiles. RGBA layers hold sRGB + roughness and GL normal + height.
//! Decode only the eight bundled JPEGs. Full resolution is retained in level zero.
use crate::MeshError;
use std::sync::OnceLock;
const SIDE: usize = 1024;
const LEVELS: u32 = 11;
const CHANNELS: usize = 4;
type Pyramid = Vec<Vec<u8>>;
macro_rules! tile {
    ($name:literal,$suffix:literal) => {
        include_bytes!(concat!("../scans/", $name, "-", $suffix, ".jpg")).as_slice()
    };
}
fn read(bytes: &[u8], channels: usize) -> Result<Vec<u8>, MeshError> {
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(SIDE * SIDE * 3);
    decoder.read_info().map_err(|_| MeshError::InvalidColor)?;
    let info = decoder.info().ok_or(MeshError::InvalidColor)?;
    if info.width as usize != SIDE
        || info.height as usize != SIDE
        || info.pixel_format.pixel_bytes() != channels
    {
        return Err(MeshError::Capacity);
    }
    let pixels = decoder.decode().map_err(|_| MeshError::InvalidColor)?;
    if pixels.len() != SIDE * SIDE * channels {
        return Err(MeshError::Capacity);
    }
    Ok(pixels)
}
fn pyramid() -> Result<Pyramid, MeshError> {
    let pairs = [
        (tile!("Bark016", "Color"), tile!("Bark016", "Roughness")),
        (
            tile!("Bark016", "NormalGL"),
            tile!("Bark016", "Displacement"),
        ),
        (tile!("Wood092", "Color"), tile!("Wood092", "Roughness")),
        (
            tile!("Wood092", "NormalGL"),
            tile!("Wood092", "Displacement"),
        ),
    ];
    let mut base = Vec::with_capacity(SIDE * SIDE * CHANNELS * 4);
    for (a, b) in pairs {
        let rgb = read(a, 3)?;
        let scalar = read(b, 1)?;
        for (c, v) in rgb.chunks_exact(3).zip(scalar) {
            base.extend_from_slice(c);
            base.push(v);
        }
    }
    let mut mip = vec![base];
    for level in 1..LEVELS {
        let w = SIDE >> level;
        let prev = &mip[level as usize - 1];
        let mut next = Vec::with_capacity(w * w * 4 * CHANNELS);
        for layer in 0..4 {
            for y in 0..w {
                for x in 0..w {
                    let start = ((layer * w + y) * w * 4 + 2 * x) * 4;
                    for k in 0..4 {
                        let color = layer % 2 == 0 && k < 3;
                        let sum: u32 = [0, 4, w * 8, w * 8 + 4]
                            .into_iter()
                            .map(|offset| {
                                let v = u32::from(prev[start + k + offset]);
                                if color { v * v } else { v }
                            })
                            .sum();
                        // Gamma 2 approximation for colour, linear for scalar and vector data.
                        next.push(if color {
                            (sum as f32 * 0.25).sqrt().round() as u8
                        } else {
                            ((sum + 2) / 4) as u8
                        });
                    }
                }
            }
        }
        mip.push(next);
    }
    Ok(mip)
}
pub(crate) fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Result<wgpu::TextureView, MeshError> {
    static MIPS: OnceLock<Option<Pyramid>> = OnceLock::new();
    let data = MIPS
        .get_or_init(|| pyramid().ok())
        .as_ref()
        .ok_or(MeshError::InvalidColor)?;
    let extent = wgpu::Extent3d {
        width: SIDE as u32,
        height: SIDE as u32,
        depth_or_array_layers: 4,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ambientCG Bark016 and Wood092"),
        size: extent,
        mip_level_count: LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, bytes) in data.iter().enumerate() {
        let w = extent.width >> level;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                mip_level: level as u32,
                ..texture.as_image_copy()
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(w),
            },
            wgpu::Extent3d {
                width: w,
                height: w,
                ..extent
            },
        );
    }
    Ok(texture.create_view(&Default::default()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_channels_and_mips() {
        assert!(read(b"bad", 3).is_err());
        let levels = pyramid().unwrap();
        assert_eq!(levels.len(), 11);
        for (i, level) in levels.iter().enumerate() {
            assert_eq!(level.len(), (SIDE >> i).pow(2) * 16);
        }
        let last = levels.last().unwrap();
        assert!(last[6] > 157 && last[14] > 180);
        assert_ne!(last[..4], last[8..12]);
    }
}
