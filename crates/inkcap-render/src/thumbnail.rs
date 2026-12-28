use inkcap_core::{Point, Rect};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Stroke, Transform};

use crate::canvas::{ellipse_path, rounded_rect_path};
use crate::icons::{draw_icon, IconKind};

pub const THUMB_W: f64 = 340.0;
pub const THUMB_H: f64 = 268.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbnailHit {
    Close,
    DragBar,
    Edit,
    Copy,
    Save,
    Ocr,
    Pin,
    Ai,
}

#[derive(Debug, Clone)]
pub struct ThumbnailItem {
    pub rect: Rect,
    pub hit: ThumbnailHit,
}

#[derive(Debug, Clone, Default)]
pub struct ThumbnailLayout {
    pub items: Vec<ThumbnailItem>,
}

impl ThumbnailLayout {
    pub fn compute() -> Self {
        let mut items = Vec::new();
        // Top-left close × button
        items.push(ThumbnailItem {
            rect: Rect::new(10.0, 8.0, 26.0, 26.0),
            hit: ThumbnailHit::Close,
        });
        // Top drag handle bar
        items.push(ThumbnailItem {
            rect: Rect::new(40.0, 0.0, THUMB_W - 80.0, 32.0),
            hit: ThumbnailHit::DragBar,
        });

        // Bottom 6 crisp monochrome icons matching Shottr screenshot 6 + AI
        let acts = [
            ThumbnailHit::Edit,
            ThumbnailHit::Copy,
            ThumbnailHit::Save,
            ThumbnailHit::Ocr,
            ThumbnailHit::Pin,
            ThumbnailHit::Ai,
        ];
        let btn_w = 42.0;
        let btn_h = 36.0;
        let total_w = THUMB_W - 36.0;
        let gap = (total_w - acts.len() as f64 * btn_w) / (acts.len() as f64 - 1.0);
        let by = THUMB_H - 46.0;
        for (i, hit) in acts.into_iter().enumerate() {
            items.push(ThumbnailItem {
                rect: Rect::new(18.0 + i as f64 * (btn_w + gap), by, btn_w, btn_h),
                hit,
            });
        }
        Self { items }
    }

    pub fn hit_test(&self, p: Point) -> Option<ThumbnailHit> {
        for item in &self.items {
            if item.rect.contains(p) {
                return Some(item.hit);
            }
        }
        None
    }
}

