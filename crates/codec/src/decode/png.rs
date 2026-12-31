use super::check_size;
use crate::types::{DecodeError, Limits};

/// Check PNG IHDR dimensions against limits before invoking the PNG decoder.
pub(crate) fn check_ihdr_limits(bytes: &[u8], limits: &Limits) -> Result<(), DecodeError> {
    if bytes.len() < 33 || &bytes[12..16] != b"IHDR" {
        return Ok(());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let bit_depth = bytes[24];
    let color_type = bytes[25];
    let channels: u64 = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Ok(()),
    };
    let bpp = channels.saturating_mul(if bit_depth > 8 { 2 } else { 1 });
    check_size(u64::from(width), u64::from(height), limits, bpp)
}

/// Inspect PNG color chunks. Returns `Ok(true)` if `COLOR_METADATA_DROPPED` should be emitted.
pub(crate) fn check_color_metadata(bytes: &[u8]) -> Result<bool, DecodeError> {
    let mut offset = 8usize;
    let mut has_gama_or_chrm = false;
    let mut has_srgb = false;
    let mut has_iccp = false;
    let mut cicp: Option<[u8; 4]> = None;

    while offset.checked_add(12).is_some_and(|end| end <= bytes.len()) {
        let len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let Some(end) = offset.checked_add(12).and_then(|v| v.checked_add(len)) else {
            break;
        };
        if end > bytes.len() {
            break;
        }
        match &bytes[offset + 4..offset + 8] {
            b"gAMA" | b"cHRM" => has_gama_or_chrm = true,
            b"sRGB" => has_srgb = true,
            b"iCCP" => has_iccp = true,
            b"cICP" if len >= 4 => {
                let data = &bytes[offset + 8..offset + 12];
                cicp = Some([data[0], data[1], data[2], data[3]]);
            }
            b"IEND" => break,
            _ => {}
        }
        offset = end;
    }

    if let Some([primaries, transfer, matrix, full_range]) = cicp {
        if !has_iccp && ((primaries != 1 && primaries != 2) || transfer == 16 || transfer == 18) {
            return Err(DecodeError::UnsupportedInput(
                "未対応のPNG cICP色空間です".into(),
            ));
        }
        let is_srgb_equivalent = primaries == 1 && transfer == 13 && matrix == 0 && full_range == 1;
        return Ok(!is_srgb_equivalent);
    }

    Ok(has_gama_or_chrm && !has_srgb && !has_iccp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + data.len());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
        out
    }

    fn png_with_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in chunks {
            out.extend_from_slice(&chunk(kind, data));
        }
        out.extend_from_slice(&chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn cicp_srgb_produces_no_warning() {
        let png = png_with_chunks(&[(b"cICP", &[1, 13, 0, 1])]);
        assert_eq!(check_color_metadata(&png).ok(), Some(false));
    }

    #[test]
    fn cicp_non_srgb_bt709_warns_color_metadata_dropped() {
        let png = png_with_chunks(&[(b"cICP", &[1, 1, 0, 1])]);
        assert_eq!(check_color_metadata(&png).ok(), Some(true));
    }

    #[test]
    fn cicp_pq_without_iccp_is_rejected() {
        let png = png_with_chunks(&[(b"cICP", &[1, 16, 0, 1])]);
        assert_eq!(
            check_color_metadata(&png).err().map(|e| e.code()),
            Some("UNSUPPORTED_INPUT")
        );
    }

    #[test]
    fn cicp_p3_before_iccp_is_allowed_with_warning() {
        // iCCP comes AFTER cICP; must check all chunks before rejecting
        let png = png_with_chunks(&[(b"cICP", &[12, 13, 0, 1]), (b"iCCP", b"icc\0\0")]);
        assert_eq!(check_color_metadata(&png).ok(), Some(true));
    }

    #[test]
    fn cicp_p3_without_iccp_is_rejected() {
        let png = png_with_chunks(&[(b"cICP", &[12, 13, 0, 1])]);
        assert_eq!(
            check_color_metadata(&png).err().map(|e| e.code()),
            Some("UNSUPPORTED_INPUT")
        );
    }

    #[test]
    fn gama_without_srgb_iccp_cicp_warns() {
        let gama_only = png_with_chunks(&[(b"gAMA", &[0, 0, 0xB1, 0x8F])]);
        let with_srgb = png_with_chunks(&[(b"gAMA", &[0; 4]), (b"sRGB", &[0])]);
        let with_iccp = png_with_chunks(&[(b"gAMA", &[0; 4]), (b"iCCP", b"icc\0\0")]);
        let with_cicp = png_with_chunks(&[(b"gAMA", &[0; 4]), (b"cICP", &[1, 13, 0, 1])]);
        assert_eq!(check_color_metadata(&gama_only).ok(), Some(true));
        assert_eq!(check_color_metadata(&with_srgb).ok(), Some(false));
        assert_eq!(check_color_metadata(&with_iccp).ok(), Some(false));
        assert_eq!(check_color_metadata(&with_cicp).ok(), Some(false));
    }

    #[test]
    fn chrm_without_srgb_iccp_cicp_warns() {
        let chrm_only = png_with_chunks(&[(b"cHRM", &[0; 32])]);
        assert_eq!(check_color_metadata(&chrm_only).ok(), Some(true));
    }
}
