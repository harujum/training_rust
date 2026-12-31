//! Declarations written from libjxl's public headers (`jxl/*.h`, BSD-3-Clause, v0.13).
//!
//! Only what this crate calls is declared. Enums that libjxl returns are plain integers here,
//! so an unknown value can never become an invalid Rust enum.

use std::ffi::{c_int, c_void};

#[repr(C)]
pub struct JxlEncoder {
    _private: [u8; 0],
}

#[repr(C)]
pub struct JxlEncoderFrameSettings {
    _private: [u8; 0],
}

#[repr(C)]
pub struct JxlDecoder {
    _private: [u8; 0],
}

pub type JxlBool = c_int;
pub const JXL_FALSE: JxlBool = 0;
pub const JXL_TRUE: JxlBool = 1;

pub const JXL_TYPE_UINT8: u32 = 2;
pub const JXL_TYPE_UINT16: u32 = 3;
pub const JXL_NATIVE_ENDIAN: u32 = 0;

pub const JXL_CHANNEL_ALPHA: u32 = 0;

pub const JXL_ENC_SUCCESS: u32 = 0;
pub const JXL_ENC_NEED_MORE_OUTPUT: u32 = 2;

pub const JXL_ENC_FRAME_SETTING_EFFORT: u32 = 0;
pub const JXL_ENC_FRAME_SETTING_RESAMPLING: u32 = 2;
pub const JXL_ENC_FRAME_SETTING_KEEP_INVISIBLE: u32 = 12;

pub const JXL_DEC_SUCCESS: u32 = 0;
pub const JXL_DEC_NEED_IMAGE_OUT_BUFFER: u32 = 5;
pub const JXL_DEC_JPEG_NEED_MORE_OUTPUT: u32 = 6;
pub const JXL_DEC_BOX_NEED_MORE_OUTPUT: u32 = 7;
pub const JXL_DEC_BASIC_INFO: u32 = 0x40;
pub const JXL_DEC_COLOR_ENCODING: u32 = 0x100;
pub const JXL_DEC_FULL_IMAGE: u32 = 0x1000;
pub const JXL_DEC_JPEG_RECONSTRUCTION: u32 = 0x2000;
pub const JXL_DEC_BOX: u32 = 0x4000;

pub const JXL_COLOR_PROFILE_TARGET_ORIGINAL: u32 = 0;

