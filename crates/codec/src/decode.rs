#[cfg(feature = "avif")]
mod avif;
mod exif;
mod heic;
mod jpeg;
mod png;
mod raster;
mod tiff;
mod webp;

#[cfg(feature = "avif")]
pub(crate) use avif::into_image as avif_image;

use crate::types::{DecodeError, InputFormat, Limits, SourceImage};

pub fn identify(bytes: &[u8]) -> Option<InputFormat> {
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
    } else if heic::is_heic_ftyp(bytes) {
        Some(InputFormat::Heic)
    } else if cfg!(feature = "avif") && is_avif_ftyp(bytes) {
        Some(InputFormat::Avif)
    } else {
        None
    }
}

fn is_avif_ftyp(bytes: &[u8]) -> bool {
    heic::ftyp_brands(bytes)
        .is_some_and(|brands| brands.contains(b"avif") || brands.contains(b"avis"))
}

pub fn decode(bytes: &[u8], limits: &Limits) -> Result<SourceImage, DecodeError> {
    let format = identify(bytes)
        .ok_or_else(|| DecodeError::UnsupportedInput("対応していない画像形式です".into()))?;
    match format {
        InputFormat::Heic => heic::decode(bytes, limits),
        #[cfg(feature = "avif")]
        InputFormat::Avif => avif::decode(bytes, limits),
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
    pixels
        .checked_mul(bytes_per_pixel)
        .filter(|&n| n <= limits.max_alloc)
        .ok_or(DecodeError::DimensionsTooLarge)?;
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
