//! Safe wrapper around the parts of libavif this crate needs. All `unsafe` of this crate is here.

#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks, unsafe_op_in_unsafe_fn)]

use std::ptr::{self, NonNull};

use libavif_sys as ffi;

/// The most pixels libavif accepts in one image.
pub(crate) const MAX_PIXELS: u64 = ffi::AVIF_DEFAULT_IMAGE_SIZE_LIMIT as u64;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Failed,
    TooLarge,
    Unsupported(&'static str),
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Samples {
    U8(Vec<u8>),
    /// 10 or 12 significant bits, in the low end.
    U16(Vec<u16>),
}

/// Interleaved RGB or RGBA pixels to encode.
pub(crate) struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    /// 8 for [`Samples::U8`], 10 or 12 for [`Samples::U16`].
    pub depth: u8,
    pub has_alpha: bool,
    pub samples: &'a Samples,
    /// Without a profile the pixels are marked as sRGB.
    pub icc: Option<&'a [u8]>,
    pub exif: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Lossless,
    Lossy { quality: u8 },
}

/// Transformations the file asks for, to be applied in this order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Transform {
    /// x, y, width and height.
    pub crop: Option<[u32; 4]>,
    /// In units of 90 degrees.
    pub counter_clockwise_turns: u8,
    pub mirror: Option<Mirror>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mirror {
    TopBottom,
    LeftRight,
}

/// Gray (+ alpha) pixels for monochrome files, RGB (+ alpha) for others.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub width: u32,
    pub height: u32,
    pub depth: u8,
    pub channels: u8,
    pub samples: Samples,
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
    pub primaries: u16,
    pub transfer: u16,
    pub transform: Transform,
    /// Whether the pixels are stored in a form that can be lossless: RGB planes in full range.
    pub is_identity_444: bool,
}

fn check(result: ffi::avifResult) -> Result<(), Error> {
    if result == ffi::AVIF_RESULT_OK {
        Ok(())
    } else {
        Err(Error::Failed)
    }
}

fn threads() -> i32 {
    // Two conversions run side by side by default, so each one takes half of the cores.
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 64) as i32)
}

struct Image(NonNull<ffi::avifImage>);

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: created by avifImageCreate and destroyed only here.
        unsafe { ffi::avifImageDestroy(self.0.as_ptr()) }
    }
}

struct Encoder(NonNull<ffi::avifEncoder>);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created by avifEncoderCreate and destroyed only here.
        unsafe { ffi::avifEncoderDestroy(self.0.as_ptr()) }
    }
}

struct Decoder(NonNull<ffi::avifDecoder>);

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created by avifDecoderCreate and destroyed only here.
        unsafe { ffi::avifDecoderDestroy(self.0.as_ptr()) }
    }
}

struct OutputData(ffi::avifRWData);

impl Drop for OutputData {
    fn drop(&mut self) {
        // SAFETY: either still empty or filled by libavif, and freed only here.
        unsafe { ffi::avifRWDataFree(&raw mut self.0) }
    }
}

/// Copy a buffer owned by libavif.
///
/// # Safety
/// `data` must be empty, or point to `size` readable bytes.
unsafe fn copy_data(data: &ffi::avifRWData) -> Option<Vec<u8>> {
    if data.data.is_null() || data.size == 0 {
        return None;
    }
    // SAFETY: guaranteed by the caller.
    Some(unsafe { std::slice::from_raw_parts(data.data, data.size) }.to_vec())
}

/// Bytes per row, if the buffer holds exactly the described pixels.
fn row_bytes(width: u32, height: u32, channels: u8, samples: &Samples) -> Option<u32> {
    let (len, sample_size) = match samples {
        Samples::U8(data) => (data.len(), 1),
        Samples::U16(data) => (data.len(), 2),
    };
    let row = u64::from(width) * u64::from(channels);
    if row.checked_mul(u64::from(height)) != Some(len as u64) || len == 0 {
        return None;
    }
    u32::try_from(row * sample_size).ok()
}

/// `speed` is 0 (small) to 10 (fast).
pub(crate) fn encode(picture: &Picture<'_>, mode: Mode, speed: u8) -> Result<Vec<u8>, Error> {
    encode_with(picture, mode, speed, |_| {})
}

