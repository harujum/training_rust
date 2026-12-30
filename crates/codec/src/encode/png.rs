use std::io::Cursor;

use image::{DynamicImage, ImageFormat};

use crate::types::{Effort, EncodeError};

pub(crate) fn encode(
    image: &DynamicImage,
    effort: Effort,
    bit_depth: u8,
    has_icc: bool,
) -> Result<Vec<u8>, EncodeError> {
    let mut raw = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut raw), ImageFormat::Png)
        .map_err(|_| EncodeError::EncodeFailed)?;
    let mut options = oxipng::Options::from_preset(match effort {
        Effort::Fast => 1,
        Effort::Balanced => 3,
        Effort::Max => 5,
    });
    options.optimize_alpha = false;
    options.scale_16 = false;
    options.interlace = Some(false);
    options.bit_depth_reduction = bit_depth == 8;
    options.grayscale_reduction = !has_icc;
    options.strip = oxipng::StripChunks::None;
    oxipng::optimize_from_memory(&raw, &options).map_err(|_| EncodeError::EncodeFailed)
}
