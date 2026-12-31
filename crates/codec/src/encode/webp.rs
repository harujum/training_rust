use std::borrow::Cow;

use image::DynamicImage;
use webp::{Encoder as WebpEncoder, PixelLayout, WebPConfig};

use crate::types::{Effort, EncodeError, Mode};

pub(crate) fn encode(
    image: &DynamicImage,
    mode: Mode,
    effort: Effort,
) -> Result<Vec<u8>, EncodeError> {
    let (pixels, layout, width, height): (Cow<'_, [u8]>, PixelLayout, u32, u32) = match image {
        DynamicImage::ImageLuma8(img) => {
            let rgb: Vec<u8> = img.as_raw().iter().flat_map(|&l| [l, l, l]).collect();
            (Cow::Owned(rgb), PixelLayout::Rgb, img.width(), img.height())
        }
        DynamicImage::ImageLumaA8(img) => {
            let rgba: Vec<u8> = img
                .as_raw()
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect();
            (
                Cow::Owned(rgba),
                PixelLayout::Rgba,
                img.width(),
                img.height(),
            )
        }
        DynamicImage::ImageRgb8(img) => (
            Cow::Borrowed(img.as_raw().as_slice()),
            PixelLayout::Rgb,
            img.width(),
            img.height(),
        ),
        DynamicImage::ImageRgba8(img) => (
            Cow::Borrowed(img.as_raw().as_slice()),
            PixelLayout::Rgba,
            img.width(),
            img.height(),
        ),
        _ => return Err(EncodeError::EncodeFailed),
    };

    let encoder = WebpEncoder::new(&pixels, layout, width, height);
    let mut config = WebPConfig::new().map_err(|_| EncodeError::EncodeFailed)?;
    config.method = match effort {
        Effort::Fast => 1,
        Effort::Balanced => 4,
        Effort::Max => 6,
    };
    match mode {
        Mode::Lossless => {
            config.lossless = 1;
            config.exact = 1;
            config.quality = 75.0;
        }
        Mode::Lossy { quality } => {
            config.lossless = 0;
            config.quality = f32::from(quality.get());
        }
    }
    encoder
        .encode_advanced(&config)
        .map_err(|_| EncodeError::EncodeFailed)
        .map(|data| data.to_vec())
}
