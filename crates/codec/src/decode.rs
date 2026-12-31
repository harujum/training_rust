mod exif;
mod heic;
mod jpeg;
mod png;
mod raster;
mod tiff;
mod webp;

use crate::types::{DecodeError, InputFormat, Limits, SourceImage};

fn identify(bytes: &[u8]) -> Option<InputFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(InputFormat::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(InputFormat::Jpeg)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(InputFormat::Webp)
    } else if bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
        || bytes.starts_with(b"II+\0")
        || bytes.starts_with(b"MM\0+")
    {
        Some(InputFormat::Tiff)
    } else if bytes.get(4..8) == Some(b"ftyp") && heic::is_heic_ftyp(bytes) {
        Some(InputFormat::Heic)
    } else {
        None
    }
}

pub fn decode(bytes: &[u8], limits: &Limits) -> Result<SourceImage, DecodeError> {
    let format = identify(bytes)
        .ok_or_else(|| DecodeError::UnsupportedInput("対応していない画像形式です".into()))?;
    match format {
        InputFormat::Heic => heic::decode(bytes, limits),
        _ => raster::decode(bytes, format, limits),
    }
}

pub(super) fn check_size(
    width: u64,
    height: u64,
    limits: &Limits,
    bytes_per_pixel: u64,
) -> Result<(), DecodeError> {
    let pixels = width
        .checked_mul(height)
        .filter(|&p| p > 0 && p <= limits.max_pixels)
        .ok_or(DecodeError::DimensionsTooLarge)?;
    let alloc = pixels
        .checked_mul(bytes_per_pixel)
        .filter(|&n| n <= limits.max_alloc)
        .ok_or(DecodeError::DimensionsTooLarge)?;
    let _ = alloc;
    Ok(())
}

pub(super) fn check_alloc(bytes: u64, limits: &Limits) -> Result<(), DecodeError> {
    if bytes > limits.max_alloc {
        Err(DecodeError::DimensionsTooLarge)
    } else {
        Ok(())
    }
}

pub(super) fn map_image_error(error: image::ImageError) -> DecodeError {
    match error {
        image::ImageError::Limits(_) => DecodeError::DimensionsTooLarge,
        _ => DecodeError::DecodeFailed,
    }
}
