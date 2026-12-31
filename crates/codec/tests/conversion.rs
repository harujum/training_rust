#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::Cursor;

use codec::{
    Effort, EncodeOptions, Limits, Mode, OutputFormat, Quality, Verification, Warning, convert,
    decode,
};
use image::{DynamicImage, ImageDecoder, ImageFormat};
use img_parts::{Bytes, ImageEXIF, ImageICC};

fn png(image: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode test PNG");
    bytes
}

fn png_with_meta(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let raw = png(image);
    let mut p = img_parts::png::Png::from_bytes(Bytes::from(raw)).expect("parse test PNG");
    p.set_icc_profile(icc.map(Bytes::copy_from_slice));
    p.set_exif(exif.map(Bytes::copy_from_slice));
    let mut out = Vec::new();
    p.encoder().write_to(&mut out).expect("write test PNG");
    out
}

fn webp_with_meta(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let rgb = image.to_rgb8();
    let enc = webp::Encoder::from_rgb(rgb.as_raw(), rgb.width(), rgb.height());
    let raw = enc.encode_lossless().to_vec();
    let mut w = img_parts::webp::WebP::from_bytes(Bytes::from(raw)).expect("parse test WebP");
    w.set_icc_profile(icc.map(Bytes::copy_from_slice));
    w.set_exif(exif.map(Bytes::copy_from_slice));
    let mut out = Vec::new();
    w.encoder().write_to(&mut out).expect("write test WebP");
    out
}

fn jpeg_with_meta(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let rgb = image.to_rgb8();
    let mut comp = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
    comp.set_size(rgb.width() as usize, rgb.height() as usize);
    comp.set_color_space(mozjpeg::ColorSpace::JCS_YCbCr);
    comp.set_chroma_sampling_pixel_sizes((1, 1), (1, 1));
    comp.set_quality(100.0);
    let mut comp = comp.start_compress(Vec::new()).expect("start jpeg");
    comp.write_scanlines(rgb.as_raw()).expect("write scanlines");
    let raw = comp.finish().expect("finish jpeg");
    let mut j = img_parts::jpeg::Jpeg::from_bytes(Bytes::from(raw)).expect("parse test JPEG");
    j.set_icc_profile(icc.map(Bytes::copy_from_slice));
    j.set_exif(exif.map(Bytes::copy_from_slice));
    let mut out = Vec::new();
    j.encoder().write_to(&mut out).expect("write test JPEG");
    out
}

fn fake_icc(color_space: &[u8; 4], size: usize) -> Vec<u8> {
    let len = size.max(128);
    let mut icc = vec![0u8; len];
    icc[..4].copy_from_slice(&(len as u32).to_be_bytes());
    icc[16..20].copy_from_slice(color_space);
    icc[36..40].copy_from_slice(b"acsp");
    // Give it recognizable payload bytes so split/reassembly issues fail immediately.
    for (i, byte) in icc[40..].iter_mut().enumerate() {
        *byte = (i % 251) as u8;
    }
    icc
}

fn exif_with_orientation_and_make(
    orientation: u16,
    little_endian: bool,
    with_prefix: bool,
    make: &[u8],
) -> Vec<u8> {
    let mut tiff = Vec::new();
    if little_endian {
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        // Entry 1: Make (0x010F), ASCII (2), count = make.len()
        let make_offset = 8u32 + 2 + 2 * 12 + 4;
        tiff.extend_from_slice(&0x010fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(make.len() as u32).to_le_bytes());
        if make.len() <= 4 {
            let mut inline = [0u8; 4];
            inline[..make.len()].copy_from_slice(make);
            tiff.extend_from_slice(&inline);
        } else {
            tiff.extend_from_slice(&make_offset.to_le_bytes());
        }
        // Entry 2: Orientation (0x0112), SHORT (3), count = 1
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&0u16.to_le_bytes());
        // Next IFD = 0
        tiff.extend_from_slice(&0u32.to_le_bytes());
    } else {
        tiff.extend_from_slice(b"MM\0*");
        tiff.extend_from_slice(&8u32.to_be_bytes());
        tiff.extend_from_slice(&2u16.to_be_bytes());
        let make_offset = 8u32 + 2 + 2 * 12 + 4;
        tiff.extend_from_slice(&0x010fu16.to_be_bytes());
        tiff.extend_from_slice(&2u16.to_be_bytes());
        tiff.extend_from_slice(&(make.len() as u32).to_be_bytes());
        if make.len() <= 4 {
            let mut inline = [0u8; 4];
            inline[..make.len()].copy_from_slice(make);
            tiff.extend_from_slice(&inline);
        } else {
            tiff.extend_from_slice(&make_offset.to_be_bytes());
        }
        tiff.extend_from_slice(&0x0112u16.to_be_bytes());
        tiff.extend_from_slice(&3u16.to_be_bytes());
        tiff.extend_from_slice(&1u32.to_be_bytes());
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&0u16.to_be_bytes());
        tiff.extend_from_slice(&0u32.to_be_bytes());
    }
    if make.len() > 4 {
        tiff.extend_from_slice(make);
    }
    if with_prefix {
        let mut out = b"Exif\0\0".to_vec();
        out.extend_from_slice(&tiff);
        out
    } else {
        tiff
    }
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

