/// Walk JPEG markers by segment length and inspect the frame header (SOF) component count.
/// Returns `Some(true)` for 1 or 3 components, `Some(false)` for unsupported counts (e.g. CMYK/YCCK),
/// and `None` if the marker stream cannot be parsed (e.g. truncated input).
pub(crate) fn components_supported(bytes: &[u8]) -> Option<bool> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut offset = 2usize;
    while offset < bytes.len() {
        if bytes.get(offset) != Some(&0xff) {
            offset += 1;
            continue;
        }
        while bytes.get(offset) == Some(&0xff) {
            offset += 1;
        }
        let marker = *bytes.get(offset)?;
        offset += 1;
        if marker == 0xda || marker == 0xd9 {
            return None;
        }
        if marker == 0x01 || marker == 0x00 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let len_bytes = bytes.get(offset..offset.checked_add(2)?)?;
        let length = u16::from_be_bytes([len_bytes[0], len_bytes[1]]) as usize;
        if length < 2 {
            return None;
        }
        let end = offset.checked_add(length)?;
        if end > bytes.len() {
            return None;
        }
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            if length < 8 {
                return None;
            }
            let components = *bytes.get(offset + 7)?;
            return Some(components == 1 || components == 3);
        }
        offset = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sof_reads_component_count_and_skips_app_payloads() {
        // Put a fake 4-component SOF0 inside an APP1 segment before the real 3-component SOF0.
        let mut data = vec![0xff, 0xd8];
        let fake_sof = [
            0xff, 0xc0, 0, 17, 8, 0, 1, 0, 1, 4, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11, 0,
        ];
        let app1_len = (fake_sof.len() + 2) as u16;
        data.extend_from_slice(&[0xff, 0xe1]);
        data.extend_from_slice(&app1_len.to_be_bytes());
        data.extend_from_slice(&fake_sof);
        data.extend_from_slice(&[
            0xff, 0xc0, 0, 17, 8, 0, 1, 0, 1, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xff, 0xda,
        ]);
        assert_eq!(components_supported(&data), Some(true));
    }

    #[test]
    fn sof_rejects_cmyk_and_handles_gray() {
        let gray = [
            0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 1, 0, 1, 1, 1, 0x11, 0, 0xff, 0xda,
        ];
        let cmyk = [
            0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 1, 4, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4,
            0x11, 0, 0xff, 0xda,
        ];
        assert_eq!(components_supported(&gray), Some(true));
        assert_eq!(components_supported(&cmyk), Some(false));
    }

    #[test]
    fn truncated_jpeg_returns_none_instead_of_unsupported() {
        assert_eq!(components_supported(&[0xff, 0xd8, 0xff, 0xc0, 0, 5]), None);
        assert_eq!(components_supported(&[0xff, 0xd8, 0xff, 0xc0, 0, 2]), None);
    }
}
