use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::Font;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Font;

// GDI memory DCs belong to their creating thread. Keep native handles local
// and share only Rust-owned advances and coverage masks across threads.
thread_local! {
    static SYSTEM_FONT: Option<Font> = Font::load();
}

const MAX_GLYPHS: usize = 1024;
const MAX_MASK_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Mask {
    left: i32,
    top: i32,
    width: usize,
    coverage: Vec<u8>,
}

#[derive(Default)]
struct GlyphCache {
    // Advances in em units are independent of display scale and editor zoom.
    advances: HashMap<char, f32>,
    advance_order: VecDeque<char>,
    masks: HashMap<(char, u32), Mask>,
    order: VecDeque<(char, u32)>,
    bytes: usize,
}

impl GlyphCache {
    fn advance(&mut self, font: &Font, ch: char, px: f32) -> f32 {
        if let Some(advance) = self.advances.get(&ch) {
            return advance * px;
        }
        if self.advances.len() == MAX_GLYPHS {
            if let Some(oldest) = self.advance_order.pop_front() {
                self.advances.remove(&oldest);
            }
        }
        let advance = font.advance(ch);
        self.advance_order.push_back(ch);
        self.advances.insert(ch, advance);
        advance * px
    }

    fn insert_mask(&mut self, key: (char, u32), mask: Mask) -> &Mask {
        let bytes = mask.coverage.capacity();
        // Both backends check this size before allocating. Evict in insertion
        // order so repeated draws need only a lookup, even at the limit.
        debug_assert!(bytes <= MAX_MASK_BYTES);
        while self.masks.len() >= MAX_GLYPHS || self.bytes + bytes > MAX_MASK_BYTES {
            let oldest = self.order.pop_front().unwrap();
            self.bytes -= self.masks.remove(&oldest).unwrap().coverage.capacity();
        }
        self.bytes += bytes;
        self.order.push_back(key);
        self.masks.insert(key, mask);
        &self.masks[&key]
    }
}

/// Lightweight system font wrapper for annotation text, step numbers, and HUD labels.
#[derive(Default)]
pub struct TextRenderer {
    cache: Mutex<GlyphCache>,
}

impl TextRenderer {
    pub fn load_system() -> Self {
        Self::default()
    }

    pub fn has_font(&self) -> bool {
        SYSTEM_FONT.with(Option::is_some)
    }

    pub fn measure_width(&self, text: &str, px: f32) -> f32 {
        SYSTEM_FONT.with(|font| {
            let Some(font) = font else {
                return (text.chars().count() as f32) * px * 0.56;
            };
            let mut cache = self.cache.lock().unwrap();
            text.chars()
                .filter(|&ch| ch != '\n')
                .map(|ch| cache.advance(font, ch, px))
                .sum()
        })
    }

