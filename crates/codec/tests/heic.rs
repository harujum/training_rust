#![allow(clippy::expect_used, clippy::unwrap_used)]

use codec::{
    Effort, EncodeOptions, Limits, Mode, OutputFormat, Quality, Verification, Warning, convert,
    decode,
};
use image::{DynamicImage, ImageFormat, metadata::Orientation};

fn options(format: OutputFormat, mode: Mode) -> EncodeOptions {
    EncodeOptions {
        format,
        mode,
        effort: Effort::Fast,
        background: Some([255, 255, 255]),
        strip_exif: false,
    }
}

fn compare_with_reference(name: &str, heic: &[u8], ref_png: &[u8], expect_16bit: bool) {
    let decoded = decode(heic, &Limits::default()).expect("decode heic");
    if expect_16bit {
        assert_eq!(decoded.bit_depth(), 16, "{name}: expected 16-bit");
    }
    let reference = image::load_from_memory_with_format(ref_png, ImageFormat::Png)
        .expect("decode reference PNG");
    assert_eq!(
        (decoded.width(), decoded.height()),
        (reference.width(), reference.height()),
        "{name}: dimension mismatch"
    );

    if expect_16bit {
        let got16 = decoded.pixels().to_rgb16();
        let ref16 = reference.to_rgb16();
        assert_eq!(got16.dimensions(), ref16.dimensions());
        let total = got16.as_raw().len() as f64;
        let mut within_2_rounded = 0usize;
        let mut sum_abs = 0.0f64;
        for (&g, &r) in got16.as_raw().iter().zip(ref16.as_raw().iter()) {
            let g8 = ((u32::from(g) + 128) / 257) as u8;
            let r8 = ((u32::from(r) + 128) / 257) as u8;
            if g8.abs_diff(r8) <= 2 {
                within_2_rounded += 1;
            }
            sum_abs += (f64::from(g) - f64::from(r)).abs() / 257.0;
        }
        let ratio = within_2_rounded as f64 / total;
        let mae = sum_abs / total;
        assert!(
            ratio >= 0.90,
            "{name}: only {:.2}% values within +-2 (rounded 8-bit equiv)",
            ratio * 100.0
        );
        assert!(mae <= 2.0, "{name}: MAE too high: {mae:.3}");
        return;
    }

    let (got, want): (Vec<u8>, Vec<u8>) = if name == "alpha8" {
        (
            decoded.pixels().to_rgba8().into_raw(),
            reference.to_rgba8().into_raw(),
        )
    } else {
        (
            decoded.pixels().to_rgb8().into_raw(),
            reference.to_rgb8().into_raw(),
        )
    };
    let total = got.len() as f64;
    let mut within_2 = 0usize;
    let mut sum_abs = 0.0f64;
    for (&g, &r) in got.iter().zip(want.iter()) {
        let diff = g.abs_diff(r);
        if diff <= 2 {
            within_2 += 1;
        }
        sum_abs += f64::from(diff);
    }
    let ratio = within_2 as f64 / total;
    let mae = sum_abs / total;
    assert!(
        ratio >= 0.90,
        "{name}: only {:.2}% values within +-2",
        ratio * 100.0
    );
    assert!(mae <= 2.0, "{name}: MAE too high: {mae:.3}");
}

#[test]
fn heic_fixtures_match_reference_pngs() {
    compare_with_reference(
        "rgb8",
        include_bytes!("fixtures/rgb8.heic"),
        include_bytes!("fixtures/rgb8.png"),
        false,
    );
    compare_with_reference(
        "rgb10",
        include_bytes!("fixtures/rgb10.heic"),
        include_bytes!("fixtures/rgb10.png"),
        true,
    );
    compare_with_reference(
        "alpha8",
        include_bytes!("fixtures/alpha8.heic"),
        include_bytes!("fixtures/alpha8.png"),
        false,
    );
    compare_with_reference(
        "rotated",
        include_bytes!("fixtures/rotated.heic"),
        include_bytes!("fixtures/rotated.png"),
        false,
    );
}

#[test]
fn heic_rotated_has_expected_dims_and_resets_exif_orientation() {
    let bytes = include_bytes!("fixtures/rotated.heic");
    let decoded = decode(bytes, &Limits::default()).expect("decode rotated.heic");
    assert_eq!((decoded.width(), decoded.height()), (64, 96));
    let exif = decoded.exif().expect("rotated.heic should carry EXIF");
    assert_eq!(
        Orientation::from_exif_chunk(exif),
        Some(Orientation::NoTransforms)
    );
}

#[test]
fn heic_converts_to_png_webp_jpeg_with_expected_warnings() {
    let rgb8 = include_bytes!("fixtures/rgb8.heic");
    let png_out = convert(
        rgb8,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("heic rgb8 -> png");
    assert_eq!(png_out.verification, Verification::PixelExact);
    assert!(!png_out.warnings.contains(&Warning::GenerationLoss));

    let webp_out = convert(
        rgb8,
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect("heic rgb8 -> webp lossless");
    assert_eq!(webp_out.verification, Verification::PixelExact);

    let jpeg_out = convert(
        rgb8,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("heic rgb8 -> jpeg");
    assert_eq!(jpeg_out.verification, Verification::Decodable);
    assert!(jpeg_out.warnings.contains(&Warning::GenerationLoss));

    // 10-bit HEIC -> PNG keeps 16-bit
    let rgb10 = include_bytes!("fixtures/rgb10.heic");
    let png10 = convert(
        rgb10,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("heic rgb10 -> png");
    let dec10 =
        image::load_from_memory_with_format(&png10.bytes, ImageFormat::Png).expect("decode png10");
    assert!(matches!(dec10, DynamicImage::ImageRgb16(_)));

    // 10-bit HEIC -> WebP lossless rejected
    let err10 = convert(
        rgb10,
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect_err("heic rgb10 -> webp lossless must fail");
    assert_eq!(err10.code(), "LOSSLESS_NOT_POSSIBLE");

    // 10-bit HEIC -> JPEG warns BIT_DEPTH_REDUCED and GENERATION_LOSS
    let jpeg10 = convert(
        rgb10,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("heic rgb10 -> jpeg");
    assert!(jpeg10.warnings.contains(&Warning::BitDepthReduced));
    assert!(jpeg10.warnings.contains(&Warning::GenerationLoss));

    // 10-bit HEIC -> WebP lossy warns BIT_DEPTH_REDUCED and GENERATION_LOSS
    let webp10 = convert(
        rgb10,
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("heic rgb10 -> webp lossy");
    assert!(webp10.warnings.contains(&Warning::BitDepthReduced));
    assert!(webp10.warnings.contains(&Warning::GenerationLoss));
}
