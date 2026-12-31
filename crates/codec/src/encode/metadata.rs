use img_parts::{Bytes, ImageEXIF, ImageICC};

use crate::types::{EncodeError, EncodeOptions, OutputFormat, SourceImage, Warning};

/// Maximum EXIF payload size in bytes for a single JPEG APP1 segment (65535 - 2 - "Exif\0\0").
pub(crate) const JPEG_EXIF_MAX_SIZE: usize = 65_527;

pub(crate) fn embed(
    bytes: Vec<u8>,
    source: &SourceImage,
    options: &EncodeOptions,
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u8>, EncodeError> {
    let icc = source.icc.as_deref().map(Bytes::copy_from_slice);
    let exif = if options.strip_exif {
        None
    } else {
        source.exif.as_deref().map(Bytes::copy_from_slice)
    };
    let exif = if options.format == OutputFormat::Jpeg
        && exif.as_ref().is_some_and(|d| d.len() > JPEG_EXIF_MAX_SIZE)
    {
        warnings.push(Warning::ExifDropped);
        None
    } else {
        exif
    };

    let mut out = Vec::new();
    match options.format {
        OutputFormat::Jpeg => {
            let mut image = img_parts::jpeg::Jpeg::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(exif);
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        OutputFormat::Png => {
            let mut image = img_parts::png::Png::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(exif);
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        OutputFormat::Webp => {
            let mut image = img_parts::webp::WebP::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(exif);
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        OutputFormat::Avif | OutputFormat::Jxl => {
            // These libraries write the metadata themselves.
            return Err(EncodeError::EncodeFailed);
        }
    }
    Ok(out)
}
