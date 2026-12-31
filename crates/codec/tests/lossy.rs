#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::Cursor;

use codec::{
    Effort, EncodeOptions, Limits, Mode, OutputFormat, Quality, Verification, Warning, convert,
};
use image::{DynamicImage, ImageDecoder, ImageFormat};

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

fn photo_like_rgb(width: u32, height: u32) -> DynamicImage {
    // Smooth gradient plus deterministic low-amplitude noise.
    let mut seed: u32 = 0x1234_5678;
    let mut next_noise = || -> i32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 24) as i32 % 5) - 2
    };
    DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
        let r = (x * 255 / width.max(1)) as i32 + next_noise();
        let g = (y * 255 / height.max(1)) as i32 + next_noise();
        let b = (((x + y) * 127) / (width + height).max(1)) as i32 + next_noise();
        image::Rgb([
            r.clamp(0, 255) as u8,
            g.clamp(0, 255) as u8,
            b.clamp(0, 255) as u8,
        ])
    }))
}

fn psnr(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut mse = 0.0f64;
    let n = (a.width() * a.height() * 3) as f64;
    for (&pa, &pb) in a.as_raw().iter().zip(b.as_raw().iter()) {
        let diff = f64::from(pa) - f64::from(pb);
        mse += diff * diff;
    }
    mse /= n;
    if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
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

#[test]
fn jpeg_and_webp_quality_95_psnr_and_lower_quality_decreases_psnr_and_size() {
    let src = photo_like_rgb(128, 128);
    let src_rgb = src.to_rgb8();
    let input = png(&src);

    let jpeg95 = convert(
        &input,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg 95");
    let jpeg50 = convert(
        &input,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(50).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg 50");
    assert_eq!(jpeg95.verification, Verification::Decodable);
    let dec_j95 = image::load_from_memory_with_format(&jpeg95.bytes, ImageFormat::Jpeg)
        .expect("decode j95")
        .to_rgb8();
    let dec_j50 = image::load_from_memory_with_format(&jpeg50.bytes, ImageFormat::Jpeg)
        .expect("decode j50")
        .to_rgb8();
    let psnr_j95 = psnr(&src_rgb, &dec_j95);
    let psnr_j50 = psnr(&src_rgb, &dec_j50);
    assert!(psnr_j95 >= 40.0, "JPEG q95 PSNR too low: {psnr_j95}");
    assert!(
        psnr_j50 < psnr_j95,
        "expected JPEG q50 PSNR ({psnr_j50}) < q95 ({psnr_j95})"
    );
    assert!(
        jpeg50.bytes.len() < jpeg95.bytes.len(),
        "expected JPEG q50 size ({}) < q95 ({})",
        jpeg50.bytes.len(),
        jpeg95.bytes.len()
    );

    let webp95 = convert(
        &input,
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("webp 95");
    let webp50 = convert(
        &input,
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(50).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("webp 50");
    assert_eq!(webp95.verification, Verification::Decodable);
    let dec_w95 = image::load_from_memory_with_format(&webp95.bytes, ImageFormat::WebP)
        .expect("decode w95")
        .to_rgb8();
    let dec_w50 = image::load_from_memory_with_format(&webp50.bytes, ImageFormat::WebP)
        .expect("decode w50")
        .to_rgb8();
    let psnr_w95 = psnr(&src_rgb, &dec_w95);
    let psnr_w50 = psnr(&src_rgb, &dec_w50);
    assert!(psnr_w95 >= 38.0, "WebP q95 PSNR too low: {psnr_w95}");
    assert!(
        psnr_w50 < psnr_w95,
        "expected WebP q50 PSNR ({psnr_w50}) < q95 ({psnr_w95})"
    );
    assert!(
        webp50.bytes.len() < webp95.bytes.len(),
        "expected WebP q50 size ({}) < q95 ({})",
        webp50.bytes.len(),
        webp95.bytes.len()
    );
}

#[test]
fn jpeg_output_is_progressive_444_and_gray_is_single_component() {
    let rgb = photo_like_rgb(32, 32);
    let jpeg = convert(
        &png(&rgb),
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg rgb");
    let (marker, comps, sampling) = parse_jpeg_sof(&jpeg.bytes).expect("parse SOF");
    assert_eq!(marker, 0xc2, "expected SOF2 (progressive)");
    assert_eq!(comps, 3);
    assert_eq!(sampling, vec![(1, 1), (1, 1), (1, 1)], "expected 4:4:4");

    // 8-bit gray -> 1 component
    let gray8 = DynamicImage::ImageLuma8(image::GrayImage::from_fn(16, 16, |x, y| {
        image::Luma([(x * 16 + y) as u8])
    }));
    let out8 = convert(
        &png(&gray8),
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg gray8");
    let (m8, c8, _) = parse_jpeg_sof(&out8.bytes).expect("SOF8");
    assert_eq!((m8, c8), (0xc2, 1));

    // 16-bit gray -> 1 component + BIT_DEPTH_REDUCED
    let gray16 = DynamicImage::ImageLuma16(
        image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::from_fn(16, 16, |x, y| {
            image::Luma([(x * 4000 + y * 200) as u16])
        }),
    );
    let out16 = convert(
        &png(&gray16),
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg gray16");
    assert!(out16.warnings.contains(&Warning::BitDepthReduced));
    let (m16, c16, _) = parse_jpeg_sof(&out16.bytes).expect("SOF16");
    assert_eq!((m16, c16), (0xc2, 1));

    // Opaque LA -> 1 component
    let la_opaque = DynamicImage::ImageLumaA8(image::ImageBuffer::from_fn(16, 16, |x, y| {
        image::LumaA([(x * 15 + y) as u8, 255])
    }));
    let out_la = convert(
        &png(&la_opaque),
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg opaque LA");
    let (mla, cla, _) = parse_jpeg_sof(&out_la.bytes).expect("SOF LA");
    assert_eq!((mla, cla), (0xc2, 1));
}

#[test]
fn lossy_webp_does_not_add_alpha_to_opaque_rgb_or_gray() {
    for src in [
        DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            8,
            8,
            image::Rgb([100, 120, 140]),
        )),
        DynamicImage::ImageLuma8(image::GrayImage::from_pixel(8, 8, image::Luma([120]))),
    ] {
        let out = convert(
            &png(&src),
            &options(
                OutputFormat::Webp,
                Mode::Lossy {
                    quality: Quality::new(90).unwrap(),
                },
            ),
            &Limits::default(),
        )
        .expect("lossy webp");
        let dec = image::ImageReader::with_format(Cursor::new(&out.bytes), ImageFormat::WebP)
            .into_decoder()
            .expect("decode webp");
        assert!(!dec.color_type().has_alpha());
    }
}

#[test]
fn warnings_for_bit_depth_generation_loss_and_size_may_increase() {
    let rgb16 =
        DynamicImage::ImageRgb16(image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_pixel(
            8,
            8,
            image::Rgb([10000, 30000, 50000]),
        ));
    let out_webp16 = convert(
        &png(&rgb16),
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("16bit -> lossy webp");
    assert!(out_webp16.warnings.contains(&Warning::BitDepthReduced));
    assert!(!out_webp16.warnings.contains(&Warning::GenerationLoss));

    let jpeg = convert(
        &png(&photo_like_rgb(16, 16)),
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("make jpeg");
    let jpeg_to_png = convert(
        &jpeg.bytes,
        &options(OutputFormat::Png, Mode::Lossless),
        &Limits::default(),
    )
    .expect("jpeg -> png");
    assert!(jpeg_to_png.warnings.contains(&Warning::SizeMayIncrease));
    assert!(!jpeg_to_png.warnings.contains(&Warning::GenerationLoss));

    let jpeg_to_lossy_webp = convert(
        &jpeg.bytes,
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("jpeg -> lossy webp");
    assert!(
        jpeg_to_lossy_webp
            .warnings
            .contains(&Warning::GenerationLoss)
    );

    // Lossless WebP -> lossy JPEG must NOT warn GENERATION_LOSS
    let lossless_webp = convert(
        &png(&photo_like_rgb(16, 16)),
        &options(OutputFormat::Webp, Mode::Lossless),
        &Limits::default(),
    )
    .expect("make lossless webp");
    let ll_webp_to_jpeg = convert(
        &lossless_webp.bytes,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("lossless webp -> jpeg");
    assert!(!ll_webp_to_jpeg.warnings.contains(&Warning::GenerationLoss));

    // Lossy WebP -> lossy JPEG MUST warn GENERATION_LOSS
    let lossy_webp = convert(
        &png(&photo_like_rgb(16, 16)),
        &options(
            OutputFormat::Webp,
            Mode::Lossy {
                quality: Quality::new(90).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("make lossy webp");
    let lossy_webp_to_jpeg = convert(
        &lossy_webp.bytes,
        &options(
            OutputFormat::Jpeg,
            Mode::Lossy {
                quality: Quality::new(95).unwrap(),
            },
        ),
        &Limits::default(),
    )
    .expect("lossy webp -> jpeg");
    assert!(
        lossy_webp_to_jpeg
            .warnings
            .contains(&Warning::GenerationLoss)
    );
}

#[test]
fn background_compositing_produces_expected_pixel_values() {
    // 8-bit semi-transparent red (a=128) on blue [0, 0, 255] -> ~[128, 0, 127]
    let rgba8 = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([255, 0, 0, 128]),
    ));
    let mut opts = options(
        OutputFormat::Jpeg,
        Mode::Lossy {
            quality: Quality::new(100).unwrap(),
        },
    );
    opts.background = Some([0, 0, 255]);
    let out = convert(&png(&rgba8), &opts, &Limits::default()).expect("rgba8 composite");
    let p = image::load_from_memory_with_format(&out.bytes, ImageFormat::Jpeg)
        .expect("decode")
        .to_rgb8()
        .get_pixel(4, 4)
        .0;
    assert!(
        p[0].abs_diff(128) <= 3 && p[1] <= 3 && p[2].abs_diff(127) <= 3,
        "got {p:?}"
    );

    // 16-bit semi-transparent white (a=32768) on black [0, 0, 0] -> ~[128, 128, 128]
    let rgba16 = DynamicImage::ImageRgba16(
        image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
            8,
            8,
            image::Rgba([65535, 65535, 65535, 32768]),
        ),
    );
    opts.background = Some([0, 0, 0]);
    let out16 = convert(&png(&rgba16), &opts, &Limits::default()).expect("rgba16 composite");
    let p16 = image::load_from_memory_with_format(&out16.bytes, ImageFormat::Jpeg)
        .expect("decode")
        .to_rgb8()
        .get_pixel(4, 4)
        .0;
    assert!(
        p16[0].abs_diff(128) <= 3 && p16[1].abs_diff(128) <= 3 && p16[2].abs_diff(128) <= 3,
        "got {p16:?}"
    );

    // 8-bit LA (l=200, a=128) on gray [100, 100, 100] -> 1-component ~150
    let la8 = DynamicImage::ImageLumaA8(image::ImageBuffer::from_pixel(
        8,
        8,
        image::LumaA([200, 128]),
    ));
    opts.background = Some([100, 100, 100]);
    let out_la = convert(&png(&la8), &opts, &Limits::default()).expect("la8 gray composite");
    let (_, comps, _) = parse_jpeg_sof(&out_la.bytes).expect("SOF");
    assert_eq!(comps, 1);
    let pl = image::load_from_memory_with_format(&out_la.bytes, ImageFormat::Jpeg)
        .expect("decode")
        .to_luma8()
        .get_pixel(4, 4)
        .0[0];
    assert!(pl.abs_diff(150) <= 3, "got {pl}");

    // 8-bit LA (l=0, a=128) on chromatic green [0, 255, 0] -> 3-component ~[0, 127, 0]
    let la8_dark =
        DynamicImage::ImageLumaA8(image::ImageBuffer::from_pixel(8, 8, image::LumaA([0, 128])));
    opts.background = Some([0, 255, 0]);
    let out_la_color =
        convert(&png(&la8_dark), &opts, &Limits::default()).expect("la8 color composite");
    let (_, comps_c, _) = parse_jpeg_sof(&out_la_color.bytes).expect("SOF");
    assert_eq!(comps_c, 3);
    let pc = image::load_from_memory_with_format(&out_la_color.bytes, ImageFormat::Jpeg)
        .expect("decode")
        .to_rgb8()
        .get_pixel(4, 4)
        .0;
    assert!(
        pc[0] <= 3 && pc[1].abs_diff(127) <= 3 && pc[2] <= 3,
        "got {pc:?}"
    );
}
