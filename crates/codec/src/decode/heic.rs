use image::{DynamicImage, ImageBuffer, Luma, LumaA, Rgb, Rgba};

use super::exif::process_exif;
use super::{check_alloc, check_size};
use crate::types::{DecodeError, InputFormat, Limits, SourceImage, Warning};

/// The major brand followed by the compatible ones. Never empty.
pub(crate) fn ftyp_brands(bytes: &[u8]) -> Option<Vec<[u8; 4]>> {
    if bytes.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let size = u32::from_be_bytes(*bytes.first_chunk()?) as usize;
    let data = bytes.get(8..size)?;
    let mut brands = vec![*data.first_chunk()?];
    brands.extend_from_slice(data.get(8..).unwrap_or_default().as_chunks().0);
    Some(brands)
}

pub(crate) fn is_heic_ftyp(bytes: &[u8]) -> bool {
    let Some(brands) = ftyp_brands(bytes) else {
        return false;
    };
    let major = &brands[0];
    if matches!(major, b"msf1" | b"hevc" | b"hevx") {
        return false;
    }
    let has_brand = |target: &[[u8; 4]]| brands.iter().any(|brand| target.contains(brand));
    let is_heic = has_brand(&[*b"heic", *b"heix", *b"heim", *b"heis"]);
    let is_avif = has_brand(&[*b"avif", *b"avis"]);
    is_heic || (major == b"mif1" && !is_avif)
}

