use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, metadata::Orientation};

use crate::types::{DecodeError, InputFormat, Limits, SourceImage, Warning};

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
    } else if bytes.get(4..8) == Some(b"ftyp") && is_heic_ftyp(bytes) {
        Some(InputFormat::Heic)
    } else {
        None
    }
}

pub fn decode(bytes: &[u8], limits: &Limits) -> Result<SourceImage, DecodeError> {
    let format = identify(bytes)
        .ok_or_else(|| DecodeError::UnsupportedInput("対応していない画像形式です".into()))?;
    let (image, icc, mut exif, lossy, bad_exif) = if format == InputFormat::Heic {
        let info = heic_decoder::probe(bytes).map_err(|_| DecodeError::DecodeFailed)?;
        let chroma_bytes = match info.chroma_format_idc {
            0 => 0,
            1 => 2,
            2 => 4,
            _ => 6,
        };
        let sample_bytes = if info.bit_depth_luma > 8
            || info.bit_depth_chroma > 8
            || info.alpha_bit_depth.is_some_and(|d| d > 8)
        {
            2
        } else {
            1
        };
        let estimate =
            (1 + chroma_bytes + u8::from(info.alpha_bit_depth.is_some())) as u64 * sample_bytes + 3;
        check_size(
            info.coded_width as u64,
            info.coded_height as u64,
            limits,
            estimate,
        )?;
        check_size(info.width as u64, info.height as u64, limits, estimate)?;
        let decoded = heic_decoder::decode(bytes).map_err(|_| DecodeError::DecodeFailed)?;
        if decoded.alpha.as_ref().is_some_and(|a| a.premultiplied) {
            return Err(DecodeError::UnsupportedInput(
                "premultiplied alpha は扱えません".into(),
            ));
        }
        if decoded.metadata.icc_profile.is_none()
            && decoded
                .color_info
                .is_some_and(|c| c.color_primaries != 1 && c.color_primaries != 2)
        {
            return Err(DecodeError::UnsupportedInput("未対応のHEIC色域です".into()));
        }
        if decoded.metadata.icc_profile.is_none()
            && decoded.color_info.is_some_and(|c| {
                c.transfer_characteristics == 16 || c.transfer_characteristics == 18
            })
        {
            return Err(DecodeError::UnsupportedInput(
                "ICCのないHDR HEICは扱えません".into(),
            ));
        }
        let icc = decoded.metadata.icc_profile.clone();
        let high_bit_depth = info.bit_depth_luma > 8
            || info.bit_depth_chroma > 8
            || info.alpha_bit_depth.is_some_and(|d| d > 8);
        let mut exif = decoded.metadata.exif.clone().and_then(normalize_exif);
        if let Some(chunk) = exif.as_mut() {
            let _ = Orientation::remove_from_exif_chunk(chunk);
        }
        let image = if decoded.alpha.is_none() && decoded.chroma_format_idc == 0 {
            if high_bit_depth {
                let rgb = decoded.to_rgb16().map_err(|_| DecodeError::DecodeFailed)?;
                let data: Vec<u16> = rgb.data.as_chunks::<3>().0.iter().map(|p| p[0]).collect();
                DynamicImage::ImageLuma16(
                    image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::from_raw(
                        info.width as u32,
                        info.height as u32,
                        data,
                    )
                    .ok_or(DecodeError::DecodeFailed)?,
                )
            } else {
                let rgb = decoded.to_rgb8().map_err(|_| DecodeError::DecodeFailed)?;
                let data: Vec<u8> = rgb.data.as_chunks::<3>().0.iter().map(|p| p[0]).collect();
                DynamicImage::ImageLuma8(
                    image::ImageBuffer::<image::Luma<u8>, Vec<u8>>::from_raw(
                        info.width as u32,
                        info.height as u32,
                        data,
                    )
                    .ok_or(DecodeError::DecodeFailed)?,
                )
            }
        } else if decoded.alpha.is_some() {
            if high_bit_depth {
                let i = decoded.to_rgba16().map_err(|_| DecodeError::DecodeFailed)?;
                DynamicImage::ImageRgba16(
                    image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
                        i.width as u32,
                        i.height as u32,
                        i.data,
                    )
                    .ok_or(DecodeError::DecodeFailed)?,
                )
            } else {
                let i = decoded.to_rgba8().map_err(|_| DecodeError::DecodeFailed)?;
                DynamicImage::ImageRgba8(
                    image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.data)
                        .ok_or(DecodeError::DecodeFailed)?,
                )
            }
        } else if high_bit_depth {
            let i = decoded.to_rgb16().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgb16(
                image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(
                    i.width as u32,
                    i.height as u32,
                    i.data,
                )
                .ok_or(DecodeError::DecodeFailed)?,
            )
        } else {
            let i = decoded.to_rgb8().map_err(|_| DecodeError::DecodeFailed)?;
            DynamicImage::ImageRgb8(
                image::RgbImage::from_raw(i.width as u32, i.height as u32, i.data)
                    .ok_or(DecodeError::DecodeFailed)?,
            )
        };
        (image, icc, exif, true, false)
    } else {
        if format == InputFormat::Tiff && tiff_has_next_page(bytes) {
            return Err(DecodeError::UnsupportedInput(
                "複数ページTIFFは扱えません".into(),
            ));
        }
        if format == InputFormat::Png {
            let png = image::codecs::png::PngDecoder::new(Cursor::new(bytes))
                .map_err(|_| DecodeError::DecodeFailed)?;
            if png.is_apng().map_err(|_| DecodeError::DecodeFailed)? {
                return Err(DecodeError::UnsupportedInput("APNG は扱えません".into()));
            }
        }
        if format == InputFormat::Webp {
            let webp = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                .map_err(|_| DecodeError::DecodeFailed)?;
            if webp.has_animation() {
                return Err(DecodeError::UnsupportedInput(
                    "アニメーションWebPは扱えません".into(),
                ));
            }
        }
        let image_format = match format {
            InputFormat::Png => ImageFormat::Png,
            InputFormat::Jpeg => ImageFormat::Jpeg,
            InputFormat::Webp => ImageFormat::WebP,
            InputFormat::Tiff => ImageFormat::Tiff,
            InputFormat::Heic => return Err(DecodeError::DecodeFailed),
        };
        let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format);
        let mut image_limits = image::Limits::default();
        image_limits.max_alloc = Some(limits.max_alloc);
        reader.limits(image_limits);
        let mut decoder = reader.into_decoder().map_err(map_image_error)?;
        let (w, h) = decoder.dimensions();
        check_size(
            w as u64,
            h as u64,
            limits,
            decoder.color_type().bytes_per_pixel() as u64,
        )?;
        if format == InputFormat::Jpeg && !jpeg_components_supported(bytes) {
            return Err(DecodeError::UnsupportedInput(
                "CMYK/YCCK画像は扱えません".into(),
            ));
        }
        if matches!(
            decoder.original_color_type(),
            image::ExtendedColorType::Rgb32F | image::ExtendedColorType::Rgba32F
        ) {
            return Err(DecodeError::UnsupportedInput(
                "浮動小数点画素は扱えません".into(),
            ));
        }
        let icc = decoder
            .icc_profile()
            .map_err(|_| DecodeError::DecodeFailed)?;
        let exif_result = decoder.exif_metadata();
        let bad_exif = exif_result.is_err();
        let mut exif = exif_result.ok().flatten().and_then(normalize_exif);
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let image = DynamicImage::from_decoder(decoder).map_err(|_| DecodeError::DecodeFailed)?;
        let mut image = image;
        image.apply_orientation(orientation);
        if let Some(chunk) = exif.as_mut() {
            let _ = Orientation::remove_from_exif_chunk(chunk);
        }
        (
            image,
            icc,
            exif,
            format == InputFormat::Jpeg || (format == InputFormat::Webp && webp_is_lossy(bytes)),
            bad_exif,
        )
    };
    let mut warnings = Vec::new();
    if format == InputFormat::Png && png_color_metadata(bytes)? {
        warnings.push(Warning::ColorMetadataDropped);
    }
    if bad_exif {
        warnings.push(Warning::ExifDropped);
    }
    if exif.as_ref().is_some_and(|e| !valid_exif(e)) {
        exif = None;
        warnings.push(Warning::ExifDropped);
    }
    Ok(SourceImage {
        image,
        format,
        icc,
        exif,
        source_was_lossy: lossy,
        warnings,
    })
}

