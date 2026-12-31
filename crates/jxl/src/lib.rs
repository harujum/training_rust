//! Safe wrapper around the parts of libjxl this project needs. All `unsafe` stays in here.

#[allow(non_snake_case)]
mod ffi;

use std::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};

use thiserror::Error;

#[derive(Debug, Error, Eq, PartialEq)]
pub enum Error {
    #[error("the pixel buffer does not match the image description")]
    InvalidInput,
    #[error("libjxl does not accept the color profile")]
    InvalidProfile,
    #[error("libjxl could not encode the image")]
    Encode,
    #[error("libjxl could not decode the image")]
    Decode,
    #[error("the file does not contain a reconstructible JPEG")]
    NotReconstructible,
}

#[derive(Clone, Copy, Debug)]
pub enum Samples<'a> {
    U8(&'a [u8]),
    U16(&'a [u16]),
}

impl Samples<'_> {
    fn len(&self) -> usize {
        match self {
            Self::U8(data) => data.len(),
            Self::U16(data) => data.len(),
        }
    }
}

/// Interleaved pixels: gray, gray + alpha, RGB or RGBA.
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub samples: Samples<'a>,
    /// Without a profile the pixels are sRGB.
    pub icc: Option<&'a [u8]>,
    /// TIFF structure without any prefix.
    pub exif: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Lossless,
    /// 1 to 100, mapped to a distance by libjxl. Alpha stays lossless.
    Lossy {
        quality: u8,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub enum SampleBuffer {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

#[derive(Debug)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub samples: SampleBuffer,
    /// The profile stored in the file, or the one libjxl derives from its color description.
    pub icc: Vec<u8>,
    /// Whether the file describes its colors as plain sRGB instead of carrying a profile.
    pub is_srgb: bool,
    pub exif: Option<Vec<u8>>,
}

struct Runner(NonNull<c_void>);

impl Runner {
    fn new() -> Option<Self> {
        // Two conversions run side by side by default, so each one takes half of the cores.
        let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        // SAFETY: a null memory manager selects malloc. The result is checked for null.
        NonNull::new(unsafe { ffi::JxlThreadParallelRunnerCreate(ptr::null(), threads) }).map(Self)
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // SAFETY: created by JxlThreadParallelRunnerCreate and destroyed only here. The codec
        // structs below declare their runner after the handle using it, so it is dropped last.
        unsafe { ffi::JxlThreadParallelRunnerDestroy(self.0.as_ptr()) }
    }
}

fn default_cms() -> Option<ffi::JxlCmsInterface> {
    // SAFETY: returns null or a pointer to a static table, which is copied here.
    unsafe { ffi::JxlGetDefaultCms().as_ref().copied() }
}

fn encoded(status: u32) -> Result<(), Error> {
    if status == ffi::JXL_ENC_SUCCESS {
        Ok(())
    } else {
        Err(Error::Encode)
    }
}

fn decoded(status: u32) -> Result<(), Error> {
    if status == ffi::JXL_DEC_SUCCESS {
        Ok(())
    } else {
        Err(Error::Decode)
    }
}

struct EncoderHandle(NonNull<ffi::JxlEncoder>);

impl Drop for EncoderHandle {
    fn drop(&mut self) {
        // SAFETY: created by JxlEncoderCreate and destroyed only here.
        unsafe { ffi::JxlEncoderDestroy(self.0.as_ptr()) }
    }
}

struct Encoder {
    handle: EncoderHandle,
    /// Owned by the encoder and valid as long as it is.
    settings: NonNull<ffi::JxlEncoderFrameSettings>,
    _runner: Runner,
}

impl Encoder {
    fn new(effort: u8) -> Result<Self, Error> {
        let runner = Runner::new().ok_or(Error::Encode)?;
        let cms = default_cms().ok_or(Error::Encode)?;
        // SAFETY: a null memory manager selects malloc. The result is checked for null.
        let handle = NonNull::new(unsafe { ffi::JxlEncoderCreate(ptr::null()) })
            .map(EncoderHandle)
            .ok_or(Error::Encode)?;
        let enc = handle.0.as_ptr();
        // SAFETY: `enc` is a live encoder. `runner` is the matching state for
        // JxlThreadParallelRunner and outlives the encoder (see `Drop for Runner`).
        // The returned settings are checked for null.
        let settings = unsafe {
            encoded(ffi::JxlEncoderSetParallelRunner(
                enc,
                ffi::JxlThreadParallelRunner,
                runner.0.as_ptr(),
            ))?;
            ffi::JxlEncoderSetCms(enc, cms);
            NonNull::new(ffi::JxlEncoderFrameSettingsCreate(enc, ptr::null()))
                .ok_or(Error::Encode)?
        };
        let encoder = Self {
            handle,
            settings,
            _runner: runner,
        };
        encoder.set_option(ffi::JXL_ENC_FRAME_SETTING_EFFORT, i64::from(effort))?;
        Ok(encoder)
    }

    fn ptr(&self) -> *mut ffi::JxlEncoder {
        self.handle.0.as_ptr()
    }

    fn set_option(&self, option: u32, value: i64) -> Result<(), Error> {
        // SAFETY: `settings` belongs to the live encoder. Unknown values are reported as errors.
        encoded(unsafe {
            ffi::JxlEncoderFrameSettingsSetOption(self.settings.as_ptr(), option, value)
        })
    }

    fn finish(self) -> Result<Vec<u8>, Error> {
        // SAFETY: `enc` is live, and nothing is added after closing the input.
        unsafe { ffi::JxlEncoderCloseInput(self.ptr()) };
        let mut output = vec![0u8; 64 * 1024];
        let mut written = 0;
        loop {
            let free = &mut output[written..];
            let mut next = free.as_mut_ptr();
            let mut available = free.len();
            // SAFETY: `next` and `available` describe the initialized, exclusively borrowed tail
            // of `output`. libjxl writes at most `available` bytes and updates both.
            let status = unsafe {
                ffi::JxlEncoderProcessOutput(self.ptr(), &raw mut next, &raw mut available)
            };
            written = output.len() - available;
            match status {
                ffi::JXL_ENC_SUCCESS => {
                    output.truncate(written);
                    return Ok(output);
                }
                ffi::JXL_ENC_NEED_MORE_OUTPUT => output.resize(output.len() * 2, 0),
                _ => return Err(Error::Encode),
            }
        }
    }
}

fn pixel_format(channels: u8, sixteen_bit: bool) -> ffi::JxlPixelFormat {
    ffi::JxlPixelFormat {
        num_channels: u32::from(channels),
        data_type: if sixteen_bit {
            ffi::JXL_TYPE_UINT16
        } else {
            ffi::JXL_TYPE_UINT8
        },
        endianness: ffi::JXL_NATIVE_ENDIAN,
        align: 0,
    }
}

/// Encode pixels. `effort` is 1 (fast) to 10 (small).
pub fn encode(image: &Image<'_>, mode: Mode, effort: u8) -> Result<Vec<u8>, Error> {
    let expected = u64::from(image.width)
        .checked_mul(u64::from(image.height))
        .and_then(|pixels| pixels.checked_mul(u64::from(image.channels)));
    if !(1..=4).contains(&image.channels)
        || image.samples.len() == 0
        || expected != Some(image.samples.len() as u64)
    {
        return Err(Error::InvalidInput);
    }
    let (sixteen_bit, data, bytes) = match image.samples {
        Samples::U8(data) => (false, data.as_ptr().cast::<c_void>(), size_of_val(data)),
        Samples::U16(data) => (true, data.as_ptr().cast::<c_void>(), size_of_val(data)),
    };
    let bits = if sixteen_bit { 16 } else { 8 };
    let has_alpha = image.channels.is_multiple_of(2);
    let is_gray = image.channels <= 2;
    let lossless = mode == Mode::Lossless;

    let encoder = Encoder::new(effort)?;
    let enc = encoder.ptr();
    let settings = encoder.settings.as_ptr();

    let mut info = MaybeUninit::uninit();
    // SAFETY: JxlEncoderInitBasicInfo initializes every field, padding included.
    let mut info: ffi::JxlBasicInfo = unsafe {
        ffi::JxlEncoderInitBasicInfo(info.as_mut_ptr());
        info.assume_init()
    };
    info.xsize = image.width;
    info.ysize = image.height;
    info.bits_per_sample = bits;
    // Without this, pixels go through the lossy XYB color space even in lossless mode. Lossy
    // mode turns it off below.
    info.uses_original_profile = ffi::JXL_TRUE;
    info.num_color_channels = if is_gray { 1 } else { 3 };
    // Alpha must be declared, or it is dropped.
    info.num_extra_channels = u32::from(has_alpha);
    info.alpha_bits = if has_alpha { bits } else { 0 };
    // SAFETY: `enc` is live and `info` is initialized.
    encoded(unsafe { ffi::JxlEncoderSetBasicInfo(enc, &raw const info) })?;
    if has_alpha {
        let mut alpha = MaybeUninit::uninit();
        // SAFETY: the init function sets every field before the value is used.
        unsafe {
            ffi::JxlEncoderInitExtraChannelInfo(ffi::JXL_CHANNEL_ALPHA, alpha.as_mut_ptr());
            let mut alpha: ffi::JxlExtraChannelInfo = alpha.assume_init();
            alpha.bits_per_sample = bits;
            encoded(ffi::JxlEncoderSetExtraChannelInfo(enc, 0, &raw const alpha))?;
        }
    }

    match image.icc {
        Some(icc) => {
            // SAFETY: pointer and length come from one slice. libjxl copies the profile.
            encoded(unsafe { ffi::JxlEncoderSetICCProfile(enc, icc.as_ptr(), icc.len()) })
                .map_err(|_| Error::InvalidProfile)?;
        }
        None => {
            let mut color = MaybeUninit::zeroed();
            // SAFETY: all fields are integers or floats, so zeroed memory is a valid value, and
            // JxlColorEncodingSetToSRGB fills in the ones that matter.
            unsafe {
                ffi::JxlColorEncodingSetToSRGB(color.as_mut_ptr(), ffi::JxlBool::from(is_gray));
                encoded(ffi::JxlEncoderSetColorEncoding(enc, color.as_ptr()))?;
            }
        }
    }

    if !lossless {
        // Only now, after the profile is set: otherwise libjxl may replace the profile by a
        // description of its own that is merely similar.
        info.uses_original_profile = ffi::JXL_FALSE;
        // SAFETY: `enc` is live and `info` is initialized.
        encoded(unsafe { ffi::JxlEncoderSetBasicInfo(enc, &raw const info) })?;
    }

    match mode {
        Mode::Lossless => {
            // SAFETY: `settings` belongs to the live encoder.
            encoded(unsafe { ffi::JxlEncoderSetFrameLossless(settings, ffi::JXL_TRUE) })?;
            // Keep the colors of fully transparent pixels.
            encoder.set_option(ffi::JXL_ENC_FRAME_SETTING_KEEP_INVISIBLE, 1)?;
        }
        Mode::Lossy { quality } => {
            // At low quality, libjxl would halve the resolution, also that of alpha.
            encoder.set_option(ffi::JXL_ENC_FRAME_SETTING_RESAMPLING, 1)?;
            // SAFETY: a pure function, and `settings` belongs to the live encoder.
            unsafe {
                let distance = ffi::JxlEncoderDistanceFromQuality(f32::from(quality));
                // 0 would mean lossless, which contradicts the XYB color space chosen above.
                encoded(ffi::JxlEncoderSetFrameDistance(
                    settings,
                    distance.clamp(0.01, 25.0),
                ))?;
                if has_alpha {
                    encoded(ffi::JxlEncoderSetExtraChannelDistance(settings, 0, 0.0))?;
                }
            }
        }
    }

    if let Some(exif) = image.exif {
        // The box starts with the offset of the TIFF header.
        let mut contents = vec![0; 4];
        contents.extend_from_slice(exif);
        // SAFETY: pointer and length come from one buffer. libjxl copies the contents.
        unsafe {
            encoded(ffi::JxlEncoderUseBoxes(enc))?;
            encoded(ffi::JxlEncoderAddBox(
                enc,
                b"Exif",
                contents.as_ptr(),
                contents.len(),
                ffi::JXL_FALSE,
            ))?;
        }
    }

    let format = pixel_format(image.channels, sixteen_bit);
    // SAFETY: `data` points to `bytes` initialized bytes, whose count was checked against the
    // dimensions and channels in `format`. The borrow of `image` outlives the encoder.
    encoded(unsafe { ffi::JxlEncoderAddImageFrame(settings, &raw const format, data, bytes) })?;
    encoder.finish()
}

/// Repack a JPEG file without decoding it to pixels. [`reconstruct_jpeg`] gives it back.
pub fn recompress_jpeg(jpeg: &[u8], effort: u8) -> Result<Vec<u8>, Error> {
    let encoder = Encoder::new(effort)?;
    // SAFETY: the encoder and its settings are live. Pointer and length come from one slice,
    // which libjxl copies.
    unsafe {
        encoded(ffi::JxlEncoderStoreJPEGMetadata(
            encoder.ptr(),
            ffi::JXL_TRUE,
        ))?;
        encoded(ffi::JxlEncoderAddJPEGFrame(
            encoder.settings.as_ptr(),
            jpeg.as_ptr(),
            jpeg.len(),
        ))?;
    }
    encoder.finish()
}

struct DecoderHandle(NonNull<ffi::JxlDecoder>);

impl Drop for DecoderHandle {
    fn drop(&mut self) {
        // SAFETY: created by JxlDecoderCreate and destroyed only here.
        unsafe { ffi::JxlDecoderDestroy(self.0.as_ptr()) }
    }
}

/// `'a` keeps the input alive, because libjxl reads from it until the decoder is destroyed.
struct Decoder<'a> {
    handle: DecoderHandle,
    _runner: Runner,
    _input: &'a [u8],
}

