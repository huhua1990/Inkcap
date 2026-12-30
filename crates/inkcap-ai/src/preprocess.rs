use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageBuffer, ImageEncoder, Rgba};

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
    let raw = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, rgba)
        .filter(|_| width > 0 && height > 0 && rgba.len() == width as usize * height as usize * 4)
        .ok_or_else(|| AiError::Image("invalid RGBA buffer length".into()))?;
    let max_dim = width.max(height);
    let resized;
    let (pixels, width, height) = if max_edge > 0 && max_dim > max_edge {
        let ratio = max_edge as f64 / max_dim as f64;
        let nw = (width as f64 * ratio).round().max(1.0) as u32;
        let nh = (height as f64 * ratio).round().max(1.0) as u32;
        resized = image::imageops::resize(&raw, nw, nh, FilterType::Triangle);
        (resized.as_raw().as_slice(), nw, nh)
    } else {
        (rgba, width, height)
    };

    let mut bytes = Vec::new();
    let mime_type = if prefer_png {
        PngEncoder::new(&mut bytes)
            .write_image(pixels, width, height, ExtendedColorType::Rgba8)
            .map_err(|e| AiError::Image(e.to_string()))?;
        "image/png"
    } else {
        let image = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, pixels)
            .ok_or_else(|| AiError::Image("invalid resized buffer".into()))?;
        JpegEncoder::new_with_quality(&mut bytes, quality.clamp(40, 95))
            .encode_image(&image)
            .map_err(|e| AiError::Image(e.to_string()))?;
        "image/jpeg"
    };
    Ok(PreparedImage {
        bytes,
        mime_type,
        width,
        height,
    })
}
