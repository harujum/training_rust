use image::{DynamicImage, GrayImage, ImageBuffer, Luma, LumaA, Rgb, RgbImage, RgbaImage};

pub(crate) fn is_achromatic(bg: [u8; 3]) -> bool {
    bg[0] == bg[1] && bg[1] == bg[2]
}

pub(crate) fn has_transparency(image: &DynamicImage) -> bool {
    match image {
        DynamicImage::ImageRgba8(img) => img.as_raw().as_chunks::<4>().0.iter().any(|p| p[3] < 255),
        DynamicImage::ImageRgba16(img) => {
            img.as_raw().as_chunks::<4>().0.iter().any(|p| p[3] < 65535)
        }
        DynamicImage::ImageLumaA8(img) => {
            img.as_raw().as_chunks::<2>().0.iter().any(|p| p[1] < 255)
        }
        DynamicImage::ImageLumaA16(img) => {
            img.as_raw().as_chunks::<2>().0.iter().any(|p| p[1] < 65535)
        }
        _ => false,
    }
}

/// Remove the alpha channel from an opaque image without applying any background color.
pub(crate) fn strip_alpha(image: &DynamicImage) -> DynamicImage {
    match image {
        DynamicImage::ImageLumaA8(img) => {
            let data: Vec<u8> = img
                .as_raw()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| p[0])
                .collect();
            DynamicImage::ImageLuma8(
                GrayImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        DynamicImage::ImageLumaA16(img) => {
            let data: Vec<u16> = img
                .as_raw()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| p[0])
                .collect();
            DynamicImage::ImageLuma16(
                ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(img.width(), img.height(), data)
                    .unwrap_or_default(),
            )
        }
        DynamicImage::ImageRgba8(img) => {
            let data: Vec<u8> = img
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            DynamicImage::ImageRgb8(
                RgbImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        DynamicImage::ImageRgba16(img) => {
            let data: Vec<u16> = img
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            DynamicImage::ImageRgb16(
                ImageBuffer::<Rgb<u16>, Vec<u16>>::from_raw(img.width(), img.height(), data)
                    .unwrap_or_default(),
            )
        }
        other => other.clone(),
    }
}

/// Composite an image with transparency over an sRGB background color in the source bit depth
/// with round-to-nearest. Achromatic background on LA keeps a grayscale result.
pub(crate) fn composite(image: &DynamicImage, bg: [u8; 3]) -> DynamicImage {
    match image {
        DynamicImage::ImageRgba16(img) => {
            let bg16 = bg.map(|v| u32::from(v) * 257);
            let data: Vec<u16> = img
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let a = u32::from(p[3]);
                    let inv = 65_535 - a;
                    [
                        blend16(u32::from(p[0]), bg16[0], a, inv),
                        blend16(u32::from(p[1]), bg16[1], a, inv),
                        blend16(u32::from(p[2]), bg16[2], a, inv),
                    ]
                })
                .collect();
            DynamicImage::ImageRgb16(
                ImageBuffer::<Rgb<u16>, Vec<u16>>::from_raw(img.width(), img.height(), data)
                    .unwrap_or_default(),
            )
        }
        DynamicImage::ImageLumaA16(img) => {
            if is_achromatic(bg) {
                let bg16 = u32::from(bg[0]) * 257;
                let data: Vec<u16> = img
                    .as_raw()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| {
                        let a = u32::from(p[1]);
                        blend16(u32::from(p[0]), bg16, a, 65_535 - a)
                    })
                    .collect();
                DynamicImage::ImageLuma16(
                    ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(img.width(), img.height(), data)
                        .unwrap_or_default(),
                )
            } else {
                let bg16 = bg.map(|v| u32::from(v) * 257);
                let data: Vec<u16> = img
                    .as_raw()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|p| {
                        let l = u32::from(p[0]);
                        let a = u32::from(p[1]);
                        let inv = 65_535 - a;
                        [
                            blend16(l, bg16[0], a, inv),
                            blend16(l, bg16[1], a, inv),
                            blend16(l, bg16[2], a, inv),
                        ]
                    })
                    .collect();
                DynamicImage::ImageRgb16(
                    ImageBuffer::<Rgb<u16>, Vec<u16>>::from_raw(img.width(), img.height(), data)
                        .unwrap_or_default(),
                )
            }
        }
        DynamicImage::ImageLumaA8(img) => {
            if is_achromatic(bg) {
                let bg8 = u16::from(bg[0]);
                let data: Vec<u8> = img
                    .as_raw()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| {
                        let a = u16::from(p[1]);
                        blend8(u16::from(p[0]), bg8, a, 255 - a)
                    })
                    .collect();
                DynamicImage::ImageLuma8(
                    GrayImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
                )
            } else {
                let data: Vec<u8> = img
                    .as_raw()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|p| {
                        let l = u16::from(p[0]);
                        let a = u16::from(p[1]);
                        let inv = 255 - a;
                        [
                            blend8(l, u16::from(bg[0]), a, inv),
                            blend8(l, u16::from(bg[1]), a, inv),
                            blend8(l, u16::from(bg[2]), a, inv),
                        ]
                    })
                    .collect();
                DynamicImage::ImageRgb8(
                    RgbImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
                )
            }
        }
        DynamicImage::ImageRgba8(img) => {
            let data: Vec<u8> = img
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let a = u16::from(p[3]);
                    let inv = 255 - a;
                    [
                        blend8(u16::from(p[0]), u16::from(bg[0]), a, inv),
                        blend8(u16::from(p[1]), u16::from(bg[1]), a, inv),
                        blend8(u16::from(p[2]), u16::from(bg[2]), a, inv),
                    ]
                })
                .collect();
            DynamicImage::ImageRgb8(
                RgbImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        other => other.clone(),
    }
}

