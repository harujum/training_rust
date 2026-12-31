use std::io::Cursor;

use tiff::TiffError;
use tiff::decoder::{Decoder, Limits as TiffLimits};
use tiff::tags::{CompressionMethod, ExtraSamples, PhotometricInterpretation, SampleFormat, Tag};

use super::check_size;
use crate::types::{DecodeError, Limits};

pub(crate) struct TiffInfo {
    pub lossy: bool,
    pub exif_dropped: bool,
}

pub(crate) fn inspect(bytes: &[u8], limits: &Limits) -> Result<TiffInfo, DecodeError> {
    let mut decoder = Decoder::new(Cursor::new(bytes)).map_err(map_tiff_error)?;
    let max_alloc = usize::try_from(limits.max_alloc).unwrap_or(usize::MAX);
    let mut tiff_limits = TiffLimits::default();
    tiff_limits.decoding_buffer_size = max_alloc;
    tiff_limits.intermediate_buffer_size = max_alloc;
    tiff_limits.ifd_value_size = max_alloc;
    decoder = decoder.with_limits(tiff_limits);

    let (w, h) = decoder.dimensions().map_err(map_tiff_error)?;
    let color_type = decoder.colortype().map_err(map_tiff_error)?;
    let bpp = match color_type {
        tiff::ColorType::Gray(bits) => u64::from(bits).div_ceil(8),
        tiff::ColorType::GrayA(bits) => u64::from(bits).div_ceil(8).saturating_mul(2),
        tiff::ColorType::RGB(bits) => u64::from(bits).div_ceil(8).saturating_mul(3),
        tiff::ColorType::RGBA(bits) | tiff::ColorType::CMYK(bits) => {
            u64::from(bits).div_ceil(8).saturating_mul(4)
        }
        _ => 4,
    };
    check_size(u64::from(w), u64::from(h), limits, bpp)?;

    if decoder.more_images() {
        return Err(DecodeError::UnsupportedInput(
            "複数ページTIFFは扱えません".into(),
        ));
    }
    if matches!(color_type, tiff::ColorType::CMYK(_))
        || decoder
            .find_tag_unsigned::<u16>(Tag::PhotometricInterpretation)
            .map_err(map_tiff_error)?
            == Some(PhotometricInterpretation::CMYK.to_u16())
    {
        return Err(DecodeError::UnsupportedInput(
            "CMYK/YCCK画像は扱えません".into(),
        ));
    }
    if let Some(formats) = decoder
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .map_err(map_tiff_error)?
        && formats.contains(&SampleFormat::IEEEFP.to_u16())
    {
        return Err(DecodeError::UnsupportedInput(
            "浮動小数点画素は扱えません".into(),
        ));
    }
    if let Some(extras) = decoder
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
        .map_err(map_tiff_error)?
        && extras.contains(&ExtraSamples::AssociatedAlpha.to_u16())
    {
        return Err(DecodeError::UnsupportedInput(
            "premultiplied alpha は扱えません".into(),
        ));
    }
    let compression = decoder
        .find_tag_unsigned::<u16>(Tag::Compression)
        .map_err(map_tiff_error)?;
    let lossy = matches!(
        compression,
        Some(c)
            if c == CompressionMethod::JPEG.to_u16()
                || c == CompressionMethod::ModernJPEG.to_u16()
    );
    let has_exif_dir = decoder
        .find_tag(Tag::ExifDirectory)
        .map_err(map_tiff_error)?
        .is_some();
    let has_gps_dir = decoder
        .find_tag(Tag::GpsDirectory)
        .map_err(map_tiff_error)?
        .is_some();

    Ok(TiffInfo {
        lossy,
        exif_dropped: has_exif_dir || has_gps_dir,
    })
}

fn map_tiff_error(error: TiffError) -> DecodeError {
    match error {
        TiffError::LimitsExceeded => DecodeError::DimensionsTooLarge,
        TiffError::UnsupportedError(e) => DecodeError::UnsupportedInput(e.to_string()),
        _ => DecodeError::DecodeFailed,
    }
}