impl<'a> Decoder<'a> {
    fn new(input: &'a [u8], events: u32) -> Result<Self, Error> {
        let runner = Runner::new().ok_or(Error::Decode)?;
        let cms = default_cms().ok_or(Error::Decode)?;
        let events = i32::try_from(events).map_err(|_| Error::Decode)?;
        // SAFETY: a null memory manager selects malloc. The result is checked for null.
        let handle = NonNull::new(unsafe { ffi::JxlDecoderCreate(ptr::null()) })
            .map(DecoderHandle)
            .ok_or(Error::Decode)?;
        let dec = handle.0.as_ptr();
        // SAFETY: `dec` is a live decoder. The runner state matches the runner function and is
        // dropped after the decoder. `input` is borrowed for the lifetime of the result.
        unsafe {
            decoded(ffi::JxlDecoderSetParallelRunner(
                dec,
                ffi::JxlThreadParallelRunner,
                runner.0.as_ptr(),
            ))?;
            decoded(ffi::JxlDecoderSubscribeEvents(dec, events))?;
            decoded(ffi::JxlDecoderSetCms(dec, cms))?;
            decoded(ffi::JxlDecoderSetInput(dec, input.as_ptr(), input.len()))?;
            ffi::JxlDecoderCloseInput(dec);
        }
        Ok(Self {
            handle,
            _runner: runner,
            _input: input,
        })
    }

