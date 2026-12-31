mod jpeg;
mod metadata;
mod pixel;
mod png;
mod webp;

use std::borrow::Cow;

use image::DynamicImage;

pub(crate) use metadata::JPEG_EXIF_MAX_SIZE;

use crate::types::{
    EncodeError, EncodeOptions, InputFormat, Mode, OutputFormat, SourceImage, Warning,
};

const WEBP_MAX_DIM: u32 = 16_383;
const JPEG_MAX_DIM: u32 = 65_500;

pub(crate) fn encode(
    source: &SourceImage,
    options: &EncodeOptions,
) -> Result<(Vec<u8>, Vec<Warning>), EncodeError> {
    match (options.format, options.mode) {
        (OutputFormat::Avif | OutputFormat::Jxl, _) => {
            return Err(EncodeError::InvalidOptions("AVIF/JXL は M3 対象です"));
        }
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

    match options.format {
        OutputFormat::Webp if source.width() > WEBP_MAX_DIM || source.height() > WEBP_MAX_DIM => {
            return Err(EncodeError::DimensionsTooLarge);
        }
        OutputFormat::Jpeg if source.width() > JPEG_MAX_DIM || source.height() > JPEG_MAX_DIM => {
            return Err(EncodeError::DimensionsTooLarge);
        }
        _ => {}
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
        OutputFormat::Webp => false,
        OutputFormat::Jpeg => {
            source_gray
                && !(has_transparency
                    && options
                        .background
                        .is_some_and(|bg| !pixel::is_achromatic(bg)))
        }
        OutputFormat::Png => source_gray,
        OutputFormat::Avif | OutputFormat::Jxl => false,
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
            source.bit_depth(),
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
        OutputFormat::Avif | OutputFormat::Jxl => {
            return Err(EncodeError::InvalidOptions("AVIF/JXL は M3 対象です"));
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
