#[cfg(feature = "avif")]
mod avif;
mod jpeg;
#[cfg(feature = "jxl")]
mod jxl;
mod metadata;
mod pixel;
mod png;
mod webp;

use std::borrow::Cow;

use image::DynamicImage;

#[cfg(feature = "jxl")]
pub(crate) use jxl::recompress_jpeg;
pub(crate) use metadata::JPEG_EXIF_MAX_SIZE;

use crate::types::{
    EncodeError, EncodeOptions, InputFormat, Mode, OutputFormat, SourceImage, Warning,
};

pub(crate) fn encode(
    source: &SourceImage,
    options: &EncodeOptions,
) -> Result<(Vec<u8>, Vec<Warning>), EncodeError> {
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

    if options
        .format
        .max_dimension()
        .is_some_and(|max| source.width().max(source.height()) > max)
    {
        return Err(EncodeError::DimensionsTooLarge);
    }

    let source_gray = matches!(
        source.image,
        DynamicImage::ImageLuma8(_)
            | DynamicImage::ImageLumaA8(_)
            | DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
    );
    let has_alpha = source.image.color().has_alpha();
    let has_transparency =
        options.format == OutputFormat::Jpeg && has_alpha && pixel::has_transparency(&source.image);
    if has_transparency && options.background.is_none() {
        return Err(EncodeError::BackgroundRequired);
    }

    let output_gray = match options.format {
        OutputFormat::Webp | OutputFormat::Avif => false,
        OutputFormat::Jpeg => {
            source_gray
                && !(has_transparency
                    && options
                        .background
                        .is_some_and(|bg| !pixel::is_achromatic(bg)))
        }
        OutputFormat::Png => source_gray,
        // Both layouts are possible, so follow the profile.
        OutputFormat::Jxl => {
            source_gray
                && source
                    .icc
                    .as_deref()
                    .is_none_or(|icc| icc.get(16..20) == Some(b"GRAY"))
        }
    };
    check_icc_match(source.icc.as_deref(), output_gray)?;

    let mut warnings: Vec<Warning> = source
        .warnings
        .iter()
        .copied()
        .filter(|warning| !options.strip_exif || *warning != Warning::ExifDropped)
        .collect();
    if source.format == InputFormat::Jpeg
        && options.format != OutputFormat::Jpeg
        && matches!(options.mode, Mode::Lossless)
    {
        warnings.push(Warning::SizeMayIncrease);
    }
    if source.source_was_lossy && matches!(options.mode, Mode::Lossy { .. }) {
        warnings.push(Warning::GenerationLoss);
    }

    #[cfg(any(feature = "avif", feature = "jxl"))]
    let exif = source.exif.as_deref().filter(|_| !options.strip_exif);
    let raw_bytes = match options.format {
        OutputFormat::Jpeg => {
            let quality = match options.mode {
                Mode::Lossy { quality } => quality.get(),
                Mode::Lossless => return Err(EncodeError::InvalidOptions("JPEG は非可逆のみです")),
            };
            let working: Cow<'_, DynamicImage> = if has_alpha {
                if has_transparency {
                    Cow::Owned(pixel::composite(
                        &source.image,
                        options.background.unwrap_or([0, 0, 0]),
                    ))
                } else {
                    Cow::Owned(pixel::strip_alpha(&source.image))
                }
            } else {
                Cow::Borrowed(&source.image)
            };
            let working: Cow<'_, DynamicImage> = if source.bit_depth() > 8 {
                warnings.push(Warning::BitDepthReduced);
                Cow::Owned(pixel::to_8bit(&working))
            } else {
                working
            };
            jpeg::encode(&working, quality)?
        }
        OutputFormat::Png => png::encode(
            &source.image,
            options.effort,
            source.sample_bits(),
            source.icc.is_some(),
        )?,
        OutputFormat::Webp => {
            let working: Cow<'_, DynamicImage> = if source.bit_depth() > 8 {
                warnings.push(Warning::BitDepthReduced);
                Cow::Owned(pixel::to_8bit(&source.image))
            } else {
                Cow::Borrowed(&source.image)
            };
            webp::encode(&working, options.mode, options.effort)?
        }
        #[cfg(feature = "avif")]
        OutputFormat::Avif => {
            let bytes = avif::encode(source, options.mode, options.effort, exif, &mut warnings)?;
            return Ok((bytes, warnings));
        }
        #[cfg(feature = "jxl")]
        OutputFormat::Jxl => {
            let bytes = jxl::encode(source, output_gray, options.mode, options.effort, exif)?;
            return Ok((bytes, warnings));
        }
        #[cfg(not(all(feature = "avif", feature = "jxl")))]
        _ => {
            return Err(EncodeError::InvalidOptions(
                "このビルドはこの形式に対応していません",
            ));
        }
    };

    let output = metadata::embed(raw_bytes, source, options, &mut warnings)?;
    Ok((output, warnings))
}

fn check_icc_match(icc: Option<&[u8]>, output_gray: bool) -> Result<(), EncodeError> {
    if let Some(icc) = icc.filter(|p| p.len() >= 20) {
        let profile_space = &icc[16..20];
        if (output_gray && profile_space != b"GRAY") || (!output_gray && profile_space == b"GRAY") {
            return Err(EncodeError::LosslessNotPossible(
                "ICC と出力チャンネル数が一致しません",
            ));
        }
    }
    Ok(())
}