    fn ptr(&self) -> *mut ffi::JxlDecoder {
        self.handle.0.as_ptr()
    }

    fn basic_info(&self) -> Result<ffi::JxlBasicInfo, Error> {
        let mut info = MaybeUninit::zeroed();
        // SAFETY: zeroed memory is a valid JxlBasicInfo (integers and floats only), and the
        // decoder is live.
        unsafe {
            decoded(ffi::JxlDecoderGetBasicInfo(self.ptr(), info.as_mut_ptr()))?;
            Ok(info.assume_init())
        }
    }

    fn icc_profile(&self) -> Result<Vec<u8>, Error> {
        let target = ffi::JXL_COLOR_PROFILE_TARGET_ORIGINAL;
        let mut size = 0;
        // SAFETY: the decoder is live, and the second call writes exactly `size` bytes into a
        // buffer of that length.
        unsafe {
            decoded(ffi::JxlDecoderGetICCProfileSize(
                self.ptr(),
                target,
                &raw mut size,
            ))?;
            let mut icc = vec![0; size];
            decoded(ffi::JxlDecoderGetColorAsICCProfile(
                self.ptr(),
                target,
                icc.as_mut_ptr(),
                icc.len(),
            ))?;
            Ok(icc)
        }
    }

    /// Whether the file describes its colors as sRGB, without a profile.
    fn is_srgb(&self) -> bool {
        let mut color = MaybeUninit::zeroed();
        // SAFETY: the decoder is live. Zeroed memory is a valid JxlColorEncoding (integers and
        // floats only), and it is written only on success.
        let color: ffi::JxlColorEncoding = unsafe {
            let status = ffi::JxlDecoderGetColorAsEncodedProfile(
                self.ptr(),
                ffi::JXL_COLOR_PROFILE_TARGET_ORIGINAL,
                color.as_mut_ptr(),
            );
            if status != ffi::JXL_DEC_SUCCESS {
                return false;
            }
            color.assume_init()
        };
        let is_gray = color.color_space == ffi::JXL_COLOR_SPACE_GRAY;
        (is_gray || color.color_space == ffi::JXL_COLOR_SPACE_RGB)
            && (is_gray || color.primaries == ffi::JXL_PRIMARIES_SRGB)
            && color.white_point == ffi::JXL_WHITE_POINT_D65
            && color.transfer_function == ffi::JXL_TRANSFER_FUNCTION_SRGB
    }
}