/// `adjust` lets tests add container properties that the app never writes.
fn encode_with(
    picture: &Picture<'_>,
    mode: Mode,
    speed: u8,
    adjust: impl FnOnce(&mut ffi::avifImage),
) -> Result<Vec<u8>, Error> {
    let depth_matches = match picture.samples {
        Samples::U8(_) => picture.depth == 8,
        Samples::U16(_) => matches!(picture.depth, 10 | 12),
    };
    let channels = if picture.has_alpha { 4 } else { 3 };
    let row = row_bytes(picture.width, picture.height, channels, picture.samples)
        .filter(|_| depth_matches)
        .ok_or(Error::Failed)?;
    let pixels = match picture.samples {
        Samples::U8(data) => data.as_ptr(),
        Samples::U16(data) => data.as_ptr().cast(),
    };

    // SAFETY: plain allocation. The result is checked for null.
    let image = NonNull::new(unsafe {
        ffi::avifImageCreate(
            picture.width,
            picture.height,
            u32::from(picture.depth),
            ffi::AVIF_PIXEL_FORMAT_YUV444,
        )
    })
    .map(Image)
    .ok_or(Error::Failed)?;
    let mut rgb = ffi::avifRGBImage::default();
    // SAFETY: `image` is live and not aliased. Pointers and lengths of the metadata come from
    // slices, which libavif copies. `rgb.pixels` points to `height` rows of `row` bytes (checked
    // by `row_bytes`), which avifImageRGBToYUV only reads, and `rgb` is not used afterwards.
    unsafe {
        let raw = image.0.as_ptr();
        (*raw).yuvRange = ffi::AVIF_RANGE_FULL;
        (*raw).matrixCoefficients = match mode {
            // Any other matrix rounds, even at quality 100.
            Mode::Lossless => ffi::AVIF_MATRIX_COEFFICIENTS_IDENTITY as _,
            Mode::Lossy { .. } => ffi::AVIF_MATRIX_COEFFICIENTS_BT601 as _,
        };
        if let Some(icc) = picture.icc {
            check(ffi::avifImageSetProfileICC(raw, icc.as_ptr(), icc.len()))?;
            (*raw).colorPrimaries = ffi::AVIF_COLOR_PRIMARIES_UNSPECIFIED as _;
            (*raw).transferCharacteristics = ffi::AVIF_TRANSFER_CHARACTERISTICS_UNSPECIFIED as _;
        } else {
            (*raw).colorPrimaries = ffi::AVIF_COLOR_PRIMARIES_SRGB as _;
            (*raw).transferCharacteristics = ffi::AVIF_TRANSFER_CHARACTERISTICS_SRGB as _;
        }
        if let Some(exif) = picture.exif {
            check(ffi::avifImageSetMetadataExif(
                raw,
                exif.as_ptr(),
                exif.len(),
            ))?;
        }

        ffi::avifRGBImageSetDefaults(&raw mut rgb, raw);
        rgb.format = if picture.has_alpha {
            ffi::AVIF_RGB_FORMAT_RGBA
        } else {
            ffi::AVIF_RGB_FORMAT_RGB
        };
        rgb.pixels = pixels.cast_mut();
        rgb.rowBytes = row;
        check(ffi::avifImageRGBToYUV(raw, &raw const rgb))?;
        adjust(&mut *raw);
    }

    // SAFETY: plain allocation. The result is checked for null.
    let encoder = NonNull::new(unsafe { ffi::avifEncoderCreate() })
        .map(Encoder)
        .ok_or(Error::Failed)?;
    let mut output = OutputData(ffi::avifRWData {
        data: ptr::null_mut(),
        size: 0,
    });
    // SAFETY: encoder and image are live, and `output` is a valid empty buffer. On success it
    // holds `size` initialized bytes, which are copied before it is freed.
    unsafe {
        let raw = encoder.0.as_ptr();
        (*raw).codecChoice = ffi::AVIF_CODEC_CHOICE_AOM;
        (*raw).maxThreads = threads();
        (*raw).speed = i32::from(speed);
        (*raw).autoTiling = 1;
        (*raw).quality = match mode {
            Mode::Lossless => 100,
            Mode::Lossy { quality } => i32::from(quality),
        };
        // Alpha stays lossless in both modes.
        (*raw).qualityAlpha = 100;
        check(ffi::avifEncoderWrite(
            raw,
            image.0.as_ptr(),
            &raw mut output.0,
        ))?;
        copy_data(&output.0).ok_or(Error::Failed)
    }
}

