#![cfg(feature = "jxl")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use codec::{Limits, Mode, Output, OutputFormat, Verification, Warning, convert};
use common::{exif, icc, images, lossy, options, photo, png, psnr};
use image::{DynamicImage, ImageBuffer};
use img_parts::{Bytes, ImageEXIF, ImageICC};
use jxl::SampleBuffer;

fn to_jxl(input: &[u8], mode: Mode) -> Output {
    convert(input, &options(OutputFormat::Jxl, mode), &Limits::default()).expect("convert")
}

fn jpeg(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90)
        .encode_image(image)
        .expect("encode test JPEG");
    let mut jpeg = img_parts::jpeg::Jpeg::from_bytes(Bytes::from(bytes)).expect("parse");
    jpeg.set_icc_profile(icc.map(Bytes::copy_from_slice));
    jpeg.set_exif(exif.map(Bytes::copy_from_slice));
    jpeg.encoder().bytes().to_vec()
}

fn image_of(decoded: jxl::Decoded) -> DynamicImage {
    let (w, h) = (decoded.width, decoded.height);
    match (decoded.channels, decoded.samples) {
        (3, SampleBuffer::U8(data)) => {
            ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgb8)
        }
        (4, SampleBuffer::U8(data)) => {
            ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgba8)
        }
        _ => None,
    }
    .expect("8-bit RGB or RGBA")
}

#[test]
fn lossless_keeps_pixels_layout_profile_and_exif() {
    let exif = exif(1);
    for (width, height) in [(1, 1), (7, 5), (65, 33)] {
        for image in images(width, height) {
            let gray = image.color().channel_count() <= 2;
            for icc in [None, Some(icc(gray))] {
                let input = png(&image, icc.as_deref(), Some(&exif));
                let out = to_jxl(&input, Mode::Lossless);
                assert_eq!(out.verification, Verification::PixelExact);
                assert_eq!(out.warnings, []);
                let decoded = jxl::decode(&out.bytes).expect("decode");
                assert_eq!(decoded.channels, image.color().channel_count());
                match decoded.samples {
                    SampleBuffer::U8(data) => assert_eq!(data, image.as_bytes()),
                    SampleBuffer::U16(data) => {
                        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
                        assert_eq!(bytes, image.as_bytes());
                    }
                }
                assert_eq!(decoded.exif.as_deref(), Some(exif.as_slice()));
                assert_eq!(decoded.is_srgb, icc.is_none());
                if let Some(icc) = icc {
                    assert_eq!(decoded.icc, icc);
                }
            }
        }
    }
}

#[test]
fn gray_pixels_with_an_rgb_profile_become_rgb() {
    let profile = icc(false);
    let input = png(&images(5, 3)[0], Some(&profile), None);
    let out = to_jxl(&input, Mode::Lossless);
    assert_eq!(out.verification, Verification::PixelExact);
    let decoded = jxl::decode(&out.bytes).expect("decode");
    assert_eq!((decoded.channels, decoded.icc), (3, profile));
}

#[test]
fn an_unusable_profile_is_an_error() {
    let mut broken = icc(false);
    broken.truncate(140);
    let error = convert(
        &png(&images(5, 3)[2], Some(&broken), None),
        &options(OutputFormat::Jxl, Mode::Lossless),
        &Limits::default(),
    )
    .expect_err("broken profile");
    assert_eq!(error.code(), "LOSSLESS_NOT_POSSIBLE");
}

#[test]
fn jpeg_is_restored_byte_by_byte() {
    let photo = photo(301, 203);
    let gray = DynamicImage::ImageLuma8(photo.to_luma8());
    let mut with_tail = jpeg(&photo, None, None);
    with_tail.extend_from_slice(b"data after the end of the image");
    for (name, input) in [
        ("plain", jpeg(&photo, None, None)),
        ("gray", jpeg(&gray, None, None)),
        ("metadata", jpeg(&photo, Some(&icc(false)), Some(&exif(6)))),
        ("tail", with_tail),
        ("tiny", jpeg(&images(1, 1)[2], None, None)),
    ] {
        let out = to_jxl(&input, Mode::Lossless);
        assert_eq!(
            out.verification,
            Verification::JpegReconstructible,
            "{name}"
        );
        assert_eq!(out.warnings, [], "{name}");
        assert_eq!(jxl::reconstruct_jpeg(&out.bytes).expect(name), input);
        if name == "plain" {
            assert!(out.bytes.len() < input.len());
        }
        if name == "metadata" {
            // The orientation is applied by viewers, and the reported size matches that.
            assert_eq!((out.width, out.height), (203, 301));
        }
    }
}

#[test]
fn removing_exif_from_a_jpeg_leaves_nothing_to_restore() {
    let input = jpeg(&photo(41, 23), None, Some(&exif(6)));
    let mut options = options(OutputFormat::Jxl, Mode::Lossless);
    options.strip_exif = true;
    let out = convert(&input, &options, &Limits::default()).expect("convert");
    assert_eq!(out.verification, Verification::PixelExact);
    assert_eq!(out.warnings, [Warning::SizeMayIncrease]);
    assert!(jxl::reconstruct_jpeg(&out.bytes).is_err());
    let decoded = jxl::decode(&out.bytes).expect("decode");
    assert_eq!(decoded.exif, None);
    assert_eq!((decoded.width, decoded.height), (23, 41));
}

#[test]
fn lossy_quality_controls_size_and_fidelity() {
    let image = photo(301, 203);
    let profile = icc(false);
    let input = png(&image, Some(&profile), Some(&exif(1)));
    let [low, high] = [30, 95].map(|quality| {
        let out = to_jxl(&input, lossy(quality));
        assert_eq!(out.verification, Verification::Decodable);
        assert_eq!(out.warnings, []);
        let decoded = jxl::decode(&out.bytes).expect("decode");
        assert_eq!(decoded.icc, profile);
        (out.bytes.len(), psnr(&image_of(decoded), &image))
    });
    assert!(low.0 < high.0, "{low:?} {high:?}");
    assert!(low.1 < high.1, "{low:?} {high:?}");
    assert!(high.1 > 40.0, "{high:?}");
}

#[test]
fn lossy_keeps_depth_and_alpha_and_warns_for_jpeg() {
    for image in images(33, 17) {
        for quality in [1, 100] {
            let out = to_jxl(&png(&image, None, None), lossy(quality));
            assert_eq!(out.warnings, []);
            let decoded = jxl::decode(&out.bytes).expect("decode");
            assert_eq!(decoded.channels, image.color().channel_count());
            let is_deep = matches!(decoded.samples, SampleBuffer::U16(_));
            assert_eq!(
                is_deep,
                image.color().bytes_per_pixel() > image.color().channel_count()
            );
            if image.color() == image::ColorType::Rgba8 {
                let got = image_of(decoded).to_rgba8();
                assert!(
                    got.pixels()
                        .zip(image.to_rgba8().pixels())
                        .all(|(a, b)| a[3] == b[3])
                );
            }
        }
    }
    let out = to_jxl(&jpeg(&photo(41, 23), None, None), lossy(90));
    assert_eq!(out.warnings, [Warning::GenerationLoss]);
    assert_eq!(out.verification, Verification::Decodable);
}
