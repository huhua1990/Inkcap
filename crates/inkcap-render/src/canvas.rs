use inkcap_core::{Annotation, Point, Rect, SceneGraph};
use tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use crate::font::TextRenderer;

mod effects;
mod privacy;
#[cfg(test)]
mod effects_tests;
pub(crate) use effects::View;
pub(crate) use privacy::apply_privacy;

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
    let view = View {
        width: buf_w,
        height: buf_h,
        origin_x,
        origin_y,
        scale,
    };
    view.render(buf, scene, draft, text_renderer);
    if let Some(selected) = scene.selected_index.and_then(|i| scene.items().get(i)) {
        draw_selection(
            buf,
            buf_w,
            buf_h,
            origin_x,
            origin_y,
            scale,
            selected,
            text_renderer,
        );
    }
}

/// Paint only document content. Selection and drafts belong to the interactive view.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_committed_rgba(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    scene: &SceneGraph,
    text_renderer: &TextRenderer,
) {
    let view = View {
        width: buf_w,
        height: buf_h,
        origin_x,
        origin_y,
        scale,
    };
    view.render(buf, scene, None, text_renderer);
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
    let view = View {
        width: buf_w,
        height: buf_h,
        origin_x,
        origin_y,
        scale,
    };
    view.render(buf, &SceneGraph::new(), Some(ann), text_renderer);
    if selected {
        draw_selection(
            buf,
            buf_w,
            buf_h,
            origin_x,
            origin_y,
            scale,
            ann,
            text_renderer,
        );
    }
}

