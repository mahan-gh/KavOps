use rayon::prelude::*;
use serde::Deserialize;

use crate::error::ConvertError;
use crate::image_buf::RgbaImage; // adjust path to wherever your custom RgbImage lives

#[derive(Debug, Deserialize)]
pub struct CropData {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotate: f64,

    #[serde(rename = "scaleX")]
    pub scale_x: f64,

    #[serde(rename = "scaleY")]
    pub scale_y: f64,
}

impl CropData {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.x.is_finite() || self.x < -20_000.0 || self.x > 20_000.0 {
            return Err("invalid x coordinate");
        }

        if !self.y.is_finite() || self.y < -20_000.0 || self.y > 20_000.0 {
            return Err("invalid y coordinate");
        }

        if !self.width.is_finite() || self.width <= 0.0 || self.width > 20_000.0 {
            return Err("invalid width");
        }

        if !self.height.is_finite() || self.height <= 0.0 || self.height > 20_000.0 {
            return Err("invalid height");
        }

        if !self.rotate.is_finite() {
            return Err("invalid rotation");
        }

        if !self.scale_x.is_finite() || self.scale_x < 0.01 || self.scale_x > 100.0 {
            return Err("invalid scaleX");
        }

        if !self.scale_y.is_finite() || self.scale_y < 0.01 || self.scale_y > 100.0 {
            return Err("invalid scaleY");
        }

        Ok(())
    }
}

#[inline]
fn get_pixel(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * img.width + x) * 4) as usize;
    [
        img.pixels[idx],
        img.pixels[idx + 1],
        img.pixels[idx + 2],
        img.pixels[idx + 3],
    ]
}

/// Preprocess the image based on transformation data.
///
/// Performs various image transformations including cropping, rotating, scaling,
/// and padding. Intelligently skips unnecessary operations for better performance.
pub fn crop_image(img: RgbaImage, data: CropData) -> Result<RgbaImage, ConvertError> {
    data.validate().map_err(|e| ConvertError(e.into()))?;

    // 1. ROTATION
    let processed_img = if data.rotate.abs() > 0.01 {
        rotate_parallel(&img, data.rotate as f32)?
    } else {
        img
    };

    let img_width = processed_img.width;
    let img_height = processed_img.height;

    let target_width = if data.width > 0.0 {
        data.width
    } else {
        img_width as f64
    };
    let target_height = if data.height > 0.0 {
        data.height
    } else {
        img_height as f64
    };

    // 2. PADDING
    let pad_left = (-data.x).max(0.0) as u32;
    let pad_top = (-data.y).max(0.0) as u32;

    let crop_right_edge = data.x + target_width;
    let crop_bottom_edge = data.y + target_height;

    let pad_right = (crop_right_edge - img_width as f64).max(0.0) as u32;
    let pad_bottom = (crop_bottom_edge - img_height as f64).max(0.0) as u32;

    let mut final_img = processed_img;

    if pad_left > 0 || pad_top > 0 || pad_right > 0 || pad_bottom > 0 {
        final_img = add_padding_parallel(&final_img, pad_left, pad_top, pad_right, pad_bottom)?;
    }

    // 3. CROP
    let crop_x = (data.x + pad_left as f64).max(0.0) as u32;
    let crop_y = (data.y + pad_top as f64).max(0.0) as u32;

    let final_crop_width = (target_width as u32).min(final_img.width.saturating_sub(crop_x));
    let final_crop_height = (target_height as u32).min(final_img.height.saturating_sub(crop_y));

    crop_region(
        &final_img,
        crop_x,
        crop_y,
        final_crop_width,
        final_crop_height,
    )
}

/// Crops a sub-region out of an RgbaImage into a new, owned RgbaImage.
fn crop_region(
    img: &RgbaImage,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<RgbaImage, ConvertError> {
    if width == 0 || height == 0 {
        return Err(ConvertError("crop region has zero width/height".into()));
    }

    let channels = 4usize;

    let row_bytes = (width as usize)
        .checked_mul(channels)
        .ok_or_else(|| ConvertError("crop row size overflow".into()))?;

    let buffer_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(channels))
        .ok_or_else(|| ConvertError("crop buffer size overflow".into()))?;

    let mut out = vec![0u8; buffer_len];

    out.par_chunks_exact_mut(row_bytes)
        .enumerate()
        .for_each(|(row, dst_row)| {
            let src_y = y + row as u32;

            let src_row_start = ((src_y * img.width + x) * channels as u32) as usize;

            let src_row_end = src_row_start + row_bytes;

            dst_row.copy_from_slice(&img.pixels[src_row_start..src_row_end]);
        });

    RgbaImage::from_raw(width, height, out)
}

