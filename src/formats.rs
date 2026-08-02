//! Codec dispatch. Each format gets a decode fn (bytes -> RgbaImage) and an
//! encode fn (RgbaImage -> bytes). `decode_any` sniffs magic bytes so callers
//! don't need to know the source format up front.

use crate::{error::ConvertError, image_buf::RgbaImage};
use enough::Unstoppable;
use image::ImageEncoder;
use image_webp::WebPDecoder;
use rayon::prelude::*;
use std::io::Cursor;
use zune_jpeg::JpegDecoder;

#[derive(Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Avif,
    Heic,
    Heif,
}

impl ImageFormat {
    pub fn from_str(s: &str) -> Result<Self, ConvertError> {
        match s.to_ascii_lowercase().as_str() {
            "png" => Ok(Self::Png),
            "jpeg" | "jpg" => Ok(Self::Jpeg),
            "webp" => Ok(Self::WebP),
            "avif" => Ok(Self::Avif),
            "heic" => Ok(Self::Heic),
            "heif" => Ok(Self::Heif),

            other => Err(ConvertError(format!(
                "unsupported target format '{other}' \
                 (supported: png, jpeg, webp, avif, heic, heif)"
            ))),
        }
    }

    /// Sniff format from magic bytes at the start of the buffer.
    fn sniff(bytes: &[u8]) -> Result<Self, ConvertError> {
        if bytes.len() < 12 {
            return Err(ConvertError("input too short to identify".into()));
        }
        if &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
            return Ok(Self::Png);
        }
        if bytes[0..2] == [0xFF, 0xD8] {
            return Ok(Self::Jpeg);
        }
        if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Ok(Self::WebP);
        }
        // ISOBMFF / HEIF / AVIF
        if &bytes[4..8] == b"ftyp" {
            let major_brand = &bytes[8..12];

            // ftyp:
            //   size       4
            //   "ftyp"     4
            //   major      4
            //   minor      4
            //   compatible brands...
            //
            // Check both the major brand and compatible brands.

            let mut is_avif = false;
            let mut is_heif = false;

            for brand in std::iter::once(major_brand).chain(bytes[16..].chunks_exact(4)) {
                match brand {
                    b"avif" | b"avis" => is_avif = true,

                    b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"hevm" | b"hevs"
                    | b"mif1" | b"msf1" | b"heif" => {
                        is_heif = true;
                    }

                    _ => {}
                }
            }

            if is_avif {
                return Ok(Self::Avif);
            }

            if is_heif {
                return Ok(Self::Heic);
            }

            return Err(ConvertError(format!(
                "unrecognized ISOBMFF brand {:?}",
                String::from_utf8_lossy(major_brand)
            )));
        }
        Err(ConvertError(
            "could not identify image format from header bytes".into(),
        ))
    }
}

pub fn decode_any(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    match ImageFormat::sniff(bytes)? {
        ImageFormat::Png => decode_png(bytes),
        ImageFormat::Jpeg => decode_jpeg(bytes),
        ImageFormat::WebP => decode_webp(bytes),
        ImageFormat::Heic | ImageFormat::Heif => decode_heic(bytes),
        ImageFormat::Avif => decode_avif(bytes),
    }
}

pub fn encode(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
    encode_jpeg(img)
    // match target {
    // ImageFormat::Png => encode_png(img),
    // ImageFormat::Jpeg => encode_jpeg(img),
    // ImageFormat::WebP => encode_webp(img),
    // ImageFormat::Avif => encode_avif(img),
    // ImageFormat::Heic | ImageFormat::Heif => encode_heic(img),
    // }
}

fn decode_png(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    let dyn_img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| ConvertError(format!("PNG decode failed: {e}")))?;
    let img_rgb = dyn_img.to_rgba8();
    let (w, h) = (img_rgb.width(), img_rgb.height());
    RgbaImage::from_raw(w, h, img_rgb.into_raw()).map_err(|e| ConvertError(e.0))
}

// fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {

//     let dyn_img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
//         .map_err(|e| ConvertError(format!("JPEG decode failed: {e}")))?;
//     let img_rgb = dyn_img.to_rgba8();
//     let (w, h) = (img_rgb.width(), img_rgb.height());
//     RgbaImage::from_raw(w, h, img_rgb.into_raw()).map_err(|e| ConvertError(e.0))
// }

fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    let mut decoder = JpegDecoder::new(Cursor::new(bytes));

    let pixels = decoder
        .decode()
        .map_err(|e| ConvertError(format!("JPEG decode failed: {e}")))?;

    let (w, h) = decoder
        .dimensions()
        .ok_or_else(|| ConvertError("JPEG decode succeeded but dimensions unknown".into()))?;

    // zune-jpeg's default output colorspace is RGB (3 channels) unless you
    // request otherwise — check `pixels.len()` vs w*h*3 to confirm, then
    // expand to RGBA the same way your HEIC path already does.
    let rgba = rgb_to_rgba(&pixels);

    RgbaImage::from_raw(w as u32, h as u32, rgba).map_err(|e| ConvertError(e.0))
}

