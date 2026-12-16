//! Perceptual comparison of two display images.
//!
//! * Structural similarity of the luma channel (Gaussian window σ = 1.5,
//!   11 taps, K1 = 0.01, K2 = 0.03): sensitive to missing shadows, contact
//!   occlusion and highlight shape. 1 means identical.
//! * Colour difference ΔE*ab (CIE 1976) in CIELAB under D65: sensitive to
//!   wrong exposure, colour bleeding and tone. Around 2.3 is a just
//!   noticeable difference; mean and 95th percentile are reported.
//! * Peak signal-to-noise ratio of RGB, for completeness.
use crate::image::{DisplayImage, ImageError, srgb_decode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    pub ssim: f32,
    pub mean_delta_e: f32,
    pub p95_delta_e: f32,
    pub psnr_db: f32,
}

fn lab(p: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = p.map(|c| srgb_decode(f32::from(c) / 255.0));
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f32| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (24389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn delta_e(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (lab(a), lab(b));
    ((la[0] - lb[0]).powi(2) + (la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2)).sqrt()
}

fn same_size(a: &DisplayImage, b: &DisplayImage) -> Result<(), ImageError> {
    if a.width != b.width
        || a.height != b.height
        || a.pixels.len() != a.width as usize * a.height as usize
        || b.pixels.len() != a.pixels.len()
        || a.pixels.is_empty()
    {
        return Err(ImageError::Size);
    }
    Ok(())
}

/// Per-pixel ΔE*ab as a heat map: black is identical, red ≈ 10, white ≥ 20.
pub fn delta_e_map(
    reference: &DisplayImage,
    test: &DisplayImage,
) -> Result<DisplayImage, ImageError> {
    same_size(reference, test)?;
    Ok(DisplayImage {
        width: reference.width,
        height: reference.height,
        pixels: reference
            .pixels
            .iter()
            .zip(&test.pixels)
            .map(|(&a, &b)| {
                let t = (delta_e(a, b) / 20.0).clamp(0.0, 1.0);
                let r = (t * 2.0).min(1.0);
                let g = (t * 2.0 - 1.0).clamp(0.0, 1.0);
                let bl = (t * 4.0 - 3.0).clamp(0.0, 1.0);
                [r, g, bl].map(|c| (c * 255.0 + 0.5) as u8)
            })
            .collect(),
    })
}

fn luma(p: [u8; 3]) -> f32 {
    (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0
}

fn gaussian() -> [f32; 11] {
    let mut w = [0.0; 11];
    for (i, v) in w.iter_mut().enumerate() {
        let d = i as f32 - 5.0;
        *v = (-d * d / (2.0 * 1.5 * 1.5)).exp();
    }
    let sum: f32 = w.iter().sum();
    w.map(|v| v / sum)
}

/// Separable blur with edge clamping.
fn blur(src: &[f32], width: usize, height: usize, w: &[f32; 11]) -> Vec<f32> {
    let mut tmp = vec![0.0; src.len()];
    for y in 0..height {
        for x in 0..width {
            let mut s = 0.0;
            for (k, wk) in w.iter().enumerate() {
                let xx = (x as isize + k as isize - 5).clamp(0, width as isize - 1) as usize;
                s += wk * src[y * width + xx];
            }
            tmp[y * width + x] = s;
        }
    }
    let mut out = vec![0.0; src.len()];
    for y in 0..height {
        for x in 0..width {
            let mut s = 0.0;
            for (k, wk) in w.iter().enumerate() {
                let yy = (y as isize + k as isize - 5).clamp(0, height as isize - 1) as usize;
                s += wk * tmp[yy * width + x];
            }
            out[y * width + x] = s;
        }
    }
    out
}

fn ssim(a: &DisplayImage, b: &DisplayImage) -> f32 {
    let (w, h) = (a.width as usize, a.height as usize);
    let x: Vec<f32> = a.pixels.iter().map(|&p| luma(p)).collect();
    let y: Vec<f32> = b.pixels.iter().map(|&p| luma(p)).collect();
    let xx: Vec<f32> = x.iter().map(|v| v * v).collect();
    let yy: Vec<f32> = y.iter().map(|v| v * v).collect();
    let xy: Vec<f32> = x.iter().zip(&y).map(|(p, q)| p * q).collect();
    let g = gaussian();
    let [mx, my, sxx, syy, sxy] = [&x, &y, &xx, &yy, &xy].map(|c| blur(c, w, h, &g));
    let (c1, c2) = (0.01f32 * 0.01, 0.03f32 * 0.03);
    let mut sum = 0.0f64;
    for i in 0..x.len() {
        let (ux, uy) = (mx[i], my[i]);
        let vx = (sxx[i] - ux * ux).max(0.0);
        let vy = (syy[i] - uy * uy).max(0.0);
        let cov = sxy[i] - ux * uy;
        let s =
            ((2.0 * ux * uy + c1) * (2.0 * cov + c2)) / ((ux * ux + uy * uy + c1) * (vx + vy + c2));
        sum += f64::from(s);
    }
    (sum / x.len() as f64) as f32
}

/// Compares a test image against the reference.
pub fn compare(reference: &DisplayImage, test: &DisplayImage) -> Result<Comparison, ImageError> {
    same_size(reference, test)?;
    let mut errors: Vec<f32> = reference
        .pixels
        .iter()
        .zip(&test.pixels)
        .map(|(&a, &b)| delta_e(a, b))
        .collect();
    let mean_delta_e =
        (errors.iter().map(|&e| f64::from(e)).sum::<f64>() / errors.len() as f64) as f32;
    errors.sort_by(f32::total_cmp);
    let p95_delta_e = errors[((errors.len() - 1) as f64 * 0.95).round() as usize];
    let mut squared = 0.0f64;
    for (a, b) in reference.pixels.iter().zip(&test.pixels) {
        for c in 0..3 {
            let d = f64::from(a[c]) - f64::from(b[c]);
            squared += d * d;
        }
    }
    let mse = squared / (reference.pixels.len() * 3) as f64;
    let psnr_db = if mse == 0.0 {
        f32::INFINITY
    } else {
        (10.0 * (255.0f64 * 255.0 / mse).log10()) as f32
    };
    Ok(Comparison {
        ssim: ssim(reference, test),
        mean_delta_e,
        p95_delta_e,
        psnr_db,
    })
}
