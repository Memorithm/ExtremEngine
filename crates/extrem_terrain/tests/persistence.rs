use extrem_terrain::{
    ControlWord, FormatError, HeightImage, HeightImageError, Region, RegionCoord, Terrain,
    TerrainConfig, TerrainError,
};

fn sample() -> Terrain {
    let mut terrain = Terrain::new(TerrainConfig::new(64, 2.0).unwrap());
    terrain.add_region(RegionCoord::new(-1, 3)).unwrap();
    terrain.add_region(RegionCoord::new(0, 3)).unwrap();
    for gx in -64..64 {
        for gz in 192..256 {
            terrain
                .set_vertex_height(gx, gz, (gx as f32 * 0.1).sin() * 12.5 - gz as f32 * 0.01)
                .unwrap();
        }
    }
    terrain
        .set_vertex_control(
            -3,
            200,
            ControlWord::default().with_base_texture(7).with_hole(true),
        )
        .unwrap();
    terrain.set_vertex_color(5, 210, [10, 20, 30, 40]).unwrap();
    terrain
}

#[test]
fn binary_round_trip_is_exact_and_compact() {
    let terrain = sample();
    let bytes = terrain.to_bytes();
    // 12 bytes per vertex plus small headers.
    assert!(bytes.len() < 2 * 64 * 64 * 12 + 128, "{}", bytes.len());
    assert_eq!(Terrain::from_bytes(&bytes).unwrap(), terrain);
    let text = ron::to_string(&terrain.to_document()).unwrap();
    assert!(bytes.len() * 2 < text.len());

    let region = terrain.region(RegionCoord::new(0, 3)).unwrap();
    let blob = region.to_bytes();
    assert_eq!(&Region::from_bytes(&blob, 64).unwrap(), region);
    assert!(matches!(
        Region::from_bytes(&blob, 128),
        Err(FormatError::Invalid(
            TerrainError::RegionSizeMismatch { .. }
        ))
    ));
}

#[test]
fn binary_decoding_fails_closed() {
    let bytes = sample().to_bytes();
    assert_eq!(
        Terrain::from_bytes(&bytes[..10]),
        Err(FormatError::ChecksumMismatch)
    );
    assert_eq!(Terrain::from_bytes(&[]), Err(FormatError::Truncated));

    let mut flipped = bytes.clone();
    flipped[100] ^= 1;
    assert_eq!(
        Terrain::from_bytes(&flipped),
        Err(FormatError::ChecksumMismatch)
    );

    // A region blob is not a terrain blob.
    let region = sample().region(RegionCoord::new(0, 3)).unwrap().to_bytes();
    assert_eq!(Terrain::from_bytes(&region), Err(FormatError::BadMagic));

    // A non-finite height with a valid checksum is still rejected.
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain.add_region(RegionCoord::new(0, 0)).unwrap();
    let mut blob = terrain.region(RegionCoord::new(0, 0)).unwrap().to_bytes();
    blob[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
    let len = blob.len();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in &blob[..len - 8] {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    blob[len - 8..].copy_from_slice(&hash.to_le_bytes());
    assert!(matches!(
        Region::from_bytes(&blob, 64),
        Err(FormatError::Invalid(TerrainError::NonFiniteHeight { .. }))
    ));
}

#[test]
fn pgm_export_and_import_round_trip_within_one_step() {
    let terrain = sample();
    let export = terrain.export_heights((-64, 192), 128, 64).unwrap();
    let pgm = export.to_pgm();
    let image = HeightImage::from_pgm(&pgm).unwrap();
    assert_eq!((image.width, image.height), (128, 64));

    let mut copy = Terrain::new(TerrainConfig::new(64, 2.0).unwrap());
    copy.import_height_image((-64, 192), &image, export.min_height, export.max_height)
        .unwrap();
    let step = (export.max_height - export.min_height) / 65_535.0;
    for gx in -64..64 {
        for gz in 192..256 {
            let a = terrain.vertex_height(gx, gz).unwrap();
            let b = copy.vertex_height(gx, gz).unwrap();
            assert!((a - b).abs() <= step, "{a} vs {b}");
        }
    }

    let r16 = HeightImage::from_r16(&export.to_r16(), 128, 64).unwrap();
    assert_eq!(r16, image);
}

#[test]
fn image_readers_validate_input() {
    let eight = b"P5\n# comment\n2 2\n255\n\x00\x80\xff\x40";
    let image = HeightImage::from_pgm(eight).unwrap();
    assert_eq!(image.samples[2], 1.0);
    assert!((image.samples[1] - 128.0 / 255.0).abs() < 1e-6);

    assert!(matches!(
        HeightImage::from_pgm(b"P5\n2 2\n255\n\x00"),
        Err(HeightImageError::SizeMismatch { .. })
    ));
    assert!(HeightImage::from_pgm(b"P2\n1 1\n255\n0").is_err());
    assert!(HeightImage::from_pgm(b"P5\n0 2\n255\n").is_err());
    assert_eq!(
        HeightImage::from_pgm(b"P5\n99999 99999\n255\n"),
        Err(HeightImageError::TooLarge)
    );

    let floats: Vec<u8> = [1.5f32, -2.0, 3.25, 0.0]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    let image = HeightImage::from_r32(&floats, 2, 2).unwrap();
    assert!(!image.normalized);
    let mut terrain = Terrain::new(TerrainConfig::new(64, 1.0).unwrap());
    terrain
        .import_height_image((0, 0), &image, 10.0, 0.0)
        .unwrap();
    assert_eq!(terrain.vertex_height(1, 0), Some(8.0));
    let bad: Vec<u8> = f32::INFINITY.to_le_bytes().to_vec();
    assert!(HeightImage::from_r32(&bad, 1, 1).is_err());
}