/// Downconvert 16-bit images to 8-bit while preserving channel layout, rounding to nearest.
pub(crate) fn to_8bit(image: &DynamicImage) -> DynamicImage {
    match image {
        DynamicImage::ImageLuma16(img) => {
            let data: Vec<u8> = img.as_raw().iter().map(|&v| round_u16_to_u8(v)).collect();
            DynamicImage::ImageLuma8(
                GrayImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        DynamicImage::ImageLumaA16(img) => {
            let data: Vec<u8> = img.as_raw().iter().map(|&v| round_u16_to_u8(v)).collect();
            DynamicImage::ImageLumaA8(
                ImageBuffer::<LumaA<u8>, Vec<u8>>::from_raw(img.width(), img.height(), data)
                    .unwrap_or_default(),
            )
        }
        DynamicImage::ImageRgb16(img) => {
            let data: Vec<u8> = img.as_raw().iter().map(|&v| round_u16_to_u8(v)).collect();
            DynamicImage::ImageRgb8(
                RgbImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        DynamicImage::ImageRgba16(img) => {
            let data: Vec<u8> = img.as_raw().iter().map(|&v| round_u16_to_u8(v)).collect();
            DynamicImage::ImageRgba8(
                RgbaImage::from_raw(img.width(), img.height(), data).unwrap_or_default(),
            )
        }
        other => other.clone(),
    }
}

#[inline]
fn round_u16_to_u8(v: u16) -> u8 {
    // 65535 == 255 * 257, so (v + 128) / 257 is exact round-half-up to 0..=255.
    ((u32::from(v) + 128) / 257) as u8
}

#[inline]
fn blend8(fg: u16, bg: u16, a: u16, inv: u16) -> u8 {
    ((fg * a + bg * inv + 127) / 255) as u8
}

#[inline]
fn blend16(fg: u32, bg: u32, a: u32, inv: u32) -> u16 {
    ((fg * a + bg * inv + 32_767) / 65_535) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_u16_to_u8_rounds_half_up() {
        assert_eq!(round_u16_to_u8(0), 0);
        assert_eq!(round_u16_to_u8(128), 0);
        assert_eq!(round_u16_to_u8(129), 1);
        assert_eq!(round_u16_to_u8(257), 1);
        assert_eq!(round_u16_to_u8(32768), 128);
        assert_eq!(round_u16_to_u8(65535), 255);
    }

    #[test]
    fn composite_handles_16bit_rgba_and_la() {
        let rgba16 =
            DynamicImage::ImageRgba16(ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
                1,
                1,
                image::Rgba([65535, 0, 32768, 32768]),
            ));
        let out = composite(&rgba16, [0, 255, 0]);
        let DynamicImage::ImageRgb16(rgb) = out else {
            panic!("expected Rgb16");
        };
        let p = rgb.as_raw();
        assert_eq!(p[0], 32768);
        assert_eq!(p[1], 32767);
        assert_eq!(p[2], 16384);

        let la8 = DynamicImage::ImageLumaA8(ImageBuffer::<LumaA<u8>, Vec<u8>>::from_pixel(
            1,
            1,
            LumaA([200, 128]),
        ));
        let gray_out = composite(&la8, [100, 100, 100]);
        assert!(matches!(gray_out, DynamicImage::ImageLuma8(_)));
        let color_out = composite(&la8, [255, 0, 0]);
        assert!(matches!(color_out, DynamicImage::ImageRgb8(_)));
    }
}
