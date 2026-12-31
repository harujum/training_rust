#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::Cursor;

use codec::{Effort, EncodeOptions, Limits, Mode, OutputFormat, Verification, convert, decode};
use image::{DynamicImage, ImageFormat};
use proptest::prelude::*;

fn png(image: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode test PNG");
    bytes
}

fn lossless_opts(format: OutputFormat) -> EncodeOptions {
    EncodeOptions {
        format,
        mode: Mode::Lossless,
        effort: Effort::Fast,
        background: None,
        strip_exif: false,
    }
}

fn random_image(layout: u8, width: u32, height: u32, data: &[u8]) -> DynamicImage {
    let count = (width * height) as usize;
    match layout {
        0 => DynamicImage::ImageLuma8(
            image::GrayImage::from_raw(width, height, data[..count].to_vec()).unwrap(),
        ),
        1 => DynamicImage::ImageLumaA8(
            image::ImageBuffer::from_raw(width, height, data[..count * 2].to_vec()).unwrap(),
        ),
        2 => DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(width, height, data[..count * 3].to_vec()).unwrap(),
        ),
        _ => DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(width, height, data[..count * 4].to_vec()).unwrap(),
        ),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn random_images_round_trip(
        layout in 0u8..4,
        width in 1u32..9,
        height in 1u32..9,
        data in prop::collection::vec(any::<u8>(), 256..=256),
    ) {
        let image = random_image(layout, width, height, &data);
        let input = png(&image);

        let png_out = convert(&input, &lossless_opts(OutputFormat::Png), &Limits::default());
        prop_assert!(png_out.is_ok());
        let png_out = png_out.unwrap();
        prop_assert_eq!(png_out.verification, Verification::PixelExact);
        let dec_png = image::load_from_memory_with_format(&png_out.bytes, ImageFormat::Png).unwrap();
        prop_assert_eq!(image.to_rgba8(), dec_png.to_rgba8());

        let webp_out = convert(&input, &lossless_opts(OutputFormat::Webp), &Limits::default());
        prop_assert!(webp_out.is_ok());
        let webp_out = webp_out.unwrap();
        prop_assert_eq!(webp_out.verification, Verification::PixelExact);
        let dec_webp = image::load_from_memory_with_format(&webp_out.bytes, ImageFormat::WebP).unwrap();
        prop_assert_eq!(image.to_rgba8(), dec_webp.to_rgba8());

        // The comparison is part of the conversion, so success means the pixels are equal.
        for format in [OutputFormat::Avif, OutputFormat::Jxl] {
            if format.is_available() {
                let out = convert(&input, &lossless_opts(format), &Limits::default());
                prop_assert_eq!(out.map(|out| out.verification).ok(), Some(Verification::PixelExact));
            }
        }
    }

    #[test]
    fn magic_prefixed_random_bytes_never_panic(
        prefix_kind in 0u8..8,
        tail in prop::collection::vec(any::<u8>(), 0..256),
    ) {
        let prefix: &[u8] = match prefix_kind {
            0 => b"\x89PNG\r\n\x1a\n",
            1 => &[0xff, 0xd8, 0xff],
            2 => b"RIFF\x20\0\0\0WEBP",
            3 => b"II*\0",
            4 => b"MM\0*",
            5 => b"\0\0\0\x18ftypheic\0\0\0\0heic",
            6 => b"\0\0\0\x14ftypavif\0\0\0\0avif",
            _ => &[],
        };
        let mut bytes = prefix.to_vec();
        bytes.extend_from_slice(&tail);
        let res = std::panic::catch_unwind(|| decode(&bytes, &Limits::default()));
        prop_assert!(res.is_ok());
    }
}
