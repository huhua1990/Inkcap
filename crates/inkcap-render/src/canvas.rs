use inkcap_core::{Annotation, Rect, SceneGraph};
use tiny_skia::{
    Color, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform,
};

use crate::font::TextRenderer;

/// Rasterize all vector annotations in `scene` onto an RGBA buffer.
///
/// Coordinates in `scene` are logical display coordinates. `origin_x/origin_y` specify
/// the logical top-left of the target buffer, and `scale` maps logical units to pixels.
pub fn rasterize_scene_rgba(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    scene: &SceneGraph,
    draft: Option<&Annotation>,
    text_renderer: &TextRenderer,
) {
    for (idx, ann) in scene.items().iter().enumerate() {
        let selected = scene.selected_index == Some(idx);
        rasterize_annotation(
            buf,
            buf_w,
            buf_h,
            origin_x,
            origin_y,
            scale,
            ann,
            selected,
            text_renderer,
        );
    }
    if let Some(d) = draft {
        rasterize_annotation(
            buf,
            buf_w,
            buf_h,
            origin_x,
            origin_y,
            scale,
            d,
            false,
            text_renderer,
        );
    }
}

pub fn rasterize_annotation(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    ann: &Annotation,
    selected: bool,
    text_renderer: &TextRenderer,
) {
    let s = scale as f32;
    let map_x = |lx: f64| ((lx - origin_x) * scale) as f32;
    let map_y = |ly: f64| ((ly - origin_y) * scale) as f32;

    match ann {
        Annotation::Mosaic { rect, block } => {
            let r = rect.normalized();
            let px = (map_x(r.x).round() as i32).max(0) as u32;
            let py = (map_y(r.y).round() as i32).max(0) as u32;
            let pw = (r.w * scale).round().max(1.0) as u32;
            let ph = (r.h * scale).round().max(1.0) as u32;
            apply_mosaic(buf, buf_w, buf_h, px, py, pw, ph, (*block as f32 * s).round().max(4.0) as u32);
            if selected {
                stroke_selection_outline(buf, buf_w, buf_h, map_x(r.x), map_y(r.y), (r.w * scale) as f32, (r.h * scale) as f32);
            }
        }
        Annotation::Blur { rect, radius } => {
            let r = rect.normalized();
            let px = (map_x(r.x).round() as i32).max(0) as u32;
            let py = (map_y(r.y).round() as i32).max(0) as u32;
            let pw = (r.w * scale).round().max(1.0) as u32;
            let ph = (r.h * scale).round().max(1.0) as u32;
            apply_box_blur(buf, buf_w, buf_h, px, py, pw, ph, (*radius as f32 * s * 0.6).round().max(2.0) as u32);
            if selected {
                stroke_selection_outline(buf, buf_w, buf_h, map_x(r.x), map_y(r.y), (r.w * scale) as f32, (r.h * scale) as f32);
            }
        }
        Annotation::Rect { rect, color, size, radius } => {
            let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
            let r = rect.normalized();
            let x = map_x(r.x);
            let y = map_y(r.y);
            let w = (r.w * scale) as f32;
            let h = (r.h * scale) as f32;
            if let Some(path) = rounded_rect_path(x, y, w, h, radius * s) {
                let mut paint = Paint::default();
                paint.set_color(to_color(*color, 1.0));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: size.line_width() * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            if selected {
                stroke_selection_outline(buf, buf_w, buf_h, x - 3.0, y - 3.0, w + 6.0, h + 6.0);
            }
        }
        Annotation::Ellipse { rect, color, size } => {
            let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
            let r = rect.normalized();
            let x = map_x(r.x);
            let y = map_y(r.y);
            let w = (r.w * scale) as f32;
            let h = (r.h * scale) as f32;
            if let Some(path) = ellipse_path(x + w * 0.5, y + h * 0.5, w * 0.5, h * 0.5) {
                let mut paint = Paint::default();
                paint.set_color(to_color(*color, 1.0));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: size.line_width() * s,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            if selected {
                stroke_selection_outline(buf, buf_w, buf_h, x - 3.0, y - 3.0, w + 6.0, h + 6.0);
            }
        }
        Annotation::Arrow { start, end, color, size } => {
            let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
            let sx = map_x(start.x);
            let sy = map_y(start.y);
            let ex = map_x(end.x);
            let ey = map_y(end.y);
            let lw = size.line_width() * s;

            let mut paint = Paint::default();
            paint.set_color(to_color(*color, 1.0));
            paint.anti_alias = true;

            let mut pb = PathBuilder::new();
            pb.move_to(sx, sy);
            pb.line_to(ex, ey);
            if let Some(path) = pb.finish() {
                let stroke = Stroke {
                    width: lw,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }

            let ang = (ey - sy).atan2(ex - sx);
            let head = 9.0 * s + lw * 2.2;
            let mut hpb = PathBuilder::new();
            hpb.move_to(ex, ey);
            hpb.line_to(ex - head * (ang - 0.45).cos(), ey - head * (ang - 0.45).sin());
            hpb.line_to(ex - head * (ang + 0.45).cos(), ey - head * (ang + 0.45).sin());
            hpb.close();
            if let Some(path) = hpb.finish() {
                pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
            if selected {
                let r = Rect::from_points(*start, *end);
                stroke_selection_outline(buf, buf_w, buf_h, map_x(r.x) - 4.0, map_y(r.y) - 4.0, (r.w * scale) as f32 + 8.0, (r.h * scale) as f32 + 8.0);
            }
        }
        Annotation::Freehand { points, color, size, highlighter } => {
            if points.len() < 2 {
                return;
            }
            let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
            let mut pb = PathBuilder::new();
            pb.move_to(map_x(points[0].x), map_y(points[0].y));
            for p in &points[1..] {
                pb.line_to(map_x(p.x), map_y(p.y));
            }
            if let Some(path) = pb.finish() {
                let mut paint = Paint::default();
                let alpha = if *highlighter { 0.36 } else { 1.0 };
                paint.set_color(to_color(*color, alpha));
                paint.anti_alias = true;
                let width = if *highlighter {
                    size.line_width() * s * 4.5
                } else {
                    size.line_width() * s
                };
                let stroke = Stroke {
                    width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        }
        Annotation::Step { center, number, color, size } => {
            let cx = map_x(center.x);
            let cy = map_y(center.y);
            let r = size.step_radius() * s;
            {
                let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
                if let Some(path) = ellipse_path(cx, cy, r, r) {
                    let mut fill = Paint::default();
                    fill.set_color(to_color(*color, 1.0));
                    fill.anti_alias = true;
                    pixmap.fill_path(&path, &fill, tiny_skia::FillRule::Winding, Transform::identity(), None);

                    let mut ring = Paint::default();
                    ring.set_color(Color::WHITE);
                    ring.anti_alias = true;
                    let stroke = Stroke { width: 2.0 * s, ..Stroke::default() };
                    pixmap.stroke_path(&path, &ring, &stroke, Transform::identity(), None);
                }
            }
            let label = number.to_string();
            text_renderer.draw_text_centered_rgba(
                buf,
                buf_w,
                buf_h,
                cx,
                cy,
                &label,
                r * 1.15,
                [255, 255, 255, 255],
            );
            if selected {
                stroke_selection_outline(buf, buf_w, buf_h, cx - r - 3.0, cy - r - 3.0, (r + 3.0) * 2.0, (r + 3.0) * 2.0);
            }
        }
        Annotation::Text { pos, text, color, size } => {
            let px = size.font_size() * s;
            let x = map_x(pos.x);
            let y = map_y(pos.y);
            // Soft dark outline for legibility on light/dark backgrounds alike.
            text_renderer.draw_text_rgba(buf, buf_w, buf_h, x + s, y + s, text, px, [0, 0, 0, 150]);
            text_renderer.draw_text_rgba(buf, buf_w, buf_h, x, y, text, px, *color);
            if selected {
                let w = text_renderer.measure_width(text, px).max(20.0);
                stroke_selection_outline(buf, buf_w, buf_h, x - 3.0, y - 3.0, w + 6.0, px * 1.3 + 6.0);
            }
        }
    }
}

pub fn apply_mosaic(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x0: u32,
    y0: u32,
    rw: u32,
    rh: u32,
    block: u32,
) {
    let b = block.max(2);
    let x_end = (x0 + rw).min(buf_w);
    let y_end = (y0 + rh).min(buf_h);

    let mut by = y0;
    while by < y_end {
        let bh = b.min(y_end - by);
        let mut bx = x0;
        while bx < x_end {
            let bw = b.min(x_end - bx);
            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for py in by..(by + bh) {
                for px in bx..(bx + bw) {
                    let idx = (py * buf_w + px) as usize * 4;
                    sum[0] += buf[idx] as u64;
                    sum[1] += buf[idx + 1] as u64;
                    sum[2] += buf[idx + 2] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let avg = [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                ];
                for py in by..(by + bh) {
                    for px in bx..(bx + bw) {
                        let idx = (py * buf_w + px) as usize * 4;
                        buf[idx] = avg[0];
                        buf[idx + 1] = avg[1];
                        buf[idx + 2] = avg[2];
                        buf[idx + 3] = 255;
                    }
                }
            }
            bx += b;
        }
        by += b;
    }
}

pub fn apply_box_blur(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x0: u32,
    y0: u32,
    rw: u32,
    rh: u32,
    radius: u32,
) {
    let r = radius.clamp(1, 14) as i32;
    let x_end = (x0 + rw).min(buf_w);
    let y_end = (y0 + rh).min(buf_h);
    if x_end <= x0 || y_end <= y0 {
        return;
    }

    let snapshot = buf.to_vec();
    for py in y0..y_end {
        for px in x0..x_end {
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            let sy0 = (py as i32 - r).max(0) as u32;
            let sy1 = (py as i32 + r).min(buf_h as i32 - 1) as u32;
            let sx0 = (px as i32 - r).max(0) as u32;
            let sx1 = (px as i32 + r).min(buf_w as i32 - 1) as u32;
            let step = (r as u32 / 2).max(1);

            let mut sy = sy0;
            while sy <= sy1 {
                let mut sx = sx0;
                while sx <= sx1 {
                    let sidx = (sy * buf_w + sx) as usize * 4;
                    sum[0] += snapshot[sidx] as u32;
                    sum[1] += snapshot[sidx + 1] as u32;
                    sum[2] += snapshot[sidx + 2] as u32;
                    count += 1;
                    sx += step;
                }
                sy += step;
            }
            if count > 0 {
                let didx = (py * buf_w + px) as usize * 4;
                buf[didx] = (sum[0] / count) as u8;
                buf[didx + 1] = (sum[1] / count) as u8;
                buf[didx + 2] = (sum[2] / count) as u8;
                buf[didx + 3] = 255;
            }
        }
    }
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    if r <= 0.1 {
        pb.push_rect(tiny_skia::Rect::from_xywh(x, y, w.max(0.1), h.max(0.1))?);
        return pb.finish();
    }
    let k = 0.552_284_8_f32 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<tiny_skia::Path> {
    if rx <= 0.1 || ry <= 0.1 {
        return None;
    }
    let kx = rx * 0.552_284_8;
    let ky = ry * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(cx + rx, cy);
    pb.cubic_to(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
    pb.cubic_to(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
    pb.cubic_to(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
    pb.cubic_to(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
    pb.close();
    pb.finish()
}

fn stroke_selection_outline(buf: &mut [u8], buf_w: u32, buf_h: u32, x: f32, y: f32, w: f32, h: f32) {
    let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
    if let Some(path) = rounded_rect_path(x, y, w, h, 3.0) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(96, 165, 250, 220));
        let stroke = Stroke { width: 1.5, ..Stroke::default() };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

#[inline]
pub fn to_color(c: [u8; 4], alpha_mul: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], (c[3] as f32 * alpha_mul).clamp(0.0, 255.0) as u8)
}

/// Convert RGBA8 pixel bytes into `softbuffer` ARGB (`0x00RRGGBB`) u32 pixels.
pub fn rgba_to_softbuffer_u32(rgba: &[u8], out: &mut [u32]) {
    let count = (rgba.len() / 4).min(out.len());
    for i in 0..count {
        let r = rgba[i * 4] as u32;
        let g = rgba[i * 4 + 1] as u32;
        let b = rgba[i * 4 + 2] as u32;
        out[i] = (r << 16) | (g << 8) | b;
    }
}
