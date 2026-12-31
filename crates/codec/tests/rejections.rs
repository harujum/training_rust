#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::Cursor;

use codec::{Effort, EncodeOptions, Limits, Mode, OutputFormat, Quality, Warning, convert, decode};
use image::{DynamicImage, ImageFormat};

fn png(image: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode test PNG");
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

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn make_png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out
}

fn inject_png_chunk(png_bytes: &[u8], kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    // Insert right after signature (8) + IHDR chunk (25) = 33
    let chunk = make_png_chunk(kind, data);
    let mut out = Vec::with_capacity(png_bytes.len() + chunk.len());
    out.extend_from_slice(&png_bytes[..33]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png_bytes[33..]);
    out
}

fn build_cmyk_jpeg() -> Vec<u8> {
    let mut comp = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_CMYK);
    comp.set_size(2, 2);
    comp.set_quality(90.0);
    let mut comp = comp.start_compress(Vec::new()).expect("start cmyk");
    comp.write_scanlines(&[0u8; 2 * 2 * 4])
        .expect("write scanlines");
    comp.finish().expect("finish cmyk")
}

fn build_apng() -> Vec<u8> {
    let base = png(&DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 0, 0, 255]),
    )));
    // acTL: num_frames = 2, num_plays = 0
    inject_png_chunk(&base, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0])
}

fn build_animated_webp() -> Vec<u8> {
    let mut chunks = Vec::new();
    // VP8X: animation flag (0x02), 1x1 canvas
    chunks.extend_from_slice(b"VP8X");
    chunks.extend_from_slice(&10u32.to_le_bytes());
    chunks.extend_from_slice(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    // ANIM chunk: bg color + loop count
    chunks.extend_from_slice(b"ANIM");
    chunks.extend_from_slice(&6u32.to_le_bytes());
    chunks.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let mut webp = b"RIFF".to_vec();
    webp.extend_from_slice(&((4 + chunks.len()) as u32).to_le_bytes());
    webp.extend_from_slice(b"WEBP");
    webp.extend_from_slice(&chunks);
    webp
}

fn build_multipage_tiff() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = tiff::encoder::TiffEncoder::new(&mut out).expect("tiff enc");
    enc.write_image::<tiff::encoder::colortype::Gray8>(1, 1, &[128])
        .expect("page 1");
    enc.write_image::<tiff::encoder::colortype::Gray8>(1, 1, &[64])
        .expect("page 2");
    out.into_inner()
}

fn build_premultiplied_tiff() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = tiff::encoder::TiffEncoder::new(&mut out).expect("tiff enc");
    let mut img = enc
        .new_image::<tiff::encoder::colortype::RGBA8>(1, 1)
        .expect("new image");
    img.encoder()
        .write_tag(tiff::tags::Tag::ExtraSamples, &[1u16][..])
        .expect("write ExtraSamples");
    img.write_data(&[100u8, 100, 100, 200]).expect("write data");
    out.into_inner()
}

fn build_float_tiff() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = tiff::encoder::TiffEncoder::new(&mut out).expect("tiff enc");
    enc.write_image::<tiff::encoder::colortype::RGB32Float>(1, 1, &[0.5f32, 0.25, 0.75])
        .expect("float tiff");
    out.into_inner()
}

fn build_exif_dir_tiff() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = tiff::encoder::TiffEncoder::new(&mut out).expect("tiff enc");
    let mut img = enc
        .new_image::<tiff::encoder::colortype::RGB8>(1, 1)
        .expect("new image");
    // Write dummy ExifDirectory pointer tag (34665)
    img.encoder()
        .write_tag(tiff::tags::Tag::ExifDirectory, 0u32)
        .expect("write ExifDirectory");
    img.write_data(&[10u8, 20, 30]).expect("write data");
    out.into_inner()
}

