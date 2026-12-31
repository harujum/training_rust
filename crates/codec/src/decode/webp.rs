pub(crate) fn has_animation(bytes: &[u8]) -> bool {
    let mut offset = 12usize;
    while let Some(header) = bytes.get(offset..offset.saturating_add(8)) {
        let kind = &header[..4];
        let Ok(size_bytes) = <[u8; 4]>::try_from(&header[4..8]) else {
            return false;
        };
        let size = u32::from_le_bytes(size_bytes) as usize;
        if kind == b"VP8X"
            && size >= 1
            && let Some(&flags) = bytes.get(offset + 8)
            && (flags & 0x02) != 0
        {
            return true;
        }
        if kind == b"ANIM" || kind == b"ANMF" {
            return true;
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

pub(crate) fn is_lossy(bytes: &[u8]) -> bool {
    let mut offset = 12usize;
    while let Some(header) = bytes.get(offset..offset.saturating_add(8)) {
        let kind = &header[..4];
        let Ok(size_bytes) = <[u8; 4]>::try_from(&header[4..8]) else {
            return false;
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
