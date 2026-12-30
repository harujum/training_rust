#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::Cursor;

use codec::{Effort, EncodeOptions, Limits, Mode, OutputFormat, Quality, Verification, convert};
use image::{DynamicImage, ImageFormat};
use proptest::prelude::*;

fn png(image: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("test PNG encoding");
    bytes
}
fn options(format: OutputFormat, mode: Mode) -> EncodeOptions {
    EncodeOptions {
        format,
        mode,
        effort: Effort::Fast,
        background: Some([255, 255, 255]),
        strip_exif: false,
    }
}

#[test]
fn png_lossless_round_trip_checks_pixels() {
    let image = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(7, 5, |x, y| {
        image::Rgba([
            x as u8 * 17,
            y as u8 * 31,
            190,
            if x == 0 { 0 } else { 255 },
        ])
    }));
    let output = convert(
        &png(&image),
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("convert PNG");
    assert_eq!(output.verification, Verification::PixelExact);
    assert_eq!(
        image.to_rgba8(),
        image::load_from_memory(&output.bytes)
            .expect("decode output")
            .to_rgba8()
    );
}

#[test]
fn webp_lossless_round_trip_preserves_transparent_rgb() {
    let image = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(9, 3, |x, y| {
        image::Rgba([
            x as u8 * 21,
            y as u8 * 43,
            201,
            if x == 0 { 0 } else { 255 },
        ])
    }));
    let output = convert(
        &png(&image),
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect("convert WebP");
    assert_eq!(output.verification, Verification::PixelExact);
    assert_eq!(
        image.to_rgba8(),
        image::load_from_memory(&output.bytes)
            .expect("decode output")
            .to_rgba8()
    );
}

#[test]
fn jpeg_to_jpeg_and_lossy_png_are_rejected() {
    let image =
        DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([10, 30, 50])));
    let source = png(&image);
    let jpeg = convert(
        &source,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).expect("quality"),
            },
        ),
        &Limits::default(),
    )
    .expect("convert JPEG");
    assert_eq!(jpeg.verification, Verification::Decodable);
    assert_eq!(
        convert(
            &jpeg.bytes,
            &options(
                OutputFormat::Jpeg,
                Mode::Lossy {
                    quality: Quality::new(95).expect("quality")
                }
            ),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("JPEG_TO_JPEG_NOT_ALLOWED")
    );
    assert_eq!(
        convert(
            &source,
            &options(
                OutputFormat::Png,
                Mode::Lossy {
                    quality: Quality::new(95).expect("quality")
                }
            ),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("INVALID_OPTIONS")
    );
}

#[test]
fn jpeg_requires_background_only_for_transparent_pixels() {
    let image = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([15, 25, 35, 0]),
    ));
    let input = png(&image);
    let mut no_background = options(
        OutputFormat::Jpeg,
        Mode::Lossy {
            quality: Quality::new(95).expect("quality"),
        },
    );
    no_background.background = None;
    assert_eq!(
        convert(&input, &no_background, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("BACKGROUND_REQUIRED")
    );
    let output = convert(
        &input,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).expect("quality"),
            },
        ),
        &Limits::default(),
    )
    .expect("JPEG background conversion");
    assert_eq!((output.width, output.height), (1, 1));
}

#[test]
fn sixteen_bit_lossless_webp_is_rejected() {
    let image = DynamicImage::ImageRgba16(
        image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
            1,
            1,
            image::Rgba([1000, 2000, 3000, 0]),
        ),
    );
    let error = convert(
        &png(&image),
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect_err("must reject 16-bit WebP");
    assert_eq!(error.code(), "LOSSLESS_NOT_POSSIBLE");
}

