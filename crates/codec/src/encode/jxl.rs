use std::borrow::Cow;

use image::DynamicImage;
use jxl::{Image, Samples};

use crate::types::{Effort, EncodeError, Mode, SourceImage};

/// Metadata is embedded by libjxl itself.
pub(crate) fn encode(
    source: &SourceImage,
    gray: bool,
    mode: Mode,
    effort: Effort,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>, EncodeError> {
    let working: Cow<'_, DynamicImage> = match &source.image {
        // The profile describes RGB, so the pixels must be RGB, too.
        image @ (DynamicImage::ImageLuma8(_)
        | DynamicImage::ImageLumaA8(_)
        | DynamicImage::ImageLuma16(_)
        | DynamicImage::ImageLumaA16(_))
            if !gray =>
        {
            Cow::Owned(to_rgb(image))
        }
        image => Cow::Borrowed(image),
    };
    let samples = match working.as_ref() {
        DynamicImage::ImageLuma8(image) => Samples::U8(image.as_raw()),
        DynamicImage::ImageLumaA8(image) => Samples::U8(image.as_raw()),
        DynamicImage::ImageRgb8(image) => Samples::U8(image.as_raw()),
        DynamicImage::ImageRgba8(image) => Samples::U8(image.as_raw()),
        DynamicImage::ImageLuma16(image) => Samples::U16(image.as_raw()),
        DynamicImage::ImageLumaA16(image) => Samples::U16(image.as_raw()),
        DynamicImage::ImageRgb16(image) => Samples::U16(image.as_raw()),
        DynamicImage::ImageRgba16(image) => Samples::U16(image.as_raw()),
        _ => return Err(EncodeError::EncodeFailed),
    };
    let image = Image {
        width: working.width(),
        height: working.height(),
        channels: working.color().channel_count(),
        samples,
        icc: source.icc.as_deref(),
        exif,
    };
    let (mode, level) = match mode {
        Mode::Lossless => (jxl::Mode::Lossless, lossless_level(effort)),
        Mode::Lossy { quality } => {
            // From 8 on, libjxl needs about 250 bytes per pixel, and files get no smaller.
            let level = match effort {
                Effort::Fast => 3,
                Effort::Balanced => 6,
                Effort::Max => 7,
            };
            let quality = quality.get();
            (jxl::Mode::Lossy { quality }, level)
        }
    };
    jxl::encode(&image, mode, level).map_err(|error| match error {
        jxl::Error::InvalidProfile => {
            EncodeError::LosslessNotPossible("このICCプロファイルはJXLに格納できません")
        }
        _ => EncodeError::EncodeFailed,
    })
}

/// Repack a JPEG so that the same file can be restored. Returns `None` if that is impossible.
pub(crate) fn recompress_jpeg(jpeg: &[u8], effort: Effort) -> Option<Vec<u8>> {
    let bytes = jxl::recompress_jpeg(jpeg, lossless_level(effort)).ok()?;
    let restored = jxl::reconstruct_jpeg(&bytes).ok()?;
    (restored == jpeg).then_some(bytes)
}

fn lossless_level(effort: Effort) -> u8 {
    match effort {
        Effort::Fast => 3,
        Effort::Balanced => 7,
        Effort::Max => 9,
    }
}

fn to_rgb(image: &DynamicImage) -> DynamicImage {
    match image {
        DynamicImage::ImageLuma8(_) => DynamicImage::ImageRgb8(image.to_rgb8()),
        DynamicImage::ImageLumaA8(_) => DynamicImage::ImageRgba8(image.to_rgba8()),
        DynamicImage::ImageLuma16(_) => DynamicImage::ImageRgb16(image.to_rgb16()),
        _ => DynamicImage::ImageRgba16(image.to_rgba16()),
    }
}
