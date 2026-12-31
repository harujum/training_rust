//! Names shown to the user. They are never used as a path on the server.

const MAX_STEM_BYTES: usize = 180;
const IMAGE_EXTENSIONS: [&str; 14] = [
    "png", "jpg", "jpeg", "jpe", "jfif", "webp", "tif", "tiff", "heic", "heif", "avif", "jxl",
    "bmp", "gif",
];

/// Replace the image extension of an uploaded file name with `extension`.
pub fn download_name(original: Option<&str>, extension: &str) -> String {
    let name = original
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) => stem,
        _ => name,
    };
    let mut clean = String::new();
    for character in stem.chars().filter(|&c| !is_invisible(c)) {
        let character = match character {
            '"' | '<' | '>' | ':' | '|' | '?' | '*' => '_',
            other => other,
        };
        if clean.len() + character.len_utf8() > MAX_STEM_BYTES {
            break;
        }
        clean.push(character);
    }
    let clean = clean.trim_matches([' ', '.']);
    let clean = if clean.is_empty() { "converted" } else { clean };
    format!("{clean}.{extension}")
}

/// Control characters, and characters that change the apparent text direction.
fn is_invisible(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// `Content-Disposition` with an ASCII fallback and an RFC 5987 encoded name.
pub fn content_disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' | '%' => '_',
            ' '..='~' => c,
            _ => '_',
        })
        .collect();
    let mut encoded = String::new();
    for &byte in name.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_image_extensions_only() {
        assert_eq!(download_name(Some("photo.PNG"), "jpg"), "photo.jpg");
        assert_eq!(download_name(Some("a.b.heic"), "webp"), "a.b.webp");
        assert_eq!(download_name(Some("v1.2"), "png"), "v1.2.png");
        assert_eq!(
            download_name(Some("旅行 写真.tiff"), "png"),
            "旅行 写真.png"
        );
    }

    #[test]
    fn neutralizes_dangerous_names() {
        for empty in [
            None,
            Some(""),
            Some(".png"),
            Some(".."),
            Some("\r\n"),
            Some("a/"),
        ] {
            assert_eq!(download_name(empty, "jpg"), "converted.jpg", "{empty:?}");
        }
        assert_eq!(download_name(Some("../../etc/passwd"), "jpg"), "passwd.jpg");
        assert_eq!(download_name(Some("C:\\x\\y.png"), "jpg"), "y.jpg");
        assert_eq!(
            download_name(Some("a\"\r\nX-Evil: 1.png"), "jpg"),
            "a_X-Evil_ 1.jpg"
        );
        assert_eq!(download_name(Some("a\u{202e}gpj.png"), "jpg"), "agpj.jpg");
        let long = download_name(Some(&"あ".repeat(500)), "webp");
        assert!(long.len() <= MAX_STEM_BYTES + 5 && long.ends_with(".webp"));
    }

    #[test]
    fn content_disposition_is_ascii_and_escaped() {
        assert_eq!(
            content_disposition("写真 1%.jpg"),
            "attachment; filename=\"__ 1_.jpg\"; filename*=UTF-8''%E5%86%99%E7%9C%9F%201%25.jpg"
        );
        assert!(content_disposition("絵'\\.jpg").is_ascii());
    }
}