fn read_meta_with_image_crate(
    bytes: &[u8],
    format: ImageFormat,
) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let mut dec = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .expect("image decoder");
    let icc = dec.icc_profile().expect("icc");
    let exif = dec.exif_metadata().expect("exif");
    (icc, exif)
}

type SofInfo = (u8, u8, Vec<(u8, u8)>);

fn parse_jpeg_sof(bytes: &[u8]) -> Option<SofInfo> {
    let mut offset = 2usize;
    while offset < bytes.len() {
        if bytes.get(offset) != Some(&0xff) {
            offset += 1;
            continue;
        }
        while bytes.get(offset) == Some(&0xff) {
            offset += 1;
        }
        let marker = *bytes.get(offset)?;
        offset += 1;
        if marker == 0xda || marker == 0xd9 {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let len = u16::from_be_bytes([*bytes.get(offset)?, *bytes.get(offset + 1)?]) as usize;
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let comps = *bytes.get(offset + 7)?;
            let mut sampling = Vec::new();
            for i in 0..comps as usize {
                let hv = *bytes.get(offset + 8 + i * 3 + 1)?;
                sampling.push((hv >> 4, hv & 0x0f));
            }
            return Some((marker, comps, sampling));
        }
        offset += len;
    }
    None
}

fn expected_rotated_pixel(x: u32, y: u32, w: u32, h: u32, orientation: u16) -> [u8; 3] {
    // Source is 4x2 asymmetric image with unique RGB per (sx, sy).
    let (sx, sy) = match orientation {
        1 => (x, y),
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        8 => (w - 1 - y, x),
        _ => panic!("invalid orientation {orientation}"),
    };
    [sx as u8 * 60 + 10, sy as u8 * 120 + 20, 150]
}

fn expected_rotated_dims(w: u32, h: u32, orientation: u16) -> (u32, u32) {
    if (5..=8).contains(&orientation) {
        (h, w)
    } else {
        (w, h)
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
                .unwrap_or_else(|e| {
                    panic!("PNG depth={depth} ch={channels} {width}x{height}: {e}")
                });
                assert_eq!(output.verification, Verification::PixelExact);
                assert_eq!((output.width, output.height), (width, height));
                let decoded = image::load_from_memory_with_format(&output.bytes, ImageFormat::Png)
                    .expect("independent PNG decode");
                assert_eq!(
                    expected.color().has_color(),
                    decoded.color().has_color(),
                    "color type depth={depth} ch={channels}"
                );
                if depth == 16 {
                    assert!(matches!(
                        decoded,
                        DynamicImage::ImageLuma16(_)
                            | DynamicImage::ImageLumaA16(_)
                            | DynamicImage::ImageRgb16(_)
                            | DynamicImage::ImageRgba16(_)
                    ));
                    assert_eq!(expected.to_rgba16(), decoded.to_rgba16());
                } else {
                    assert_eq!(expected.to_rgba8(), decoded.to_rgba8());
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
            assert_eq!(output.verification, Verification::PixelExact);
            let decoded = image::load_from_memory_with_format(&output.bytes, ImageFormat::WebP)
                .expect("independent WebP decode");
            assert_eq!(expected.to_rgba8(), decoded.to_rgba8());
        }
    }
}

#[test]
fn rgb_icc_on_visually_gray_rgb_png_stays_rgb() {
    let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_fn(4, 4, |x, _| {
        let v = x as u8 * 60;
        image::Rgb([v, v, v])
    }));
    let icc = fake_icc(b"RGB ", 256);
    let input = png_with_meta(&rgb, Some(&icc), None);
    let output = convert(
        &input,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("visually gray RGB PNG with RGB ICC");
    assert_eq!(output.verification, Verification::PixelExact);
    let mut dec = image::ImageReader::with_format(Cursor::new(&output.bytes), ImageFormat::Png)
        .into_decoder()
        .expect("decode");
    assert!(dec.color_type().has_color());
    assert_eq!(
        dec.icc_profile().expect("icc").as_deref(),
        Some(icc.as_slice())
    );
}