/// Which of the decoder's two growing byte outputs a [`ByteSink`] is attached to.
#[derive(Clone, Copy)]
enum Channel {
    Box,
    Jpeg,
}

/// A growing buffer lent to the decoder. While lent, `bytes` must not be touched.
struct ByteSink {
    bytes: Vec<u8>,
    filled: usize,
    channel: Channel,
}

impl ByteSink {
    fn new(channel: Channel, capacity: usize) -> Self {
        Self {
            bytes: vec![0; capacity.max(1024)],
            filled: 0,
            channel,
        }
    }

    fn lend(&mut self, decoder: &Decoder<'_>) -> Result<(), Error> {
        let free = &mut self.bytes[self.filled..];
        // SAFETY: the decoder is live. The pointer covers `free`, which is neither moved nor
        // accessed until `take_back`: every path calls it, or destroys the decoder, first.
        decoded(unsafe {
            match self.channel {
                Channel::Box => {
                    ffi::JxlDecoderSetBoxBuffer(decoder.ptr(), free.as_mut_ptr(), free.len())
                }
                Channel::Jpeg => {
                    ffi::JxlDecoderSetJPEGBuffer(decoder.ptr(), free.as_mut_ptr(), free.len())
                }
            }
        })
    }

    fn take_back(&mut self, decoder: &Decoder<'_>) {
        // SAFETY: the decoder is live. Releasing ends its access to the buffer.
        let unused = unsafe {
            match self.channel {
                Channel::Box => ffi::JxlDecoderReleaseBoxBuffer(decoder.ptr()),
                Channel::Jpeg => ffi::JxlDecoderReleaseJPEGBuffer(decoder.ptr()),
            }
        };
        self.filled = self.bytes.len().saturating_sub(unused);
    }

