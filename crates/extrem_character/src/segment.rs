//! Foreground extraction: separates the character from a plain background.
//!
//! An image with meaningful transparency is segmented by alpha. Otherwise the
//! background colour is the per-channel median of the border pixels and every
//! pixel far enough from it is foreground. Only the largest connected region is
//! kept, and small enclosed holes are filled.

use crate::{CharacterError, RgbaImage};

/// Tuning for [`segment_foreground`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentOptions {
    /// Minimum RGB distance from the background colour for a foreground pixel.
    pub color_threshold: f32,
    /// Alpha at or above which a pixel is foreground when alpha is used.
    pub alpha_threshold: u8,
    /// Enclosed background regions smaller than this fraction of the
    /// foreground area are treated as part of the character.
    pub max_hole_fraction: f32,
}

impl Default for SegmentOptions {
    fn default() -> Self {
        Self {
            color_threshold: 48.0,
            alpha_threshold: 128,
            max_hole_fraction: 0.002,
        }
    }
}

/// Binary foreground mask with the same dimensions as its source image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    data: Vec<bool>,
}

impl Mask {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![false; width as usize * height as usize],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// False outside the image, so callers can probe freely.
    pub fn get(&self, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return false;
        }
        self.data[y as usize * self.width as usize + x as usize]
    }

    pub fn set(&mut self, x: u32, y: u32, value: bool) {
        let index = y as usize * self.width as usize + x as usize;
        self.data[index] = value;
    }

    pub fn count(&self) -> usize {
        self.data.iter().filter(|v| **v).count()
    }

    /// Label 4-connected regions whose value equals `value`; returns one label
    /// per pixel (`u32::MAX` for others) and the size of each region.
    fn regions(&self, value: bool) -> (Vec<u32>, Vec<usize>) {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut labels = vec![u32::MAX; w * h];
        let mut sizes = Vec::new();
        let mut stack = Vec::new();
        for start in 0..w * h {
            if self.data[start] != value || labels[start] != u32::MAX {
                continue;
            }
            let label = sizes.len() as u32;
            let mut size = 0;
            labels[start] = label;
            stack.push(start);
            while let Some(i) = stack.pop() {
                size += 1;
                let (x, y) = (i % w, i / w);
                let mut visit = |j: usize| {
                    if self.data[j] == value && labels[j] == u32::MAX {
                        labels[j] = label;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < w {
                    visit(i + 1);
                }
                if y > 0 {
                    visit(i - w);
                }
                if y + 1 < h {
                    visit(i + w);
                }
            }
            sizes.push(size);
        }
        (labels, sizes)
    }
}

fn median(values: &mut [u8]) -> u8 {
    values.sort_unstable();
    values[values.len() / 2]
}

/// Extract the character's silhouette from `image`.
pub fn segment_foreground(
    image: &RgbaImage,
    options: &SegmentOptions,
) -> Result<Mask, CharacterError> {
    let (w, h) = (image.width(), image.height());
    let border: Vec<[u8; 4]> = (0..w)
        .flat_map(|x| [(x, 0), (x, h - 1)])
        .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
        .map(|(x, y)| image.pixel(x, y))
        .collect();
    let transparent_border = border
        .iter()
        .filter(|p| p[3] < options.alpha_threshold)
        .count();
    let use_alpha = transparent_border * 2 > border.len();
    let background = {
        let mut channels = [Vec::new(), Vec::new(), Vec::new()];
        for p in &border {
            for (c, values) in channels.iter_mut().enumerate() {
                values.push(p[c]);
            }
        }
        channels.map(|mut values| f32::from(median(&mut values)))
    };
    let threshold_sq = options.color_threshold * options.color_threshold;
    let mut mask = Mask::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let p = image.pixel(x, y);
            let foreground = if use_alpha {
                p[3] >= options.alpha_threshold
            } else {
                let d: f32 = (0..3)
                    .map(|c| (f32::from(p[c]) - background[c]).powi(2))
                    .sum();
                p[3] >= options.alpha_threshold && d >= threshold_sq
            };
            mask.set(x, y, foreground);
        }
    }

    let (labels, sizes) = mask.regions(true);
    let Some((largest, &largest_size)) = sizes.iter().enumerate().max_by_key(|(_, s)| **s) else {
        return Err(CharacterError::NoForeground);
    };
    let total = w as usize * h as usize;
    if largest_size * 100 < total {
        return Err(CharacterError::NoForeground);
    }
    for (value, label) in mask.data.iter_mut().zip(&labels) {
        *value = *label == largest as u32;
    }

    let (holes, hole_sizes) = mask.regions(false);
    let mut touches_border = vec![false; hole_sizes.len()];
    for y in 0..h {
        for x in 0..w {
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                let label = holes[y as usize * w as usize + x as usize];
                if label != u32::MAX {
                    touches_border[label as usize] = true;
                }
            }
        }
    }
    let max_hole = (largest_size as f32 * options.max_hole_fraction) as usize;
    for (value, label) in mask.data.iter_mut().zip(&holes) {
        if *label != u32::MAX
            && !touches_border[*label as usize]
            && hole_sizes[*label as usize] <= max_hole
        {
            *value = true;
        }
    }
    Ok(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(alpha_background: bool) -> RgbaImage {
        let bg = if alpha_background {
            [0, 0, 0, 0]
        } else {
            [240, 240, 240, 255]
        };
        let mut image = RgbaImage::filled(40, 40, bg).unwrap();
        for y in 5..35 {
            for x in 10..30 {
                image.set_pixel(x, y, [30, 60, 200, 255]);
            }
        }
        // One-pixel hole and a separate speck that must be discarded.
        image.set_pixel(20, 20, bg);
        image.set_pixel(2, 2, [0, 0, 0, 255]);
        image
    }

    #[test]
    fn keeps_largest_region_and_fills_small_holes() {
        for alpha in [false, true] {
            let options = SegmentOptions {
                max_hole_fraction: 0.01,
                ..SegmentOptions::default()
            };
            let mask = segment_foreground(&picture(alpha), &options).unwrap();
            assert_eq!(mask.count(), 20 * 30);
            assert!(mask.get(20, 20));
            assert!(!mask.get(2, 2));
            assert!(!mask.get(-1, 0));
        }
    }

    #[test]
    fn empty_picture_fails_closed() {
        let image = RgbaImage::filled(16, 16, [255, 255, 255, 255]).unwrap();
        assert_eq!(
            segment_foreground(&image, &SegmentOptions::default()),
            Err(CharacterError::NoForeground)
        );
    }
}