/// Decode a still image. Dimensions and memory are checked before any pixel is decoded.
pub(crate) fn decode(bytes: &[u8], max_pixels: u64, max_alloc: u64) -> Result<Decoded, Error> {
    // SAFETY: plain allocation. The result is checked for null.
    let decoder = NonNull::new(unsafe { ffi::avifDecoderCreate() })
        .map(Decoder)
        .ok_or(Error::Failed)?;
    let raw = decoder.0.as_ptr();
    // SAFETY: the decoder is live, and `bytes` outlives it, as libavif reads from the slice
    // without copying it.
    unsafe {
        (*raw).codecChoice = ffi::AVIF_CODEC_CHOICE_AOM;
        (*raw).maxThreads = threads();
        (*raw).ignoreXMP = 1;
        // No limit for a single side. The number of pixels is limited below.
        (*raw).imageDimensionLimit = 0;
        check(ffi::avifDecoderSetIOMemory(
            raw,
            bytes.as_ptr(),
            bytes.len(),
        ))?;
        check(ffi::avifDecoderParse(raw))?;
    }
    // SAFETY: after a successful parse `image` points to an image owned by the live decoder. The
    // reference ends before the next call that changes it.
    let (width, height, depth, is_gray, has_alpha) = unsafe {
        if (*raw).imageSequenceTrackPresent != 0 || (*raw).imageCount != 1 {
            return Err(Error::Unsupported("アニメーションAVIFは扱えません"));
        }
        let image = (*raw).image.as_ref().ok_or(Error::Failed)?;
        (
            image.width,
            image.height,
            image.depth,
            image.yuvFormat == ffi::AVIF_PIXEL_FORMAT_YUV400,
            (*raw).alphaPresent != 0,
        )
    };
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || !matches!(depth, 8 | 10 | 12) {
        return Err(Error::Failed);
    }
    let sample_size = if depth > 8 { 2 } else { 1 };
    let channels = if is_gray { 1 } else { 3 } + u8::from(has_alpha);
    // The planes held by libavif plus our interleaved copy.
    let needed = pixels * (3 + u64::from(has_alpha) + u64::from(channels)) * sample_size;
    if pixels > max_pixels || needed > max_alloc {
        return Err(Error::TooLarge);
    }

    // SAFETY: the decoder is live and parsed.
    check(unsafe {
        // The size in the AV1 data can differ from the one in the container checked above.
        (*raw).imageSizeLimit = max_pixels.min(MAX_PIXELS) as u32;
        ffi::avifDecoderNextImage(raw)
    })?;
    // SAFETY: `image` is owned by the live decoder, which is not called again.
    let image = unsafe { (*raw).image.as_ref() }.ok_or(Error::Failed)?;
    // The buffer below is sized from the values checked above.
    if (image.width, image.height, image.depth) != (width, height, depth)
        || is_gray != (image.yuvFormat == ffi::AVIF_PIXEL_FORMAT_YUV400)
        || has_alpha == image.alphaPlane.is_null()
    {
        return Err(Error::Failed);
    }
    if image.alphaPremultiplied != 0 {
        return Err(Error::Unsupported("premultiplied alpha は扱えません"));
    }

    let len = usize::try_from(pixels * u64::from(channels)).map_err(|_| Error::TooLarge)?;
    let mut samples = if depth > 8 {
        Samples::U16(vec![0; len])
    } else {
        Samples::U8(vec![0; len])
    };
    let mut rgb = ffi::avifRGBImage::default();
    // SAFETY: `image` is a valid decoded image. Only fields of `rgb` are written.
    unsafe { ffi::avifRGBImageSetDefaults(&raw mut rgb, image) };
    rgb.format = match (is_gray, has_alpha) {
        (true, false) => ffi::AVIF_RGB_FORMAT_GRAY,
        (true, true) => ffi::AVIF_RGB_FORMAT_GRAYA,
        (false, false) => ffi::AVIF_RGB_FORMAT_RGB,
        (false, true) => ffi::AVIF_RGB_FORMAT_RGBA,
    };
    rgb.chromaUpsampling = ffi::AVIF_CHROMA_UPSAMPLING_BEST_QUALITY;
    rgb.maxThreads = threads();
    rgb.rowBytes = row_bytes(width, height, channels, &samples).ok_or(Error::Failed)?;
    rgb.pixels = match &mut samples {
        Samples::U8(data) => data.as_mut_ptr(),
        Samples::U16(data) => data.as_mut_ptr().cast(),
    };
    // SAFETY: `rgb.pixels` points to `height` rows of `rowBytes` writable bytes in the format
    // and depth described by `rgb`, aligned for its sample type. `samples` is not touched
    // during the call.
    check(unsafe { ffi::avifImageYUVToRGB(image, &raw mut rgb) })?;

    // SAFETY: both buffers are owned by the image and are empty or hold `size` bytes.
    let (icc, exif) = unsafe { (copy_data(&image.icc), copy_data(&image.exif)) };
    Ok(Decoded {
        width,
        height,
        depth: depth as u8,
        channels,
        samples,
        icc,
        exif,
        primaries: image.colorPrimaries as u16,
        transfer: image.transferCharacteristics as u16,
        transform: transform(image)?,
        is_identity_444: image.yuvFormat == ffi::AVIF_PIXEL_FORMAT_YUV444
            && image.yuvRange == ffi::AVIF_RANGE_FULL
            && u32::from(image.matrixCoefficients) == ffi::AVIF_MATRIX_COEFFICIENTS_IDENTITY,
    })
}

