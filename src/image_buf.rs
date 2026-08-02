//! The common pixel representation every codec decodes into and encodes from.
//! Keeping this dumb and format-agnostic is what lets us add HEIC/JPEG-XL/etc
//! later without touching the conversion logic.
use wasm_bindgen::prelude::*;

use crate::error::ConvertError;

pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, ConvertError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| ConvertError("image dimensions overflow".into()))?;

        if pixels.len() != expected {
            return Err(ConvertError(format!(
                "pixel buffer length {} does not match {}x{}x4 = {}",
                pixels.len(),
                width,
                height,
                expected
            )));
        }

        if width == 0 || height == 0 {
            return Err(ConvertError("image dimensions must be non-zero".into()));
        }

        Ok(Self {
            width,
            height,
            pixels,
        })
    }
}

/*
 * WASM-owned decoded image.
 *
 * IMPORTANT:
 *
 * Keep the fields private.
 *
 * wasm-bindgen cannot expose Vec<u8> as a normal struct
 * field because it would require Copy.
 *
 * The explicit getters below expose only what JS needs.
 */
#[wasm_bindgen]
pub struct DecodedImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[wasm_bindgen]
impl DecodedImage {
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    /*
     * Zero-copy view into WASM memory.
     *
     * JS must not retain this view across operations that
     * can invalidate the Rust allocation.
     */
    #[wasm_bindgen(js_name = view)]
    pub fn view(&self) -> js_sys::Uint8Array {
        unsafe { js_sys::Uint8Array::view(&self.pixels) }
    }
}

/* * Internal Rust-only conversion. * * This consumes DecodedImage and moves its Vec<u8> * directly into RgbaImage. * * There is NO clone here. */
impl DecodedImage {
    pub(crate) fn into_rgba(self) -> RgbaImage {
        RgbaImage {
            width: self.width,
            height: self.height,
            pixels: self.pixels,
        }
    }
}

impl From<RgbaImage> for DecodedImage {
    fn from(img: RgbaImage) -> Self {
        Self {
            width: img.width,
            height: img.height,
            pixels: img.pixels,
        }
    }
}