#[test]
fn bundled_heic_fixtures_decode() {
    for fixture in ["rgb8.heic", "rgb10.heic", "alpha8.heic", "rotated.heic"] {
        let bytes: &[u8] = match fixture {
            "rgb8.heic" => include_bytes!("fixtures/rgb8.heic"),
            "rgb10.heic" => include_bytes!("fixtures/rgb10.heic"),
            "alpha8.heic" => include_bytes!("fixtures/alpha8.heic"),
            _ => include_bytes!("fixtures/rotated.heic"),
        };
        let decoded = codec::decode(bytes, &Limits::default()).expect("decode fixture");
        assert!(decoded.width() > 0 && decoded.height() > 0, "{fixture}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]
    #[test]
    fn small_random_rgba_webp_is_pixel_exact(
        width in 1u32..9,
        height in 1u32..9,
        pixels in prop::collection::vec(any::<[u8; 4]>(), 1..=64),
    ) {
        let expected_len = (width * height) as usize;
        prop_assume!(pixels.len() >= expected_len);
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixels[(y * width + x) as usize])));
        let result = convert(&png(&image), &options(OutputFormat::Webp, Mode::Lossless), &Limits::default());
        prop_assert!(result.is_ok());
        let output = result.unwrap();
        prop_assert_eq!(output.verification, Verification::PixelExact);
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let result = std::panic::catch_unwind(|| codec::decode(&bytes, &Limits::default()));
        prop_assert!(result.is_ok());
    }
}

fn exact_source(depth: u8, channels: u8, width: u32, height: u32) -> DynamicImage {
    match (depth, channels) {
        (8, 1) => DynamicImage::ImageLuma8(image::GrayImage::from_fn(width, height, |x, y| {
            image::Luma([(x * 31 + y * 17) as u8])
        })),
        (8, 2) => DynamicImage::ImageLumaA8(image::ImageBuffer::from_fn(width, height, |x, y| {
            image::LumaA([(x * 29 + y * 13) as u8, if x == 0 { 0 } else { 255 }])
        })),
        (8, 3) => DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x * 31) as u8, (y * 23) as u8, 199])
        })),
        (8, 4) => DynamicImage::ImageRgba8(image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([
                (x * 31) as u8,
                (y * 23) as u8,
                199,
                if x == 0 { 0 } else { 255 },
            ])
        })),
        (16, 1) => DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(width, height, |x, y| {
            image::Luma([(x * 8191 + y * 4093) as u16])
        })),
        (16, 2) => {
            DynamicImage::ImageLumaA16(image::ImageBuffer::from_fn(width, height, |x, y| {
                image::LumaA([(x * 8191 + y * 4093) as u16, if x == 0 { 0 } else { 65535 }])
            }))
        }
        (16, 3) => DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgb([(x * 8191) as u16, (y * 4093) as u16, 50001])
        })),
        _ => DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgba([
                (x * 8191) as u16,
                (y * 4093) as u16,
                50001,
                if x == 0 { 0 } else { 65535 },
            ])
        })),
    }
}

#[test]
fn lossless_png_all_depths_and_channel_layouts_decode_independently() {
    for depth in [8, 16] {
        for channels in 1..=4 {
            for (width, height) in [(1, 1), (7, 5)] {
                let expected = exact_source(depth, channels, width, height);
                let output = convert(
                    &png(&expected),
                    &options(OutputFormat::Png, Mode::Lossless),
                    &Limits::default(),
                )
                    .unwrap_or_else(|error| panic!("PNG round trip depth={depth} channels={channels} size={width}x{height}: {error}"));
                assert_eq!((output.width, output.height), (width, height));
                let independently_decoded =
                    image::load_from_memory_with_format(&output.bytes, ImageFormat::Png)
                        .expect("independent PNG decode");
                assert_eq!(
                    expected.color().has_color(),
                    independently_decoded.color().has_color()
                );
                if depth == 16 {
                    assert_eq!(expected.to_rgba16(), independently_decoded.to_rgba16());
                } else {
                    assert_eq!(expected.to_rgba8(), independently_decoded.to_rgba8());
                }
            }
        }
    }
}

#[test]
fn lossless_webp_all_eight_bit_channel_layouts_decode_independently() {
    for channels in 1..=4 {
        for (width, height) in [(1, 1), (7, 5)] {
            let expected = exact_source(8, channels, width, height);
            let output = convert(
                &png(&expected),
                &options(OutputFormat::Webp, Mode::Lossless),
                &Limits::default(),
            )
            .expect("WebP round trip");
            let independently_decoded =
                image::load_from_memory_with_format(&output.bytes, ImageFormat::WebP)
                    .expect("independent WebP decode");
            assert_eq!(expected.to_rgba8(), independently_decoded.to_rgba8());
        }
    }
}