#[test]
fn icc_and_exif_preserved_across_all_output_formats_and_strip_exif_works() {
    let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_fn(4, 4, |x, y| {
        image::Rgb([x as u8 * 50, y as u8 * 60, 120])
    }));
    let rgb_icc = fake_icc(b"RGB ", 300);
    let exif = exif_with_orientation_and_make(1, true, false, b"TestCam\0");
    let input = png_with_meta(&rgb, Some(&rgb_icc), Some(&exif));

    for (fmt, mode, img_fmt) in [
        (OutputFormat::Png, Mode::Lossless, ImageFormat::Png),
        (OutputFormat::Webp, Mode::Lossless, ImageFormat::WebP),
        (
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
            ImageFormat::Jpeg,
        ),
    ] {
        let out = convert(&input, &options(fmt, mode), &Limits::default()).expect("convert");
        let (out_icc, out_exif) = read_meta_with_image_crate(&out.bytes, img_fmt);
        assert_eq!(out_icc.as_deref(), Some(rgb_icc.as_slice()), "ICC {fmt:?}");
        assert_eq!(out_exif.as_deref(), Some(exif.as_slice()), "EXIF {fmt:?}");

        let mut stripped = options(fmt, mode);
        stripped.strip_exif = true;
        let out_stripped = convert(&input, &stripped, &Limits::default()).expect("strip exif");
        let (s_icc, s_exif) = read_meta_with_image_crate(&out_stripped.bytes, img_fmt);
        assert_eq!(s_icc.as_deref(), Some(rgb_icc.as_slice()));
        assert!(s_exif.is_none(), "EXIF must be stripped for {fmt:?}");
    }

    // GRAY ICC preserved for PNG and JPEG
    let gray = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 4, image::Luma([128])));
    let gray_icc = fake_icc(b"GRAY", 256);
    let gray_input = png_with_meta(&gray, Some(&gray_icc), Some(&exif));
    for (fmt, mode, img_fmt) in [
        (OutputFormat::Png, Mode::Lossless, ImageFormat::Png),
        (
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
            ImageFormat::Jpeg,
        ),
    ] {
        let out = convert(&gray_input, &options(fmt, mode), &Limits::default()).expect("gray ICC");
        let (out_icc, _) = read_meta_with_image_crate(&out.bytes, img_fmt);
        assert_eq!(out_icc.as_deref(), Some(gray_icc.as_slice()));
    }
}

#[test]
fn jpeg_splits_large_icc_and_drops_oversized_exif_with_warning() {
    let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30])));
    let large_icc = fake_icc(b"RGB ", 150_000);
    let input = png_with_meta(&rgb, Some(&large_icc), None);
    let out = convert(
        &input,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("large ICC to JPEG");
    let jpeg = img_parts::jpeg::Jpeg::from_bytes(Bytes::from(out.bytes.clone())).expect("jpeg");
    let app2_count = jpeg
        .segments()
        .iter()
        .filter(|s| s.marker() == img_parts::jpeg::markers::APP2)
        .count();
    assert!(
        app2_count >= 3,
        "expected multiple APP2 segments, got {app2_count}"
    );
    let (out_icc, _) = read_meta_with_image_crate(&out.bytes, ImageFormat::Jpeg);
    assert_eq!(out_icc.as_deref(), Some(large_icc.as_slice()));

    // Oversized EXIF (> 65527 bytes) -> EXIF_DROPPED warning and no EXIF in output
    let large_exif = exif_with_orientation_and_make(1, true, false, &vec![b'A'; 66_000]);
    let exif_input = png_with_meta(&rgb, None, Some(&large_exif));
    let out_exif = convert(
        &exif_input,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("oversized EXIF to JPEG");
    assert!(out_exif.warnings.contains(&Warning::ExifDropped));
    let (_, got_exif) = read_meta_with_image_crate(&out_exif.bytes, ImageFormat::Jpeg);
    assert!(got_exif.is_none());
}

#[test]
fn icc_channel_mismatch_is_rejected_and_opaque_la_keeps_gray() {
    let gray_icc = fake_icc(b"GRAY", 256);
    let rgb_icc = fake_icc(b"RGB ", 256);

    // GRAY ICC -> WebP must fail (WebP always RGB)
    let gray = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(2, 2, image::Luma([100])));
    let err = convert(
        &png_with_meta(&gray, Some(&gray_icc), None),
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect_err("GRAY ICC -> WebP");
    assert_eq!(err.code(), "LOSSLESS_NOT_POSSIBLE");

    // RGB ICC -> Luma PNG must fail
    let err = convert(
        &png_with_meta(&gray, Some(&rgb_icc), None),
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect_err("RGB ICC -> Luma PNG");
    assert_eq!(err.code(), "LOSSLESS_NOT_POSSIBLE");

    // Transparent LA + chromatic bg + GRAY ICC -> JPEG must fail
    let la_transparent = DynamicImage::ImageLumaA8(image::ImageBuffer::from_pixel(
        2,
        2,
        image::LumaA([100, 128]),
    ));
    let mut color_bg = options(
        OutputFormat::Jpeg,
        Mode::Lossy {
            quality: Quality::new(95).unwrap(),
        },
    );
    color_bg.background = Some([255, 0, 0]);
    let err = convert(
        &png_with_meta(&la_transparent, Some(&gray_icc), None),
        &color_bg,
        &Limits::default(),
    )
    .expect_err("transparent LA + chromatic bg + GRAY ICC");
    assert_eq!(err.code(), "LOSSLESS_NOT_POSSIBLE");

    // Opaque LA + chromatic bg + GRAY ICC -> JPEG MUST succeed as 1-component gray!
    let la_opaque = DynamicImage::ImageLumaA8(image::ImageBuffer::from_pixel(
        2,
        2,
        image::LumaA([100, 255]),
    ));
    let out = convert(
        &png_with_meta(&la_opaque, Some(&gray_icc), None),
        &color_bg,
        &Limits::default(),
    )
    .expect("opaque LA ignores chromatic background");
    let (_, comps, _) = parse_jpeg_sof(&out.bytes).expect("parse SOF");
    assert_eq!(comps, 1);
}

#[test]
fn corrupted_exif_emits_warning_unless_stripped() {
    let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3])));
    let input = png_with_meta(&rgb, None, Some(b"Exif\0\0corrupted"));
    let out = convert(
        &input,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("convert with corrupted EXIF");
    assert!(out.warnings.contains(&Warning::ExifDropped));

    let mut stripped = options(OutputFormat::Png, Mode::Lossless);
    stripped.strip_exif = true;
    let out_stripped = convert(&input, &stripped, &Limits::default()).expect("strip exif");
    assert!(!out_stripped.warnings.contains(&Warning::ExifDropped));
}