    fn grow(&mut self, decoder: &Decoder<'_>) -> Result<(), Error> {
        self.take_back(decoder);
        self.bytes.resize(self.bytes.len() * 2, 0);
        self.lend(decoder)
    }

    fn finish(mut self, decoder: &Decoder<'_>) -> Vec<u8> {
        self.take_back(decoder);
        self.bytes.truncate(self.filled);
        self.bytes
    }
}

/// Decode a file made by [`encode`]. There is no size limit, so do not feed it untrusted files.
pub fn decode(bytes: &[u8]) -> Result<Decoded, Error> {
    // Declared before the decoder so that the memory it writes to outlives it on every path.
    let mut samples = SampleBuffer::U8(Vec::new());
    let mut exif_sink: Option<ByteSink> = None;
    let mut exif = None;
    let mut color = None;
    let mut complete = false;
    let decoder = Decoder::new(
        bytes,
        ffi::JXL_DEC_BASIC_INFO
            | ffi::JXL_DEC_COLOR_ENCODING
            | ffi::JXL_DEC_FULL_IMAGE
            | ffi::JXL_DEC_BOX,
    )?;
    let mut finish_exif = |sink: &mut Option<ByteSink>| {
        if let Some(sink) = sink.take() {
            exif = Some(sink.finish(&decoder));
        }
    };
    loop {
        // SAFETY: the decoder is live, and every buffer lent to it is still valid.
        match unsafe { ffi::JxlDecoderProcessInput(decoder.ptr()) } {
            ffi::JXL_DEC_SUCCESS => break,
            ffi::JXL_DEC_BASIC_INFO => {
                decoder.basic_info()?;
            }
            ffi::JXL_DEC_COLOR_ENCODING => {
                let icc = decoder.icc_profile()?;
                if decoder.basic_info()?.uses_original_profile == ffi::JXL_FALSE {
                    // Stored in XYB. Ask for the colors of the source instead.
                    // SAFETY: the decoder is live. Pointer and length come from one buffer, and
                    // libjxl copies the profile. A null encoding selects the profile.
                    decoded(unsafe {
                        ffi::JxlDecoderSetOutputColorProfile(
                            decoder.ptr(),
                            ptr::null(),
                            icc.as_ptr(),
                            icc.len(),
                        )
                    })?;
                }
                color = Some((icc, decoder.is_srgb()));
            }
            ffi::JXL_DEC_NEED_IMAGE_OUT_BUFFER => {
                let format = output_format(&decoder.basic_info()?)?;
                let mut size = 0;
                // SAFETY: the decoder is live and both pointers are valid for the call.
                decoded(unsafe {
                    ffi::JxlDecoderImageOutBufferSize(
                        decoder.ptr(),
                        &raw const format,
                        &raw mut size,
                    )
                })?;
                let data = if format.data_type == ffi::JXL_TYPE_UINT16 {
                    samples = SampleBuffer::U16(vec![0; size.div_ceil(2)]);
                    match &mut samples {
                        SampleBuffer::U16(data) => data.as_mut_ptr().cast::<c_void>(),
                        SampleBuffer::U8(_) => return Err(Error::Decode),
                    }
                } else {
                    samples = SampleBuffer::U8(vec![0; size]);
                    match &mut samples {
                        SampleBuffer::U8(data) => data.as_mut_ptr().cast::<c_void>(),
                        SampleBuffer::U16(_) => return Err(Error::Decode),
                    }
                };
                // SAFETY: `data` points to at least `size` writable bytes aligned for the sample
                // type. `samples` is not touched again until the image is complete, and it
                // outlives the decoder.
                decoded(unsafe {
                    ffi::JxlDecoderSetImageOutBuffer(decoder.ptr(), &raw const format, data, size)
                })?;
            }
            ffi::JXL_DEC_FULL_IMAGE => complete = true,
            ffi::JXL_DEC_BOX => {
                finish_exif(&mut exif_sink);
                let mut kind = [0; 4];
                // SAFETY: the decoder is live and `kind` has room for the four bytes.
                decoded(unsafe {
                    ffi::JxlDecoderGetBoxType(decoder.ptr(), &raw mut kind, ffi::JXL_FALSE)
                })?;
                if &kind == b"Exif" {
                    exif_sink
                        .insert(ByteSink::new(Channel::Box, 64 * 1024))
                        .lend(&decoder)?;
                }
            }
            ffi::JXL_DEC_BOX_NEED_MORE_OUTPUT => {
                exif_sink.as_mut().ok_or(Error::Decode)?.grow(&decoder)?;
            }
            _ => return Err(Error::Decode),
        }
    }
    finish_exif(&mut exif_sink);
    let info = decoder.basic_info()?;
    let channels = output_format(&info)?.num_channels as u8;
    drop(decoder);
    let (icc, is_srgb) = color.filter(|_| complete).ok_or(Error::Decode)?;
    Ok(Decoded {
        width: info.xsize,
        height: info.ysize,
        channels,
        samples,
        icc,
        is_srgb,
        exif: exif.and_then(|contents| contents.get(4..).map(<[u8]>::to_vec)),
    })
}

