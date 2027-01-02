use super::{
    apply_privacy, draw_vector, ellipse_path, rounded_rect_path, to_color, Annotation, Color,
    Paint, PathBuilder, PixmapMut, Point, Rect, SceneGraph, Stroke, TextRenderer, Transform,
};
use tiny_skia::{FillRule, Mask, Path};

#[derive(Clone, Copy)]
pub(crate) struct View {
    pub width: u32,
    pub height: u32,
    pub origin_x: f64,
    pub origin_y: f64,
    pub scale: f64,
}

impl View {
    pub(super) fn map(self, rect: Rect) -> Rect {
        let r = rect.normalized();
        Rect::new(
            (r.x - self.origin_x) * self.scale,
            (r.y - self.origin_y) * self.scale,
            r.w * self.scale,
            r.h * self.scale,
        )
    }

    pub(super) fn render(
        self,
        buf: &mut [u8],
        scene: &SceneGraph,
        draft: Option<&Annotation>,
        text: &TextRenderer,
    ) {
        let items = scene.items().iter().chain(draft);
        apply_privacy(buf, self, items.clone());
        // All lenses sample one immutable, sanitized layer, even when mirrors overlap.
        let samples = items
            .clone()
            .any(|a| matches!(a, Annotation::Lens { .. }))
            .then(|| buf.to_vec());
        self.paint_layers(
            buf,
            items,
            samples.as_deref().map(|base| (base, self)),
            text,
        );
    }

    /// Both the destination and the optional lens source have already been masked.
    /// The editor may supply a native-resolution source for a zoomed viewport.
    pub(crate) fn paint_layers<'a>(
        self,
        buf: &mut [u8],
        items: impl Iterator<Item = &'a Annotation> + Clone,
        samples: Option<(&[u8], View)>,
        text: &TextRenderer,
    ) {
        self.spotlights(buf, items.clone());
        for item in items {
            match item {
                Annotation::Lens {
                    source,
                    mirror,
                    round,
                } => {
                    if let Some((base, native)) = samples {
                        self.lens(buf, base, native, *source, self.map(*mirror), *round);
                    }
                }
                _ => draw_vector(buf, self, item, text),
            }
        }
    }

    fn spotlights<'a>(self, buf: &mut [u8], items: impl Iterator<Item = &'a Annotation>) {
        let mut holes = None;
        let mut dim = 0;
        for item in items {
            let Annotation::Spotlight {
                rect,
                ellipse,
                opacity,
            } = item
            else {
                continue;
            };
            let rect = self.map(*rect);
            if rect.is_empty() || *opacity == 0 {
                continue;
            }
            let Some(path) = shape(rect, *ellipse) else {
                continue;
            };
            if holes.is_none() {
                holes = Mask::new(self.width, self.height);
            }
            if let Some(mask) = &mut holes {
                mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                dim = dim.max(*opacity);
            }
        }
        let Some(mut mask) = holes else { return };
        mask.invert();
        let Some(mut target) = PixmapMut::from_bytes(buf, self.width, self.height) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, dim);
        if let Some(bounds) =
            tiny_skia::Rect::from_xywh(0., 0., self.width as f32, self.height as f32)
        {
            target.fill_rect(bounds, &paint, Transform::identity(), Some(&mask));
        }
    }

    fn lens(
        self,
        buf: &mut [u8],
        base: &[u8],
        native: View,
        source: Rect,
        mirror: Rect,
        round: bool,
    ) {
        let sample = native.map(source);
        let source = self.map(source);
        if source.is_empty() || mirror.is_empty() {
            return;
        }
        let Some(outline) = shape(mirror, round) else {
            return;
        };
        let s = self.scale as f32;
        if source.intersect(mirror).is_none() {
            let Some(mut target) = PixmapMut::from_bytes(buf, self.width, self.height) else {
                return;
            };
            let mut line = PathBuilder::new();
            let a = boundary(source, mirror, round);
            let b = boundary(mirror, source, round);
            line.move_to(a.x as f32, a.y as f32);
            line.line_to(b.x as f32, b.y as f32);
            if let Some(path) = line.finish() {
                rim(&mut target, &path, s * 0.65);
            }
            if let Some(path) = shape(source, round) {
                rim(&mut target, &path, s * 0.65);
            }
        }

        // Map pixel centers before clipping, so a partial mirror keeps its zoom.
        let right = (mirror.right().ceil() as u32).min(self.width);
        let bottom = (mirror.bottom().ceil() as u32).min(self.height);
        for y in mirror.y.floor() as u32..bottom {
            let v = (y as f64 + 0.5 - mirror.y) / mirror.h;
            let sy = (sample.y + v * sample.h).floor();
            if sy < 0. || sy >= native.height as f64 {
                continue;
            }
            for x in mirror.x.floor() as u32..right {
                let u = (x as f64 + 0.5 - mirror.x) / mirror.w;
                if round && (u - 0.5).powi(2) + (v - 0.5).powi(2) > 0.25 {
                    continue;
                }
                let sx = (sample.x + u * sample.w).floor();
                if sx < 0. || sx >= native.width as f64 {
                    continue;
                }
                let from = (sy as usize * native.width as usize + sx as usize) * 4;
                let to = (y as usize * self.width as usize + x as usize) * 4;
                buf[to..to + 4].copy_from_slice(&base[from..from + 4]);
            }
        }
        if let Some(mut target) = PixmapMut::from_bytes(buf, self.width, self.height) {
            rim(&mut target, &outline, s);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn bubble(
        self,
        buf: &mut [u8],
        pos: Point,
        tip: Point,
        label: &str,
        color: [u8; 4],
        em: f32,
        text: &TextRenderer,
    ) {
        let rect = self.map(bubble_rect(pos, label, em, text));
        let px = em * self.scale as f32;
        let x = rect.x as f32;
        let y = rect.y as f32;
        let Some(mut body) = rounded_rect_path(x, y, rect.w as f32, rect.h as f32, px * 0.42)
        else {
            return;
        };
        let tip = Point::new(
            (tip.x - self.origin_x) * self.scale,
            (tip.y - self.origin_y) * self.scale,
        );
        if !rect.contains(tip) {
            let cx = x + rect.w as f32 * 0.5;
            let cy = y + rect.h as f32 * 0.5;
            let angle = (tip.y as f32 - cy).atan2(tip.x as f32 - cx);
            let dx = -angle.sin() * px * 0.58;
            let dy = angle.cos() * px * 0.58;
            let mut path = PathBuilder::new();
            path.push_path(&body);
            path.move_to(cx - dx, cy - dy);
            path.line_to(tip.x as f32, tip.y as f32);
            path.line_to(cx + dx, cy + dy);
            path.close();
            let Some(joined) = path.finish() else { return };
            body = joined;
        }
        let Some(mut target) = PixmapMut::from_bytes(buf, self.width, self.height) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color, 1.0));
        target.fill_path(
            &body,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let [r, g, b, _] = color;
        let lightness = 299 * r as u32 + 587 * g as u32 + 114 * b as u32;
        let ink = if lightness > 145000 {
            [20, 20, 24, 255]
        } else {
            [255; 4]
        };
        for (i, line) in label.lines().enumerate() {
            text.draw_text_rgba(
                buf,
                self.width,
                self.height,
                x + px * 0.5,
                y + px * (0.35 + i as f32 * 1.3),
                line,
                px,
                ink,
            );
        }
    }
}

