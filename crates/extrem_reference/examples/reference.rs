//! Renders the reference image of every test scene (or the one named).
//!
//! `cargo run --release -p extrem_reference --example reference -- [scene] \
//!     [--size WxH] [--spp N] [--out DIR]`
//!
//! Writes `<scene>.pfm` (linear radiance) and `<scene>.ppm` (sRGB display).
use extrem_reference::{RenderSettings, render_converged, scenes};
use std::error::Error;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let mut names: Vec<String> = Vec::new();
    let mut settings = RenderSettings::new(320, 180, 256);
    let mut out = PathBuf::from("reference");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--size" => {
                let value = args.next().ok_or("--size needs WxH")?;
                let (w, h) = value.split_once('x').ok_or("--size needs WxH")?;
                settings.width = w.parse()?;
                settings.height = h.parse()?;
            }
            "--spp" => settings.samples_per_pixel = args.next().ok_or("--spp needs N")?.parse()?,
            "--out" => out = args.next().ok_or("--out needs DIR")?.into(),
            name => names.push(name.to_owned()),
        }
    }
    if names.is_empty() {
        names = scenes::NAMES.iter().map(|n| (*n).to_owned()).collect();
    }
    std::fs::create_dir_all(&out)?;
    for name in names {
        let scene = scenes::by_name(&name).ok_or_else(|| format!("unknown scene {name}"))?;
        let start = Instant::now();
        let result = render_converged(&scene, &settings)?;
        result.image.write_pfm(BufWriter::new(File::create(
            out.join(format!("{name}.pfm")),
        )?))?;
        result
            .image
            .to_display(1.0)
            .write_ppm(BufWriter::new(File::create(
                out.join(format!("{name}.ppm")),
            )?))?;
        println!(
            "scene={name} size={}x{} spp={} triangles={} display_noise={:.5} seconds={:.2}",
            settings.width,
            settings.height,
            settings.samples_per_pixel,
            scene.triangle_count(),
            result.display_noise,
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