fn webp_is_lossy(bytes: &[u8]) -> bool {
    let mut offset = 12usize;
    while let Some(header) = bytes.get(offset..offset.saturating_add(8)) {
        let kind = &header[..4];
        let size_bytes: [u8; 4] = match header[4..8].try_into() {
            Ok(value) => value,
            Err(_) => return false,
        };
        let size = u32::from_le_bytes(size_bytes) as usize;
        if kind == b"VP8 " {
            return true;
        }
        if kind == b"VP8L" {
            return false;
        }
        let Some(next) = offset
            .checked_add(8)
            .and_then(|v| v.checked_add(size))
            .and_then(|v| v.checked_add(size & 1))
        else {
            return false;
        };
        if next <= offset || next > bytes.len() {
            return false;
        }
        offset = next;
    }
    false
}

fn tiff_has_next_page(bytes: &[u8]) -> bool {
    tiff::decoder::Decoder::new(Cursor::new(bytes)).is_ok_and(|decoder| decoder.more_images())
}

fn jpeg_components_supported(bytes: &[u8]) -> bool {
    let mut offset = 2usize;
    while offset < bytes.len() {
        if bytes.get(offset) != Some(&0xff) {
            offset += 1;
            continue;
        }
        while bytes.get(offset) == Some(&0xff) {
            offset += 1;
        }
        let Some(marker) = bytes.get(offset).copied() else {
            return false;
        };
        offset += 1;
        if marker == 0xda || marker == 0xd9 {
            return true;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let Some(length) = bytes
            .get(offset..offset + 2)
            .map(|v| u16::from_be_bytes([v[0], v[1]]) as usize)
        else {
            return false;
        };
        if length < 2 || offset + length > bytes.len() {
            return false;
        }
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            return bytes
                .get(offset + 7)
                .is_some_and(|components| *components == 1 || *components == 3);
        }
        offset += length;
    }
    false
}

