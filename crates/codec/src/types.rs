use image::DynamicImage;
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputFormat {
    Png,
    Jpeg,
    Webp,
    Tiff,
    Heic,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputFormat {
    Jpeg,
    Png,
    Webp,
    Avif,
    Jxl,
}
impl OutputFormat {
    pub const fn supports_lossless(self) -> bool {
        matches!(self, Self::Png | Self::Webp | Self::Avif | Self::Jxl)
    }
    pub const fn supports_lossy(self) -> bool {
        matches!(self, Self::Jpeg | Self::Webp | Self::Avif | Self::Jxl)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Lossless,
    Lossy { quality: Quality },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Quality(u8);
impl Quality {
    pub fn new(value: u8) -> Result<Self, ConvertError> {
        if (1..=100).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ConvertError::InvalidOptions("quality must be in 1..=100"))
        }
    }
    pub const fn get(self) -> u8 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effort {
    Fast,
    Balanced,
    Max,
}
#[derive(Clone, Debug)]
pub struct EncodeOptions {
    pub format: OutputFormat,
    pub mode: Mode,
    pub effort: Effort,
    pub background: Option<[u8; 3]>,
    pub strip_exif: bool,
}
impl Default for EncodeOptions {
    fn default() -> Self {
        Self {
            format: OutputFormat::Jpeg,
            mode: Mode::Lossy {
                quality: Quality(95),
            },
            effort: Effort::Balanced,
            background: None,
            strip_exif: false,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_pixels: u64,
    pub max_alloc: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pixels: 50_000_000,
            max_alloc: 512 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Warning {
    BitDepthReduced,
    GenerationLoss,
    SizeMayIncrease,
    ColorMetadataDropped,
    ExifDropped,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verification {
    PixelExact,
    Decodable,
}
#[derive(Debug)]
pub struct SourceImage {
    pub(crate) image: DynamicImage,
    pub(crate) format: InputFormat,
    pub(crate) icc: Option<Vec<u8>>,
    pub(crate) exif: Option<Vec<u8>>,
    pub(crate) source_was_lossy: bool,
    pub(crate) warnings: Vec<Warning>,
}
impl SourceImage {
    pub fn width(&self) -> u32 {
        self.image.width()
    }
    pub fn height(&self) -> u32 {
        self.image.height()
    }
    pub fn bit_depth(&self) -> u8 {
        if matches!(
            self.image,
            DynamicImage::ImageLuma16(_)
                | DynamicImage::ImageLumaA16(_)
                | DynamicImage::ImageRgb16(_)
                | DynamicImage::ImageRgba16(_)
        ) {
            16
        } else {
            8
        }
    }
    pub fn pixels(&self) -> &DynamicImage {
        &self.image
    }
    pub fn format(&self) -> InputFormat {
        self.format
    }
    pub fn icc_profile(&self) -> Option<&[u8]> {
        self.icc.as_deref()
    }
    pub fn exif(&self) -> Option<&[u8]> {
        self.exif.as_deref()
    }
}
#[derive(Debug)]
pub struct Output {
    pub bytes: Vec<u8>,
    pub format: OutputFormat,
    pub input_format: InputFormat,
    pub width: u32,
    pub height: u32,
    pub input_bit_depth: u8,
    pub verification: Verification,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("unsupported input: {0}")]
    UnsupportedInput(String),
    #[error("image exceeds configured limits")]
    DimensionsTooLarge,
    #[error("image decode failed")]
    DecodeFailed,
}
impl DecodeError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedInput(_) => "UNSUPPORTED_INPUT",
            Self::DimensionsTooLarge => "DIMENSIONS_TOO_LARGE",
            Self::DecodeFailed => "DECODE_FAILED",
        }
    }
}
#[derive(Debug, Error)]
pub enum EncodeError {
    #[error("invalid conversion options: {0}")]
    InvalidOptions(&'static str),
    #[error("lossless conversion is not possible: {0}")]
    LosslessNotPossible(&'static str),
    #[error("a background color is required for transparency")]
    BackgroundRequired,
    #[error("encoding failed")]
    EncodeFailed,
    #[error("output dimensions exceed the format limit")]
    DimensionsTooLarge,
}
impl EncodeError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidOptions(_) => "INVALID_OPTIONS",
            Self::LosslessNotPossible(_) => "LOSSLESS_NOT_POSSIBLE",
            Self::BackgroundRequired => "BACKGROUND_REQUIRED",
            Self::EncodeFailed => "ENCODE_FAILED",
            Self::DimensionsTooLarge => "DIMENSIONS_TOO_LARGE",
        }
    }
}
#[derive(Debug, Error)]
pub enum ConvertError {
    #[error(transparent)]
    Decode(#[from] DecodeError),
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error("JPEG to JPEG conversion is not allowed")]
    JpegToJpegNotAllowed,
    #[error("output verification failed")]
    Verification(#[from] crate::verify::VerificationError),
    #[error("invalid options: {0}")]
    InvalidOptions(&'static str),
}
impl ConvertError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode(e) => e.code(),
            Self::Encode(e) => e.code(),
            Self::JpegToJpegNotAllowed => "JPEG_TO_JPEG_NOT_ALLOWED",
            Self::Verification(_) => "VERIFICATION_FAILED",
            Self::InvalidOptions(_) => "INVALID_OPTIONS",
        }
    }
}
