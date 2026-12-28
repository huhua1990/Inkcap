use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbaImage};
use inkcap_core::{DisplayFrame, Rect, SaveFormat, SceneGraph};
use thiserror::Error;

use crate::canvas::rasterize_scene_rgba;
use crate::font::TextRenderer;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("image encoding failed: {0}")]
    Encode(String),
}

/// Crop the selected logical rectangle from `display` at 1:1 physical resolution
/// and rasterize all vector annotations on top.
pub fn export_selection_rgba(
    display: &DisplayFrame,
    selection: Rect,
    scene: &SceneGraph,
    text_renderer: &TextRenderer,
) -> (Vec<u8>, u32, u32) {
    let (mut rgba, w, h) = display.crop_logical_rgba(selection);
    let norm = selection.normalized();
    rasterize_scene_rgba(
        &mut rgba,
        w,
        h,
        norm.x,
        norm.y,
        display.scale_factor,
        scene,
        None,
        text_renderer,
    );
    (rgba, w, h)
}

/// Encode straight RGBA bytes to PNG bytes.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ExportError> {
    let img = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| ExportError::Encode("invalid RGBA buffer dimensions".into()))?;
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png)
        .map_err(|e| ExportError::Encode(e.to_string()))?;
    Ok(cursor.into_inner())
}

/// Shottr-aligned save encoder supporting Retina 1x downscale and Auto (PNG/JPEG) selection.
pub fn encode_image_with_options(
    rgba: &[u8],
    width: u32,
    height: u32,
    scale_factor: f64,
    format: SaveFormat,
    downscale_1x: bool,
) -> Result<(Vec<u8>, &'static str, u32, u32), ExportError> {
    let raw = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| ExportError::Encode("invalid RGBA buffer dimensions".into()))?;
    let mut img = DynamicImage::ImageRgba8(raw);

    if downscale_1x && scale_factor > 1.2 {
        let nw = (width as f64 / scale_factor).round().max(1.0) as u32;
        let nh = (height as f64 / scale_factor).round().max(1.0) as u32;
        img = img.resize_exact(nw, nh, FilterType::Triangle);
    }

    let out_w = img.width();
    let out_h = img.height();

    let use_jpeg = match format {
        SaveFormat::Png => false,
        SaveFormat::Auto => {
            // Heuristic: use high-quality JPEG for large, opaque, color-rich images.
            let pixels = (out_w as u64) * (out_h as u64);
            pixels >= 900_000 && !has_transparency(&img)
        }
    };

    if use_jpeg {
        let rgb = img.to_rgb8();
        let mut buf = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut buf, 88);
        encoder
            .encode_image(&rgb)
            .map_err(|e| ExportError::Encode(e.to_string()))?;
        Ok((buf, "jpg", out_w, out_h))
    } else {
        let mut cursor = Cursor::new(Vec::new());
        img.write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| ExportError::Encode(e.to_string()))?;
        Ok((cursor.into_inner(), "png", out_w, out_h))
    }
}

fn has_transparency(img: &DynamicImage) -> bool {
    let rgba = img.to_rgba8();
    rgba.pixels().step_by(37).any(|p| p[3] < 250)
}