#[test]
fn rejects_unsupported_inputs_with_expected_codes() {
    let cmyk = build_cmyk_jpeg();
    assert_eq!(
        decode(&cmyk, &Limits::default()).err().map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    let apng = build_apng();
    assert_eq!(
        decode(&apng, &Limits::default()).err().map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    let anim_webp = build_animated_webp();
    assert_eq!(
        decode(&anim_webp, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    let multipage = build_multipage_tiff();
    assert_eq!(
        decode(&multipage, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    let premul = build_premultiplied_tiff();
    assert_eq!(
        decode(&premul, &Limits::default()).err().map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    let float_tiff = build_float_tiff();
    assert_eq!(
        decode(&float_tiff, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    // AVIF ftyp header without any content
    let mut avif = vec![0, 0, 0, 20];
    avif.extend_from_slice(b"ftypavif\0\0\0\0avif");
    assert_eq!(
        decode(&avif, &Limits::default()).err().map(|e| e.code()),
        Some(if cfg!(feature = "avif") {
            "DECODE_FAILED"
        } else {
            "UNSUPPORTED_INPUT"
        })
    );

    // GIF header
    assert_eq!(
        decode(b"GIF89a\x01\0\x01\0\0\0\0;", &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );

    // cICP PQ PNG (primaries=1, transfer=16, matrix=0, full_range=1)
    let base = png(&DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        1,
        1,
        image::Rgb([10, 20, 30]),
    )));
    let cicp_pq = inject_png_chunk(&base, b"cICP", &[1, 16, 0, 1]);
    assert_eq!(
        decode(&cicp_pq, &Limits::default()).err().map(|e| e.code()),
        Some("UNSUPPORTED_INPUT")
    );
}

#[test]
fn png_color_metadata_and_tiff_exif_dir_warnings() {
    let base = png(&DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        1,
        1,
        image::Rgb([10, 20, 30]),
    )));
    let cicp_bt709 = inject_png_chunk(&base, b"cICP", &[1, 1, 0, 1]);
    let out_cicp = convert(
        &cicp_bt709,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("cICP BT.709");
    assert!(out_cicp.warnings.contains(&Warning::ColorMetadataDropped));

    let gama_only = inject_png_chunk(&base, b"gAMA", &45455u32.to_be_bytes());
    let out_gama = convert(
        &gama_only,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("gAMA only");
    assert!(out_gama.warnings.contains(&Warning::ColorMetadataDropped));

    let tiff_exif = build_exif_dir_tiff();
    let out_tiff = convert(
        &tiff_exif,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("tiff with ExifDirectory");
    assert!(out_tiff.warnings.contains(&Warning::ExifDropped));

    let mut stripped = options(OutputFormat::Png, Mode::Lossless);
    stripped.strip_exif = true;
    let out_tiff_stripped = convert(&tiff_exif, &stripped, &Limits::default()).expect("strip exif");
    assert!(!out_tiff_stripped.warnings.contains(&Warning::ExifDropped));
}

#[test]
fn rejects_huge_dimensions_and_exceeded_limits() {
    // Huge PNG IHDR: 100000 x 100000
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&100_000u32.to_be_bytes());
    ihdr.extend_from_slice(&100_000u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut huge_png = b"\x89PNG\r\n\x1a\n".to_vec();
    huge_png.extend_from_slice(&make_png_chunk(b"IHDR", &ihdr));
    huge_png.extend_from_slice(&make_png_chunk(b"IEND", &[]));
    assert_eq!(
        decode(&huge_png, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("DIMENSIONS_TOO_LARGE")
    );

    let img = png(&DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        10,
        10,
        image::Rgb([1, 2, 3]),
    )));
    assert_eq!(
        decode(
            &img,
            &Limits {
                max_pixels: 50,
                max_alloc: 512 * 1024 * 1024,
            }
        )
        .err()
        .map(|e| e.code()),
        Some("DIMENSIONS_TOO_LARGE")
    );
    assert_eq!(
        decode(
            &img,
            &Limits {
                max_pixels: 50_000_000,
                max_alloc: 100,
            }
        )
        .err()
        .map(|e| e.code()),
        Some("DIMENSIONS_TOO_LARGE")
    );
}

#[test]
fn rejects_invalid_options_jpeg_to_jpeg_and_missing_background() {
    assert_eq!(
        Quality::new(0).err().map(|e| e.code()),
        Some("INVALID_OPTIONS")
    );
    assert_eq!(
        Quality::new(101).err().map(|e| e.code()),
        Some("INVALID_OPTIONS")
    );
    let src = png(&DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        2,
        2,
        image::Rgb([10, 20, 30]),
    )));
    for (fmt, mode) in [
        (OutputFormat::Jpeg, Mode::Lossless),
        (
            OutputFormat::Png,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        (OutputFormat::Avif, Mode::Lossless),
        (OutputFormat::Jxl, Mode::Lossless),
    ] {
        if fmt.is_available() && fmt != OutputFormat::Jpeg && fmt != OutputFormat::Png {
            continue;
        }
        assert_eq!(
            convert(&src, &options(fmt, mode), &Limits::default())
                .err()
                .map(|e| e.code()),
            Some("INVALID_OPTIONS")
        );
    }

    // JPEG -> JPEG detected by magic bytes (even with truncated JPEG body)
    assert_eq!(
        convert(
            &[0xff, 0xd8, 0xff, 0xe0, 0, 16],
            &options(
                OutputFormat::Jpeg,
                Mode::Lossy {
                    quality: Quality::new(95).unwrap(),
                },
            ),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("JPEG_TO_JPEG_NOT_ALLOWED")
    );

    // Background required only when a pixel has alpha < max
    let transparent = png(&DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([1, 2, 3, 254]),
    )));
    let mut no_bg = options(
        OutputFormat::Jpeg,
        Mode::Lossy {
            quality: Quality::new(95).unwrap(),
        },
    );
    no_bg.background = None;
    assert_eq!(
        convert(&transparent, &no_bg, &Limits::default())
            .err()
            .map(|e| e.code()),
        Some("BACKGROUND_REQUIRED")
    );

    // 16-bit -> WebP lossless rejected
    let rgb16 = png(&DynamicImage::ImageRgb16(image::ImageBuffer::<
        image::Rgb<u16>,
        Vec<u16>,
    >::from_pixel(
        1,
        1,
        image::Rgb([1000, 2000, 3000]),
    )));
    assert_eq!(
        convert(
            &rgb16,
            &options(OutputFormat::Webp, Mode::Lossless),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("LOSSLESS_NOT_POSSIBLE")
    );
}

#[test]
fn dimension_boundaries_for_webp_and_jpeg() {
    let w_ok = png(&DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
        16_383,
        1,
        image::Luma([128]),
    )));
    assert!(
        convert(
            &w_ok,
            &options(OutputFormat::Webp, Mode::Lossless),
            &Limits::default()
        )
        .is_ok()
    );
    let w_too_wide = png(&DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
        16_384,
        1,
        image::Luma([128]),
    )));
    assert_eq!(
        convert(
            &w_too_wide,
            &options(OutputFormat::Webp, Mode::Lossless),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("DIMENSIONS_TOO_LARGE")
    );

    let j_ok = png(&DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
        65_500,
        1,
        image::Luma([128]),
    )));
    assert!(
        convert(
            &j_ok,
            &options(
                OutputFormat::Jpeg,
                Mode::Lossy {
                    quality: Quality::new(90).unwrap(),
                },
            ),
            &Limits::default()
        )
        .is_ok()
    );
    let j_too_wide = png(&DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
        65_501,
        1,
        image::Luma([128]),
    )));
    assert_eq!(
        convert(
            &j_too_wide,
            &options(
                OutputFormat::Jpeg,
                Mode::Lossy {
                    quality: Quality::new(90).unwrap(),
                },
            ),
            &Limits::default()
        )
        .err()
        .map(|e| e.code()),
        Some("DIMENSIONS_TOO_LARGE")
    );
}

