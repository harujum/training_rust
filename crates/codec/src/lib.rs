//! Image decoding, encoding and mandatory output verification.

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
        (OutputFormat::Avif | OutputFormat::Jxl, _) => {
            return Err(ConvertError::InvalidOptions("AVIF/JXL は M3 対象です"));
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
