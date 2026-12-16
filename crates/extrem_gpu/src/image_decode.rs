//! Fail-closed decoding of embedded material images into validated RGBA8 textures.
//!
//! Only PNG and JPEG streams are accepted, identified by their signature rather than by a
//! declared media type. Dimensions are checked against the texture contract before the pixel
//! buffer is allocated, and every supported channel layout is expanded to RGBA8.
use crate::{
    MAX_TEXTURE_BYTES, MAX_TEXTURE_DIMENSION, TextureColorSpace, TextureData, TextureError,
};
use std::io::Cursor;
use std::sync::Arc;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
const JPEG_SIGNATURE: [u8; 3] = [0xff, 0xd8, 0xff];
/// Encoded image size accepted by the decoders.
pub const MAX_ENCODED_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Encoded image container recognised from the stream signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    /// Identifies a stream by its leading bytes. Media types are advisory and never trusted.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(&PNG_SIGNATURE) {
            Some(Self::Png)
        } else if bytes.starts_with(&JPEG_SIGNATURE) {
            Some(Self::Jpeg)
        } else {
            None
        }
    }
}

/// Decodes a PNG or JPEG stream into one RGBA8 texture.
///
/// `color_space` describes how the RGB bytes are to be interpreted (sRGB for base color and
/// emissive data, linear for normals, occlusion, metal and roughness). Alpha stays linear.
///
/// # Examples
/// ```
/// use extrem_gpu::{TextureColorSpace, decode_image};
/// assert!(decode_image(b"not an image", TextureColorSpace::Srgb).is_err());
/// ```
pub fn decode_image(
    bytes: &[u8],
    color_space: TextureColorSpace,
) -> Result<Arc<TextureData>, TextureError> {
    if bytes.len() > MAX_ENCODED_IMAGE_BYTES {
        return Err(TextureError::Capacity);
    }
    let (width, height, rgba) = match ImageFormat::sniff(bytes) {
        Some(ImageFormat::Png) => decode_png(bytes)?,
        Some(ImageFormat::Jpeg) => decode_jpeg(bytes)?,
        None => return Err(TextureError::UnsupportedImage),
    };
    TextureData::new_rgba8(width, height, rgba, color_space)
}

fn check_extent(width: u32, height: u32) -> Result<usize, TextureError> {
    if width == 0 || height == 0 || width > MAX_TEXTURE_DIMENSION || height > MAX_TEXTURE_DIMENSION
    {
        return Err(TextureError::InvalidExtent);
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or(TextureError::Capacity)?;
    if pixels.checked_mul(4).is_none_or(|b| b > MAX_TEXTURE_BYTES) {
        return Err(TextureError::Capacity);
    }
    Ok(pixels)
}

fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), TextureError> {
    let limits = png::Limits {
        bytes: MAX_TEXTURE_BYTES,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|_| TextureError::Decode)?;
    let (width, height) = reader.info().size();
    let pixels = check_extent(width, height)?;
    if reader.info().is_animated() {
        return Err(TextureError::UnsupportedImage);
    }
    let size = reader.output_buffer_size().ok_or(TextureError::Capacity)?;
    if size > MAX_TEXTURE_BYTES {
        return Err(TextureError::Capacity);
    }
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(size)
        .map_err(|_| TextureError::Capacity)?;
    buffer.resize(size, 0);
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|_| TextureError::Decode)?;
    if info.width != width || info.height != height || info.bit_depth != png::BitDepth::Eight {
        return Err(TextureError::Decode);
    }
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(TextureError::Decode),
    };
    let row = info.line_size;
    if row < width as usize * channels || buffer.len() < row * height as usize {
        return Err(TextureError::Decode);
    }
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(pixels * 4)
        .map_err(|_| TextureError::Capacity)?;
    for line in buffer.chunks_exact(row).take(height as usize) {
        for texel in line[..width as usize * channels].chunks_exact(channels) {
            rgba.extend_from_slice(&expand(texel));
        }
    }
    Ok((width, height, rgba))
}

fn expand(texel: &[u8]) -> [u8; 4] {
    match *texel {
        [l] => [l, l, l, 255],
        [l, a] => [l, l, l, a],
        [r, g, b] => [r, g, b, 255],
        [r, g, b, a] => [r, g, b, a],
        _ => [0, 0, 0, 255],
    }
}

