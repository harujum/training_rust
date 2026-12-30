use image::DynamicImage;
use mozjpeg::{ColorSpace, Compress, ScanMode};

use crate::types::EncodeError;

pub(crate) fn encode(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, EncodeError> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        encode_inner(image, quality)
    }));
    result.map_err(|_| EncodeError::EncodeFailed)?
}

fn encode_inner(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, EncodeError> {
    let (data, width, height, color_space) = match image {
        DynamicImage::ImageLuma8(img) => (
            img.as_raw().as_slice(),
            img.width(),
            img.height(),
            ColorSpace::JCS_GRAYSCALE,
        ),
        DynamicImage::ImageRgb8(img) => (
            img.as_raw().as_slice(),
            img.width(),
            img.height(),
            ColorSpace::JCS_RGB,
        ),
        _ => return Err(EncodeError::EncodeFailed),
    };
    let is_gray = color_space == ColorSpace::JCS_GRAYSCALE;
    let mut compressor = Compress::new(color_space);
    compressor.set_size(width as usize, height as usize);
    // Call before quality/progressive/sampling because mozjpeg calls jpeg_set_defaults internally.
    compressor.set_scan_optimization_mode(ScanMode::AllComponentsTogether);
    if !is_gray {
        compressor.set_color_space(ColorSpace::JCS_YCbCr);
        compressor.set_chroma_sampling_pixel_sizes((1, 1), (1, 1));
    }
    compressor.set_progressive_mode();
    compressor.set_quality(f32::from(quality));
    let mut compressor = compressor
        .start_compress(Vec::new())
        .map_err(|_| EncodeError::EncodeFailed)?;
    compressor
        .write_scanlines(data)
        .map_err(|_| EncodeError::EncodeFailed)?;
    compressor.finish().map_err(|_| EncodeError::EncodeFailed)
}
