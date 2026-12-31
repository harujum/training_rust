#![cfg(feature = "avif")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use codec::{InputFormat, Limits, Mode, OutputFormat, Verification, Warning, convert, decode};
use common::{exif, icc, images, lossy, options, photo, png, psnr};
use image::{DynamicImage, metadata::Orientation};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect(name)
}

fn reference(name: &str) -> DynamicImage {
    image::load_from_memory(&fixture(name)).expect(name)
}

fn error_code(bytes: &[u8], limits: &Limits) -> Option<&'static str> {
    decode(bytes, limits).err().map(|error| error.code())
}

#[test]
fn lossless_round_trip_keeps_pixels_profile_and_exif() {
    let (profile, exif) = (icc(false), exif(1));
    for (width, height) in [(1, 1), (7, 5), (65, 33)] {
        for image in images(width, height).into_iter().take(4) {
            for icc in [None, Some(profile.as_slice())] {
                let input = png(&image, icc, Some(&exif));
                let out = convert(
                    &input,
                    &options(OutputFormat::Avif, Mode::Lossless),
                    &Limits::default(),
                )
                .expect("convert");
                assert_eq!(out.verification, Verification::PixelExact);
                assert_eq!(out.warnings, []);
                let decoded = decode(&out.bytes, &Limits::default()).expect("decode");
                assert_eq!(decoded.format(), InputFormat::Avif);
                assert_eq!(decoded.bit_depth(), 8);
                assert_eq!(decoded.pixels().to_rgba8(), image.to_rgba8());
                assert_eq!(decoded.icc_profile(), icc);
                assert_eq!(decoded.exif(), Some(exif.as_slice()));
            }
        }
    }
}

#[test]
fn exif_can_be_removed() {
    let input = png(&photo(9, 7), None, Some(&exif(1)));
    let mut options = options(OutputFormat::Avif, Mode::Lossless);
    options.strip_exif = true;
    let out = convert(&input, &options, &Limits::default()).expect("convert");
    let decoded = decode(&out.bytes, &Limits::default()).expect("decode");
    assert_eq!(decoded.exif(), None);
}

#[test]
fn files_of_other_encoders_match_their_reference() {
    for (name, depth, tolerance) in [
        // 4:2:0 to RGB leaves room for rounding and chroma filters.
        ("avif_rgb8_420", 8, 3 * 257),
        ("avif_rgb10", 10, 128),
        ("avif_rgba12", 12, 32),
        ("avif_gray10", 10, 128),
    ] {
        let decoded = decode(&fixture(&format!("{name}.avif")), &Limits::default()).expect(name);
        let expected = reference(&format!("{name}.png"));
        assert_eq!(decoded.bit_depth(), depth, "{name}");
        assert_eq!(decoded.pixels().color(), expected.color(), "{name}");
        let (got, want) = (decoded.pixels().to_rgba16(), expected.to_rgba16());
        assert_eq!(got.dimensions(), want.dimensions(), "{name}");
        let worst = got
            .as_raw()
            .iter()
            .zip(want.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst <= Some(tolerance), "{name}: {worst:?}");
    }
}

#[test]
fn ten_and_twelve_bits_stay_lossless() {
    for (name, depth) in [("avif_rgb10", 10), ("avif_rgba12", 12), ("avif_gray10", 10)] {
        let input = fixture(&format!("{name}.avif"));
        let source = decode(&input, &Limits::default()).expect(name);
        for format in [OutputFormat::Avif, OutputFormat::Png, OutputFormat::Jxl] {
            if !format.is_available() {
                continue;
            }
            let out =
                convert(&input, &options(format, Mode::Lossless), &Limits::default()).expect(name);
            assert_eq!(out.verification, Verification::PixelExact);
            assert_eq!(out.input_bit_depth, depth);
            if format != OutputFormat::Jxl {
                let again = decode(&out.bytes, &Limits::default()).expect(name);
                assert_eq!(again.pixels().to_rgba16(), source.pixels().to_rgba16());
                let expected = if format == OutputFormat::Avif {
                    depth
                } else {
                    16
                };
                assert_eq!(again.bit_depth(), expected);
            }
        }
        let error = convert(
            &input,
            &options(OutputFormat::Webp, Mode::Lossless),
            &Limits::default(),
        )
        .expect_err("WebP has 8 bits");
        assert_eq!(error.code(), "LOSSLESS_NOT_POSSIBLE");
    }
}