/// Render Shottr-style floating preview thumbnail card (Screenshot 6).
pub fn render_thumbnail_card(
    img_rgba: &[u8],
    img_w: u32,
    img_h: u32,
    scale_factor: f64,
    cursor: Point,
    dark_mode: bool,
) -> (Vec<u8>, ThumbnailLayout) {
    let s = scale_factor as f32;
    let pw = (THUMB_W * scale_factor).round() as u32;
    let ph = (THUMB_H * scale_factor).round() as u32;
    let layout = ThumbnailLayout::compute();

    let (card_bg, border_col, icon_col, dot_col, hover_bg) = if dark_mode {
        (
            [36u8, 37, 41, 245],
            [255u8, 255, 255, 34],
            [245u8, 245, 247, 255],
            [142u8, 142, 147, 255],
            [255u8, 255, 255, 26],
        )
    } else {
        (
            [244u8, 244, 246, 248],
            [0u8, 0, 0, 28],
            [29u8, 29, 31, 255],
            [156u8, 163, 175, 255],
            [0u8, 0, 0, 14],
        )
    };

    let mut buf = vec![0u8; (pw as usize) * (ph as usize) * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&card_bg);
    }

    // Subtle 1px inner border
    if let Some(mut pm) = PixmapMut::from_bytes(&mut buf, pw, ph) {
        if let Some(p) = rounded_rect_path(0.5 * s, 0.5 * s, pw as f32 - s, ph as f32 - s, 14.0 * s) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(border_col[0], border_col[1], border_col[2], border_col[3]));
            paint.anti_alias = true;
            pm.stroke_path(&p, &paint, &Stroke { width: s, ..Stroke::default() }, Transform::identity(), None);
        }
        // Top-center 5-dot Shottr drag grip
        let gx = pw as f32 * 0.5;
        let gy = 17.0 * s;
        let mut dp = Paint::default();
        dp.set_color(Color::from_rgba8(dot_col[0], dot_col[1], dot_col[2], 255));
        dp.anti_alias = true;
        for (dx, dy) in [(-14.0f32, -2.5f32), (-7.0, 2.5), (0.0, -2.5), (7.0, 2.5), (14.0, -2.5)] {
            if let Some(dot) = ellipse_path(gx + dx * s, gy + dy * s, 1.9 * s, 1.9 * s) {
                pm.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // Center screenshot preview area (fit preserving aspect ratio)
    let box_x = 14.0;
    let box_y = 34.0;
    let box_w = THUMB_W - 28.0;
    let box_h = THUMB_H - 92.0;
    let fit = (box_w / img_w.max(1) as f64).min(box_h / img_h.max(1) as f64);
    let dw = (img_w as f64 * fit).round().max(1.0) as u32;
    let dh = (img_h as f64 * fit).round().max(1.0) as u32;
    let draw_w_px = (dw as f64 * scale_factor).round().max(1.0) as u32;
    let draw_h_px = (dh as f64 * scale_factor).round().max(1.0) as u32;
    let dx_px = (((box_x + (box_w - dw as f64) * 0.5) * scale_factor).round() as u32).min(pw.saturating_sub(draw_w_px));
    let dy_px = (((box_y + (box_h - dh as f64) * 0.5) * scale_factor).round() as u32).min(ph.saturating_sub(draw_h_px));

    for row in 0..draw_h_px {
        let sy = ((row as u64 * img_h as u64) / draw_h_px.max(1) as u64).min(img_h.saturating_sub(1) as u64) as u32;
        for col in 0..draw_w_px {
            let sx = ((col as u64 * img_w as u64) / draw_w_px.max(1) as u64).min(img_w.saturating_sub(1) as u64) as u32;
            let sidx = (sy * img_w + sx) as usize * 4;
            let didx = ((dy_px + row) * pw + (dx_px + col)) as usize * 4;
            buf[didx..didx + 4].copy_from_slice(&img_rgba[sidx..sidx + 4]);
        }
    }
    if let Some(mut pm) = PixmapMut::from_bytes(&mut buf, pw, ph) {
        if let Some(border) = rounded_rect_path(dx_px as f32, dy_px as f32, draw_w_px as f32, draw_h_px as f32, 4.0 * s) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(border_col[0], border_col[1], border_col[2], 80));
            pm.stroke_path(&border, &paint, &Stroke { width: s, ..Stroke::default() }, Transform::identity(), None);
        }
    }

    // Close × and bottom 6 action icons
    for item in &layout.items {
        if item.hit == ThumbnailHit::DragBar {
            continue;
        }
        let r = item.rect;
        let rx = (r.x * scale_factor) as f32;
        let ry = (r.y * scale_factor) as f32;
        let rw = (r.w * scale_factor) as f32;
        let rh = (r.h * scale_factor) as f32;
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;

        if r.contains(cursor) {
            if let Some(mut pm) = PixmapMut::from_bytes(&mut buf, pw, ph) {
                if let Some(bg) = rounded_rect_path(rx, ry, rw, rh, 8.0 * s) {
                    let mut paint = Paint::default();
                    paint.set_color(Color::from_rgba8(hover_bg[0], hover_bg[1], hover_bg[2], hover_bg[3]));
                    paint.anti_alias = true;
                    pm.fill_path(&bg, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }

        let (icon, sz, col) = match item.hit {
            ThumbnailHit::Close => (IconKind::CloseX, 13.0 * s, dot_col),
            ThumbnailHit::Edit => (IconKind::PencilEdit, 18.0 * s, icon_col),
            ThumbnailHit::Copy => (IconKind::Copy, 18.0 * s, icon_col),
            ThumbnailHit::Save => (IconKind::FloppySave, 18.0 * s, icon_col),
            ThumbnailHit::Ocr => (IconKind::OcrAFrame, 18.0 * s, icon_col),
            ThumbnailHit::Pin => (IconKind::Pin, 18.0 * s, icon_col),
            ThumbnailHit::Ai => (IconKind::SparkleAi, 17.0 * s, [109, 40, 217, 255]),
            ThumbnailHit::DragBar => continue,
        };
        draw_icon(&mut buf, pw, ph, cx, cy, sz, icon, col);
    }

    (buf, layout)
}