fn draw_vector(buf: &mut [u8], view: View, ann: &Annotation, text_renderer: &TextRenderer) {
    let View {
        width: buf_w,
        height: buf_h,
        origin_x,
        origin_y,
        scale,
    } = view;
    let s = scale as f32;
    let map_x = |lx: f64| ((lx - origin_x) * scale) as f32;
    let map_y = |ly: f64| ((ly - origin_y) * scale) as f32;

    match ann {
        Annotation::Solid { .. } | Annotation::Blur { .. } | Annotation::Mosaic { .. }
        | Annotation::Lens { .. } | Annotation::Spotlight { .. } => {}
        Annotation::Bubble { pos, tip, text, color, size } => {
            view.bubble(buf, *pos, *tip, text, *color, size.font_size(), text_renderer);
        }
        Annotation::Filled { rect, ellipse, color, fill, size } => {
            let Some(path) = effects::shape(view.map(*rect), *ellipse) else { return; };
            let Some(mut pixmap) = PixmapMut::from_bytes(buf, buf_w, buf_h) else { return; };
            let mut paint = Paint::default();
            if fill[3] != 0 {
                paint.set_color(to_color(*fill, 1.0));
                pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
            paint.set_color(to_color(*color, 1.0));
            let stroke = Stroke { width: size.line_width() * s, line_join: LineJoin::Round, ..Stroke::default() };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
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
        }
        Annotation::Arrow { start, end, color, size }
        | Annotation::Curve { start, end, color, size, .. } => {
            let (control, double) = match ann {
                Annotation::Curve { control, double, .. } => (*control, *double),
                _ => (None, false),
            };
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
            if let Some(p) = control {
                pb.quad_to(map_x(p.x), map_y(p.y), ex, ey);
            } else {
                pb.line_to(ex, ey);
            }
            if let Some(path) = pb.finish() {
                let stroke = Stroke {
                    width: lw,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }

            let mut arrowhead = |tip: Point, opposite: Point| {
                let from = control.filter(|p| *p != tip).unwrap_or(opposite);
                if from == tip { return; }
                let ang = (tip.y - from.y).atan2(tip.x - from.x) as f32;
                let head = 9.0 * lw / size.preset().line_width() + lw * 2.2;
                let (x, y) = (map_x(tip.x), map_y(tip.y));
                let mut pb = PathBuilder::new();
                pb.move_to(x, y);
                for angle in [ang - 0.45, ang + 0.45] {
                    pb.line_to(x - head * angle.cos(), y - head * angle.sin());
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
                }
            };
            arrowhead(*end, *start);
            if double {
                arrowhead(*start, *end);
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
                (r * 1.15).min(2.7 * r / label.len() as f32),
                [255, 255, 255, 255],
            );
        }
        Annotation::Text { pos, text, color, size } => {
            let px = size.font_size() * s;
            let x = map_x(pos.x);
            let y = map_y(pos.y);
            // Soft dark outline for legibility on light/dark backgrounds alike.
            for (row, line) in text.lines().enumerate() {
                let top = y + row as f32 * px * 1.4;
                text_renderer.draw_text_rgba(buf, buf_w, buf_h, x + s, top + s, line, px, [0, 0, 0, 150]);
                text_renderer.draw_text_rgba(buf, buf_w, buf_h, x, top, line, px, *color);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_selection(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    ann: &Annotation,
    text: &TextRenderer,
) {
    let (bounds, pad) = match ann {
        Annotation::Solid { rect } | Annotation::Mosaic { rect, .. } | Annotation::Blur { rect, .. } => (rect.normalized(), 0.0),
        Annotation::Lens { mirror: rect, .. } | Annotation::Spotlight { rect, .. }
        | Annotation::Filled { rect, .. } | Annotation::Rect { rect, .. } | Annotation::Ellipse { rect, .. } => {
            (rect.normalized(), 3.0)
        }
        Annotation::Curve { start, end, control, .. } => {
            (freehand_bounds(&[*start, *end, control.unwrap_or(*start)]).unwrap(), 4.0)
        }
        Annotation::Bubble { pos, text: label, size, .. } => {
            (effects::bubble_rect(*pos, label, size.font_size(), text), 3.0)
        }
        Annotation::Arrow { start, end, .. } => (Rect::from_points(*start, *end), 4.0),
        Annotation::Step { center, size, .. } => {
            let r = size.step_radius() as f64;
            (Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0), 3.0)
        }
        Annotation::Text {
            pos,
            text: label,
            size,
            ..
        } => {
            let w = label.lines().map(|line| text.measure_width(line, size.font_size())).fold(20.0, f32::max);
            (
                Rect::new(pos.x, pos.y, w as f64, size.font_size() as f64 * 1.4 * label.lines().count().max(1) as f64),
                3.0,
            )
        }
        Annotation::Freehand { points, .. } => {
            let Some(bounds) = freehand_bounds(points) else {
                return;
            };
            (bounds, 4.0)
        }
    };
    stroke_selection_outline(
        buf,
        buf_w,
        buf_h,
        ((bounds.x - origin_x) * scale) as f32 - pad,
        ((bounds.y - origin_y) * scale) as f32 - pad,
        (bounds.w * scale) as f32 + pad * 2.0,
        (bounds.h * scale) as f32 + pad * 2.0,
    );
}

pub(crate) fn freehand_bounds(points: &[Point]) -> Option<Rect> {
    let mut low = *points.first()?;
    let mut high = low;
    for point in points {
        low.x = low.x.min(point.x);
        low.y = low.y.min(point.y);
        high.x = high.x.max(point.x);
        high.y = high.y.max(point.y);
    }
    Some(Rect::from_points(low, high))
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
    mosaic_blocks(
        buf,
        buf_w,
        x0 as i64,
        y0 as i64,
        x0.saturating_add(rw).min(buf_w),
        y0.saturating_add(rh).min(buf_h),
        block.max(2),
    );
}

// Anchor the grid to the annotation even when the viewport starts mid-block.
fn mosaic_blocks(
    buf: &mut [u8],
    stride: u32,
    left: i64,
    top: i64,
    right: u32,
    bottom: u32,
    block: u32,
) {
    let first = |start: i64| {
        if start < 0 {
            start % block as i64
        } else {
            start
        }
    };
    for by in (first(top)..bottom as i64).step_by(block as usize) {
        let y0 = by.max(0) as usize;
        let y1 = (by + block as i64).min(bottom as i64) as usize;
        for bx in (first(left)..right as i64).step_by(block as usize) {
            let x0 = bx.max(0) as usize;
            let x1 = (bx + block as i64).min(right as i64) as usize;
            let count = (x1 - x0) * (y1 - y0);
            if count == 0 {
                continue;
            }
            let mut sum = [0usize; 3];
            let row = |y: usize| (y * stride as usize + x0) * 4..(y * stride as usize + x1) * 4;
            for y in y0..y1 {
                for pixel in buf[row(y)].chunks_exact(4) {
                    for c in 0..3 {
                        sum[c] += pixel[c] as usize;
                    }
                }
            }
            let [r, g, b] = sum.map(|total| (total / count) as u8);
            for y in y0..y1 {
                for pixel in buf[row(y)].chunks_exact_mut(4) {
                    pixel.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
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
    let x_end = x0.saturating_add(rw).min(buf_w);
    let y_end = y0.saturating_add(rh).min(buf_h);
    if x_end <= x0 || y_end <= y0 {
        return;
    }

    // Keep a ring of horizontal sums. Each source row is read before writing
    // over it, including the halo on all four sides of the mask.
    let r = radius.clamp(1, 64);
    let width = (x_end - x0) as usize;
    let diameter = 2 * r + 1;
    let mut rows = vec![[0u16; 3]; width * diameter as usize];
    let mut totals = vec![[0u32; 3]; width];
    let mut next_y = y0.saturating_sub(r);
    for y in y0..y_end {
        let top = y.saturating_sub(r);
        let bottom = (y + r + 1).min(buf_h);
        if y > y0 && y > r {
            let offset = ((top - 1) % diameter) as usize * width;
            for (total, old) in totals.iter_mut().zip(&rows[offset..]) {
                for c in 0..3 {
                    total[c] -= old[c] as u32;
                }
            }
        }
        while next_y < bottom {
            let offset = (next_y % diameter) as usize * width;
            let src = &buf[(next_y as usize * buf_w as usize * 4)..];
            let mut sum = [0u16; 3];
            let mut next_x = x0.saturating_sub(r);
            for (i, x) in (x0..x_end).enumerate() {
                while next_x < (x + r + 1).min(buf_w) {
                    for c in 0..3 {
                        sum[c] += src[next_x as usize * 4 + c] as u16;
                    }
                    next_x += 1;
                }
                rows[offset + i] = sum;
                for c in 0..3 {
                    totals[i][c] += sum[c] as u32;
                    if x >= r {
                        sum[c] -= src[(x - r) as usize * 4 + c] as u16;
                    }
                }
            }
            next_y += 1;
        }
        let start = (y as usize * buf_w as usize + x0 as usize) * 4;
        for (i, pixel) in buf[start..].chunks_exact_mut(4).take(width).enumerate() {
            let x = x0 + i as u32;
            let count = (bottom - top) * ((x + r + 1).min(buf_w) - x.saturating_sub(r));
            for c in 0..3 {
                pixel[c] = (totals[i][c] / count) as u8;
            }
            pixel[3] = 255;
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
    for (pixel, dest) in rgba.chunks_exact(4).zip(out.iter_mut()) {
        *dest = u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_matches_box_average_with_halo_and_clipped_edges() {
        let (w, h) = (23u32, 19u32);
        let src: Vec<u8> = (0..w * h * 4).map(|i| (i * 47) as u8).collect();
        for (x, y, rw, rh, r) in [(5, 4, 12, 13, 2), (0, 0, 9, 11, 5), (17, 8, 20, 20, 9)] {
            let mut expected = src.clone();
            for py in y..h.min(y + rh) {
                for px in x..w.min(x + rw) {
                    let mut sum = [0u32; 3];
                    let mut count = 0;
                    for sy in py.saturating_sub(r)..h.min(py + r + 1) {
                        for sx in px.saturating_sub(r)..w.min(px + r + 1) {
                            for c in 0..3 {
                                sum[c] += src[((sy * w + sx) * 4) as usize + c] as u32;
                            }
                            count += 1;
                        }
                    }
                    let off = ((py * w + px) * 4) as usize;
                    for c in 0..3 {
                        expected[off + c] = (sum[c] / count) as u8;
                    }
                    expected[off + 3] = 255;
                }
            }
            let mut actual = src.clone();
            apply_box_blur(&mut actual, w, h, x, y, rw, rh, r);
            assert!(actual == expected);
        }
    }
}