fn map_image_error(error: image::ImageError) -> DecodeError {
    if matches!(error, image::ImageError::Limits(_)) {
        DecodeError::DimensionsTooLarge
    } else {
        DecodeError::DecodeFailed
    }
}

fn normalize_exif(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"Exif\0\0") {
        bytes.drain(..6);
    }
    valid_exif(&bytes).then_some(bytes)
}

fn valid_exif(bytes: &[u8]) -> bool {
    if bytes.len() < 8 {
        return false;
    }
    let little = bytes.starts_with(b"II*\0");
    if !little && !bytes.starts_with(b"MM\0*") {
        return false;
    }
    let Some(raw) = bytes.get(4..8) else {
        return false;
    };
    let offset = if little {
        u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])
    } else {
        u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]])
    } as usize;
    offset >= 8 && bytes.get(offset..offset.saturating_add(2)).is_some()
}

fn is_heic_ftyp(bytes: &[u8]) -> bool {
    let Some(raw) = bytes.get(..4) else {
        return false;
    };
    let size = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    let Some(data) = bytes.get(8..size) else {
        return false;
    };
    let Some(major) = data.get(..4) else {
        return false;
    };
    if [b"msf1".as_slice(), b"hevc", b"hevx"].contains(&major) {
        return false;
    }
    let brands: Vec<&[u8]> = std::iter::once(major)
        .chain(
            data.get(8..)
                .unwrap_or_default()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| v.as_slice()),
        )
        .collect();
    let heic = brands
        .iter()
        .any(|brand| [b"heic".as_slice(), b"heix", b"heim", b"heis"].contains(brand));
    let avif = brands
        .iter()
        .any(|brand| [b"avif".as_slice(), b"avis"].contains(brand));
    heic || (major == b"mif1" && !avif)
}