#[test]
fn exif_orientation_all_8_cases_ii_mm_with_and_without_prefix() {
    let w = 4u32;
    let h = 2u32;
    let src = DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([x as u8 * 60 + 10, y as u8 * 120 + 20, 150])
    }));
    let make = b"OrientCam\0";

    for format in ["png", "webp", "jpeg"] {
        for little in [true, false] {
            for with_prefix in [false, true] {
                // JPEG always gets "Exif\0\0" via img-parts, so test both flag values for PNG/WebP.
                if format == "jpeg" && with_prefix {
                    continue;
                }
                for orientation in 1u16..=8 {
                    let exif =
                        exif_with_orientation_and_make(orientation, little, with_prefix, make);
                    let input = match format {
                        "png" => png_with_meta(&src, None, Some(&exif)),
                        "webp" => webp_with_meta(&src, None, Some(&exif)),
                        _ => jpeg_with_meta(&src, None, Some(&exif)),
                    };
                    let decoded = decode(&input, &Limits::default()).unwrap_or_else(|e| {
                        panic!("{format} le={little} prefix={with_prefix} ori={orientation}: {e}")
                    });
                    let (ew, eh) = expected_rotated_dims(w, h, orientation);
                    assert_eq!(
                        (decoded.width(), decoded.height()),
                        (ew, eh),
                        "{format} le={little} prefix={with_prefix} ori={orientation}"
                    );
                    let rgb = decoded.pixels().to_rgb8();
                    for y in 0..eh {
                        for x in 0..ew {
                            let want = expected_rotated_pixel(x, y, w, h, orientation);
                            let got = rgb.get_pixel(x, y).0;
                            if format == "png" || format == "webp" {
                                assert_eq!(
                                    got, want,
                                    "{format} le={little} prefix={with_prefix} ori={orientation} ({x},{y})"
                                );
                            } else {
                                // JPEG is lossy
                                for c in 0..3 {
                                    assert!(
                                        got[c].abs_diff(want[c]) <= 15,
                                        "jpeg le={little} ori={orientation} ({x},{y}) got={got:?} want={want:?}"
                                    );
                                }
                            }
                        }
                    }
                    // Verify orientation tag reset to 1 and Make tag preserved
                    let out_exif = decoded.exif().expect("exif retained");
                    assert_eq!(
                        image::metadata::Orientation::from_exif_chunk(out_exif),
                        Some(image::metadata::Orientation::NoTransforms),
                        "{format} le={little} prefix={with_prefix} ori={orientation}"
                    );
                    assert!(
                        out_exif.windows(make.len()).any(|w| w == make),
                        "Make tag lost for {format} le={little} prefix={with_prefix} ori={orientation}"
                    );
                }
            }
        }
    }
}
