use image::DynamicImage;

use crate::avif::{self, Error, MAX_PIXELS, Picture, Samples};
use crate::types::{Effort, EncodeError, Mode, SourceImage, Warning};

/// Metadata is embedded by libavif itself.
pub(crate) fn encode(
    source: &SourceImage,
    mode: Mode,
    effort: Effort,
    exif: Option<&[u8]>,
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u8>, EncodeError> {
    let (width, height) = (source.width(), source.height());
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(EncodeError::DimensionsTooLarge);
    }
    let depth = match (source.bit_depth(), mode) {
        (16, Mode::Lossless) => {
            return Err(EncodeError::LosslessNotPossible(
                "AVIF は16bit入力を保持できません",
            ));
        }
        (16, Mode::Lossy { .. }) => {
            warnings.push(Warning::BitDepthReduced);
            10
        }
        (depth, _) => depth,
    };
    let has_alpha = source.image.color().has_alpha();
    let samples = match (depth, has_alpha) {
        (8, true) => Samples::U8(source.image.to_rgba8().into_raw()),
        (8, false) => Samples::U8(source.image.to_rgb8().into_raw()),
        _ => Samples::U16(narrow(&source.image, has_alpha, depth)),
    };
    let picture = Picture {
        width,
        height,
        depth,
        has_alpha,
        samples: &samples,
        icc: source.icc.as_deref(),
        exif,
    };
    let mode = match mode {
        Mode::Lossless => avif::Mode::Lossless,
        Mode::Lossy { quality } => avif::Mode::Lossy {
            quality: quality.get(),
        },
    };
    let speed = match effort {
        Effort::Fast => 8,
        Effort::Balanced => 6,
        Effort::Max => 4,
    };
    avif::encode(&picture, mode, speed).map_err(|error| match error {
        Error::TooLarge => EncodeError::DimensionsTooLarge,
        Error::Failed | Error::Unsupported(_) => EncodeError::EncodeFailed,
    })
}

/// Rounds to nearest, and exactly undoes the expansion done when decoding 10 and 12-bit files.
fn narrow(image: &DynamicImage, has_alpha: bool, depth: u8) -> Vec<u16> {
    let mut data = if has_alpha {
        image.to_rgba16().into_raw()
    } else {
        image.to_rgb16().into_raw()
    };
    let max = (1u32 << depth) - 1;
    for value in &mut data {
        *value = ((u32::from(*value) * max + 32_767) / 65_535) as u16;
    }
    data
}
