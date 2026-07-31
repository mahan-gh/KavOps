//! Codec dispatch. Each format gets a decode fn (bytes -> RgbaImage) and an
//! encode fn (RgbaImage -> bytes). `decode_any` sniffs magic bytes so callers
//! don't need to know the source format up front.

use crate::image_buf::RgbaImage;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Avif,
}

#[derive(Debug)]
pub struct FormatError(pub String);
impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for FormatError {}

impl ImageFormat {
    pub fn from_str(s: &str) -> Result<Self, FormatError> {
        match s.to_ascii_lowercase().as_str() {
            "png" => Ok(Self::Png),
            "jpeg" | "jpg" => Ok(Self::Jpeg),
            "webp" => Ok(Self::WebP),
            "avif" => Ok(Self::Avif),
            other => Err(FormatError(format!(
                "unsupported target format '{other}' (supported: png, jpeg, webp, avif)"
            ))),
        }
    }

    /// Sniff format from magic bytes at the start of the buffer.
    fn sniff(bytes: &[u8]) -> Result<Self, FormatError> {
        if bytes.len() < 12 {
            return Err(FormatError("input too short to identify".into()));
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
        // ISOBMFF: bytes 4..8 == "ftyp", brand at 8..12 tells us avif/heic/etc.
        if &bytes[4..8] == b"ftyp" {
            let brand = &bytes[8..12];
            return match brand {
                b"avif" | b"avis" => Ok(Self::Avif),
                b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"hevm" | b"hevs" | b"mif1" => {
                    Err(FormatError(
                        "HEIF/HEIC detected but not yet supported — no mature pure-Rust HEVC decoder exists yet. \
                         See project notes: this needs a C libheif/libde265 binding compiled to wasm."
                            .into(),
                    ))
                }
                other => Err(FormatError(format!(
                    "unrecognized ISOBMFF brand {:?}",
                    String::from_utf8_lossy(other)
                ))),
            };
        }
        Err(FormatError(
            "could not identify image format from header bytes".into(),
        ))
    }
}

pub fn decode_any(bytes: &[u8]) -> Result<RgbaImage, FormatError> {
    match ImageFormat::sniff(bytes)? {
        ImageFormat::Png => decode_png(bytes),
        ImageFormat::Jpeg => decode_jpeg(bytes),
        ImageFormat::WebP => decode_webp(bytes),
        ImageFormat::Avif => Err(FormatError(
            "AVIF decode not yet implemented (needs an AV1 decoder — see project notes)".into(),
        )),
    }
}

pub fn encode(img: &RgbaImage, target: ImageFormat) -> Result<Vec<u8>, FormatError> {
    match target {
        ImageFormat::Png => encode_png(img),
        ImageFormat::Jpeg => encode_jpeg(img),
        ImageFormat::WebP => encode_webp(img),
        ImageFormat::Avif => encode_avif(img),
    }
}

// ---- PNG (via `image` crate) ----

fn decode_png(bytes: &[u8]) -> Result<RgbaImage, FormatError> {
    let dyn_img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| FormatError(format!("PNG decode failed: {e}")))?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    RgbaImage::from_raw(w, h, rgba.into_raw()).map_err(|e| FormatError(e.0))
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    use image::ImageEncoder;
    encoder
        .write_image(
            &img.pixels,
            img.width,
            img.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| FormatError(format!("PNG encode failed: {e}")))?;
    Ok(out)
}

// ---- JPEG (via `image` crate; decode only sensible, lossy encode included for completeness) ----

fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, FormatError> {
    let dyn_img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .map_err(|e| FormatError(format!("JPEG decode failed: {e}")))?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    RgbaImage::from_raw(w, h, rgba.into_raw()).map_err(|e| FormatError(e.0))
}

fn encode_jpeg(img: &RgbaImage) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    use image::ImageEncoder;
    encoder
        .write_image(
            &img.to_rgb(),
            img.width,
            img.height,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| FormatError(format!("JPEG encode failed: {e}")))?;
    Ok(out)
}

// ---- WebP (pure-Rust `image-webp`; lossless only for now, see notes) ----

fn decode_webp(bytes: &[u8]) -> Result<RgbaImage, FormatError> {
    use image_webp::WebPDecoder;
    let mut decoder = WebPDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|e| FormatError(format!("WebP decode init failed: {e}")))?;
    let (w, h) = decoder.dimensions();
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    decoder
        .read_image(&mut buf)
        .map_err(|e| FormatError(format!("WebP decode failed: {e}")))?;
    RgbaImage::from_raw(w, h, buf).map_err(|e| FormatError(e.0))
}

fn encode_webp(img: &RgbaImage) -> Result<Vec<u8>, FormatError> {
    // image-webp's encoder is lossless-only (VP8L). That's fine for a first pass;
    // lossy VP8 encode would need to be added upstream or via a different crate.
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out)
        .encode(
            &img.pixels,
            img.width,
            img.height,
            image_webp::ColorType::Rgba8,
        )
        .map_err(|e| FormatError(format!("WebP encode failed: {e}")))?;
    Ok(out)
}

// ---- AVIF (encode via `ravif`/rav1e, pure Rust; decode not yet available) ----

fn encode_avif(img: &RgbaImage) -> Result<Vec<u8>, FormatError> {
    use rgb::RGBA8;
    let pixels: Vec<RGBA8> = img
        .pixels
        .chunks_exact(4)
        .map(|p| RGBA8::new(p[0], p[1], p[2], p[3]))
        .collect();
    let buf = ravif::Img::new(pixels.as_slice(), img.width as usize, img.height as usize);
    let result = ravif::Encoder::new()
        .with_quality(80.0)
        .with_speed(6)
        .encode_rgba(buf)
        .map_err(|e| FormatError(format!("AVIF encode failed: {e}")))?;
    Ok(result.avif_file)
}
