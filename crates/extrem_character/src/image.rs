//! RGBA8 images, PNG decoding and encoding with fail-closed size limits.

use crate::CharacterError;

/// Straight-alpha RGBA8 image stored row by row from the top-left corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbaImage {
    /// Largest accepted side, in pixels, for any input image.
    pub const MAX_SIDE: u32 = 4096;

    /// Wrap raw RGBA8 bytes. Rejects empty, oversized or inconsistent buffers.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, CharacterError> {
        if width == 0 || height == 0 || width > Self::MAX_SIDE || height > Self::MAX_SIDE {
            return Err(CharacterError::ImageSize { width, height });
        }
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(CharacterError::ImageBufferLength {
                expected: width as usize * height as usize * 4,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Solid image, mainly useful for tests and placeholders.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Result<Self, CharacterError> {
        let count = width as usize * height as usize;
        Self::new(width, height, rgba.repeat(count))
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        (y as usize * self.width as usize + x as usize) * 4
    }

    /// Pixel at `(x, y)`. Panics when out of bounds, like slice indexing.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height, "pixel out of bounds");
        let o = self.offset(x, y);
        [
            self.pixels[o],
            self.pixels[o + 1],
            self.pixels[o + 2],
            self.pixels[o + 3],
        ]
    }

    /// Overwrite the pixel at `(x, y)`. Panics when out of bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        assert!(x < self.width && y < self.height, "pixel out of bounds");
        let o = self.offset(x, y);
        self.pixels[o..o + 4].copy_from_slice(&rgba);
    }

    /// Decode a PNG file. Palette, grey and 16-bit inputs are expanded to RGBA8.
    pub fn decode_png(bytes: &[u8]) -> Result<Self, CharacterError> {
        let limit = Self::MAX_SIDE as usize * Self::MAX_SIDE as usize * 8;
        let mut decoder = png::Decoder::new_with_limits(bytes, png::Limits { bytes: limit });
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| CharacterError::Png(e.to_string()))?;
        let (width, height) = {
            let info = reader.info();
            (info.width, info.height)
        };
        if width == 0 || height == 0 || width > Self::MAX_SIDE || height > Self::MAX_SIDE {
            return Err(CharacterError::ImageSize { width, height });
        }
        let mut buffer = vec![0; reader.output_buffer_size()];
        let frame = reader
            .next_frame(&mut buffer)
            .map_err(|e| CharacterError::Png(e.to_string()))?;
        let data = &buffer[..frame.buffer_size()];
        let channels = match frame.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => {
                return Err(CharacterError::Png("unexpanded palette image".into()));
            }
        };
        if frame.bit_depth != png::BitDepth::Eight {
            return Err(CharacterError::Png("unsupported bit depth".into()));
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in 0..height as usize {
            let line = &data[row * frame.line_size..][..width as usize * channels];
            for px in line.chunks_exact(channels) {
                pixels.extend_from_slice(&match channels {
                    1 => [px[0], px[0], px[0], 255],
                    2 => [px[0], px[0], px[0], px[1]],
                    3 => [px[0], px[1], px[2], 255],
                    _ => [px[0], px[1], px[2], px[3]],
                });
            }
        }
        Self::new(width, height, pixels)
    }

    /// Encode as an RGBA8 PNG file.
    pub fn encode_png(&self) -> Result<Vec<u8>, CharacterError> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|e| CharacterError::Png(e.to_string()))?;
            writer
                .write_image_data(&self.pixels)
                .map_err(|e| CharacterError::Png(e.to_string()))?;
        }
        Ok(out)
    }

    /// Internal constructor for buffers whose size is known to be right.
    pub(crate) fn from_parts(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        debug_assert_eq!(pixels.len(), width as usize * height as usize * 4);
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Bilinear resampling to exactly `width` by `height` pixels.
    pub fn resized(&self, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        let sx = self.width as f32 / width as f32;
        let sy = self.height as f32 / height as f32;
        for y in 0..height {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (self.height - 1) as f32);
            let (y0, ty) = (fy.floor() as u32, fy.fract());
            let y1 = (y0 + 1).min(self.height - 1);
            for x in 0..width {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (self.width - 1) as f32);
                let (x0, tx) = (fx.floor() as u32, fx.fract());
                let x1 = (x0 + 1).min(self.width - 1);
                let [a, b, c, d] =
                    [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| self.pixel(x, y));
                for ch in 0..4 {
                    let top = f32::from(a[ch]) * (1.0 - tx) + f32::from(b[ch]) * tx;
                    let bottom = f32::from(c[ch]) * (1.0 - tx) + f32::from(d[ch]) * tx;
                    pixels.push((top * (1.0 - ty) + bottom * ty).round() as u8);
                }
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Area-averaged downscale so that neither side exceeds `max_side`.
    pub fn downscaled(&self, max_side: u32) -> Self {
        let max_side = max_side.max(1);
        let longest = self.width.max(self.height);
        if longest <= max_side {
            return self.clone();
        }
        let factor = longest.div_ceil(max_side);
        let width = self.width.div_ceil(factor);
        let height = self.height.div_ceil(factor);
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for sy in y * factor..((y + 1) * factor).min(self.height) {
                    for sx in x * factor..((x + 1) * factor).min(self.width) {
                        let p = self.pixel(sx, sy);
                        for (s, v) in sum.iter_mut().zip(p) {
                            *s += u32::from(v);
                        }
                        count += 1;
                    }
                }
                pixels.extend(sum.map(|s| ((s + count / 2) / count) as u8));
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_inconsistent_buffers() {
        assert!(RgbaImage::new(0, 4, vec![]).is_err());
        assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
        assert!(RgbaImage::new(RgbaImage::MAX_SIDE + 1, 1, vec![0; 0]).is_err());
    }

    #[test]
    fn png_round_trip_preserves_pixels() {
        let mut image = RgbaImage::filled(5, 3, [10, 20, 30, 255]).unwrap();
        image.set_pixel(4, 2, [200, 100, 50, 128]);
        let bytes = image.encode_png().unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(RgbaImage::decode_png(&bytes).unwrap(), image);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(RgbaImage::decode_png(b"not a png").is_err());
    }

    #[test]
    fn resize_keeps_flat_colours_and_size() {
        let image = RgbaImage::filled(7, 3, [10, 200, 30, 255]).unwrap();
        let big = image.resized(20, 9);
        assert_eq!((big.width(), big.height()), (20, 9));
        assert!(
            big.pixels()
                .chunks_exact(4)
                .all(|p| p == [10, 200, 30, 255])
        );
    }

    #[test]
    fn downscale_averages_blocks() {
        let mut image = RgbaImage::filled(4, 2, [0, 0, 0, 255]).unwrap();
        image.set_pixel(0, 0, [200, 200, 200, 255]);
        let small = image.downscaled(2);
        assert_eq!((small.width(), small.height()), (2, 1));
        assert_eq!(small.pixel(0, 0), [50, 50, 50, 255]);
        assert_eq!(small.pixel(1, 0), [0, 0, 0, 255]);
    }
}