    /// Measure from the typing end so long annotations only scan the visible tail.
    pub(crate) fn fitting_suffix<'a>(&self, text: &'a str, px: f32, limit: f32) -> (&'a str, f32) {
        SYSTEM_FONT.with(|font| {
            let mut cache = self.cache.lock().unwrap();
            let mut width = 0.0;
            for (index, ch) in text.char_indices().rev() {
                if ch == '\n' {
                    continue;
                }
                let advance = font.as_ref().map_or(px * 0.56, |f| cache.advance(f, ch, px));
                if width + advance > limit {
                    return (&text[index + ch.len_utf8()..], width);
                }
                width += advance;
            }
            (text, width)
        })
    }

    /// Compute exact baseline Y given a desired visual vertical center `cy`.
    fn baseline_for_center(&self, cy: f32, px: f32) -> f32 {
        // Cap/CJK visual center sits slightly above the line's metric center.
        let center = SYSTEM_FONT.with(|font| font.as_ref().map_or(0.38, Font::line_center));
        cy + px * (center - 0.04)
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
        if !(px > 0.0 && px.is_finite()) {
            return;
        }
        SYSTEM_FONT.with(|font| {
            let Some(font) = font else { return };
            let mut cache = self.cache.lock().unwrap();
            let mut cursor_x = x;
            for ch in text.chars().filter(|&ch| ch != '\n') {
                let advance = cache.advance(font, ch, px);
                let key = (ch, px.to_bits());
                let mask = match cache.masks.get(&key) {
                    Some(mask) => mask,
                    None => cache.insert_mask(key, font.rasterize(ch, px).unwrap_or_default()),
                };
                let gx = (cursor_x + mask.left as f32).round() as i32;
                let gy = (baseline - mask.top as f32).round() as i32;
                cursor_x += advance;

                if mask.width == 0 || gx >= buf_w as i32 || gy >= buf_h as i32 {
                    continue;
                }
                for (row, pixels) in mask.coverage.chunks_exact(mask.width).enumerate() {
                    let dy = gy + row as i32;
                    if dy < 0 || dy >= buf_h as i32 {
                        continue;
                    }
                    for (col, &cov) in pixels.iter().enumerate() {
                        let dx = gx + col as i32;
                        if cov == 0 || dx < 0 || dx >= buf_w as i32 {
                            continue;
                        }
                        let alpha = (cov as f32 / 255.0) * (color[3] as f32 / 255.0);
                        let idx = (dy as usize * buf_w as usize + dx as usize) * 4;
                        blend_pixel(&mut buf[idx..idx + 4], color, alpha);
                    }
                }
            }
        });
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
struct Font;

#[cfg(not(any(target_os = "macos", windows)))]
impl Font {
    fn load() -> Option<Self> {
        None
    }

    fn line_center(&self) -> f32 {
        0.38
    }

    fn advance(&self, _: char) -> f32 {
        0.56
    }

    fn rasterize(&self, _: char, _: f32) -> Option<Mask> {
        None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_preview_keeps_the_last_complete_characters() {
        let renderer = TextRenderer::load_system();
        let width = renderer.measure_width("测试", 15.0);
        let (tail, measured) = renderer.fitting_suffix("abc测试", 15.0, width);
        assert_eq!(tail, "测试");
        assert_eq!(measured, width);
        assert_eq!(renderer.fitting_suffix("abc", 15.0, 0.0), ("", 0.0));
    }

    #[test]
    fn cache_bounds_both_empty_and_large_masks() {
        let mut cache = GlyphCache::default();
        for size in 0..=MAX_GLYPHS {
            cache.insert_mask((' ', (size as f32).to_bits()), Mask::default());
        }
        assert_eq!(cache.masks.len(), MAX_GLYPHS);
        assert!(!cache.masks.contains_key(&(' ', 0)));

        for ch in ['A', 'B', 'C'] {
            let mask = Mask {
                width: 1024,
                coverage: vec![255; MAX_MASK_BYTES / 2],
                ..Mask::default()
            };
            cache.insert_mask((ch, 1024_f32.to_bits()), mask);
        }
        assert_eq!(cache.bytes, MAX_MASK_BYTES);
        assert_eq!(cache.masks.len(), 2);
        assert_eq!(cache.order.len(), 2);
        assert!(!cache.masks.contains_key(&('A', 1024_f32.to_bits())));
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn measuring_is_lazy_and_drawing_reuses_masks_at_fractional_sizes() {
        let renderer = TextRenderer::load_system();
        assert!(renderer.has_font());
        let width = renderer.measure_width("OCR 复制", 11.25);
        assert!(width > 0.0);
        assert_eq!(renderer.measure_width("OCR 复制", 22.5), width * 2.0);
        assert!(renderer.cache.lock().unwrap().masks.is_empty());

        let mut buf = vec![0; 128 * 40 * 4];
        for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
            renderer.draw_text_centered_rgba(
                &mut buf,
                128,
                40,
                64.0,
                20.0,
                "OCR 复制",
                22.5,
                color,
            );
            assert!(buf.chunks_exact(4).any(|pixel| pixel == color));
        }
        let cache = renderer.cache.lock().unwrap();
        assert_eq!(cache.order.len(), 6);
        assert!(cache.bytes > 0);
        #[cfg(target_os = "macos")]
        {
            let mask = |ch| &cache.masks[&(ch, 22.5_f32.to_bits())].coverage;
            assert_ne!(mask('复'), mask('制'));
            assert!((cache.advances[&'复'] + cache.advances[&'制'] - 2.0).abs() < 0.01);
        }
    }
}
