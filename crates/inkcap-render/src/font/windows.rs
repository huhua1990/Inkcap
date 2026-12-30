use std::ptr;

use windows_sys::core::w;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetGlyphOutlineW, GetTextMetricsW,
    SelectObject, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_PITCH, FIXED, FW_NORMAL,
    GB2312_CHARSET, GDI_ERROR, GGO_GRAY8_BITMAP, GGO_METRICS, GLYPHMETRICS, HDC, HFONT, MAT2,
    OUT_TT_ONLY_PRECIS, TEXTMETRICW,
};

use super::{Mask, MAX_MASK_BYTES};

// Measure at the design size of Microsoft YaHei. Scaling the outline instead
// of rounding the font height keeps fractional HUD sizes and zoom levels.
const EM: i32 = 2048;

pub(super) struct Font {
    dc: HDC,
    face: HFONT,
    center: f32,
}

impl Drop for Font {
    fn drop(&mut self) {
        // Deleting the private DC deselects the font before we release it.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.face);
        }
    }
}

impl Font {
    pub(super) fn load() -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let face = CreateFontW(
                -EM,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                GB2312_CHARSET.into(),
                OUT_TT_ONLY_PRECIS.into(),
                CLIP_DEFAULT_PRECIS.into(),
                ANTIALIASED_QUALITY.into(),
                DEFAULT_PITCH.into(),
                w!("Microsoft YaHei"),
            );
            if face.is_null() {
                DeleteDC(dc);
                return None;
            }
            let mut font = Self {
                dc,
                face,
                center: 0.0,
            };
            let mut metrics = TEXTMETRICW::default();
            if SelectObject(dc, face).is_null() || GetTextMetricsW(dc, &mut metrics) == 0 {
                return None;
            }
            font.center = (metrics.tmAscent - metrics.tmDescent) as f32 / (2 * EM) as f32;
            Some(font)
        }
    }

    pub(super) fn line_center(&self) -> f32 {
        self.center
    }

    pub(super) fn advance(&self, ch: char) -> f32 {
        let mut metrics = GLYPHMETRICS::default();
        self.outline(ch, EM as f32, GGO_METRICS, &mut metrics, &mut [])
            .map_or(0.56, |_| metrics.gmCellIncX as f32 / EM as f32)
    }

    fn outline(
        &self,
        ch: char,
        px: f32,
        format: u32,
        metrics: &mut GLYPHMETRICS,
        buffer: &mut [u8],
    ) -> Option<usize> {
        // GetGlyphOutlineW takes one UTF-16 code unit and a 16.16 matrix.
        let code = u16::try_from(ch as u32).unwrap_or(0xfffd);
        let fixed = (px * (65536.0 / EM as f32)).round() as u32;
        let scale = FIXED {
            value: (fixed >> 16) as i16,
            fract: fixed as u16,
        };
        let matrix = MAT2 {
            eM11: scale,
            eM22: scale,
            ..MAT2::default()
        };
        let data = if buffer.is_empty() {
            ptr::null_mut()
        } else {
            buffer.as_mut_ptr().cast()
        };
        // The DC is local to this thread. An empty buffer queries the length.
        let bytes = unsafe {
            GetGlyphOutlineW(
                self.dc,
                code.into(),
                format,
                metrics,
                buffer.len() as u32,
                data,
                &matrix,
            )
        };
        (bytes != GDI_ERROR as u32).then_some(bytes as usize)
    }

    pub(super) fn rasterize(&self, ch: char, px: f32) -> Option<Mask> {
        let mut metrics = GLYPHMETRICS::default();
        let bytes = self.outline(ch, px, GGO_GRAY8_BITMAP, &mut metrics, &mut [])?;
        if bytes == 0 || bytes > MAX_MASK_BYTES {
            return None;
        }
        let mut coverage = vec![0; bytes];
        self.outline(ch, px, GGO_GRAY8_BITMAP, &mut metrics, &mut coverage)?;
        let width = metrics.gmBlackBoxX as usize;
        let height = metrics.gmBlackBoxY as usize;
        let stride = (width + 3) & !3;
        if stride.checked_mul(height)? > coverage.len() {
            return None;
        }
        // GRAY8 uses DWORD-aligned scanlines and 65 levels of coverage (0..=64).
        for row in 0..height {
            coverage.copy_within(row * stride..row * stride + width, row * width);
        }
        coverage.truncate(width * height);
        for value in &mut coverage {
            *value = value.saturating_mul(4);
        }
        Some(Mask {
            left: metrics.gmptGlyphOrigin.x,
            top: metrics.gmptGlyphOrigin.y,
            width,
            coverage,
        })
    }
}
