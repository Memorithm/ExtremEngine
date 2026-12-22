//! EE-PERF-TERRAIN: CPU cost of terrain meshing, synchronisation and
//! persistence. Not a GPU or complete-frame benchmark.
use std::hint::black_box;
use std::time::Instant;

use extrem_ecs::World;
use extrem_engine::{TerrainHeightmap, TerrainRenderer};
use extrem_math::Vec3;
use extrem_terrain::{
    Brush, BrushOp, LodSettings, Region, RegionCoord, Terrain, TerrainConfig, TerrainPalette,
    TerrainPatch,
};

const WARMUP: usize = 3;
const SAMPLES: usize = 21;

fn world(regions: i32, size: u32) -> Terrain {
    let mut terrain = Terrain::new(TerrainConfig::new(size, 1.0).expect("config"));
    for rz in 0..regions {
        for rx in 0..regions {
            terrain
                .add_region(RegionCoord::new(rx, rz))
                .expect("region");
        }
    }
    let span = i64::from(regions) * i64::from(size);
    for gz in 0..span {
        for gx in 0..span {
            let h = (gx as f32 * 0.031).sin() * 9.0 + (gz as f32 * 0.017).cos() * 14.0;
            terrain.set_vertex_height(gx, gz, h).expect("height");
        }
    }
    terrain
}

fn report(name: &str, mut samples: Vec<u128>) {
    for (index, ns) in samples.iter().enumerate() {
        println!("raw,{name},{index},{ns}");
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95 = samples[((samples.len() * 95).div_ceil(100)).saturating_sub(1)];
    println!("summary,{name},{median},{p95}");
}

/// Runs `sample` (which times its own measured section) after warm-up.
fn measure(name: &str, mut sample: impl FnMut() -> u128) {
    for _ in 0..WARMUP {
        sample();
    }
    let samples = (0..SAMPLES).map(|_| sample()).collect();
    report(name, samples);
}

fn timed(run: impl FnOnce()) -> u128 {
    let start = Instant::now();
    run();
    start.elapsed().as_nanos()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let revision = std::env::var("EXTREM_BENCH_REVISION")?;
    if revision.len() != 40 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "EXTREM_BENCH_REVISION must be the checked-out 40-digit Git SHA",
        )
        .into());
    }
    println!("# code_revision={revision}");
    println!("# warmup={WARMUP},samples={SAMPLES},unit=nanoseconds");
    println!("# fixture=4x4 regions of 256x256 vertices, spacing 1.0");
    println!("# raw,case,sample,ns");
    println!("# summary,case,median_ns,p95_ns");

    let terrain = world(4, 256);
    let palette = TerrainPalette::default();
    let settings = LodSettings::default();
    let camera = Vec3::new(512.0, 20.0, 512.0);

    measure("select_patches", || {
        timed(|| {
            black_box(terrain.select_patches(camera, &settings).expect("select"));
        })
    });

    for stride in [1u32, 4] {
        let patch = TerrainPatch {
            region: RegionCoord::new(1, 1),
            origin: (256, 256),
            stride,
            cells: 32,
        };
        measure(&format!("patch_mesh_32_stride{stride}"), || {
            timed(|| {
                black_box(
                    terrain
                        .build_patch_mesh(&patch, &palette, 2.0)
                        .expect("mesh"),
                );
            })
        });
    }

    let mut renderer = TerrainRenderer::default();
    let mut ecs = World::new();
    measure("renderer_sync_cold", || {
        renderer.clear(&mut ecs).expect("clear");
        timed(|| {
            black_box(renderer.sync(&mut ecs, &terrain, camera).expect("sync"));
        })
    });
    measure("renderer_sync_warm", || {
        timed(|| {
            black_box(renderer.sync(&mut ecs, &terrain, camera).expect("sync"));
        })
    });

    let mut edited = terrain.clone();
    let brush = Brush {
        radius: 6.0,
        strength: 0.25,
        ..Brush::default()
    };
    renderer.sync(&mut ecs, &edited, camera)?;
    let mut flip = 0usize;
    measure("brush_dab_r6", || {
        flip += 1;
        let center = [500.0 + (flip % 7) as f32, 500.0];
        timed(|| {
            black_box(
                edited
                    .apply_brush(center, &brush, BrushOp::Raise)
                    .expect("brush"),
            );
        })
    });
    measure("renderer_sync_after_dab", || {
        edited
            .apply_brush([500.0, 500.0], &brush, BrushOp::Raise)
            .expect("brush");
        timed(|| {
            black_box(renderer.sync(&mut ecs, &edited, camera).expect("sync"));
        })
    });

    edited
        .apply_brush([500.0, 500.0], &brush, BrushOp::Raise)
        .expect("brush");
    let stats = renderer.sync(&mut ecs, &edited, camera)?;
    println!(
        "# after_dab_rebuilt={} of {} patches",
        stats.rebuilt, stats.patches
    );

    // Opt-in GPU heightmap path: CPU side only (tile building and patch lists), not the
    // texture upload or the draw.
    let mut heightmap = TerrainHeightmap::default();
    measure("heightmap_layer_cold", || {
        heightmap.invalidate();
        timed(|| {
            black_box(heightmap.layer(&terrain, camera).expect("layer"));
        })
    });
    measure("heightmap_layer_warm", || {
        timed(|| {
            black_box(heightmap.layer(&terrain, camera).expect("layer"));
        })
    });
    heightmap.layer(&edited, camera)?;
    measure("heightmap_layer_after_dab", || {
        edited
            .apply_brush([500.0, 500.0], &brush, BrushOp::Raise)
            .expect("brush");
        timed(|| {
            black_box(heightmap.layer(&edited, camera).expect("layer"));
        })
    });
    edited
        .apply_brush([500.0, 500.0], &brush, BrushOp::Raise)
        .expect("brush");
    let (_, stats) = heightmap.layer(&edited, camera)?;
    println!(
        "# heightmap_tiles={} patches={} after_dab_patched={} after_dab_rebuilt={}",
        stats.tiles, stats.patches, stats.patched_tiles, stats.rebuilt_tiles
    );

    let region = terrain.region(RegionCoord::new(1, 1)).expect("region");
    let blob = region.to_bytes();
    println!("# region_blob_bytes={}", blob.len());
    measure("region_encode_256", || {
        timed(|| {
            black_box(region.to_bytes());
        })
    });
    measure("region_decode_256", || {
        timed(|| {
            black_box(Region::from_bytes(&blob, 256).expect("decode"));
        })
    });
    measure("region_heightfield_256", || {
        timed(|| {
            black_box(
                terrain
                    .region_heightfield(RegionCoord::new(1, 1))
                    .expect("tile"),
            );
        })
    });
    Ok(())
}
