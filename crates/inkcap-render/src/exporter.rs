use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageBuffer, ImageEncoder, Rgba};
use inkcap_core::history::Screenshot;
use inkcap_core::{Annotation, DisplayFrame, Rect, SaveFormat, SceneGraph};
use thiserror::Error;

use crate::canvas::{apply_privacy, rasterize_committed_rgba, View};
use crate::font::TextRenderer;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("image encoding failed: {0}")]
    Encode(String),
}

/// Bake privacy into the shared image on first write. History retains only
/// editable non-privacy objects and cannot undo back to unmasked pixels.
pub fn flatten_privacy(image: &Screenshot, scene: &SceneGraph) -> (Screenshot, SceneGraph) {
    let mut base = image.clone();
    if scene.items().iter().any(Annotation::is_privacy) {
        let view = View {
            width: image.width,
            height: image.height,
            origin_x: 0.0,
            origin_y: 0.0,
            scale: image.scale,
        };
        let pixels = std::sync::Arc::make_mut(&mut base.rgba);
        apply_privacy(pixels, view, scene.items().iter());
    }
    (base, scene.filtered(|item| !item.is_privacy()))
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
    let (x, y, _, _) = selection.to_physical(display.scale_factor);
    rasterize_committed_rgba(
        &mut rgba,
        w,
        h,
        x as f64 / display.scale_factor,
        y as f64 / display.scale_factor,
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
    use inkcap_core::{MmapFrameBuffer, StrokeSize, PRESET_COLORS};

    #[test]
    fn opaque_mask_covers_fractional_edges_in_both_exports_and_png() {
        let text = TextRenderer::load_system();
        let mut base = [240, 240, 240, 120].repeat(240 * 120);
        text.draw_text_centered_rgba(&mut base, 240, 120, 76.0, 39.0, "ORDER 00123", 12.0, [10, 10, 10, 255]);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let display = DisplayFrame {
                id: 1,
                name: "Test".into(),
                logical_rect: Rect::new(0.0, 0.0, 240.0 / scale, 120.0 / scale),
                physical_width: 240,
                physical_height: 120,
                scale_factor: scale,
                buffer: MmapFrameBuffer::from_rgba(240, 120, scale, &base).unwrap(),
            };
            let mut scene = SceneGraph::new();
            scene.push(Annotation::Solid {
                rect: Rect::new(19.7 / scale, 23.9 / scale, 114.6 / scale, 32.4 / scale),
            });
            let full = export_editor_rgba(&base, 240, 120, scale, &scene, &text);
            let crop = Rect::new(25.45 / scale, 14.45 / scale, 150.0 / scale, 70.0 / scale);
            let (rgba, w, h) = export_selection_rgba(&display, crop, &scene, &text);
            let png = encode_png(&rgba, w, h).unwrap();
            let decoded = image::load_from_memory(&png).unwrap().into_rgba8();
            for (x, y, pixel) in decoded.enumerate_pixels() {
                let offset = ((y + 14) * 240 + x + 25) as usize * 4;
                let expected = if x < 110 && (9..43).contains(&y) {
                    &[0, 0, 0, 255][..]
                } else {
                    &base[offset..offset + 4]
                };
                assert_eq!(pixel.0, expected);
                assert_eq!(&full[offset..offset + 4], expected);
            }
            assert!(scene.undo());
            assert_eq!(export_editor_rgba(&base, 240, 120, scale, &scene, &text), base);
        }
    }

    #[test]
    fn downscaled_jpeg_is_independent_of_masked_pixels() {
        let text = TextRenderer::load_system();
        let (width, height) = (1900, 1900);
        let mut base = vec![255; (width * height * 4) as usize];
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Solid { rect: Rect::new(40.0, 25.0, 200.0, 40.0) });
        let encode = |base: &[u8]| {
            let pixels = export_editor_rgba(base, width, height, 2.0, &scene, &text);
            let (data, ext, w, h) = encode_image_with_options(
                &pixels, width, height, 2.0, SaveFormat::Auto, true,
            ).unwrap();
            assert_eq!((ext, w, h), ("jpg", 950, 950));
            data
        };
        let blank = encode(&base);
        text.draw_text_centered_rgba(
            &mut base, width, height, 280.0, 90.0, "ORDER 00123", 32.0, [0, 0, 0, 255],
        );
        // Include both boundary pixels even on machines without a system font.
        for (x, y) in [(80, 50), (479, 129)] {
            base[((y * width + x) * 4) as usize] = 0;
        }
        assert!(blank == encode(&base));
    }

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
