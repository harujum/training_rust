//! Image decoding, encoding and mandatory output verification.

#[cfg(feature = "avif")]
mod avif;
mod decode;
mod encode;
mod types;
mod verify;

pub use decode::{decode, identify};
pub use types::{
    ConvertError, DecodeError, Effort, EncodeError, EncodeOptions, InputFormat, Limits, Mode,
    Output, OutputFormat, Quality, SourceImage, Verification, Warning,
};
pub use verify::VerificationError;

/// Decode, encode and verify an image. Unverified bytes are never returned.
pub fn convert(
    bytes: &[u8],
    options: &EncodeOptions,
    limits: &Limits,
) -> Result<Output, ConvertError> {
    match (options.format, options.mode) {
        (OutputFormat::Jpeg, Mode::Lossless) | (OutputFormat::Png, Mode::Lossy { .. }) => {
            return Err(ConvertError::InvalidOptions(
                "この形式とモードの組み合わせは使えません",
            ));
        }
        (format, _) if !format.is_available() => {
            return Err(ConvertError::InvalidOptions(
                "このビルドはこの形式に対応していません",
            ));
        }
        _ => {}
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) && options.format == OutputFormat::Jpeg {
        return Err(ConvertError::JpegToJpegNotAllowed);
    }
    let source = decode(bytes, limits).map_err(ConvertError::Decode)?;
    if source.format == InputFormat::Jpeg && options.format == OutputFormat::Jpeg {
        return Err(ConvertError::JpegToJpegNotAllowed);
    }
    #[cfg(feature = "jxl")]
    if let Some(output) = recompress_jpeg(bytes, &source, options) {
        return Ok(output);
    }
    let (encoded, warnings) = encode::encode(&source, options)?;
    let verification =
        verify::verify(&source, &encoded, options).map_err(ConvertError::Verification)?;
    Ok(Output {
        bytes: encoded,
        format: options.format,
        input_format: source.format(),
        width: source.width(),
        height: source.height(),
        input_bit_depth: source.bit_depth(),
        verification,
        warnings,
    })
}

/// JPEG to lossless JXL keeps the file itself instead of its pixels, so nothing is dropped and
/// there is nothing to warn about. A file that cannot be restored exactly takes the usual path.
/// So does one whose EXIF must go, because the data for restoring it would still contain it.
#[cfg(feature = "jxl")]
fn recompress_jpeg(bytes: &[u8], source: &SourceImage, options: &EncodeOptions) -> Option<Output> {
    if source.format != InputFormat::Jpeg
        || options.format != OutputFormat::Jxl
        || options.mode != Mode::Lossless
        || options.strip_exif
    {
        return None;
    }
    Some(Output {
        bytes: encode::recompress_jpeg(bytes, options.effort)?,
        format: options.format,
        input_format: source.format(),
        width: source.width(),
        height: source.height(),
        input_bit_depth: source.bit_depth(),
        verification: Verification::JpegReconstructible,
        warnings: Vec::new(),
    })
}
