//! Texture preparation: bleed the character's colours into the background so
//! that projected texture lookups near the silhouette never pick up the
//! backdrop, then downscale.

use crate::RgbaImage;
use crate::segment::Mask;

/// Copy `image`, replace every background pixel by the colour of a nearby
/// foreground pixel (two raster sweeps), and limit the size to `max_side`.
pub fn bleed_texture(image: &RgbaImage, mask: &Mask, max_side: u32) -> RgbaImage {
    let (w, h) = (image.width() as usize, image.height() as usize);
    // Source pixel index and squared distance to it, per pixel.
    let mut source: Vec<Option<(usize, u64)>> = (0..w * h)
        .map(|i| mask.get((i % w) as i64, (i / w) as i64).then_some((i, 0)))
        .collect();
    let relax = |i: usize, j: usize, source: &mut Vec<Option<(usize, u64)>>| {
        if let Some((s, _)) = source[j] {
            let (dx, dy) = (
                (i % w) as i64 - (s % w) as i64,
                (i / w) as i64 - (s / w) as i64,
            );
            let d = (dx * dx + dy * dy) as u64;
            if source[i].is_none_or(|(_, current)| d < current) {
                source[i] = Some((s, d));
            }
        }
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x > 0 {
                relax(i, i - 1, &mut source);
            }
            if y > 0 {
                relax(i, i - w, &mut source);
                if x > 0 {
                    relax(i, i - w - 1, &mut source);
                }
                if x + 1 < w {
                    relax(i, i - w + 1, &mut source);
                }
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if x + 1 < w {
                relax(i, i + 1, &mut source);
            }
            if y + 1 < h {
                relax(i, i + w, &mut source);
                if x + 1 < w {
                    relax(i, i + w + 1, &mut source);
                }
                if x > 0 {
                    relax(i, i + w - 1, &mut source);
                }
            }
        }
    }
    let mut out = image.clone();
    for (i, s) in source.iter().enumerate() {
        if let Some((s, _)) = s {
            let p = image.pixel((s % w) as u32, (s / w) as u32);
            out.set_pixel((i % w) as u32, (i / w) as u32, [p[0], p[1], p[2], 255]);
        }
    }
    out.downscaled(max_side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_takes_nearest_character_colour() {
        let mut image = RgbaImage::filled(8, 1, [255, 255, 255, 255]).unwrap();
        let mut mask = Mask::new(8, 1);
        image.set_pixel(1, 0, [255, 0, 0, 255]);
        image.set_pixel(6, 0, [0, 0, 255, 255]);
        mask.set(1, 0, true);
        mask.set(6, 0, true);
        let out = bleed_texture(&image, &mask, 64);
        assert_eq!(out.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(out.pixel(3, 0), [255, 0, 0, 255]);
        assert_eq!(out.pixel(5, 0), [0, 0, 255, 255]);
        assert_eq!(out.pixel(7, 0), [0, 0, 255, 255]);
    }
}