pub(super) fn bubble_rect(pos: Point, label: &str, em: f32, text: &TextRenderer) -> Rect {
    let width = label
        .lines()
        .map(|line| text.measure_width(line, em))
        .fold(em, f32::max);
    let height = em * (0.5 + 1.3 * label.lines().count().max(1) as f32);
    Rect::new(
        pos.x - em as f64 * 0.5,
        pos.y - em as f64 * 0.35,
        (width + em) as f64,
        height as f64,
    )
}

pub(super) fn shape(r: Rect, ellipse: bool) -> Option<Path> {
    let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    if ellipse {
        ellipse_path(x + w * 0.5, y + h * 0.5, w * 0.5, h * 0.5)
    } else {
        rounded_rect_path(x, y, w, h, 0.)
    }
}

// Intersect the center-to-center ray with the actual edge of each lens.
fn boundary(r: Rect, other: Rect, round: bool) -> Point {
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let dx = other.x + other.w * 0.5 - cx;
    let dy = other.y + other.h * 0.5 - cy;
    let u = dx.abs() / r.w;
    let v = dy.abs() / r.h;
    let factor = 0.5 / if round { u.hypot(v) } else { u.max(v) };
    Point::new(cx + dx * factor, cy + dy * factor)
}

fn rim(target: &mut PixmapMut, path: &Path, scale: f32) {
    let mut paint = Paint::default();
    for (width, color) in [(4., Color::from_rgba8(20, 24, 32, 200)), (2., Color::WHITE)] {
        paint.set_color(color);
        let stroke = Stroke {
            width: width * scale,
            ..Stroke::default()
        };
        target.stroke_path(path, &paint, &stroke, Transform::identity(), None);
    }
}