fn check_size(
    width: u64,
    height: u64,
    limits: &Limits,
    bytes_per_pixel: u64,
) -> Result<(), DecodeError> {
    if width == 0
        || height == 0
        || width
            .checked_mul(height)
            .is_none_or(|p| p > limits.max_pixels)
        || width
            .checked_mul(height)
            .and_then(|p| p.checked_mul(bytes_per_pixel))
            .is_none_or(|n| n > limits.max_alloc)
    {
        Err(DecodeError::DimensionsTooLarge)
    } else {
        Ok(())
    }
}
fn png_color_metadata(bytes: &[u8]) -> Result<bool, DecodeError> {
    let mut offset = 8usize;
    let mut gamma = false;
    let mut chroma = false;
    let mut profile = false;
    let mut cicp_present = false;
    let mut cicp_srgb = false;
    while offset.checked_add(12).is_some_and(|end| end <= bytes.len()) {
        let len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let Some(end) = offset.checked_add(12).and_then(|v| v.checked_add(len)) else {
            return Ok(false);
        };
        if end > bytes.len() {
            return Ok(false);
        }
        match &bytes[offset + 4..offset + 8] {
            b"gAMA" => gamma = true,
            b"cHRM" => chroma = true,
            b"cICP" if len >= 4 => {
                let data = &bytes[offset + 8..end - 4];
                cicp_present = true;
                if !profile && (data[0] != 1 && data[0] != 2 || data[1] == 16 || data[1] == 18) {
                    return Err(DecodeError::UnsupportedInput(
                        "未対応のPNG cICP色空間です".into(),
                    ));
                }
                cicp_srgb = data[0] == 1 && data[1] == 13 && data[3] == 1;
                profile = true;
            }
            b"iCCP" | b"sRGB" => profile = true,
            b"IEND" => break,
            _ => {}
        }
        offset = end;
    }
    Ok((cicp_present && !cicp_srgb) || ((gamma || chroma) && !profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_prefix_is_normalized_and_invalid_ifd_is_rejected() {
        let tiff = b"II*\0\x08\0\0\0\0\0".to_vec();
        let mut prefixed = b"Exif\0\0".to_vec();
        prefixed.extend_from_slice(&tiff);
        assert_eq!(normalize_exif(prefixed), Some(tiff));
        assert!(normalize_exif(b"Exif\0\0broken!".to_vec()).is_none());
    }

    #[test]
    fn jpeg_sof_reads_component_count_without_scanning_segment_payloads() {
        let gray = [
            0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 1, 0, 1, 1, 1, 0x11, 0, 0xff, 0xda,
        ];
        let cmyk = [
            0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 1, 4, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4,
            0x11, 0, 0xff, 0xda,
        ];
        assert!(jpeg_components_supported(&gray));
        assert!(!jpeg_components_supported(&cmyk));
    }

    #[test]
    fn heic_ftyp_rejects_avif_and_image_sequences() {
        let mut avif = vec![0, 0, 0, 24];
        avif.extend_from_slice(b"ftypmif1\0\0\0\0avif");
        let mut heic = vec![0, 0, 0, 20];
        heic.extend_from_slice(b"ftypmif1\0\0\0\0heic");
        let mut seq = vec![0, 0, 0, 16];
        seq.extend_from_slice(b"ftypmsf1\0\0\0\0");
        assert!(!is_heic_ftyp(&avif));
        assert!(is_heic_ftyp(&heic));
        assert!(!is_heic_ftyp(&seq));
    }
}