fn decode_jpeg(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), TextureError> {
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(MAX_TEXTURE_BYTES);
    decoder.read_info().map_err(|_| TextureError::Decode)?;
    let info = decoder.info().ok_or(TextureError::Decode)?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let pixels = check_extent(width, height)?;
    let channels = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => 1,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::L16 | jpeg_decoder::PixelFormat::CMYK32 => {
            return Err(TextureError::UnsupportedImage);
        }
    };
    let decoded = decoder.decode().map_err(|_| TextureError::Decode)?;
    if decoded.len() != pixels * channels {
        return Err(TextureError::Decode);
    }
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(pixels * 4)
        .map_err(|_| TextureError::Capacity)?;
    for texel in decoded.chunks_exact(channels) {
        rgba.extend_from_slice(&expand(texel));
    }
    Ok((width, height, rgba))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimal valid PNG encoder used only by tests (stored deflate blocks).
    pub(crate) fn encode_png(width: u32, height: u32, channels: u8, data: &[u8]) -> Vec<u8> {
        let color_type = match channels {
            1 => 0u8,
            2 => 4,
            3 => 2,
            4 => 6,
            _ => panic!("channels"),
        };
        let mut raw = Vec::new();
        let row = width as usize * channels as usize;
        for line in data.chunks_exact(row) {
            raw.push(0);
            raw.extend_from_slice(line);
        }
        let mut z = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (i, block) in blocks.iter().enumerate() {
            z.push(u8::from(i + 1 == blocks.len()));
            let len = block.len() as u16;
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&(!len).to_le_bytes());
            z.extend_from_slice(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in &raw {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        z.extend_from_slice(&((b << 16) | a).to_be_bytes());
        let mut out = PNG_SIGNATURE.to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
        for (kind, body) in [(*b"IHDR", ihdr), (*b"IDAT", z), (*b"IEND", Vec::new())] {
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            let mut crc_input = kind.to_vec();
            crc_input.extend_from_slice(&body);
            out.extend_from_slice(&crc_input);
            out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        }
        out
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn png_layouts_expand_to_rgba8() {
        let gray = encode_png(2, 1, 1, &[10, 200]);
        let t = decode_image(&gray, TextureColorSpace::Linear).unwrap();
        assert_eq!(t.rgba8(), &[10, 10, 10, 255, 200, 200, 200, 255]);
        let ga = encode_png(1, 1, 2, &[7, 9]);
        assert_eq!(
            decode_image(&ga, TextureColorSpace::Linear)
                .unwrap()
                .rgba8(),
            &[7, 7, 7, 9]
        );
        let rgb = encode_png(1, 2, 3, &[1, 2, 3, 4, 5, 6]);
        let t = decode_image(&rgb, TextureColorSpace::Srgb).unwrap();
        assert_eq!((t.width(), t.height()), (1, 2));
        assert_eq!(t.rgba8(), &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(t.color_space(), TextureColorSpace::Srgb);
        let rgba = encode_png(1, 1, 4, &[9, 8, 7, 6]);
        assert_eq!(
            decode_image(&rgba, TextureColorSpace::Linear)
                .unwrap()
                .rgba8(),
            &[9, 8, 7, 6]
        );
    }

    #[test]
    fn rejects_unknown_truncated_and_oversized_streams() {
        assert_eq!(
            decode_image(b"GIF89a....", TextureColorSpace::Linear).unwrap_err(),
            TextureError::UnsupportedImage
        );
        let png = encode_png(2, 2, 4, &[0; 16]);
        assert!(decode_image(&png[..png.len() - 20], TextureColorSpace::Linear).is_err());
        // A header that claims a texture wider than the contract is rejected before decoding.
        let mut wide = encode_png(1, 1, 4, &[0; 4]);
        wide[16..20].copy_from_slice(&(MAX_TEXTURE_DIMENSION + 1).to_be_bytes());
        assert!(decode_image(&wide, TextureColorSpace::Linear).is_err());
        assert_eq!(
            decode_image(&[0xff, 0xd8, 0xff, 0x00], TextureColorSpace::Linear).unwrap_err(),
            TextureError::Decode
        );
    }
}
