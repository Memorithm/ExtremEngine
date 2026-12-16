//! Bounded silent AVI capture from rendered Studio frames. It does not drive
//! gameplay or render time; it samples only submitted frames.
use super::{Result, viewport_capture};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FRAMES: usize = 25;
const FPS: u32 = 5;
pub(super) struct Clip {
    project: PathBuf,
    source: (u32, u32),
    output: (u32, u32),
    started: Instant,
    next: Instant,
    frames: Vec<Vec<u8>>,
}

impl Clip {
    pub fn new(project: PathBuf, source: (u32, u32)) -> Result<Self> {
        let (width, height) = source;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return Err("Dimensions vidéo non prises en charge".into());
        }
        let output = if width * 360 > height * 640 {
            (width.min(640), (height * width.min(640) / width).max(1))
        } else {
            ((width * height.min(360) / height).max(1), height.min(360))
        };
        let started = Instant::now();
        Ok(Self {
            project,
            source,
            output,
            started,
            next: started,
            frames: Vec::new(),
        })
    }

    pub fn due(&self, project: Option<&std::path::Path>, size: (u32, u32)) -> Result<bool> {
        if project != Some(self.project.as_path()) {
            return Err("Projet modifié pendant la capture".into());
        }
        if size != self.source {
            return Err("Dimensions de la fenêtre modifiées".into());
        }
        if self.started.elapsed() > Duration::from_secs(12) {
            return Err("Délai de capture vidéo dépassé".into());
        }
        Ok(Instant::now() >= self.next)
    }

    pub fn push(&mut self, rgba: Vec<u8>) -> Result<Option<String>> {
        if self.frames.len() >= FRAMES {
            return Err("Capture déjà terminée".into());
        }
        let (w, h) = self.source;
        let (dw, dh) = self.output;
        if rgba.len() != (w * h * 4) as usize {
            return Err("Capture de taille inattendue".into());
        }
        self.frames.push(dib(&rgba, w, h, dw, dh));
        self.next = Instant::now() + Duration::from_millis(1000 / u64::from(FPS));
        if self.frames.len() == FRAMES {
            let video = avi(dw, dh, &self.frames);
            return viewport_capture::write_new(&self.project, "Clip", "avi", &video).map(Some);
        }
        Ok(None)
    }
}

fn dib(rgba: &[u8], w: u32, h: u32, dw: u32, dh: u32) -> Vec<u8> {
    let pitch = (dw * 3).div_ceil(4) * 4;
    let mut image = vec![0; (pitch * dh) as usize];
    for y in 0..dh {
        for x in 0..dw {
            let source = (((dh - 1 - y) * h / dh * w + x * w / dw) * 4) as usize;
            let target = (y * pitch + 3 * x) as usize;
            image[target..target + 3].copy_from_slice(&[
                rgba[source + 2],
                rgba[source + 1],
                rgba[source],
            ]);
        }
    }
    image
}

fn u32s(output: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        output.extend_from_slice(&value.to_le_bytes());
    }
}
fn start(out: &mut Vec<u8>, kind: &[u8; 4]) -> usize {
    out.extend_from_slice(kind);
    let at = out.len();
    u32s(out, &[0]);
    at
}
fn finish(out: &mut Vec<u8>, at: usize) {
    let size = out.len() - at - 4;
    out[at..at + 4].copy_from_slice(&(size as u32).to_le_bytes());
    if !size.is_multiple_of(2) {
        out.push(0);
    }
}

fn avi(width: u32, height: u32, frames: &[Vec<u8>]) -> Vec<u8> {
    let bytes = frames[0].len() as u32;
    let count = frames.len() as u32;
    let mut out = Vec::with_capacity((bytes * count) as usize + 2048);
    let riff = start(&mut out, b"RIFF");
    out.extend_from_slice(b"AVI ");
    let hdrl = start(&mut out, b"LIST");
    out.extend_from_slice(b"hdrl");
    let avih = start(&mut out, b"avih");
    u32s(
        &mut out,
        &[
            1_000_000 / FPS,
            bytes * FPS,
            0,
            0x10,
            count,
            0,
            1,
            bytes,
            width,
            height,
            0,
            0,
            0,
            0,
        ],
    );
    finish(&mut out, avih);
    let strl = start(&mut out, b"LIST");
    out.extend_from_slice(b"strl");
    let strh = start(&mut out, b"strh");
    out.extend_from_slice(b"vidsDIB ");
    u32s(
        &mut out,
        &[
            0,
            0,
            0,
            1,
            FPS,
            0,
            count,
            bytes,
            u32::MAX,
            0,
            0,
            width | (height << 16),
        ],
    );
    finish(&mut out, strh);
    let strf = start(&mut out, b"strf");
    u32s(
        &mut out,
        &[40, width, height, 1 | (24 << 16), 0, bytes, 0, 0, 0, 0],
    );
    finish(&mut out, strf);
    finish(&mut out, strl);
    finish(&mut out, hdrl);
    let movi = start(&mut out, b"LIST");
    let movi_type = out.len();
    out.extend_from_slice(b"movi");
    let mut offsets = Vec::new();
    for frame in frames {
        offsets.push((out.len() - movi_type) as u32);
        let chunk = start(&mut out, b"00db");
        out.extend_from_slice(frame);
        finish(&mut out, chunk);
    }
    finish(&mut out, movi);
    let index = start(&mut out, b"idx1");
    for offset in offsets {
        out.extend_from_slice(b"00db");
        u32s(&mut out, &[0x10, offset, bytes]);
    }
    finish(&mut out, index);
    finish(&mut out, riff);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avi_clip_has_fixed_rate_rgb_frames_and_resolvable_index() {
        let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
        let frame = dib(&pixels, 1, 2, 1, 2);
        assert_eq!(frame, [255, 0, 0, 0, 0, 0, 255, 0]);
        let out = avi(1, 2, &vec![frame.clone(); FRAMES]);
        let tag = |key| out.windows(4).position(|w| w == key).unwrap();
        let value = |p| u32::from_le_bytes(out[p..p + 4].try_into().unwrap()) as usize;
        assert_eq!(&out[..4], b"RIFF");
        assert_eq!(value(4) + 8, out.len());
        assert_eq!(value(tag(b"avih") + 8), 200_000);
        assert_eq!(value(tag(b"avih") + 24), FRAMES);
        let m = tag(b"movi");
        let index = tag(b"idx1");
        assert_eq!(value(index + 4), FRAMES * 16);
        for i in 0..FRAMES {
            let offset = m + value(index + 16 + 16 * i);
            assert_eq!(&out[offset..offset + 4], b"00db");
            assert_eq!(value(offset + 4), frame.len());
            assert_eq!(&out[offset + 8..offset + 8 + frame.len()], frame);
        }
    }
}