fn transform(image: &ffi::avifImage) -> Result<Transform, Error> {
    let has = |flag| image.transformFlags & flag as ffi::avifTransformFlags != 0;
    if has(ffi::AVIF_TRANSFORM_PASP) && image.pasp.hSpacing != image.pasp.vSpacing {
        return Err(Error::Unsupported("画素が正方形でないAVIFは扱えません"));
    }
    let crop = if has(ffi::AVIF_TRANSFORM_CLAP) {
        let mut rect = ffi::avifCropRect::default();
        let mut diagnostics = ffi::avifDiagnostics::default();
        // SAFETY: all pointers are valid for the call, which only does arithmetic.
        let valid = unsafe {
            ffi::avifCropRectFromCleanApertureBox(
                &raw mut rect,
                &raw const image.clap,
                image.width,
                image.height,
                &raw mut diagnostics,
            )
        };
        if valid == 0 {
            return Err(Error::Failed);
        }
        Some([rect.x, rect.y, rect.width, rect.height])
    } else {
        None
    };
    Ok(Transform {
        crop,
        counter_clockwise_turns: if has(ffi::AVIF_TRANSFORM_IROT) {
            image.irot.angle & 3
        } else {
            0
        },
        mirror: has(ffi::AVIF_TRANSFORM_IMIR).then_some(if image.imir.axis == 0 {
            Mirror::TopBottom
        } else {
            Mirror::LeftRight
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: u32 = 16;
    const HEIGHT: u32 = 12;

    fn encoded(adjust: impl FnOnce(&mut ffi::avifImage)) -> Vec<u8> {
        let samples = Samples::U8((0..WIDTH * HEIGHT * 4).map(|v| (v * 7) as u8).collect());
        let picture = Picture {
            width: WIDTH,
            height: HEIGHT,
            depth: 8,
            has_alpha: true,
            samples: &samples,
            icc: None,
            exif: None,
        };
        encode_with(&picture, Mode::Lossless, 10, adjust).expect("encode")
    }

    fn read(bytes: &[u8]) -> Result<Decoded, Error> {
        decode(bytes, MAX_PIXELS, u64::MAX)
    }

    #[test]
    fn container_transformations_are_reported() {
        let plain = read(&encoded(|_| {})).expect("decode");
        assert_eq!(plain.transform, Transform::default());
        assert!(plain.is_identity_444);

        let bytes = encoded(|image| {
            image.transformFlags = (ffi::AVIF_TRANSFORM_CLAP
                | ffi::AVIF_TRANSFORM_IROT
                | ffi::AVIF_TRANSFORM_IMIR) as _;
            image.irot.angle = 3;
            image.imir.axis = 1;
            // 10x6 pixels, 2 right of and 1 above the center: x = 3 + 2, y = 3 - 1.
            image.clap = ffi::avifCleanApertureBox {
                widthN: 10,
                widthD: 1,
                heightN: 6,
                heightD: 1,
                horizOffN: 2,
                horizOffD: 1,
                vertOffN: (-1i32) as u32,
                vertOffD: 1,
            };
        });
        assert_eq!(
            read(&bytes).expect("decode").transform,
            Transform {
                crop: Some([5, 2, 10, 6]),
                counter_clockwise_turns: 3,
                mirror: Some(Mirror::LeftRight),
            }
        );
    }

    #[test]
    fn properties_that_would_change_the_look_are_refused() {
        let premultiplied = encoded(|image| image.alphaPremultiplied = 1);
        assert!(matches!(read(&premultiplied), Err(Error::Unsupported(_))));
        let stretched = encoded(|image| {
            image.transformFlags = ffi::AVIF_TRANSFORM_PASP as _;
            image.pasp.hSpacing = 2;
            image.pasp.vSpacing = 1;
        });
        assert!(matches!(read(&stretched), Err(Error::Unsupported(_))));
    }

    #[test]
    fn limits_apply_before_decoding() {
        let bytes = encoded(|_| {});
        let pixels = u64::from(WIDTH * HEIGHT);
        assert!(decode(&bytes, pixels, pixels * 8).is_ok());
        assert!(decode(&bytes, pixels - 1, u64::MAX).is_err());
        assert_eq!(
            decode(&bytes, pixels, pixels * 8 - 1).err(),
            Some(Error::TooLarge)
        );
    }

    #[test]
    fn mismatched_buffers_are_rejected() {
        for (width, depth, len) in [(2, 8, 11), (2, 8, 13), (0, 8, 0), (2, 10, 12)] {
            let picture = Picture {
                width,
                height: 2,
                depth,
                has_alpha: false,
                samples: &Samples::U8(vec![0; len]),
                icc: None,
                exif: None,
            };
            assert_eq!(encode(&picture, Mode::Lossless, 10), Err(Error::Failed));
        }
    }
}