/// Rotates an image using Rayon for multi-threading and Bilinear interpolation.
fn rotate_parallel(img: &RgbaImage, angle_degrees: f32) -> Result<RgbaImage, ConvertError> {
    let normalized_angle = angle_degrees.rem_euclid(360.0);

    // Fast path: no-op rotation
    if normalized_angle.abs() < 0.01 {
        return RgbaImage::from_raw(img.width, img.height, img.pixels.clone());
    }

    let (src_w, src_h) = (img.width, img.height);

    let angle_rad = normalized_angle.to_radians();
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();

    let new_w = (src_w as f32 * cos_a.abs() + src_h as f32 * sin_a.abs()).ceil() as u32;
    let new_h = (src_w as f32 * sin_a.abs() + src_h as f32 * cos_a.abs()).ceil() as u32;

    let mut dst_buffer = vec![0u8; (new_w as usize) * (new_h as usize) * 4];

    let src_cx = src_w as f32 / 2.0;
    let src_cy = src_h as f32 / 2.0;
    let dst_cx = new_w as f32 / 2.0;
    let dst_cy = new_h as f32 / 2.0;

    let bg_pixel = [0u8, 0, 0, 255];

    dst_buffer
        .par_chunks_exact_mut((new_w as usize) * 4)
        .enumerate()
        .for_each(|(y, row_pixels)| {
            let y_float = y as f32;

            for (x, pixel) in row_pixels.chunks_exact_mut(4).enumerate() {
                let x_float = x as f32;

                let dx = x_float - dst_cx;
                let dy = y_float - dst_cy;

                let src_x_rot = dx * cos_a + dy * sin_a + src_cx;
                let src_y_rot = dy * cos_a - dx * sin_a + src_cy;

                if src_x_rot >= 0.0
                    && src_x_rot < (src_w as f32 - 1.0)
                    && src_y_rot >= 0.0
                    && src_y_rot < (src_h as f32 - 1.0)
                {
                    let x0 = src_x_rot.floor() as u32;
                    let y0 = src_y_rot.floor() as u32;

                    let wx = src_x_rot - x0 as f32;
                    let wy = src_y_rot - y0 as f32;

                    let w00 = (1.0 - wx) * (1.0 - wy);
                    let w10 = wx * (1.0 - wy);
                    let w01 = (1.0 - wx) * wy;
                    let w11 = wx * wy;

                    // Bounds already checked above, so direct indexing is safe.
                    let p00 = get_pixel(img, x0, y0);
                    let p10 = get_pixel(img, x0 + 1, y0);
                    let p01 = get_pixel(img, x0, y0 + 1);
                    let p11 = get_pixel(img, x0 + 1, y0 + 1);

                    pixel[0] = (p00[0] as f32 * w00
                        + p10[0] as f32 * w10
                        + p01[0] as f32 * w01
                        + p11[0] as f32 * w11) as u8;

                    pixel[1] = (p00[1] as f32 * w00
                        + p10[1] as f32 * w10
                        + p01[1] as f32 * w01
                        + p11[1] as f32 * w11) as u8;

                    pixel[2] = (p00[2] as f32 * w00
                        + p10[2] as f32 * w10
                        + p01[2] as f32 * w01
                        + p11[2] as f32 * w11) as u8;

                    pixel[3] = (p00[3] as f32 * w00
                        + p10[3] as f32 * w10
                        + p01[3] as f32 * w01
                        + p11[3] as f32 * w11) as u8;
                } else {
                    pixel[0] = bg_pixel[0];
                    pixel[1] = bg_pixel[1];
                    pixel[2] = bg_pixel[2];
                }
            }
        });

    RgbaImage::from_raw(new_w, new_h, dst_buffer)
}

fn add_padding_parallel(
    img: &RgbaImage,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
) -> Result<RgbaImage, ConvertError> {
    let (width, height) = (img.width, img.height);
    let new_width = width + left + right;
    let new_height = height + top + bottom;

    let mut new_buffer = vec![0u8; (new_width as usize) * (new_height as usize) * 4];

    // Copy each source row into its new offset position within the padded buffer.
    new_buffer
        .par_chunks_exact_mut((new_width as usize) * 4)
        .enumerate()
        .for_each(|(row, dst_row)| {
            let row = row as u32;
            if row >= top && row < top + height {
                let src_y = row - top;
                let src_start = ((src_y * width) * 4) as usize;
                let src_end = src_start + (width * 3) as usize;
                let dst_start = (left * 4) as usize;
                let dst_end = dst_start + (width * 3) as usize;
                dst_row[dst_start..dst_end].copy_from_slice(&img.pixels[src_start..src_end]);
            }
            // Rows outside [top, top+height) and the left/right margins stay
            // zero-initialized (black), matching the original background fill.
        });

    RgbaImage::from_raw(new_width, new_height, new_buffer)
}
