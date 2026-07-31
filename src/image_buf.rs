//! The common pixel representation every codec decodes into and encodes from.
//! Keeping this dumb and format-agnostic is what lets us add HEIC/JPEG-XL/etc
//! later without touching the conversion logic.

use std::fmt;

#[derive(Debug)]
pub struct BufError(pub String);

impl fmt::Display for BufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for BufError {}

/// Straight RGBA8, row-major, no padding. This is the pivot format:
/// every decoder produces one, every encoder consumes one.
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>, // len == width * height * 4
}

impl RgbaImage {
    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, BufError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| BufError("image dimensions overflow".into()))?;
        if pixels.len() != expected {
            return Err(BufError(format!(
                "pixel buffer length {} does not match {}x{}x4 = {}",
                pixels.len(),
                width,
                height,
                expected
            )));
        }
        if width == 0 || height == 0 {
            return Err(BufError("image dimensions must be non-zero".into()));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Split into (r,g,b) rows without alpha, for encoders that don't support it.
    /// Used by e.g. plain-RGB fallback paths.
    pub fn to_rgb(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity((self.width * self.height * 3) as usize);
        for px in self.pixels.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        out
    }
}
