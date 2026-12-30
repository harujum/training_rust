use std::io::Cursor;

use image::{DynamicImage, ImageFormat};
use img_parts::{Bytes, ImageEXIF, ImageICC};
use mozjpeg::{ColorSpace, Compress, ScanMode};
use webp::{Encoder as WebpEncoder, WebPConfig};

use crate::types::{Effort, EncodeError, EncodeOptions, Mode, OutputFormat, SourceImage, Warning};

pub(crate) fn encode(
    source: &SourceImage,
    options: &EncodeOptions,
) -> Result<(Vec<u8>, Vec<Warning>), EncodeError> {
    if options.format == OutputFormat::Avif || options.format == OutputFormat::Jxl {
        return Err(EncodeError::InvalidOptions("AVIF/JXL は M3 対象です"));
    }
    match (options.format, options.mode) {
        (OutputFormat::Jpeg, Mode::Lossless) | (OutputFormat::Png, Mode::Lossy { .. }) => {
            return Err(EncodeError::InvalidOptions(
                "この形式とモードの組み合わせは使えません",
            ));
        }
        (OutputFormat::Webp, Mode::Lossless) if source.bit_depth() > 8 => {
            return Err(EncodeError::LosslessNotPossible(
                "WebP は16bit入力を保持できません",
            ));
        }
        _ => {}
    }
    if let Some(icc) = source.icc.as_deref().filter(|p| p.len() >= 20) {
        let profile_space = &icc[16..20];
        let source_gray = matches!(
            source.image,
            DynamicImage::ImageLuma8(_)
                | DynamicImage::ImageLumaA8(_)
                | DynamicImage::ImageLuma16(_)
                | DynamicImage::ImageLumaA16(_)
        );
        let output_gray = match options.format {
            OutputFormat::Webp => false,
            OutputFormat::Jpeg
                if source.image.color().has_alpha()
                    && options
                        .background
                        .is_some_and(|b| b[0] != b[1] || b[1] != b[2]) =>
            {
                false
            }
            _ => source_gray,
        };
        if (output_gray && profile_space != b"GRAY") || (!output_gray && profile_space == b"GRAY") {
            return Err(EncodeError::LosslessNotPossible(
                "ICC と出力チャンネル数が一致しません",
            ));
        }
    }
    let mut warnings: Vec<Warning> = source
        .warnings
        .iter()
        .copied()
        .filter(|warning| !options.strip_exif || *warning != Warning::ExifDropped)
        .collect();
    if source.format == crate::types::InputFormat::Jpeg
        && options.format != OutputFormat::Jpeg
        && matches!(options.mode, Mode::Lossless)
    {
        warnings.push(Warning::SizeMayIncrease);
    }
    if source.source_was_lossy && matches!(options.mode, Mode::Lossy { .. }) {
        warnings.push(Warning::GenerationLoss);
    }
    let mut image = source.image.clone();
    if options.format == OutputFormat::Jpeg {
        let transparent = image_has_transparency(&image);
        if transparent && options.background.is_none() {
            return Err(EncodeError::BackgroundRequired);
        }
        if image.color().has_alpha() {
            image = composite(image, options.background.unwrap_or([0, 0, 0]));
        }
        if source.bit_depth() > 8 {
            image = to_8bit(&image);
            warnings.push(Warning::BitDepthReduced);
        }
        let quality = match options.mode {
            Mode::Lossy { quality } => quality.get(),
            Mode::Lossless => return Err(EncodeError::InvalidOptions("JPEG は非可逆のみです")),
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            encode_jpeg(&image, quality)
        }));
        let bytes = result.map_err(|_| EncodeError::EncodeFailed)??;
        let bytes = embed_metadata(bytes, source, options, &mut warnings)?;
        return Ok((bytes, warnings));
    }
    let bytes = match options.format {
        OutputFormat::Png => {
            let mut raw = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut raw), ImageFormat::Png)
                .map_err(|_| EncodeError::EncodeFailed)?;
            let mut opts = oxipng::Options::from_preset(match options.effort {
                Effort::Fast => 1,
                Effort::Balanced => 3,
                Effort::Max => 5,
            });
            opts.optimize_alpha = false;
            opts.bit_depth_reduction = source.bit_depth() == 8;
            opts.grayscale_reduction = source.icc.is_none();
            opts.strip = oxipng::StripChunks::None;
            oxipng::optimize_from_memory(&raw, &opts).map_err(|_| EncodeError::EncodeFailed)?
        }
        OutputFormat::Webp => {
            if source.bit_depth() > 8 {
                image = to_8bit(&image);
                warnings.push(Warning::BitDepthReduced);
            }
            let (data, layout, w, h) = match image {
                DynamicImage::ImageLuma8(i) => {
                    let w = i.width();
                    let h = i.height();
                    let rgba = DynamicImage::ImageLuma8(i).to_rgb8();
                    (rgba.into_raw(), webp::PixelLayout::Rgb, w, h)
                }
                DynamicImage::ImageLumaA8(i) => {
                    let w = i.width();
                    let h = i.height();
                    let rgba = DynamicImage::ImageLumaA8(i).to_rgba8();
                    (rgba.into_raw(), webp::PixelLayout::Rgba, w, h)
                }
                DynamicImage::ImageRgb8(i) => {
                    let w = i.width();
                    let h = i.height();
                    (i.into_raw(), webp::PixelLayout::Rgb, w, h)
                }
                DynamicImage::ImageRgba8(i) => {
                    let w = i.width();
                    let h = i.height();
                    (i.into_raw(), webp::PixelLayout::Rgba, w, h)
                }
                other => {
                    let rgb = other.to_rgba8();
                    let w = rgb.width();
                    let h = rgb.height();
                    (rgb.into_raw(), webp::PixelLayout::Rgba, w, h)
                }
            };
            if w > 16_383 || h > 16_383 {
                return Err(EncodeError::DimensionsTooLarge);
            }
            let enc = WebpEncoder::new(&data, layout, w, h);
            let mut config = WebPConfig::new().map_err(|_| EncodeError::EncodeFailed)?;
            config.method = match options.effort {
                Effort::Fast => 1,
                Effort::Balanced => 4,
                Effort::Max => 6,
            };
            match options.mode {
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
            enc.encode_advanced(&config)
                .map_err(|_| EncodeError::EncodeFailed)?
                .to_vec()
        }
        OutputFormat::Jpeg | OutputFormat::Avif | OutputFormat::Jxl => {
            return Err(EncodeError::InvalidOptions("unsupported output format"));
        }
    };
    let bytes = embed_metadata(bytes, source, options, &mut warnings)?;
    Ok((bytes, warnings))
}

