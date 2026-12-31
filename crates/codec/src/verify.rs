use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use thiserror::Error;

use crate::encode::JPEG_EXIF_MAX_SIZE;
use crate::types::{EncodeOptions, Mode, OutputFormat, SourceImage, Verification};

#[derive(Debug, Error)]
#[error("encoded output did not pass mandatory verification")]
pub struct VerificationError;

pub(crate) fn verify(
    source: &SourceImage,
    bytes: &[u8],
    options: &EncodeOptions,
) -> Result<Verification, VerificationError> {
    let Reread {
        image: decoded,
        icc: output_icc,
        exif: output_exif,
    } = match options.format {
        OutputFormat::Jpeg => reread(bytes, ImageFormat::Jpeg)?,
        OutputFormat::Png => reread(bytes, ImageFormat::Png)?,
        OutputFormat::Webp => reread(bytes, ImageFormat::WebP)?,
        #[cfg(feature = "avif")]
        OutputFormat::Avif => reread_avif(bytes, options.mode)?,
        #[cfg(feature = "jxl")]
        OutputFormat::Jxl => reread_jxl(bytes, source.icc.is_some())?,
        #[cfg(not(all(feature = "avif", feature = "jxl")))]
        _ => return Err(VerificationError),
    };

    if decoded.width() != source.width() || decoded.height() != source.height() {
        return Err(VerificationError);
    }
    if output_icc.as_deref() != source.icc.as_deref() {
        return Err(VerificationError);
    }
    let expected_exif = if options.strip_exif
        || (options.format == OutputFormat::Jpeg
            && source
                .exif
                .as_ref()
                .is_some_and(|e| e.len() > JPEG_EXIF_MAX_SIZE))
    {
        None
    } else {
        source.exif.as_deref()
    };
    if output_exif.as_deref() != expected_exif {
        return Err(VerificationError);
    }

    if matches!(options.mode, Mode::Lossless) && options.format != OutputFormat::Jpeg {
        if options.format == OutputFormat::Png && source.sample_bits() != image_depth(&decoded) {
            return Err(VerificationError);
        }
        if !pixels_equal(&source.image, &decoded) {
            return Err(VerificationError);
        }
        return Ok(Verification::PixelExact);
    }
    Ok(Verification::Decodable)
}

/// An output file as a reader sees it.
struct Reread {
    image: DynamicImage,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
}

fn reread(bytes: &[u8], format: ImageFormat) -> Result<Reread, VerificationError> {
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(|_| VerificationError)?;
    decoder
        .set_limits(image::Limits::no_limits())
        .map_err(|_| VerificationError)?;
    Ok(Reread {
        icc: decoder.icc_profile().map_err(|_| VerificationError)?,
        exif: decoder.exif_metadata().map_err(|_| VerificationError)?,
        image: DynamicImage::from_decoder(decoder).map_err(|_| VerificationError)?,
    })
}

#[cfg(feature = "avif")]
fn reread_avif(bytes: &[u8], mode: Mode) -> Result<Reread, VerificationError> {
    use crate::avif::{self, Transform};

    let mut decoded =
        avif::decode(bytes, avif::MAX_PIXELS, u64::MAX).map_err(|_| VerificationError)?;
    let is_srgb = (decoded.primaries, decoded.transfer) == (1, 13);
    if decoded.transform != Transform::default()
        || is_srgb == decoded.icc.is_some()
        || decoded.is_identity_444 != (mode == Mode::Lossless)
    {
        return Err(VerificationError);
    }
    Ok(Reread {
        icc: decoded.icc.take(),
        exif: decoded.exif.take(),
        image: crate::decode::avif_image(decoded).ok_or(VerificationError)?,
    })
}