#[test]
fn container_rotation_is_applied_once() {
    for orientation in 2..=8 {
        let name = format!("avif_orientation{orientation}");
        let input = fixture(&format!("{name}.avif"));
        let decoded = decode(&input, &Limits::default()).expect(&name);
        let expected = reference(&format!("{name}.png"));
        assert_eq!(decoded.width(), expected.width(), "{name}");
        assert!(psnr(decoded.pixels(), &expected) > 40.0, "{name}");
        if let Some(exif) = decoded.exif() {
            assert_eq!(
                Orientation::from_exif_chunk(exif).unwrap_or(Orientation::NoTransforms),
                Orientation::NoTransforms
            );
        }
    }
}

#[test]
fn sixteen_bits_are_refused_or_reduced_with_a_warning() {
    let input = png(&images(9, 7)[6], None, None);
    let limits = Limits::default();
    let error = convert(
        &input,
        &options(OutputFormat::Avif, Mode::Lossless),
        &limits,
    )
    .expect_err("AVIF has at most 12 bits");
    assert_eq!(error.code(), "LOSSLESS_NOT_POSSIBLE");
    let out = convert(&input, &options(OutputFormat::Avif, lossy(90)), &limits).expect("lossy");
    assert_eq!(out.warnings, [Warning::BitDepthReduced]);
    assert_eq!(decode(&out.bytes, &limits).expect("decode").bit_depth(), 10);
}

#[test]
fn lossy_quality_controls_size_and_fidelity() {
    let image = photo(301, 203);
    let profile = icc(false);
    let input = png(&image, Some(&profile), Some(&exif(1)));
    let limits = Limits::default();
    let [low, high] = [30, 95].map(|quality| {
        let out = convert(
            &input,
            &options(OutputFormat::Avif, lossy(quality)),
            &limits,
        )
        .expect("convert");
        assert_eq!(out.verification, Verification::Decodable);
        assert_eq!(out.warnings, []);
        let decoded = decode(&out.bytes, &limits).expect("decode");
        assert_eq!(decoded.icc_profile(), Some(profile.as_slice()));
        (out.bytes.len(), psnr(decoded.pixels(), &image))
    });
    assert!(low.0 < high.0, "{low:?} {high:?}");
    assert!(low.1 < high.1, "{low:?} {high:?}");
    assert!(high.1 > 42.0, "{high:?}");
}

#[test]
fn lossy_input_warns_about_generation_loss() {
    let input = fixture("avif_rgb8_420.avif");
    let out = convert(
        &input,
        &options(OutputFormat::Avif, lossy(90)),
        &Limits::default(),
    )
    .expect("convert");
    assert_eq!(out.warnings, [Warning::GenerationLoss]);
}

#[test]
fn unsupported_and_oversized_files_are_refused() {
    let limits = Limits::default();
    for name in ["avif_animated.avif", "avif_premultiplied.avif"] {
        assert_eq!(
            error_code(&fixture(name), &limits),
            Some("UNSUPPORTED_INPUT"),
            "{name}"
        );
    }
    let input = fixture("avif_rgb10.avif");
    let small = Limits {
        max_pixels: 100,
        ..limits
    };
    assert_eq!(error_code(&input, &small), Some("DIMENSIONS_TOO_LARGE"));
    let small = Limits {
        max_alloc: 1000,
        ..limits
    };
    assert_eq!(error_code(&input, &small), Some("DIMENSIONS_TOO_LARGE"));
}

#[test]
fn damaged_files_never_panic() {
    let bytes = fixture("avif_rgba12.avif");
    for length in 0..bytes.len() {
        assert!(decode(&bytes[..length], &Limits::default()).is_err());
    }
    for position in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut damaged = bytes.clone();
            damaged[position] ^= flip;
            let _ = decode(&damaged, &Limits::default());
        }
    }
}

#[test]
fn longest_side_is_checked() {
    let limits = Limits::default();
    let options = options(OutputFormat::Avif, Mode::Lossless);
    let line = |width| {
        png(
            &DynamicImage::ImageLuma8(image::GrayImage::from_pixel(width, 1, image::Luma([90]))),
            None,
            None,
        )
    };
    let out = convert(&line(65_536), &options, &limits).expect("largest width");
    assert_eq!(out.width, 65_536);
    let error = convert(&line(65_537), &options, &limits).expect_err("too wide");
    assert_eq!(error.code(), "DIMENSIONS_TOO_LARGE");
}
