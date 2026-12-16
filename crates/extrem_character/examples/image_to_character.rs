//! Build a rigged character from a front-view PNG and save it as GLB, with
//! its rig in the `extrem.rig` format next to it (`output.rig.json`).
//!
//! ```text
//! cargo run -p extrem_character --example image_to_character -- input.png output.glb [height_m]
//! ```

use extrem_character::{CharacterOptions, RgbaImage, character_from_image};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: image_to_character <input.png> <output.glb> [height_m]");
        return ExitCode::FAILURE;
    }
    let mut options = CharacterOptions::default();
    if let Some(height) = args.get(3) {
        match height.parse::<f32>() {
            Ok(h) => options.height = h,
            Err(_) => {
                eprintln!("height must be a number of metres");
                return ExitCode::FAILURE;
            }
        }
    }
    let result = std::fs::read(&args[1])
        .map_err(|e| e.to_string())
        .and_then(|bytes| RgbaImage::decode_png(&bytes).map_err(|e| e.to_string()))
        .and_then(|image| character_from_image(&image, &options).map_err(|e| e.to_string()))
        .and_then(|character| {
            let name = std::path::Path::new(&args[2])
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("character")
                .to_string();
            let glb = character.to_glb(&name).map_err(|e| e.to_string())?;
            std::fs::write(&args[2], glb).map_err(|e| e.to_string())?;
            let rig_path = std::path::Path::new(&args[2]).with_extension("rig.json");
            let rig = character.rig_json().map_err(|e| e.to_string())?;
            std::fs::write(rig_path, rig).map_err(|e| e.to_string())?;
            Ok(character)
        });
    match result {
        Ok(character) => {
            println!(
                "{} joints, {} vertices, {} triangles",
                character.rig.len(),
                character.mesh.vertex_count(),
                character.mesh.triangle_count()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
