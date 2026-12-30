use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageBuffer, ImageEncoder, Rgba};
use inkcap_core::{DisplayFrame, Rect, SaveFormat, SceneGraph};
use thiserror::Error;

use crate::canvas::rasterize_committed_rgba;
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
    rasterize_committed_rgba(
        &mut rgba,
        w,
        h,
        norm.x,
        norm.y,
        display.scale_factor,
        scene,
        text_renderer,
    );
    (rgba, w, h)
}

/// Encode straight RGBA bytes to PNG bytes.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ExportError> {
    validate_rgba(rgba, width, height)?;
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| ExportError::Encode(e.to_string()))?;
    Ok(out)
}

fn validate_rgba(rgba: &[u8], width: u32, height: u32) -> Result<(), ExportError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if rgba.is_empty() || len != Some(rgba.len()) {
        return Err(ExportError::Encode("invalid RGBA buffer dimensions".into()));
    }
    Ok(())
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
    validate_rgba(rgba, width, height)?;
    let resized;
    let (pixels, out_w, out_h) = if downscale_1x && scale_factor > 1.2 {
        let nw = (width as f64 / scale_factor).round().max(1.0) as u32;
        let nh = (height as f64 / scale_factor).round().max(1.0) as u32;
        let source = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, rgba)
            .ok_or_else(|| ExportError::Encode("invalid RGBA buffer dimensions".into()))?;
        resized = image::imageops::resize(&source, nw, nh, FilterType::Triangle);
        (resized.as_raw().as_slice(), nw, nh)
    } else {
        (rgba, width, height)
    };

    let use_jpeg = matches!(format, SaveFormat::Auto)
        && u64::from(out_w) * u64::from(out_h) >= 900_000
        && pixels.chunks_exact(4).all(|p| p[3] == 255);
    if use_jpeg {
        let source = ImageBuffer::<Rgba<u8>, _>::from_raw(out_w, out_h, pixels)
            .ok_or_else(|| ExportError::Encode("invalid RGBA buffer dimensions".into()))?;
        let mut buf = Vec::new();
        JpegEncoder::new_with_quality(&mut buf, 88)
            .encode_image(&source)
            .map_err(|e| ExportError::Encode(e.to_string()))?;
        Ok((buf, "jpg", out_w, out_h))
    } else {
        Ok((encode_png(pixels, out_w, out_h)?, "png", out_w, out_h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::export_editor_rgba;
    use inkcap_core::{Annotation, MmapFrameBuffer, StrokeSize, PRESET_COLORS};

    #[test]
    fn exports_omit_selection_outline_without_changing_selection() {
        let text = TextRenderer::load_system();
        let base = vec![255; 80 * 60 * 4];
        let display = DisplayFrame {
            id: 1,
            name: "Test".into(),
            logical_rect: Rect::new(0.0, 0.0, 40.0, 30.0),
            physical_width: 80,
            physical_height: 60,
            scale_factor: 2.0,
            buffer: MmapFrameBuffer::from_rgba(80, 60, 2.0, &base).unwrap(),
        };
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Rect {
            rect: Rect::new(8.0, 6.0, 20.0, 16.0),
            color: PRESET_COLORS[0],
            size: StrokeSize::Small,
            radius: 0.0,
        });
        let editor = export_editor_rgba(&base, 80, 60, 2.0, &scene, &text);
        let (crop, _, _) = export_selection_rgba(&display, display.logical_rect, &scene, &text);
        assert_eq!(scene.selected_index, Some(0));
        scene.selected_index = None;
        let expected = export_editor_rgba(&base, 80, 60, 2.0, &scene, &text);
        assert!(expected != base);
        assert!(editor == expected, "selection leaked into editor export");
        assert!(crop == expected, "selection leaked into capture export");
    }
}
