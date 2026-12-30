use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use thiserror::Error;

use crate::types::{EncodeOptions, Mode, OutputFormat, SourceImage, Verification};

#[derive(Debug, Error)]
#[error("encoded output did not pass mandatory verification")]
pub struct VerificationError;

pub(crate) fn verify(
    source: &SourceImage,
    bytes: &[u8],
    options: &EncodeOptions,
) -> Result<Verification, VerificationError> {
    let format = match options.format {
        OutputFormat::Jpeg => ImageFormat::Jpeg,
        OutputFormat::Png => ImageFormat::Png,
        OutputFormat::Webp => ImageFormat::WebP,
        _ => return Err(VerificationError),
    };
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(|_| VerificationError)?;
    decoder
        .set_limits(image::Limits::no_limits())
        .map_err(|_| VerificationError)?;
    let output_icc = decoder.icc_profile().map_err(|_| VerificationError)?;
    let output_exif = decoder.exif_metadata().map_err(|_| VerificationError)?;
    let decoded = DynamicImage::from_decoder(decoder).map_err(|_| VerificationError)?;
    if decoded.width() != source.width() || decoded.height() != source.height() {
        return Err(VerificationError);
    }
    let metadata = (output_icc, output_exif);
    if metadata.0.as_deref() != source.icc.as_deref() {
        return Err(VerificationError);
    }
    let expected_exif = if options.strip_exif
        || (options.format == OutputFormat::Jpeg
            && source.exif.as_ref().is_some_and(|e| e.len() > 65_527))
    {
        None
    } else {
        source.exif.as_deref()
    };
    if metadata.1.as_deref() != expected_exif {
        return Err(VerificationError);
    }
    if matches!(options.mode, Mode::Lossless) && options.format != OutputFormat::Jpeg {
        if options.format == OutputFormat::Png && source.bit_depth() != image_depth(&decoded) {
            return Err(VerificationError);
        }
        if !pixels_equal(&source.image, &decoded) {
            return Err(VerificationError);
        }
        return Ok(Verification::PixelExact);
    }
    Ok(Verification::Decodable)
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

fn pixels_equal(a: &DynamicImage, b: &DynamicImage) -> bool {
    let depth_a = if matches!(
        a,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
    ) {
        16
    } else {
        8
    };
    let depth_b = if matches!(
        b,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
    ) {
        16
    } else {
        8
    };
    if depth_a != depth_b {
        return false;
    }
    if depth_a == 16 {
        a.to_rgba16().as_raw() == b.to_rgba16().as_raw()
    } else {
        a.to_rgba8().as_raw() == b.to_rgba8().as_raw()
    }
}