pub const JXL_COLOR_SPACE_RGB: u32 = 0;
pub const JXL_COLOR_SPACE_GRAY: u32 = 1;
pub const JXL_WHITE_POINT_D65: u32 = 1;
pub const JXL_PRIMARIES_SRGB: u32 = 1;
pub const JXL_TRANSFER_FUNCTION_SRGB: u32 = 13;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlPixelFormat {
    pub num_channels: u32,
    pub data_type: u32,
    pub endianness: u32,
    pub align: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlPreviewHeader {
    pub xsize: u32,
    pub ysize: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlAnimationHeader {
    pub tps_numerator: u32,
    pub tps_denominator: u32,
    pub num_loops: u32,
    pub have_timecodes: JxlBool,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlBasicInfo {
    pub have_container: JxlBool,
    pub xsize: u32,
    pub ysize: u32,
    pub bits_per_sample: u32,
    pub exponent_bits_per_sample: u32,
    pub intensity_target: f32,
    pub min_nits: f32,
    pub relative_to_max_display: JxlBool,
    pub linear_below: f32,
    pub uses_original_profile: JxlBool,
    pub have_preview: JxlBool,
    pub have_animation: JxlBool,
    pub orientation: u32,
    pub num_color_channels: u32,
    pub num_extra_channels: u32,
    pub alpha_bits: u32,
    pub alpha_exponent_bits: u32,
    pub alpha_premultiplied: JxlBool,
    pub preview: JxlPreviewHeader,
    pub animation: JxlAnimationHeader,
    pub intrinsic_xsize: u32,
    pub intrinsic_ysize: u32,
    pub padding: [u8; 100],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlExtraChannelInfo {
    pub channel_type: u32,
    pub bits_per_sample: u32,
    pub exponent_bits_per_sample: u32,
    pub dim_shift: u32,
    pub name_length: u32,
    pub alpha_premultiplied: JxlBool,
    pub spot_color: [f32; 4],
    pub cfa_channel: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlColorEncoding {
    pub color_space: u32,
    pub white_point: u32,
    pub white_point_xy: [f64; 2],
    pub primaries: u32,
    pub primaries_red_xy: [f64; 2],
    pub primaries_green_xy: [f64; 2],
    pub primaries_blue_xy: [f64; 2],
    pub transfer_function: u32,
    pub gamma: f64,
    pub rendering_intent: u32,
}

/// Passed through from `JxlGetDefaultCms` to the encoder and decoder without being inspected:
/// two data pointers and six callbacks, all pointer-sized.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct JxlCmsInterface {
    pub fields: [*mut c_void; 8],
}

/// `JxlParallelRunner`. Its callback parameters are only used between libjxl functions.
pub type JxlParallelRunner = unsafe extern "C" fn(
    runner_opaque: *mut c_void,
    jpegxl_opaque: *mut c_void,
    init: *const c_void,
    func: *const c_void,
    start_range: u32,
    end_range: u32,
) -> c_int;

// Sizes on every supported 64-bit target. A mismatch would mean memory corruption, so it must
// not even compile.
const _: () = {
    assert!(size_of::<JxlPixelFormat>() == 24);
    assert!(size_of::<JxlBasicInfo>() == 204);
    assert!(size_of::<JxlExtraChannelInfo>() == 44);
    assert!(size_of::<JxlColorEncoding>() == 104);
    assert!(size_of::<JxlCmsInterface>() == 64);
};

unsafe extern "C" {
    pub fn JxlEncoderCreate(memory_manager: *const c_void) -> *mut JxlEncoder;
    pub fn JxlEncoderDestroy(enc: *mut JxlEncoder);
    pub fn JxlEncoderSetCms(enc: *mut JxlEncoder, cms: JxlCmsInterface);
    pub fn JxlEncoderSetParallelRunner(
        enc: *mut JxlEncoder,
        runner: JxlParallelRunner,
        opaque: *mut c_void,
    ) -> u32;
    pub fn JxlEncoderFrameSettingsCreate(
        enc: *mut JxlEncoder,
        source: *const JxlEncoderFrameSettings,
    ) -> *mut JxlEncoderFrameSettings;
    pub fn JxlEncoderFrameSettingsSetOption(
        settings: *mut JxlEncoderFrameSettings,
        option: u32,
        value: i64,
    ) -> u32;
    pub fn JxlEncoderInitBasicInfo(info: *mut JxlBasicInfo);
    pub fn JxlEncoderSetBasicInfo(enc: *mut JxlEncoder, info: *const JxlBasicInfo) -> u32;
    pub fn JxlEncoderInitExtraChannelInfo(channel_type: u32, info: *mut JxlExtraChannelInfo);
    pub fn JxlEncoderSetExtraChannelInfo(
        enc: *mut JxlEncoder,
        index: usize,
        info: *const JxlExtraChannelInfo,
    ) -> u32;
    pub fn JxlEncoderSetExtraChannelDistance(
        settings: *mut JxlEncoderFrameSettings,
        index: usize,
        distance: f32,
    ) -> u32;
    pub fn JxlEncoderSetColorEncoding(enc: *mut JxlEncoder, color: *const JxlColorEncoding) -> u32;
    pub fn JxlColorEncodingSetToSRGB(color: *mut JxlColorEncoding, is_gray: JxlBool);
    pub fn JxlEncoderSetICCProfile(enc: *mut JxlEncoder, icc: *const u8, size: usize) -> u32;
    pub fn JxlEncoderSetFrameLossless(
        settings: *mut JxlEncoderFrameSettings,
        lossless: JxlBool,
    ) -> u32;
    pub fn JxlEncoderSetFrameDistance(settings: *mut JxlEncoderFrameSettings, distance: f32)
    -> u32;
    pub fn JxlEncoderDistanceFromQuality(quality: f32) -> f32;
    pub fn JxlEncoderStoreJPEGMetadata(enc: *mut JxlEncoder, store: JxlBool) -> u32;
    pub fn JxlEncoderAddJPEGFrame(
        settings: *const JxlEncoderFrameSettings,
        buffer: *const u8,
        size: usize,
    ) -> u32;
    pub fn JxlEncoderAddImageFrame(
        settings: *const JxlEncoderFrameSettings,
        format: *const JxlPixelFormat,
        buffer: *const c_void,
        size: usize,
    ) -> u32;
    pub fn JxlEncoderUseBoxes(enc: *mut JxlEncoder) -> u32;
    pub fn JxlEncoderAddBox(
        enc: *mut JxlEncoder,
        box_type: *const [u8; 4],
        contents: *const u8,
        size: usize,
        compress: JxlBool,
    ) -> u32;
    pub fn JxlEncoderCloseInput(enc: *mut JxlEncoder);
    pub fn JxlEncoderProcessOutput(
        enc: *mut JxlEncoder,
        next_out: *mut *mut u8,
        avail_out: *mut usize,
    ) -> u32;

    pub fn JxlDecoderCreate(memory_manager: *const c_void) -> *mut JxlDecoder;
    pub fn JxlDecoderDestroy(dec: *mut JxlDecoder);
    pub fn JxlDecoderSetParallelRunner(
        dec: *mut JxlDecoder,
        runner: JxlParallelRunner,
        opaque: *mut c_void,
    ) -> u32;
    pub fn JxlDecoderSubscribeEvents(dec: *mut JxlDecoder, events: c_int) -> u32;
    pub fn JxlDecoderSetCms(dec: *mut JxlDecoder, cms: JxlCmsInterface) -> u32;
    pub fn JxlDecoderSetInput(dec: *mut JxlDecoder, data: *const u8, size: usize) -> u32;
    pub fn JxlDecoderCloseInput(dec: *mut JxlDecoder);
    pub fn JxlDecoderProcessInput(dec: *mut JxlDecoder) -> u32;
    pub fn JxlDecoderGetBasicInfo(dec: *const JxlDecoder, info: *mut JxlBasicInfo) -> u32;
    pub fn JxlDecoderGetColorAsEncodedProfile(
        dec: *const JxlDecoder,
        target: u32,
        color: *mut JxlColorEncoding,
    ) -> u32;
    pub fn JxlDecoderGetICCProfileSize(
        dec: *const JxlDecoder,
        target: u32,
        size: *mut usize,
    ) -> u32;
    pub fn JxlDecoderGetColorAsICCProfile(
        dec: *const JxlDecoder,
        target: u32,
        icc: *mut u8,
        size: usize,
    ) -> u32;
    pub fn JxlDecoderSetOutputColorProfile(
        dec: *mut JxlDecoder,
        color: *const JxlColorEncoding,
        icc: *const u8,
        icc_size: usize,
    ) -> u32;
    pub fn JxlDecoderImageOutBufferSize(
        dec: *const JxlDecoder,
        format: *const JxlPixelFormat,
        size: *mut usize,
    ) -> u32;
    pub fn JxlDecoderSetImageOutBuffer(
        dec: *mut JxlDecoder,
        format: *const JxlPixelFormat,
        buffer: *mut c_void,
        size: usize,
    ) -> u32;
    pub fn JxlDecoderGetBoxType(
        dec: *mut JxlDecoder,
        box_type: *mut [u8; 4],
        decompressed: JxlBool,
    ) -> u32;
    pub fn JxlDecoderSetBoxBuffer(dec: *mut JxlDecoder, data: *mut u8, size: usize) -> u32;
    pub fn JxlDecoderReleaseBoxBuffer(dec: *mut JxlDecoder) -> usize;
    pub fn JxlDecoderSetJPEGBuffer(dec: *mut JxlDecoder, data: *mut u8, size: usize) -> u32;
    pub fn JxlDecoderReleaseJPEGBuffer(dec: *mut JxlDecoder) -> usize;

    pub fn JxlGetDefaultCms() -> *const JxlCmsInterface;

    pub fn JxlThreadParallelRunner(
        runner_opaque: *mut c_void,
        jpegxl_opaque: *mut c_void,
        init: *const c_void,
        func: *const c_void,
        start_range: u32,
        end_range: u32,
    ) -> c_int;
    pub fn JxlThreadParallelRunnerCreate(
        memory_manager: *const c_void,
        num_worker_threads: usize,
    ) -> *mut c_void;
    pub fn JxlThreadParallelRunnerDestroy(runner_opaque: *mut c_void);
}
