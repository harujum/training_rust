use std::io::Cursor;

use codec::{Effort, EncodeOptions, Mode, OutputFormat, Quality};
use image::{DynamicImage, ImageBuffer, ImageFormat};
use img_parts::{Bytes, ImageEXIF, ImageICC};

pub fn png(image: &DynamicImage, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode test PNG");
    let mut png = img_parts::png::Png::from_bytes(Bytes::from(bytes)).expect("parse test PNG");
    png.set_icc_profile(icc.map(Bytes::copy_from_slice));
    png.set_exif(exif.map(Bytes::copy_from_slice));
    png.encoder().bytes().to_vec()
}

pub fn options(format: OutputFormat, mode: Mode) -> EncodeOptions {
    EncodeOptions {
        format,
        mode,
        effort: Effort::Fast,
        background: None,
        strip_exif: false,
    }
}

pub fn lossy(quality: u8) -> Mode {
    Mode::Lossy {
        quality: Quality::new(quality).expect("quality"),
    }
}

/// Colorful pixels in every layout. With alpha, some are fully transparent but not black.
pub fn images(width: u32, height: u32) -> Vec<DynamicImage> {
    let value = |x: u32, y: u32, c: u32| (x * 8191 + y * 4093 + c * 20_011) as u16;
    let alpha = |x: u32, y: u32| [0, 65_535, 30_000][((x + y) % 3) as usize];
    let gray16 = ImageBuffer::from_fn(width, height, |x, y| image::Luma([value(x, y, 0)]));
    let gray_alpha16 = ImageBuffer::from_fn(width, height, |x, y| {
        image::LumaA([value(x, y, 0), alpha(x, y)])
    });
    let rgb16 = ImageBuffer::from_fn(width, height, |x, y| {
        image::Rgb([0, 1, 2].map(|c| value(x, y, c)))
    });
    let rgba16 = ImageBuffer::from_fn(width, height, |x, y| {
        image::Rgba([value(x, y, 0), value(x, y, 1), value(x, y, 2), alpha(x, y)])
    });
    let deep = [
        DynamicImage::ImageLuma16(gray16),
        DynamicImage::ImageLumaA16(gray_alpha16),
        DynamicImage::ImageRgb16(rgb16),
        DynamicImage::ImageRgba16(rgba16),
    ];
    let mut all = vec![
        DynamicImage::ImageLuma8(deep[0].to_luma8()),
        DynamicImage::ImageLumaA8(deep[1].to_luma_alpha8()),
        DynamicImage::ImageRgb8(deep[2].to_rgb8()),
        DynamicImage::ImageRgba8(deep[3].to_rgba8()),
    ];
    all.extend(deep);
    all
}

/// EXIF with only an orientation tag.
pub fn exif(orientation: u8) -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tiff.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
    tiff
}

/// A small but valid profile: Display P3 primaries with gamma 2.2, or gray with gamma 2.2.
pub fn icc(gray: bool) -> Vec<u8> {
    let xyz = |v: [f64; 3]| {
        let mut tag = b"XYZ \0\0\0\0".to_vec();
        for v in v {
            tag.extend_from_slice(&((v * 65_536.0).round() as i32).to_be_bytes());
        }
        tag
    };
    let curve = b"curv\0\0\0\0\0\0\0\x01\x02\x33\0\0".to_vec();
    let mut description = b"desc\0\0\0\0\0\0\0\x05test\0".to_vec();
    description.resize(12 + 5 + 78 + 1, 0);
    let mut tags = vec![
        (b"desc", description),
        (b"cprt", b"text\0\0\0\0none\0\0\0\0".to_vec()),
        (b"wtpt", xyz([0.9642, 1.0, 0.8249])),
    ];
    if gray {
        tags.push((b"kTRC", curve));
    } else {
        tags.push((b"rXYZ", xyz([0.5151, 0.2412, -0.0011])));
        tags.push((b"gXYZ", xyz([0.2919, 0.6922, 0.0419])));
        tags.push((b"bXYZ", xyz([0.1572, 0.0666, 0.7841])));
        tags.push((b"rTRC", curve.clone()));
        tags.push((b"gTRC", curve.clone()));
        tags.push((b"bTRC", curve));
    }

    let mut header = vec![0; 128];
    header[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
    header[12..16].copy_from_slice(b"mntr");
    header[16..20].copy_from_slice(if gray { b"GRAY" } else { b"RGB " });
    header[20..24].copy_from_slice(b"XYZ ");
    header[24..36].copy_from_slice(&[7, 0xea, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    header[36..40].copy_from_slice(b"acsp");
    header[68..80].copy_from_slice(&xyz([0.9642, 1.0, 0.8249])[8..]);
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let data_start = 128 + 4 + tags.len() * 12;
    for (name, tag) in &tags {
        table.extend_from_slice(*name);
        table.extend_from_slice(&((data_start + data.len()) as u32).to_be_bytes());
        table.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        data.extend_from_slice(tag);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut profile = [header, table, data].concat();
    let size = profile.len() as u32;
    profile[..4].copy_from_slice(&size.to_be_bytes());
    profile
}

pub fn psnr(a: &DynamicImage, b: &DynamicImage) -> f64 {
    let (a, b) = (a.to_rgb16(), b.to_rgb16());
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: f64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
        .sum();
    20.0 * 65_535f64.log10() - 10.0 * (sum / a.as_raw().len() as f64).log10()
}

/// A smooth picture, as lossy formats expect.
pub fn photo(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
        let wave =
            |a: f32, b: f32| (127.5 + 120.0 * ((x as f32 / a).sin() * (y as f32 / b).cos())) as u8;
        image::Rgb([wave(9.0, 14.0), wave(17.0, 11.0), wave(23.0, 8.0)])
    }))
}
