use std::fs;

use fontdue::{Font, FontSettings};

/// Lightweight system font wrapper for annotation text, step numbers, and HUD labels.
pub struct TextRenderer {
    font: Option<Font>,
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::load_system()
    }
}

impl TextRenderer {
    pub fn load_system() -> Self {
        let candidates = [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\segoeui.ttf",
        ];

        for path in candidates {
            if let Ok(bytes) = fs::read(path) {
                let settings = FontSettings {
                    collection_index: 0,
                    scale: 40.0,
                    ..FontSettings::default()
                };
                if let Ok(font) = Font::from_bytes(bytes, settings) {
                    return Self { font: Some(font) };
                }
            }
        }
        Self { font: None }
    }

    pub fn has_font(&self) -> bool {
        self.font.is_some()
    }

    pub fn measure_width(&self, text: &str, px: f32) -> f32 {
        let Some(font) = &self.font else {
            return (text.chars().count() as f32) * px * 0.56;
        };
        text.chars()
            .map(|ch| font.metrics(ch, px).advance_width)
            .sum()
    }

    /// Compute exact baseline Y given a desired visual vertical center `cy`.
    fn baseline_for_center(&self, cy: f32, px: f32) -> f32 {
        if let Some(font) = &self.font {
            if let Some(lm) = font.horizontal_line_metrics(px) {
                // Cap/CJK visual center sits slightly above (ascent + descent) / 2.
                return cy + (lm.ascent + lm.descent) * 0.5 - px * 0.04;
            }
        }
        cy + px * 0.34
    }

    /// Alpha-blend UTF-8 text into an RGBA pixel buffer, anchored at top-left `(x, y)`.
    pub fn draw_text_rgba(
        &self,
        buf: &mut [u8],
        buf_w: u32,
        buf_h: u32,
        x: f32,
        y: f32,
        text: &str,
        px: f32,
        color: [u8; 4],
    ) {
        let baseline = y + px * 0.86;
        self.draw_text_at_baseline(buf, buf_w, buf_h, x, baseline, text, px, color);
    }

    /// Alpha-blend UTF-8 text left-aligned at `x` and mathematically vertically centered at `cy`.
    pub fn draw_text_vcentered_rgba(
        &self,
        buf: &mut [u8],
        buf_w: u32,
        buf_h: u32,
        x: f32,
        cy: f32,
        text: &str,
        px: f32,
        color: [u8; 4],
    ) {
        let baseline = self.baseline_for_center(cy, px);
        self.draw_text_at_baseline(buf, buf_w, buf_h, x, baseline, text, px, color);
    }

    /// Alpha-blend UTF-8 text centered horizontally at `cx` and vertically at `cy`.
    pub fn draw_text_centered_rgba(
        &self,
        buf: &mut [u8],
        buf_w: u32,
        buf_h: u32,
        cx: f32,
        cy: f32,
        text: &str,
        px: f32,
        color: [u8; 4],
    ) {
        let w = self.measure_width(text, px);
        let x = cx - w * 0.5;
        let baseline = self.baseline_for_center(cy, px);
        self.draw_text_at_baseline(buf, buf_w, buf_h, x, baseline, text, px, color);
    }

    fn draw_text_at_baseline(
        &self,
        buf: &mut [u8],
        buf_w: u32,
        buf_h: u32,
        x: f32,
        baseline: f32,
        text: &str,
        px: f32,
        color: [u8; 4],
    ) {
        let Some(font) = &self.font else {
            return;
        };
        let mut cursor_x = x;

        for ch in text.chars() {
            if ch == '\n' {
                continue;
            }
            let (metrics, bitmap) = font.rasterize(ch, px);
            let gx = (cursor_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline - metrics.height as f32 - metrics.ymin as f32).round() as i32;

            for row in 0..metrics.height {
                let dy = gy + row as i32;
                if dy < 0 || dy >= buf_h as i32 {
                    continue;
                }
                for col in 0..metrics.width {
                    let dx = gx + col as i32;
                    if dx < 0 || dx >= buf_w as i32 {
                        continue;
                    }
                    let cov = bitmap[row * metrics.width + col];
                    if cov == 0 {
                        continue;
                    }
                    let alpha = (cov as f32 / 255.0) * (color[3] as f32 / 255.0);
                    let idx = ((dy as u32) * buf_w + (dx as u32)) as usize * 4;
                    blend_pixel(&mut buf[idx..idx + 4], color, alpha);
                }
            }
            cursor_x += metrics.advance_width;
        }
    }
}

#[inline]
pub fn blend_pixel(dst: &mut [u8], src: [u8; 4], alpha: f32) {
    let inv = 1.0 - alpha;
    dst[0] = ((src[0] as f32) * alpha + (dst[0] as f32) * inv).clamp(0.0, 255.0) as u8;
    dst[1] = ((src[1] as f32) * alpha + (dst[1] as f32) * inv).clamp(0.0, 255.0) as u8;
    dst[2] = ((src[2] as f32) * alpha + (dst[2] as f32) * inv).clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}
