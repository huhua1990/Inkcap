use std::path::Path;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFRange, CFRetained, CFString, CGPoint};
use objc2_core_graphics::{CGBitmapContextCreate, CGContext, CGImageAlphaInfo};
use objc2_core_text::{CTFont, CTFontOrientation};

use super::{Mask, MAX_MASK_BYTES};

const EM: f64 = 1000.0;

pub(super) struct Font(CFRetained<CTFont>);

impl Font {
    pub(super) fn load() -> Option<Self> {
        // Preserve the previous face choice when PingFang is an optional
        // system asset and the local collection is Hiragino Sans GB.
        let name = if Path::new("/System/Library/Fonts/PingFang.ttc").exists() {
            "PingFangSC-Regular"
        } else {
            "HiraginoSansGB-W3"
        };
        // A null matrix selects the identity transform.
        let face = unsafe { CTFont::with_name(&CFString::from_str(name), EM, ptr::null()) };
        Some(Self(face))
    }

    pub(super) fn line_center(&self) -> f32 {
        // Core Text reports descent as a positive distance below the baseline.
        unsafe { ((self.0.ascent() - self.0.descent()) / (2.0 * EM)) as f32 }
    }

    fn glyph(&self, ch: char) -> (CFRetained<CTFont>, u16) {
        let mut units = [0; 2];
        let count = ch.encode_utf16(&mut units).len() as isize;
        let lookup = |font: &CTFont| {
            let mut glyphs = [0; 2];
            // Both buffers contain count UTF-16 slots. For surrogate pairs
            // Core Text writes the single glyph index into the first slot.
            unsafe {
                font.glyphs_for_characters(
                    NonNull::from(&units).cast(),
                    NonNull::from(&mut glyphs).cast(),
                    count,
                );
            }
            glyphs[0]
        };
        let index = lookup(&self.0);
        if index != 0 {
            return (self.0.clone(), index);
        }

        let text = CFString::from_str(ch.encode_utf8(&mut [0; 4]));
        let fallback = unsafe { self.0.for_string(&text, CFRange::new(0, count)) };
        let index = lookup(&fallback);
        (fallback, index)
    }

    pub(super) fn advance(&self, ch: char) -> f32 {
        let (face, index) = self.glyph(ch);
        // Only the total advance is needed, so omit the per-glyph output array.
        let width = unsafe {
            face.advances_for_glyphs(
                CTFontOrientation::Horizontal,
                NonNull::from(&index),
                ptr::null_mut(),
                1,
            )
        };
        (width / EM) as f32
    }

    pub(super) fn rasterize(&self, ch: char, px: f32) -> Option<Mask> {
        let (face, index) = self.glyph(ch);
        let glyph = NonNull::from(&index);
        let sized = unsafe { face.copy_with_attributes(px.into(), ptr::null(), None) };
        let bounds = unsafe {
            sized.bounding_rects_for_glyphs(
                CTFontOrientation::Horizontal,
                glyph,
                ptr::null_mut(),
                1,
            )
        };
        if bounds.is_empty() {
            return None;
        }

        let left = bounds.origin.x.floor();
        let bottom = bounds.origin.y.floor();
        let top = bounds.max().y.ceil();
        let width = (bounds.max().x.ceil() - left) as usize;
        let height = (top - bottom) as usize;
        let bytes = width.checked_mul(height)?;
        if bytes == 0 || bytes > MAX_MASK_BYTES {
            return None;
        }
        let mut coverage = vec![0; bytes];
        // Quartz draws in a y-up coordinate system and stores the top row first.
        // The context borrows exactly width * height bytes until dropped here.
        unsafe {
            let context = CGBitmapContextCreate(
                coverage.as_mut_ptr().cast(),
                width,
                height,
                8,
                width,
                None,
                CGImageAlphaInfo::Only.0,
            )?;
            CGContext::set_should_antialias(Some(&context), true);
            // Fill outlines directly to avoid a second system bitmap cache.
            // Bitmap-only fallback fonts still need Core Text's glyph drawing.
            if let Some(path) = sized.path_for_glyph(index, ptr::null()) {
                CGContext::translate_ctm(Some(&context), -left, -bottom);
                CGContext::add_path(Some(&context), Some(&path));
                CGContext::fill_path(Some(&context));
            } else {
                let origin = CGPoint::new(-left, -bottom);
                sized.draw_glyphs(glyph, NonNull::from(&origin), 1, &context);
            }
        }
        Some(Mask {
            left: left as i32,
            top: top as i32,
            width,
            coverage,
        })
    }
}