fn embed_metadata(
    bytes: Vec<u8>,
    source: &SourceImage,
    options: &EncodeOptions,
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u8>, EncodeError> {
    let icc = source.icc.as_deref().map(Bytes::copy_from_slice);
    let exif = if options.strip_exif {
        None
    } else {
        source.exif.as_deref().map(Bytes::copy_from_slice)
    };
    if exif.as_ref().is_some_and(|data| data.len() > 65_527) && options.format == OutputFormat::Jpeg
    {
        warnings.push(Warning::ExifDropped);
    }
    let mut out = Vec::new();
    match options.format {
        OutputFormat::Jpeg => {
            let mut image = img_parts::jpeg::Jpeg::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(if exif.as_ref().is_some_and(|d| d.len() <= 65_527) {
                exif
            } else {
                None
            });
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        OutputFormat::Png => {
            let mut image = img_parts::png::Png::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(exif);
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        OutputFormat::Webp => {
            let mut image = img_parts::webp::WebP::from_bytes(Bytes::from(bytes))
                .map_err(|_| EncodeError::EncodeFailed)?;
            image.set_icc_profile(icc);
            image.set_exif(exif);
            image
                .encoder()
                .write_to(&mut out)
                .map_err(|_| EncodeError::EncodeFailed)?;
        }
        _ => return Err(EncodeError::InvalidOptions("unsupported output format")),
    }
    Ok(out)
}

fn encode_jpeg(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, EncodeError> {
    let gray = matches!(
        image,
        DynamicImage::ImageLuma8(_) | DynamicImage::ImageLuma16(_)
    );
    let (data, w, h, cs) = if gray {
        let i = image.to_luma8();
        (
            i.into_raw(),
            image.width(),
            image.height(),
            ColorSpace::JCS_GRAYSCALE,
        )
    } else {
        let i = image.to_rgb8();
        (
            i.into_raw(),
            image.width(),
            image.height(),
            ColorSpace::JCS_RGB,
        )
    };
    if w > 65_500 || h > 65_500 {
        return Err(EncodeError::DimensionsTooLarge);
    }
    let mut c = Compress::new(cs);
    c.set_size(w as usize, h as usize);
    c.set_quality(f32::from(quality));
    c.set_progressive_mode();
    c.set_scan_optimization_mode(ScanMode::AllComponentsTogether);
    if !gray {
        c.set_color_space(ColorSpace::JCS_YCbCr);
        c.set_chroma_sampling_pixel_sizes((1, 1), (1, 1));
    }
    let mut c = c
        .start_compress(Vec::new())
        .map_err(|_| EncodeError::EncodeFailed)?;
    c.write_scanlines(&data)
        .map_err(|_| EncodeError::EncodeFailed)?;
    c.finish().map_err(|_| EncodeError::EncodeFailed)
}
fn to_8bit(image: &DynamicImage) -> DynamicImage {
    match image {
        DynamicImage::ImageLuma16(i) => {
            DynamicImage::ImageLuma8(image::GrayImage::from_fn(i.width(), i.height(), |x, y| {
                image::Luma([(i.get_pixel(x, y).0[0] / 257) as u8])
            }))
        }
        DynamicImage::ImageLumaA16(i) => DynamicImage::ImageLumaA8(image::ImageBuffer::from_fn(
            i.width(),
            i.height(),
            |x, y| {
                let p = i.get_pixel(x, y).0;
                image::LumaA([(p[0] / 257) as u8, (p[1] / 257) as u8])
            },
        )),
        DynamicImage::ImageRgb16(i) => {
            DynamicImage::ImageRgb8(image::RgbImage::from_fn(i.width(), i.height(), |x, y| {
                let p = i.get_pixel(x, y).0;
                image::Rgb([(p[0] / 257) as u8, (p[1] / 257) as u8, (p[2] / 257) as u8])
            }))
        }
        DynamicImage::ImageRgba16(i) => {
            DynamicImage::ImageRgba8(image::RgbaImage::from_fn(i.width(), i.height(), |x, y| {
                let p = i.get_pixel(x, y).0;
                image::Rgba([
                    (p[0] / 257) as u8,
                    (p[1] / 257) as u8,
                    (p[2] / 257) as u8,
                    (p[3] / 257) as u8,
                ])
            }))
        }
        other => other.clone(),
    }
}
fn image_has_transparency(image: &DynamicImage) -> bool {
    match image {
        DynamicImage::ImageRgba8(i) => i.pixels().any(|p| p.0[3] < 255),
        DynamicImage::ImageRgba16(i) => i.pixels().any(|p| p.0[3] < 65535),
        DynamicImage::ImageLumaA8(i) => i.pixels().any(|p| p.0[1] < 255),
        DynamicImage::ImageLumaA16(i) => i.pixels().any(|p| p.0[1] < 65535),
        _ => false,
    }
}
fn composite(image: DynamicImage, bg: [u8; 3]) -> DynamicImage {
    if let DynamicImage::ImageRgba16(img) = image {
        let bg = bg.map(|v| u16::from(v) * 257);
        return DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(
            img.width(),
            img.height(),
            |x, y| {
                let p = img.get_pixel(x, y).0;
                let a = u32::from(p[3]);
                image::Rgb(std::array::from_fn(|c| {
                    ((u32::from(p[c]) * a + u32::from(bg[c]) * (65535 - a) + 32767) / 65535) as u16
                }))
            },
        ));
    }
    if let DynamicImage::ImageLumaA16(ref img) = image {
        if bg[0] == bg[1] && bg[1] == bg[2] {
            let value = u16::from(bg[0]) * 257;
            return DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(
                img.width(),
                img.height(),
                |x, y| {
                    let p = img.get_pixel(x, y).0;
                    let a = u32::from(p[1]);
                    image::Luma([
                        ((u32::from(p[0]) * a + u32::from(value) * (65535 - a) + 32767) / 65535)
                            as u16,
                    ])
                },
            ));
        }
        let bg = bg.map(|v| u16::from(v) * 257);
        return DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(
            img.width(),
            img.height(),
            |x, y| {
                let p = img.get_pixel(x, y).0;
                let a = u32::from(p[1]);
                image::Rgb(std::array::from_fn(|c| {
                    ((u32::from(p[0]) * a + u32::from(bg[c]) * (65535 - a) + 32767) / 65535) as u16
                }))
            },
        ));
    }
    if let DynamicImage::ImageLumaA8(ref img) = image
        && bg[0] == bg[1]
        && bg[1] == bg[2]
    {
        return DynamicImage::ImageLuma8(image::GrayImage::from_fn(
            img.width(),
            img.height(),
            |x, y| {
                let p = img.get_pixel(x, y).0;
                let a = u16::from(p[1]);
                image::Luma([
                    ((u16::from(p[0]) * a + u16::from(bg[0]) * (255 - a) + 127) / 255) as u8,
                ])
            },
        ));
    }
    let img = image.to_rgba8();
    DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(
        img.width(),
        img.height(),
        |x, y| {
            let p = img.get_pixel(x, y).0;
            let a = u16::from(p[3]);
            image::Rgb(std::array::from_fn(|c| {
                ((u16::from(p[c]) * a + u16::from(bg[c]) * (255 - a) + 127) / 255) as u8
            }))
        },
    ))
}