fn output_format(info: &ffi::JxlBasicInfo) -> Result<ffi::JxlPixelFormat, Error> {
    let channels = info.num_color_channels + u32::from(info.alpha_bits > 0);
    let channels = u8::try_from(channels)
        .ok()
        .filter(|channels| (1..=4).contains(channels))
        .ok_or(Error::Decode)?;
    Ok(pixel_format(channels, info.bits_per_sample > 8))
}

/// Give back the exact JPEG file stored by [`recompress_jpeg`].
pub fn reconstruct_jpeg(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    // Declared before the decoder so that the memory it writes to outlives it on every path.
    let mut sink: Option<ByteSink> = None;
    let decoder = Decoder::new(
        bytes,
        ffi::JXL_DEC_JPEG_RECONSTRUCTION | ffi::JXL_DEC_FULL_IMAGE,
    )?;
    loop {
        // SAFETY: the decoder is live, and the buffer lent to it is still valid.
        match unsafe { ffi::JxlDecoderProcessInput(decoder.ptr()) } {
            ffi::JXL_DEC_JPEG_RECONSTRUCTION if sink.is_none() => {
                sink.insert(ByteSink::new(Channel::Jpeg, bytes.len() * 2))
                    .lend(&decoder)?;
            }
            ffi::JXL_DEC_JPEG_NEED_MORE_OUTPUT => {
                sink.as_mut().ok_or(Error::Decode)?.grow(&decoder)?;
            }
            ffi::JXL_DEC_FULL_IMAGE => {
                return sink
                    .take()
                    .map(|sink| sink.finish(&decoder))
                    .ok_or(Error::NotReconstructible);
            }
            // The decoder wants to output pixels, so there is no JPEG inside.
            ffi::JXL_DEC_NEED_IMAGE_OUT_BUFFER | ffi::JXL_DEC_SUCCESS => {
                return Err(Error::NotReconstructible);
            }
            _ => return Err(Error::Decode),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(count: usize) -> impl Iterator<Item = u16> {
        let mut state = 1u32;
        (0..count).map(move |_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as u16
        })
    }

    #[test]
    fn lossless_round_trip_for_every_layout() {
        for (width, height) in [(1, 1), (3, 5), (257, 31)] {
            for channels in 1..=4u8 {
                let count = (width * height) as usize * usize::from(channels);
                let wide: Vec<u16> = noise(count).collect();
                let narrow: Vec<u8> = wide.iter().map(|&v| v as u8).collect();
                for samples in [Samples::U8(&narrow), Samples::U16(&wide)] {
                    let image = Image {
                        width,
                        height,
                        channels,
                        samples,
                        icc: None,
                        exif: Some(b"II*\0test"),
                    };
                    let bytes = encode(&image, Mode::Lossless, 3).expect("encode");
                    let decoded = decode(&bytes).expect("decode");
                    assert_eq!(
                        (decoded.width, decoded.height, decoded.channels),
                        (width, height, channels)
                    );
                    match samples {
                        Samples::U8(data) => {
                            assert_eq!(decoded.samples, SampleBuffer::U8(data.to_vec()));
                        }
                        Samples::U16(data) => {
                            assert_eq!(decoded.samples, SampleBuffer::U16(data.to_vec()));
                        }
                    }
                    assert_eq!(decoded.exif.as_deref(), Some(&b"II*\0test"[..]));
                    assert!(decoded.is_srgb);
                }
            }
        }
    }

    #[test]
    fn a_large_exif_box_grows_the_buffer() {
        let exif: Vec<u8> = noise(300_000).map(|v| v as u8).collect();
        let image = Image {
            width: 2,
            height: 2,
            channels: 1,
            samples: Samples::U8(&[1, 2, 3, 4]),
            icc: None,
            exif: Some(&exif),
        };
        let bytes = encode(&image, Mode::Lossless, 1).expect("encode");
        assert_eq!(decode(&bytes).expect("decode").exif, Some(exif));
    }

    #[test]
    fn mismatched_buffers_are_rejected() {
        let image = |width, height, channels, samples| Image {
            width,
            height,
            channels,
            samples,
            icc: None,
            exif: None,
        };
        for bad in [
            image(2, 2, 3, Samples::U8(&[0; 11])),
            image(2, 2, 3, Samples::U8(&[0; 13])),
            image(0, 2, 3, Samples::U8(&[])),
            image(2, 2, 5, Samples::U8(&[0; 20])),
            image(2, 2, 0, Samples::U8(&[])),
            image(u32::MAX, u32::MAX, 4, Samples::U16(&[0; 4])),
        ] {
            assert_eq!(
                encode(&bad, Mode::Lossless, 3).err(),
                Some(Error::InvalidInput)
            );
        }
    }

    #[test]
    fn broken_files_are_errors() {
        let image = Image {
            width: 64,
            height: 64,
            channels: 3,
            samples: Samples::U8(&noise(64 * 64 * 3).map(|v| v as u8).collect::<Vec<_>>()),
            icc: None,
            exif: None,
        };
        let bytes = encode(&image, Mode::Lossy { quality: 90 }, 3).expect("encode");
        assert!(decode(&bytes).is_ok());
        for length in [0, 1, 12, bytes.len() / 2, bytes.len() - 1] {
            assert!(decode(&bytes[..length]).is_err(), "{length}");
        }
        assert!(decode(b"not a JPEG XL file").is_err());
        assert_eq!(
            reconstruct_jpeg(&bytes).err(),
            Some(Error::NotReconstructible)
        );
        assert!(recompress_jpeg(b"\xff\xd8\xff", 3).is_err());
    }
}