fn encode_jpeg(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
    let pixel_count = (img.width as usize)
        .checked_mul(img.height as usize)
        .ok_or_else(|| ConvertError("JPEG image dimensions overflow".into()))?;

    let expected_rgba_len = pixel_count
        .checked_mul(4)
        .ok_or_else(|| ConvertError("JPEG buffer size overflow".into()))?;

    if img.pixels.len() != expected_rgba_len {
        return Err(ConvertError(format!(
            "invalid RGBA buffer for JPEG: got {}, expected {}",
            img.pixels.len(),
            expected_rgba_len
        )));
    }

    let mut rgb = vec![0u8; pixel_count * 3];
    rgb.par_chunks_exact_mut(3)
        .zip(img.pixels.par_chunks_exact(4))
        .for_each(|(dst, src)| dst.copy_from_slice(&src[..3]));

    let mut out = Vec::new();

    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);

    encoder
        .write_image(&rgb, img.width, img.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| ConvertError(format!("JPEG encode failed: {e}")))?;

    Ok(out)
}

fn decode_avif(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    use zenavif::{DecoderConfig, decode_with};
    use zenpixels_convert::PixelBufferConvertTypedExt; // brings `.to_rgb8()` onto PixelBuffer

    let threads = rayon::current_num_threads().max(1) as u32;

    let config = DecoderConfig::new()
        .threads(threads)
        .prefer_8bit(true)
        .frame_size_limit(0);

    let image = decode_with(bytes, &config, &Unstoppable)
        .map_err(|e| ConvertError(format!("AVIF decode failed: {e}")))?;

    let width = image.width();
    let height = image.height();

    // Normalize whatever native format the decoder produced (grayscale,
    // indexed, RGB, 16-bit, ...) directly to packed RGBA8. No branching on
    // pixel type and no ownership juggling required.
    let img_rgb = image.to_rgba8();

    let rgb_bytes = img_rgb
        .as_contiguous_bytes()
        .map(|b| b.to_vec())
        .unwrap_or_else(|| img_rgb.copy_to_contiguous_bytes());

    RgbaImage::from_raw(width, height, rgb_bytes).map_err(|e| ConvertError(e.0))
}

fn decode_webp(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    let mut decoder = WebPDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|e| ConvertError(format!("WebP decode init failed: {e}")))?;
    let (w, h) = decoder.dimensions();
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    decoder
        .read_image(&mut buf)
        .map_err(|e| ConvertError(format!("WebP decode failed: {e}")))?;
    RgbaImage::from_raw(w, h, buf).map_err(|e| ConvertError(e.0))
}

fn decode_heic(bytes: &[u8]) -> Result<RgbaImage, ConvertError> {
    use heic::{DecoderConfig, PixelLayout};

    let output = DecoderConfig::new()
        .decode(bytes, PixelLayout::Rgba8)
        .map_err(|e| ConvertError(format!("HEIC/HEIF decode failed: {e:?}")))?;

    let pixel_count = (output.width as usize) * (output.height as usize);
    let data = match output.data.len() {
        n if n == pixel_count * 4 => output.data,
        n if n == pixel_count * 3 => rgb_to_rgba(&output.data),
        n => {
            return Err(ConvertError(format!(
                "unexpected HEIC pixel buffer length {n} for {}x{} image",
                output.width, output.height
            )));
        }
    };

    RgbaImage::from_raw(output.width, output.height, data).map_err(|e| ConvertError(e.0))
}

/// Expand packed RGB8 to RGBA8 with full opacity.
fn rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgb.len() / 3 * 4];
    out.par_chunks_exact_mut(4)
        .zip(rgb.par_chunks_exact(3))
        .for_each(|(dst, src)| {
            dst[..3].copy_from_slice(src);
            dst[3] = 255;
        });
    out
}

// fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
//     let mut out = Vec::new();
//     let encoder = image::codecs::png::PngEncoder::new(&mut out);
//     use image::ImageEncoder;
//     encoder
//         .write_image(
//             &img.pixels,
//             img.width,
//             img.height,
//             image::ExtendedColorType::Rgb8,
//         )
//         .map_err(|e| ConvertError(format!("PNG encode failed: {e}")))?;
//     Ok(out)
// }

// fn encode_webp(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
//     // image-webp's encoder is lossless-only (VP8L). That's fine for a first pass;
//     // lossy VP8 encode would need to be added upstream or via a different crate.
//     let mut out = Vec::new();
//     image_webp::WebPEncoder::new(&mut out)
//         .encode(
//             &img.pixels,
//             img.width,
//             img.height,
//             image_webp::ColorType::Rgb8,
//         )
//         .map_err(|e| ConvertError(format!("WebP encode failed: {e}")))?;
//     Ok(out)
// }

// fn encode_avif(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
//     use rgb::RGB8;
//     let pixels: Vec<RGB8> = img
//         .pixels
//         .chunks_exact(4)
//         .map(|p| RGB8::new(p[0], p[1], p[2]))
//         .collect();
//     let buf = ravif::Img::new(pixels.as_slice(), img.width as usize, img.height as usize);
//     let result = ravif::Encoder::new()
//         .with_quality(80.0)
//         .with_speed(6)
//         .encode_rgb(buf)
//         .map_err(|e| ConvertError(format!("AVIF encode failed: {e}")))?;
//     Ok(result.avif_file)
// }

// fn encode_heic(img: &RgbaImage) -> Result<Vec<u8>, ConvertError> {
//     hpvca::encode_rgb(
//         &img.pixels,
//         img.width,
//         img.height,
//         &hpvca::EncodeConfig::default(),
//     )
//     .map_err(|e| ConvertError(format!("HEIC encode failed: {e:?}")))
// }