#[test]
fn truncated_inputs_never_panic() {
    let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(8, 8, |x, y| {
        image::Rgb([x as u8 * 30, y as u8 * 30, 120])
    }));
    let png_bytes = png(&img);
    let jpeg_bytes = convert(
        &png_bytes,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(90).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg")
    .bytes;
    let webp_bytes = convert(
        &png_bytes,
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect("webp")
    .bytes;
    let mut tiff_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut tiff_bytes), ImageFormat::Tiff)
        .expect("tiff");
    let heic_bytes = include_bytes!("fixtures/rgb8.heic").to_vec();

    for (name, bytes) in [
        ("png", &png_bytes),
        ("jpeg", &jpeg_bytes),
        ("webp", &webp_bytes),
        ("tiff", &tiff_bytes),
        ("heic", &heic_bytes),
    ] {
        for cut in [
            0usize,
            1,
            4,
            8,
            12,
            bytes.len() / 4,
            bytes.len() / 2,
            bytes.len() - 1,
        ] {
            let cut = cut.min(bytes.len());
            let slice = &bytes[..cut];
            let res = std::panic::catch_unwind(|| decode(slice, &Limits::default()));
            assert!(
                res.is_ok(),
                "panic on truncated {name} at {cut}/{}",
                bytes.len()
            );
        }
    }
}
