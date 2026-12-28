use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbaImage};

use crate::provider::AiError;

#[derive(Debug, Clone)]
pub struct PreparedImage {
    pub bytes: Vec<u8>,
    pub mime_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Downscale large screenshots proportionally so the longest edge does not exceed `max_edge`
/// (default 1568px), then compress to JPEG/PNG to reduce latency and token usage.
pub fn prepare_vision_image(
    rgba: &[u8],
    width: u32,
    height: u32,
    max_edge: u32,
    quality: u8,
    prefer_png: bool,
) -> Result<PreparedImage, AiError> {
    let raw = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| AiError::Image("invalid RGBA buffer length".into()))?;
    let mut img = DynamicImage::ImageRgba8(raw);

    let max_dim = width.max(height);
    if max_edge > 0 && max_dim > max_edge {
        let ratio = max_edge as f64 / max_dim as f64;
        let nw = (width as f64 * ratio).round().max(1.0) as u32;
        let nh = (height as f64 * ratio).round().max(1.0) as u32;
        img = img.resize_exact(nw, nh, FilterType::Triangle);
    }

    let out_w = img.width();
    let out_h = img.height();

    if prefer_png {
        let mut cursor = Cursor::new(Vec::new());
        img.write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| AiError::Image(e.to_string()))?;
        Ok(PreparedImage {
            bytes: cursor.into_inner(),
            mime_type: "image/png",
            width: out_w,
            height: out_h,
        })
    } else {
        let rgb = img.to_rgb8();
        let mut buf = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality.clamp(40, 95));
        encoder
            .encode_image(&rgb)
            .map_err(|e| AiError::Image(e.to_string()))?;
        Ok(PreparedImage {
            bytes: buf,
            mime_type: "image/jpeg",
            width: out_w,
            height: out_h,
        })
    }
}
