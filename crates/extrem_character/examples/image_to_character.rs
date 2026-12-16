//! Build a rigged character from a front-view PNG and save it as GLB, with
//! its rig in the `extrem.rig` format next to it (`output.rig.json`).
//!
//! ```text
//! cargo run -p extrem_character --example image_to_character -- \
//!     front.png output.glb [--height 1.75] [--side side.png] [--side-faces-left] [--back back.png]
//! ```

use extrem_character::{CharacterOptions, RgbaImage, SideView, Views, character_from_views};
use std::process::ExitCode;

fn load(path: &str) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    RgbaImage::decode_png(&bytes).map_err(|e| format!("{path}: {e}"))
}

fn run(args: &[String]) -> Result<String, String> {
    let (front_path, out_path) = match args {
        [front, out, ..] => (front, out),
        _ => return Err("usage: image_to_character <front.png> <output.glb> [--height m] [--side side.png] [--side-faces-left] [--back back.png]".into()),
    };
    let mut options = CharacterOptions::default();
    let (mut side_path, mut back_path, mut faces_right) = (None, None, true);
    let mut rest = args[2..].iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--height" => {
                let value = rest.next().ok_or("--height needs a value")?;
                options.height = value
                    .parse()
                    .map_err(|_| "height must be a number of metres")?;
            }
            "--side" => side_path = Some(rest.next().ok_or("--side needs a file")?.clone()),
            "--back" => back_path = Some(rest.next().ok_or("--back needs a file")?.clone()),
            "--side-faces-left" => faces_right = false,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let front = load(front_path)?;
    let side = side_path.as_deref().map(load).transpose()?;
    let back = back_path.as_deref().map(load).transpose()?;
    let views = Views {
        front: &front,
        side: side.as_ref().map(|image| SideView { image, faces_right }),
        back: back.as_ref(),
    };
    let character = character_from_views(&views, &options).map_err(|e| e.to_string())?;
    let name = std::path::Path::new(out_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("character")
        .to_string();
    let glb = character.to_glb(&name).map_err(|e| e.to_string())?;
    std::fs::write(out_path, glb).map_err(|e| e.to_string())?;
    let rig_path = std::path::Path::new(out_path).with_extension("rig.json");
    let rig = character.rig_json().map_err(|e| e.to_string())?;
    std::fs::write(rig_path, rig).map_err(|e| e.to_string())?;
    Ok(format!(
        "{} joints, {} vertices, {} triangles",
        character.rig.len(),
        character.mesh.vertex_count(),
        character.mesh.triangle_count()
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
