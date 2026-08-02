//!
//! A wasm-targeted image decode/encode/convert library.
//! Pipeline: bytes -> decode(format) -> RgbImage -> encode(format) -> bytes.
//! This indirection through a single common representation is what makes
//! format conversion (e.g. WebP -> AVIF) "free" once two codecs exist.

mod crop;
mod error;
mod formats;
mod image_buf;

use wasm_bindgen::prelude::*;
use web_sys;

pub use formats::ImageFormat;
pub use image_buf::RgbaImage;

use crate::{
    crop::{CropData, crop_image},
    image_buf::DecodedImage,
};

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

fn now_ms() -> f64 {
    web_sys::window()
        .expect("no window")
        .performance()
        .expect("no performance API")
        .now()
}

// receive the decoded image buffer (or read the buffer it already has), crop the image and encode it to jpeg
// Returns the encoded bytes, or throws a JS error with a readable message.
#[wasm_bindgen]
pub fn convert(image: DecodedImage, crop_data: JsValue) -> Result<Vec<u8>, JsError> {
    let total_start = now_ms();

    let serde_start = now_ms();
    let crop_data: CropData =
        serde_wasm_bindgen::from_value(crop_data).map_err(|e| JsError::new(&e.to_string()))?;
    let serde_end = now_ms() - serde_start;

    let rgba = image.into_rgba();

    let cropped_start = now_ms();
    let cropped_img = crop_image(rgba, crop_data).map_err(|e| JsError::new(&e.to_string()))?;
    let cropped_end = now_ms() - cropped_start;

    let encode_start = now_ms();
    let final_img = formats::encode(&cropped_img).map_err(|e| JsError::new(&e.to_string()));
    let encode_end = now_ms() - encode_start;

    web_sys::console::log_1(
        &format!(
            "serde={:?}, crop={:?}, encode={:?}, total={:?}",
            serde_end,
            cropped_end,
            encode_end,
            now_ms() - total_start
        )
        .into(),
    );
    final_img
}

#[wasm_bindgen]
pub fn decode(bytes: &[u8]) -> Result<DecodedImage, JsError> {
    let decode_start = now_ms();
    let rgba = formats::decode_any(bytes).map_err(|e| JsError::new(&e.to_string()))?;
    let decode_time = now_ms() - decode_start;

    web_sys::console::log_1(&format!("decode={:.3}ms", decode_time,).into());

    Ok(rgba.into())
}
