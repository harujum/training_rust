use image::{DynamicImage, ImageBuffer};

use super::check_size;
use super::exif::process_exif;
use crate::avif::{self, Decoded, Error, Mirror, Samples};
use crate::types::{DecodeError, InputFormat, Limits, SourceImage, Warning};

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<SourceImage, DecodeError> {
    let mut decoded =
        avif::decode(bytes, limits.max_pixels, limits.max_alloc).map_err(|error| match error {
            Error::Failed => DecodeError::DecodeFailed,
            Error::TooLarge => DecodeError::DimensionsTooLarge,
            Error::Unsupported(reason) => DecodeError::UnsupportedInput(reason.into()),
        })?;
    let mut warnings = Vec::new();
    if decoded.icc.is_none() && check_color(decoded.primaries, decoded.transfer)? {
        warnings.push(Warning::ColorMetadataDropped);
    }
    // The orientation is given by the container. The EXIF tag is only informative.
    let (exif, _ignored_orientation, bad_exif) = process_exif(decoded.exif.take());
    if bad_exif {
        warnings.push(Warning::ExifDropped);
    }
    let icc = decoded.icc.take();
    let narrow_depth = (decoded.depth > 8).then_some(decoded.depth);
    let source_was_lossy = !decoded.is_identity_444;
    let transform = decoded.transform;
    let mut image = into_image(decoded).ok_or(DecodeError::DecodeFailed)?;

    if let Some([x, y, width, height]) = transform.crop {
        check_size(u64::from(width), u64::from(height), limits, 1)?;
        image = image.crop_imm(x, y, width, height);
    }
    image = match transform.counter_clockwise_turns {
        1 => image.rotate270(),
        2 => image.rotate180(),
        3 => image.rotate90(),
        _ => image,
    };
    image = match transform.mirror {
        Some(Mirror::TopBottom) => image.flipv(),
        Some(Mirror::LeftRight) => image.fliph(),
        None => image,
    };

    Ok(SourceImage {
        image,
        format: InputFormat::Avif,
        icc,
        exif,
        source_was_lossy,
        narrow_depth,
        warnings,
    })
}

/// The same rules as for the PNG `cICP` chunk. Returns whether color information gets lost.
fn check_color(primaries: u16, transfer: u16) -> Result<bool, DecodeError> {
    if !matches!(primaries, 1 | 2) || matches!(transfer, 16 | 18) {
        return Err(DecodeError::UnsupportedInput(
            "ICCのない広色域・HDRのAVIFは扱えません".into(),
        ));
    }
    // Readers treat unspecified values as sRGB, which is also what our outputs mean.
    Ok(!matches!(transfer, 2 | 13))
}

/// Expand 10 and 12-bit samples to 16 bits. [`crate::encode`] can undo this exactly.
pub(crate) fn into_image(decoded: Decoded) -> Option<DynamicImage> {
    let (width, height) = (decoded.width, decoded.height);
    match decoded.samples {
        Samples::U8(data) => match decoded.channels {
            1 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageLuma8),
            2 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageLumaA8),
            3 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageRgb8),
            4 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageRgba8),
            _ => None,
        },
        Samples::U16(mut data) => {
            let max = (1u32 << decoded.depth) - 1;
            for value in &mut data {
                *value = ((u32::from(*value).min(max) * 65_535 + max / 2) / max) as u16;
            }
            match decoded.channels {
                1 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageLuma16),
                2 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageLumaA16),
                3 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageRgb16),
                4 => ImageBuffer::from_raw(width, height, data).map(DynamicImage::ImageRgba16),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_policy_matches_png() {
        for (primaries, transfer) in [(1, 13), (2, 2), (1, 2), (2, 13)] {
            assert!(!check_color(primaries, transfer).expect("supported"));
        }
        assert!(check_color(1, 1).expect("supported"));
        for (primaries, transfer) in [(12, 13), (9, 16), (1, 16), (1, 18)] {
            assert!(check_color(primaries, transfer).is_err());
        }
    }
}