#[cfg(feature = "jxl")]
fn reread_jxl(bytes: &[u8], expect_icc: bool) -> Result<Reread, VerificationError> {
    use image::ImageBuffer;
    use jxl::SampleBuffer::{U8, U16};

    let decoded = jxl::decode(bytes).map_err(|_| VerificationError)?;
    // Without a profile in the file, libjxl makes one up, so `is_srgb` tells the cases apart.
    if decoded.is_srgb == expect_icc {
        return Err(VerificationError);
    }
    let (w, h) = (decoded.width, decoded.height);
    let image = match (decoded.channels, decoded.samples) {
        (1, U8(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageLuma8),
        (2, U8(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageLumaA8),
        (3, U8(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgb8),
        (4, U8(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgba8),
        (1, U16(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageLuma16),
        (2, U16(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageLumaA16),
        (3, U16(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgb16),
        (4, U16(data)) => ImageBuffer::from_raw(w, h, data).map(DynamicImage::ImageRgba16),
        _ => None,
    };
    Ok(Reread {
        image: image.ok_or(VerificationError)?,
        icc: expect_icc.then_some(decoded.icc),
        exif: decoded.exif,
    })
}

fn image_depth(image: &DynamicImage) -> u8 {
    match image {
        DynamicImage::ImageLuma16(_)
        | DynamicImage::ImageLumaA16(_)
        | DynamicImage::ImageRgb16(_)
        | DynamicImage::ImageRgba16(_) => 16,
        _ => 8,
    }
}

/// Compare two images pixel-by-pixel after normalizing to RGBA in their shared bit depth,
/// without allocating fullRGBA copies.
fn pixels_equal(a: &DynamicImage, b: &DynamicImage) -> bool {
    if a.width() != b.width() || a.height() != b.height() {
        return false;
    }
    match (a, b) {
        (DynamicImage::ImageLuma8(x), DynamicImage::ImageLuma8(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageLumaA8(x), DynamicImage::ImageLumaA8(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageRgb8(x), DynamicImage::ImageRgb8(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageRgba8(x), DynamicImage::ImageRgba8(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageLuma16(x), DynamicImage::ImageLuma16(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageLumaA16(x), DynamicImage::ImageLumaA16(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageRgb16(x), DynamicImage::ImageRgb16(y)) => x.as_raw() == y.as_raw(),
        (DynamicImage::ImageRgba16(x), DynamicImage::ImageRgba16(y)) => x.as_raw() == y.as_raw(),
        _ => match (image_depth(a), image_depth(b)) {
            (8, 8) => match (rgba_iter8(a), rgba_iter8(b)) {
                (Some(mut ia), Some(mut ib)) => compare_iters(&mut ia, &mut ib),
                _ => false,
            },
            (16, 16) => match (rgba_iter16(a), rgba_iter16(b)) {
                (Some(mut ia), Some(mut ib)) => compare_iters(&mut ia, &mut ib),
                _ => false,
            },
            _ => false,
        },
    }
}

fn compare_iters<T: PartialEq>(
    a: &mut impl Iterator<Item = T>,
    b: &mut impl Iterator<Item = T>,
) -> bool {
    loop {
        match (a.next(), b.next()) {
            (Some(pa), Some(pb)) if pa == pb => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

enum RgbaIter8<'a> {
    Luma(std::slice::Iter<'a, u8>),
    LumaA(std::slice::Iter<'a, [u8; 2]>),
    Rgb(std::slice::Iter<'a, [u8; 3]>),
    Rgba(std::slice::Iter<'a, [u8; 4]>),
}

impl Iterator for RgbaIter8<'_> {
    type Item = [u8; 4];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Luma(it) => it.next().map(|&l| [l, l, l, u8::MAX]),
            Self::LumaA(it) => it.next().map(|&[l, a]| [l, l, l, a]),
            Self::Rgb(it) => it.next().map(|&[r, g, b]| [r, g, b, u8::MAX]),
            Self::Rgba(it) => it.next().copied(),
        }
    }
}

fn rgba_iter8(image: &DynamicImage) -> Option<RgbaIter8<'_>> {
    match image {
        DynamicImage::ImageLuma8(img) => Some(RgbaIter8::Luma(img.as_raw().iter())),
        DynamicImage::ImageLumaA8(img) => {
            Some(RgbaIter8::LumaA(img.as_raw().as_chunks::<2>().0.iter()))
        }
        DynamicImage::ImageRgb8(img) => {
            Some(RgbaIter8::Rgb(img.as_raw().as_chunks::<3>().0.iter()))
        }
        DynamicImage::ImageRgba8(img) => {
            Some(RgbaIter8::Rgba(img.as_raw().as_chunks::<4>().0.iter()))
        }
        _ => None,
    }
}

enum RgbaIter16<'a> {
    Luma(std::slice::Iter<'a, u16>),
    LumaA(std::slice::Iter<'a, [u16; 2]>),
    Rgb(std::slice::Iter<'a, [u16; 3]>),
    Rgba(std::slice::Iter<'a, [u16; 4]>),
}

impl Iterator for RgbaIter16<'_> {
    type Item = [u16; 4];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Luma(it) => it.next().map(|&l| [l, l, l, u16::MAX]),
            Self::LumaA(it) => it.next().map(|&[l, a]| [l, l, l, a]),
            Self::Rgb(it) => it.next().map(|&[r, g, b]| [r, g, b, u16::MAX]),
            Self::Rgba(it) => it.next().copied(),
        }
    }
}

fn rgba_iter16(image: &DynamicImage) -> Option<RgbaIter16<'_>> {
    match image {
        DynamicImage::ImageLuma16(img) => Some(RgbaIter16::Luma(img.as_raw().iter())),
        DynamicImage::ImageLumaA16(img) => {
            Some(RgbaIter16::LumaA(img.as_raw().as_chunks::<2>().0.iter()))
        }
        DynamicImage::ImageRgb16(img) => {
            Some(RgbaIter16::Rgb(img.as_raw().as_chunks::<3>().0.iter()))
        }
        DynamicImage::ImageRgba16(img) => {
            Some(RgbaIter16::Rgba(img.as_raw().as_chunks::<4>().0.iter()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Effort, InputFormat};
    use img_parts::{Bytes, ImageEXIF, ImageICC};

    fn make_source(
        image: DynamicImage,
        icc: Option<Vec<u8>>,
        exif: Option<Vec<u8>>,
    ) -> SourceImage {
        SourceImage {
            image,
            format: InputFormat::Png,
            icc,
            exif,
            source_was_lossy: false,
            narrow_depth: None,
            warnings: Vec::new(),
        }
    }

    fn encode_png(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
        let mut raw = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut raw), ImageFormat::Png)
            .expect("encode png");
        let mut png = img_parts::png::Png::from_bytes(Bytes::from(raw)).expect("parse png");
        png.set_icc_profile(icc.map(Bytes::copy_from_slice));
        png.set_exif(exif.map(Bytes::copy_from_slice));
        let mut out = Vec::new();
        png.encoder().write_to(&mut out).expect("write png");
        out
    }

    fn minimal_exif() -> Vec<u8> {
        let mut raw = b"II*\0\x08\0\0\0\x01\0".to_vec();
        raw.extend_from_slice(&0x0112u16.to_le_bytes());
        raw.extend_from_slice(&3u16.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw
    }

    fn lossless_png_options() -> EncodeOptions {
        EncodeOptions {
            format: OutputFormat::Png,
            mode: Mode::Lossless,
            effort: Effort::Fast,
            background: None,
            strip_exif: false,
        }
    }

    #[test]
    fn tamper_single_pixel_is_rejected() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([10, 20, 30, 255]),
        ));
        let source = make_source(img.clone(), None, None);
        let mut tampered = img.to_rgba8();
        tampered.put_pixel(1, 0, image::Rgba([11, 20, 30, 255]));
        let bytes = encode_png(&DynamicImage::ImageRgba8(tampered), None, None);
        assert!(verify(&source, &bytes, &lossless_png_options()).is_err());
    }

    #[test]
    fn tamper_transparent_pixel_rgb_is_rejected() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([10, 20, 30, 0]),
        ));
        let source = make_source(img.clone(), None, None);
        let mut tampered = img.to_rgba8();
        tampered.put_pixel(0, 1, image::Rgba([10, 21, 30, 0]));
        let bytes = encode_png(&DynamicImage::ImageRgba8(tampered), None, None);
        assert!(verify(&source, &bytes, &lossless_png_options()).is_err());
    }

    #[test]
    fn tamper_icc_is_rejected() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([5, 6, 7])));
        let icc = b"fake-icc-profile-bytes".to_vec();
        let source = make_source(img.clone(), Some(icc), None);
        let bytes = encode_png(&img, Some(b"different-icc-profile!"), None);
        assert!(verify(&source, &bytes, &lossless_png_options()).is_err());
    }

    #[test]
    fn tamper_dimensions_is_rejected() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([5, 6, 7])));
        let source = make_source(img, None, None);
        let resized =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3, 2, image::Rgb([5, 6, 7])));
        let bytes = encode_png(&resized, None, None);
        assert!(verify(&source, &bytes, &lossless_png_options()).is_err());
    }

    #[test]
    fn tamper_bit_depth_is_rejected() {
        let img16 =
            DynamicImage::ImageRgb16(image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_pixel(
                2,
                2,
                image::Rgb([2570, 5140, 7710]),
            ));
        let source = make_source(img16, None, None);
        let img8 =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([10, 20, 30])));
        let bytes = encode_png(&img8, None, None);
        assert!(verify(&source, &bytes, &lossless_png_options()).is_err());
    }

    #[test]
    fn tamper_exif_is_rejected() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([5, 6, 7])));
        let exif = minimal_exif();
        let source = make_source(img.clone(), None, Some(exif));
        let bytes_without_exif = encode_png(&img, None, None);
        assert!(verify(&source, &bytes_without_exif, &lossless_png_options()).is_err());

        let mut strip_opts = lossless_png_options();
        strip_opts.strip_exif = true;
        let bytes_with_exif = encode_png(&img, None, Some(&minimal_exif()));
        assert!(verify(&source, &bytes_with_exif, &strip_opts).is_err());
    }

    #[test]
    fn cross_layout_pixel_comparison_works_without_copy() {
        let luma = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(2, 2, image::Luma([42])));
        let rgb =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([42, 42, 42])));
        let rgba = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([42, 42, 42, 255]),
        ));
        assert!(pixels_equal(&luma, &rgb));
        assert!(pixels_equal(&luma, &rgba));
        assert!(pixels_equal(&rgb, &rgba));
    }
}
