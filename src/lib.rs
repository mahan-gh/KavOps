//!
//! A wasm-targeted image decode/encode/convert library.
//! Pipeline: bytes -> decode(format) -> RgbaImage -> encode(format) -> bytes.
//! This indirection through a single common representation is what makes
//! format conversion (e.g. WebP -> AVIF) "free" once two codecs exist.

mod formats;
mod image_buf;

use wasm_bindgen::prelude::*;

pub use formats::ImageFormat;
pub use image_buf::RgbaImage;

#[cfg(feature = "panic-hook")]
fn set_panic_hook() {
    console_error_panic_hook::set_once();
}

#[cfg(not(feature = "panic-hook"))]
fn set_panic_hook() {}

/// Call once from JS on module init. Wires up better panic messages in the
/// browser console instead of an opaque "unreachable" trap.
#[wasm_bindgen(start)]
pub fn init() {
    set_panic_hook();
}

/// Decode `bytes` (guessing format from content) and re-encode as `target_format`.
/// `target_format` is a lowercase string: "webp" or "avif" for now.
/// Returns the encoded bytes, or throws a JS error with a readable message.
#[wasm_bindgen]
pub fn convert(bytes: &[u8], target_format: &str) -> Result<Vec<u8>, JsError> {
    let img = formats::decode_any(bytes).map_err(|e| JsError::new(&e.to_string()))?;
    let target = ImageFormat::from_str(target_format).map_err(|e| JsError::new(&e.to_string()))?;
    formats::encode(&img, target).map_err(|e| JsError::new(&e.to_string()))
}

/// Decode only. Returns raw RGBA8 pixels plus width/height, packed as
/// [width_le_u32, height_le_u32, ...rgba_bytes] so JS can read it with one
/// Uint8Array view without a second round trip for dimensions.
#[wasm_bindgen]
pub fn decode_to_rgba(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    let img = formats::decode_any(bytes).map_err(|e| JsError::new(&e.to_string()))?;
    let mut out = Vec::with_capacity(8 + img.pixels.len());
    out.extend_from_slice(&img.width.to_le_bytes());
    out.extend_from_slice(&img.height.to_le_bytes());
    out.extend_from_slice(&img.pixels);
    Ok(out)
}

/// Encode raw RGBA8 pixels (width * height * 4 bytes) to `target_format`.
#[wasm_bindgen]
pub fn encode_from_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    target_format: &str,
) -> Result<Vec<u8>, JsError> {
    let img = RgbaImage::from_raw(width, height, rgba.to_vec())
        .map_err(|e| JsError::new(&e.to_string()))?;
    let target = ImageFormat::from_str(target_format).map_err(|e| JsError::new(&e.to_string()))?;
    formats::encode(&img, target).map_err(|e| JsError::new(&e.to_string()))
}
