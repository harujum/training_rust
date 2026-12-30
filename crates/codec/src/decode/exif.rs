use image::metadata::Orientation;

pub(crate) fn normalize_exif(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"Exif\0\0") {
        bytes.drain(..6);
    }
    is_valid_exif(&bytes).then_some(bytes)
}

pub(crate) fn is_valid_exif(bytes: &[u8]) -> bool {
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
    let ifd_offset = if little {
        u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])
    } else {
        u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]])
    } as usize;
    if ifd_offset < 8 {
        return false;
    }
    let Some(count_bytes) = bytes.get(ifd_offset..ifd_offset.saturating_add(2)) else {
        return false;
    };
    let count = if little {
        u16::from_le_bytes([count_bytes[0], count_bytes[1]])
    } else {
        u16::from_be_bytes([count_bytes[0], count_bytes[1]])
    } as usize;
    let Some(entries_end) = count
        .checked_mul(12)
        .and_then(|len| len.checked_add(2))
        .and_then(|len| ifd_offset.checked_add(len))
    else {
        return false;
    };
    entries_end <= bytes.len()
}

/// Normalize EXIF to start at the TIFF header, read its orientation tag, and reset the tag to 1.
/// Returns `(normalized_exif, orientation, dropped_invalid_exif)`.
pub(crate) fn process_exif(raw: Option<Vec<u8>>) -> (Option<Vec<u8>>, Orientation, bool) {
    let Some(raw) = raw else {
        return (None, Orientation::NoTransforms, false);
    };
    let Some(mut exif) = normalize_exif(raw) else {
        return (None, Orientation::NoTransforms, true);
    };
    let orientation =
        Orientation::remove_from_exif_chunk(&mut exif).unwrap_or(Orientation::NoTransforms);
    (Some(exif), orientation, false)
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
        // Truncated IFD entry count (claims 1 entry = 12 bytes, has 0 bytes)
        assert!(!is_valid_exif(b"II*\0\x08\0\0\0\x01\0"));
        // Invalid IFD0 offset < 8
        assert!(!is_valid_exif(b"II*\0\x04\0\0\0\0\0"));
        // Big-endian valid EXIF
        assert!(is_valid_exif(b"MM\0*\0\0\0\x08\0\0"));
        // Invalid header
        assert!(!is_valid_exif(b"XXXX\x08\0\0\0\0\0"));
    }

    #[test]
    fn process_exif_reports_dropped_for_corrupted_bytes() {
        let (exif, orientation, dropped) = process_exif(Some(b"Exif\0\0bad".to_vec()));
        assert!(exif.is_none());
        assert_eq!(orientation, Orientation::NoTransforms);
        assert!(dropped);
    }

    #[test]
    fn process_exif_extracts_and_resets_orientation_with_prefix() {
        let mut raw = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        // Tag 0x0112 (Orientation), type SHORT (3), count 1, value 6
        raw.extend_from_slice(&0x0112u16.to_le_bytes());
        raw.extend_from_slice(&3u16.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&6u16.to_le_bytes());
        raw.extend_from_slice(&0u16.to_le_bytes());
        let (exif, orientation, dropped) = process_exif(Some(raw));
        assert!(!dropped);
        assert_eq!(orientation, Orientation::Rotate90);
        let exif = exif.expect("normalized exif");
        assert!(exif.starts_with(b"II*\0"));
        assert_eq!(
            Orientation::from_exif_chunk(&exif),
            Some(Orientation::NoTransforms)
        );
    }
}
