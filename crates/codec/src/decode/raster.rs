use std::io::Cursor;

use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader};

use super::exif::process_exif;
use super::{check_size, jpeg, map_image_error, png, tiff, webp};
use crate::types::{DecodeError, InputFormat, Limits, SourceImage, Warning};

pub(crate) fn decode(
    bytes: &[u8],
    format: InputFormat,
    limits: &Limits,
) -> Result<SourceImage, DecodeError> {
    let mut image_limits = image::Limits::default();
    image_limits.max_alloc = Some(limits.max_alloc);
    image_limits.max_image_width = None;
    image_limits.max_image_height = None;

    let mut warnings = Vec::new();
    let mut source_was_lossy = false;

    match format {
        InputFormat::Png => {
            png::check_ihdr_limits(bytes, limits)?;
            let color_dropped = png::check_color_metadata(bytes)?;
            let decoder =
                image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), image_limits)
                    .map_err(map_image_error)?;
            if decoder.is_apng().map_err(map_image_error)? {
                return Err(DecodeError::UnsupportedInput("APNG は扱えません".into()));
            }
            if color_dropped {
                warnings.push(Warning::ColorMetadataDropped);
            }
            finish_decode(decoder, format, limits, source_was_lossy, warnings)
        }
        InputFormat::Webp => {
            if webp::has_animation(bytes) {
                return Err(DecodeError::UnsupportedInput(
                    "アニメーションWebPは扱えません".into(),
                ));
            }
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                .map_err(map_image_error)?;
            if decoder.has_animation() {
                return Err(DecodeError::UnsupportedInput(
                    "アニメーションWebPは扱えません".into(),
                ));
            }
            decoder.set_limits(image_limits).map_err(map_image_error)?;
            source_was_lossy = webp::is_lossy(bytes);
            finish_decode(decoder, format, limits, source_was_lossy, warnings)
        }
        InputFormat::Jpeg => {
            if jpeg::components_supported(bytes) == Some(false) {
                return Err(DecodeError::UnsupportedInput(
                    "CMYK/YCCK画像は扱えません".into(),
                ));
            }
            let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
            reader.limits(image_limits);
            let decoder = reader.into_decoder().map_err(map_image_error)?;
            source_was_lossy = true;
            finish_decode(decoder, format, limits, source_was_lossy, warnings)
        }
        InputFormat::Tiff => {
            let info = tiff::inspect(bytes, limits)?;
            source_was_lossy = info.lossy;
            if info.exif_dropped {
                warnings.push(Warning::ExifDropped);
            }
            let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Tiff);
            reader.limits(image_limits);
            let decoder = reader.into_decoder().map_err(map_image_error)?;
            finish_decode(decoder, format, limits, source_was_lossy, warnings)
        }
        InputFormat::Avif | InputFormat::Heic => Err(DecodeError::DecodeFailed),
    }
}

fn finish_decode<D: ImageDecoder>(
    mut decoder: D,
    format: InputFormat,
    limits: &Limits,
    source_was_lossy: bool,
    mut warnings: Vec<Warning>,
) -> Result<SourceImage, DecodeError> {
    let (w, h) = decoder.dimensions();
    check_size(
        u64::from(w),
        u64::from(h),
        limits,
        u64::from(decoder.color_type().bytes_per_pixel()),
    )?;
    if matches!(
        decoder.original_color_type(),
        ExtendedColorType::Rgb32F | ExtendedColorType::Rgba32F
    ) {
        return Err(DecodeError::UnsupportedInput(
            "浮動小数点画素は扱えません".into(),
        ));
    }

    let icc = decoder.icc_profile().map_err(map_image_error)?;
    let (exif, orientation) = if format == InputFormat::Tiff {
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        (None, orientation)
    } else {
        let exif_result = decoder.exif_metadata();
        if exif_result.is_err() {
            warnings.push(Warning::ExifDropped);
            (None, image::metadata::Orientation::NoTransforms)
        } else {
            let (exif, orientation, dropped) = process_exif(exif_result.ok().flatten());
            if dropped {
                warnings.push(Warning::ExifDropped);
            }
            (exif, orientation)
        }
    };

    let mut image = DynamicImage::from_decoder(decoder).map_err(map_image_error)?;
    image.apply_orientation(orientation);

    Ok(SourceImage {
        image,
        format,
        icc,
        exif,
        source_was_lossy,
        narrow_depth: None,
        warnings,
    })
}