fn estimate_heic_bytes(
    width: u64,
    height: u64,
    chroma_format_idc: u32,
    has_alpha: bool,
    high_bit_depth: bool,
) -> Option<u64> {
    let luma_samples = width.checked_mul(height)?;
    let chroma_samples = match chroma_format_idc {
        0 => 0,
        1 => width.div_ceil(2).checked_mul(height.div_ceil(2))?,
        2 => width.div_ceil(2).checked_mul(height)?,
        _ => luma_samples,
    };
    let plane_samples = luma_samples
        .checked_add(chroma_samples.checked_mul(2)?)?
        .checked_add(if has_alpha { luma_samples } else { 0 })?;
    // heic-decoder stores Y, Cb, Cr and alpha planes as Vec<i32> (4 bytes per sample).
    let planar_bytes = plane_samples.checked_mul(4)?;
    let output_bpp: u64 = match (has_alpha, high_bit_depth) {
        (false, false) => 3,
        (true, false) => 4,
        (false, true) => 6,
        (true, true) => 8,
    };
    let output_bytes = luma_samples.checked_mul(output_bpp)?;
    planar_bytes.checked_add(output_bytes)
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<SourceImage, DecodeError> {
    let info = heic_decoder::probe(bytes).map_err(|_| DecodeError::DecodeFailed)?;
    let has_alpha = info.alpha_bit_depth.is_some();
    let high_bit_depth = info.bit_depth_luma > 8
        || info.bit_depth_chroma > 8
        || info.alpha_bit_depth.is_some_and(|d| d > 8);

    check_size(info.coded_width as u64, info.coded_height as u64, limits, 1)?;
    check_size(info.width as u64, info.height as u64, limits, 1)?;
    let coded_bytes = estimate_heic_bytes(
        info.coded_width as u64,
        info.coded_height as u64,
        info.chroma_format_idc,
        has_alpha,
        high_bit_depth,
    )
    .ok_or(DecodeError::DimensionsTooLarge)?;
    let display_bytes = estimate_heic_bytes(
        info.width as u64,
        info.height as u64,
        info.chroma_format_idc,
        has_alpha,
        high_bit_depth,
    )
    .ok_or(DecodeError::DimensionsTooLarge)?;
    check_alloc(coded_bytes.max(display_bytes), limits)?;

    let decoded = heic_decoder::decode(bytes).map_err(|_| DecodeError::DecodeFailed)?;
    if decoded.alpha.as_ref().is_some_and(|a| a.premultiplied) {
        return Err(DecodeError::UnsupportedInput(
            "premultiplied alpha は扱えません".into(),
        ));
    }
    if decoded.metadata.icc_profile.is_none()
        && let Some(color) = decoded.color_info
    {
        if color.color_primaries != 1 && color.color_primaries != 2 {
            return Err(DecodeError::UnsupportedInput("未対応のHEIC色域です".into()));
        }
        if color.transfer_characteristics == 16 || color.transfer_characteristics == 18 {
            return Err(DecodeError::UnsupportedInput(
                "ICCのないHDR HEICは扱えません".into(),
            ));
        }
    }

    let icc = decoded.metadata.icc_profile.clone();
    // HEIC decoder already applies container rotation; only reset the EXIF orientation tag to 1.
    let (exif, _ignored_orientation, bad_exif) = process_exif(decoded.metadata.exif.clone());
    let mut warnings = Vec::new();
    if bad_exif {
        warnings.push(Warning::ExifDropped);
    }

    let width = decoded.width as u32;
    let height = decoded.height as u32;
    let high_bit_depth = decoded.bit_depth_luma > 8
        || decoded.bit_depth_chroma > 8
        || decoded.alpha.as_ref().is_some_and(|a| a.bit_depth > 8);
    let is_mono = decoded.chroma_format_idc == 0;
    let has_alpha = decoded.alpha.is_some();

    let image = match (is_mono, has_alpha, high_bit_depth) {
        (true, false, true) => {
            let rgb = decoded.to_rgb16().map_err(|_| DecodeError::DecodeFailed)?;
            let luma: Vec<u16> = rgb.data.as_chunks::<3>().0.iter().map(|p| p[0]).collect();
            DynamicImage::ImageLuma16(
                ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(width, height, luma)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (true, false, false) => {
            let rgb = decoded.to_rgb8().map_err(|_| DecodeError::DecodeFailed)?;
            let luma: Vec<u8> = rgb.data.as_chunks::<3>().0.iter().map(|p| p[0]).collect();
            DynamicImage::ImageLuma8(
                ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(width, height, luma)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (true, true, true) => {
            let rgba = decoded.to_rgba16().map_err(|_| DecodeError::DecodeFailed)?;
            let la: Vec<u16> = rgba
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[3]])
                .collect();
            DynamicImage::ImageLumaA16(
                ImageBuffer::<LumaA<u16>, Vec<u16>>::from_raw(width, height, la)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (true, true, false) => {
            let rgba = decoded.to_rgba8().map_err(|_| DecodeError::DecodeFailed)?;
            let la: Vec<u8> = rgba
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[3]])
                .collect();
            DynamicImage::ImageLumaA8(
                ImageBuffer::<LumaA<u8>, Vec<u8>>::from_raw(width, height, la)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (false, true, true) => {
            let rgba = decoded.to_rgba16().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgba16(
                ImageBuffer::<Rgba<u16>, Vec<u16>>::from_raw(width, height, rgba.data)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (false, true, false) => {
            let rgba = decoded.to_rgba8().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgba8(
                ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, rgba.data)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (false, false, true) => {
            let rgb = decoded.to_rgb16().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgb16(
                ImageBuffer::<Rgb<u16>, Vec<u16>>::from_raw(width, height, rgb.data)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
        (false, false, false) => {
            let rgb = decoded.to_rgb8().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgb8(
                ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(width, height, rgb.data)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        }
    };

    Ok(SourceImage {
        image,
        format: InputFormat::Heic,
        icc,
        exif,
        source_was_lossy: true,
        narrow_depth: None,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
        let size = (16 + compatible.len() * 4) as u32;
        let mut out = size.to_be_bytes().to_vec();
        out.extend_from_slice(b"ftyp");
        out.extend_from_slice(major);
        out.extend_from_slice(&0u32.to_be_bytes());
        for brand in compatible {
            out.extend_from_slice(*brand);
        }
        out
    }

    #[test]
    fn heic_ftyp_accepts_heic_variants_and_rejects_avif_and_sequences() {
        assert!(is_heic_ftyp(&ftyp(b"heic", &[])));
        assert!(is_heic_ftyp(&ftyp(b"heix", &[])));
        assert!(is_heic_ftyp(&ftyp(b"heim", &[])));
        assert!(is_heic_ftyp(&ftyp(b"heis", &[])));
        assert!(is_heic_ftyp(&ftyp(b"mif1", &[b"heic"])));
        assert!(is_heic_ftyp(&ftyp(b"mif1", &[b"heim"])));
        assert!(is_heic_ftyp(&ftyp(b"mif1", &[b"avif", b"heic"])));
        assert!(is_heic_ftyp(&ftyp(b"mif1", &[])));
        assert!(!is_heic_ftyp(&ftyp(b"mif1", &[b"avif"])));
        assert!(!is_heic_ftyp(&ftyp(b"mif1", &[b"avis"])));
        assert!(!is_heic_ftyp(&ftyp(b"avif", &[])));
        assert!(!is_heic_ftyp(&ftyp(b"msf1", &[b"heic"])));
        assert!(!is_heic_ftyp(&ftyp(b"hevc", &[b"heic"])));
        assert!(!is_heic_ftyp(&ftyp(b"hevx", &[b"heic"])));
    }

    #[test]
    fn memory_estimate_allows_48mp_8bit_420_within_512mib() {
        let bytes = estimate_heic_bytes(8064, 6048, 1, false, false).expect("estimate");
        assert!(bytes <= 512 * 1024 * 1024, "bytes={bytes}");
        // 8-bit 4:2:0 without alpha is 6 bytes planar + 3 bytes RGB = 9 bytes/px.
        assert_eq!(bytes, 8064 * 6048 * 9);
    }
}
