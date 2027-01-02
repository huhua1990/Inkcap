use inkcap_core::ToolKind;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use crate::canvas::{ellipse_path, rounded_rect_path};

/// Crisp vector icon set drawn purely with `tiny-skia` paths (zero Unicode glyph fallbacks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Rect,
    Ellipse,
    Arrow,
    Curve,
    DoubleArrow,
    Bubble,
    Lens,
    Spotlight,
    Rotate(bool),
    Pen,
    Highlighter,
    Mosaic,
    Blur,
    Text,
    Step,
    Undo,
    Redo,
    Pin,
    Ocr,
    SparkleAi,
    Save,
    Copy,
    Edit,
    Trash,
    #[cfg(feature = "lan-share")]
    Share,
    FloppySave,
    OcrAFrame,
    SelectPointer,
    CloseX,
    PencilEdit,
    RecordDot,
    FullscreenFrame,
    Speaker,
    SpeakerOff,
    Mic,
    MicOff,
    MonitorScreen,
    AreaDash,
    Gear,
    Clipboard,
}

impl From<ToolKind> for IconKind {
    fn from(t: ToolKind) -> Self {
        match t {
            ToolKind::Shape => IconKind::Rect,
            ToolKind::Arrow => IconKind::Arrow,
            ToolKind::Pen => IconKind::Pen,
            ToolKind::Privacy => IconKind::Mosaic,
            ToolKind::Text => IconKind::Text,
            ToolKind::Step => IconKind::Step,
            ToolKind::Lens => IconKind::Lens,
            ToolKind::Spotlight => IconKind::Spotlight,
        }
    }
}

/// Draw a centered anti-aliased vector icon at `(cx, cy)` with pixel size `size` (e.g. `14.0 * scale`).
pub fn draw_icon(
    buf: &mut [u8],
    pw: u32,
    ph: u32,
    cx: f32,
    cy: f32,
    size: f32,
    icon: IconKind,
    col: [u8; 4],
) {
    let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) else {
        return;
    };
    let u = size / 16.0;
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(col[0], col[1], col[2], col[3]));
    paint.anti_alias = true;

    let stroke = Stroke {
        width: (1.18 * u).max(0.95),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let stroke_path = |pm: &mut PixmapMut<'_>, pb: PathBuilder, st: &Stroke| {
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, st, Transform::identity(), None);
        }
    };

    match icon {
        #[cfg(feature = "lan-share")]
        IconKind::Share => {
            let mut path = PathBuilder::new();
            path.move_to(cx - 6.5 * u, cy - 1.0 * u);
            path.line_to(cx + 6.5 * u, cy - 6.5 * u);
            path.line_to(cx + 1.0 * u, cy + 6.5 * u);
            path.line_to(cx - 1.0 * u, cy + u);
            path.close();
            path.move_to(cx - u, cy + u);
            path.line_to(cx + 6.5 * u, cy - 6.5 * u);
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Rect => {
            if let Some(p) = rounded_rect_path(cx - 6.0 * u, cy - 4.8 * u, 12.0 * u, 9.6 * u, 2.0 * u) {
                pixmap.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
            }
        }
        IconKind::Ellipse => {
            if let Some(p) = ellipse_path(cx, cy, 6.0 * u, 4.6 * u) {
                pixmap.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
            }
        }
        IconKind::Lens => {
            let mut path = PathBuilder::new();
            path.push_circle(cx - u, cy - u, 5.0 * u);
            path.move_to(cx + 2.6 * u, cy + 2.6 * u);
            path.line_to(cx + 6.5 * u, cy + 6.5 * u);
            path.move_to(cx - 3.2 * u, cy - u);
            path.line_to(cx + 1.2 * u, cy - u);
            path.move_to(cx - u, cy - 3.2 * u);
            path.line_to(cx - u, cy + 1.2 * u);
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Spotlight => {
            let mut path = PathBuilder::new();
            path.push_circle(cx, cy, 4.0 * u);
            for (dx, dy) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
                path.move_to(cx + dx * 5.7 * u, cy + dy * 5.7 * u);
                path.line_to(cx + dx * 7.2 * u, cy + dy * 7.2 * u);
            }
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Rotate(clockwise) => {
            let d = if clockwise { u } else { -u };
            let mut path = PathBuilder::new();
            path.move_to(cx + 5.6 * d, cy + u);
            path.cubic_to(cx + 4.0 * d, cy + 9.0 * u, cx - 6.0 * d, cy + 7.0 * u, cx - 6.0 * d, cy);
            path.cubic_to(cx - 6.0 * d, cy - 6.5 * u, cx + d, cy - 8.0 * u, cx + 5.5 * d, cy - 3.0 * u);
            path.move_to(cx + 5.5 * d, cy - 6.8 * u);
            path.line_to(cx + 5.5 * d, cy - 3.0 * u);
            path.line_to(cx + 1.7 * d, cy - 3.0 * u);
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Curve => {
            let mut path = PathBuilder::new();
            path.move_to(cx - 6.0 * u, cy + 5.0 * u);
            path.quad_to(cx - 5.0 * u, cy - 4.0 * u, cx + 6.0 * u, cy - 3.0 * u);
            path.move_to(cx + 3.0 * u, cy - 6.0 * u);
            path.line_to(cx + 6.0 * u, cy - 3.0 * u);
            path.line_to(cx + 3.0 * u, cy);
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::DoubleArrow => {
            let mut path = PathBuilder::new();
            path.move_to(cx - 6.5 * u, cy);
            path.line_to(cx + 6.5 * u, cy);
            for d in [-u, u] {
                path.move_to(cx + 3.0 * d, cy - 3.5 * u);
                path.line_to(cx + 6.5 * d, cy);
                path.line_to(cx + 3.0 * d, cy + 3.5 * u);
            }
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Bubble => {
            let mut path = PathBuilder::new();
            path.move_to(cx - 6.5 * u, cy - 5.0 * u);
            path.line_to(cx + 6.5 * u, cy - 5.0 * u);
            path.line_to(cx + 6.5 * u, cy + 3.5 * u);
            path.line_to(cx, cy + 3.5 * u);
            path.line_to(cx - 4.0 * u, cy + 6.5 * u);
            path.line_to(cx - 4.0 * u, cy + 3.5 * u);
            path.line_to(cx - 6.5 * u, cy + 3.5 * u);
            path.close();
            path.move_to(cx - 3.0 * u, cy - u);
            path.line_to(cx + 3.0 * u, cy - u);
            stroke_path(&mut pixmap, path, &stroke);
        }
        IconKind::Arrow => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.2 * u, cy + 5.2 * u);
            pb.line_to(cx + 5.2 * u, cy - 5.2 * u);
            pb.move_to(cx + 0.6 * u, cy - 5.2 * u);
            pb.line_to(cx + 5.2 * u, cy - 5.2 * u);
            pb.line_to(cx + 5.2 * u, cy - 0.6 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Pen => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.5 * u, cy + 5.2 * u);
            pb.line_to(cx - 4.5 * u, cy + 1.8 * u);
            pb.line_to(cx + 3.0 * u, cy - 5.7 * u);
            pb.line_to(cx + 5.8 * u, cy - 2.9 * u);
            pb.line_to(cx - 1.7 * u, cy + 4.6 * u);
            pb.close();
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Highlighter => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.5 * u, cy + 5.5 * u);
            pb.line_to(cx + 5.5 * u, cy + 5.5 * u);
            let thick = Stroke {
                width: (1.45 * u).max(1.05),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            stroke_path(&mut pixmap, pb, &thick);

            let mut nib = PathBuilder::new();
            nib.move_to(cx - 3.6 * u, cy + 2.8 * u);
            nib.line_to(cx + 2.2 * u, cy - 5.2 * u);
            nib.line_to(cx + 5.2 * u, cy - 3.0 * u);
            nib.line_to(cx - 0.6 * u, cy + 4.4 * u);
            nib.close();
            stroke_path(&mut pixmap, nib, &stroke);
        }
        IconKind::Mosaic => {
            let sz = 3.0 * u;
            for r in 0..3 {
                for c in 0..3 {
                    if (r + c) % 2 == 0 {
                        if let Some(rect) = tiny_skia::Rect::from_xywh(
                            cx - 4.5 * u + c as f32 * sz,
                            cy - 4.5 * u + r as f32 * sz,
                            sz,
                            sz,
                        ) {
                            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                        }
                    }
                }
            }
            if let Some(p) = rounded_rect_path(cx - 5.6 * u, cy - 5.6 * u, 11.2 * u, 11.2 * u, 1.8 * u) {
                pixmap.stroke_path(&p, &paint, &Stroke { width: (0.95 * u).max(0.85), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }, Transform::identity(), None);
            }
        }
        IconKind::Blur => {
            // Concentric droplet/focus rings
            if let Some(c1) = ellipse_path(cx, cy, 5.8 * u, 5.8 * u) {
                pixmap.stroke_path(&c1, &paint, &Stroke { width: (1.05 * u).max(0.9), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }, Transform::identity(), None);
            }
            if let Some(c2) = ellipse_path(cx, cy, 3.0 * u, 3.0 * u) {
                pixmap.fill_path(&c2, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Text => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.2 * u, cy - 5.2 * u);
            pb.line_to(cx + 5.2 * u, cy - 5.2 * u);
            pb.move_to(cx, cy - 5.2 * u);
            pb.line_to(cx, cy + 5.6 * u);
            pb.move_to(cx - 2.4 * u, cy + 5.6 * u);
            pb.line_to(cx + 2.4 * u, cy + 5.6 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Step => {
            if let Some(c) = ellipse_path(cx, cy, 6.2 * u, 6.2 * u) {
                pixmap.stroke_path(&c, &paint, &stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 1.3 * u, cy - 1.8 * u);
            pb.line_to(cx + 0.3 * u, cy - 3.2 * u);
            pb.line_to(cx + 0.3 * u, cy + 3.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Undo => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.4 * u, cy - 1.4 * u);
            pb.line_to(cx + 1.1 * u, cy - 1.4 * u);
            pb.cubic_to(cx + 5.2 * u, cy - 1.4 * u, cx + 5.2 * u, cy + 4.2 * u, cx + 1.1 * u, cy + 4.2 * u);
            pb.line_to(cx - 2.2 * u, cy + 4.2 * u);
            pb.move_to(cx - 2.6 * u, cy - 4.2 * u);
            pb.line_to(cx - 5.4 * u, cy - 1.4 * u);
            pb.line_to(cx - 2.6 * u, cy + 1.4 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Redo => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx + 5.4 * u, cy - 1.4 * u);
            pb.line_to(cx - 1.1 * u, cy - 1.4 * u);
            pb.cubic_to(cx - 5.2 * u, cy - 1.4 * u, cx - 5.2 * u, cy + 4.2 * u, cx - 1.1 * u, cy + 4.2 * u);
            pb.line_to(cx + 2.2 * u, cy + 4.2 * u);
            pb.move_to(cx + 2.6 * u, cy - 4.2 * u);
            pb.line_to(cx + 5.4 * u, cy - 1.4 * u);
            pb.line_to(cx + 2.6 * u, cy + 1.4 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Pin => {
            // Clean vertical pushpin silhouette
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 3.6 * u, cy - 5.2 * u);
            pb.line_to(cx + 3.6 * u, cy - 5.2 * u);
            pb.move_to(cx - 2.4 * u, cy - 5.2 * u);
            pb.line_to(cx - 2.8 * u, cy - 0.5 * u);
            pb.line_to(cx - 5.0 * u, cy + 1.4 * u);
            pb.line_to(cx + 5.0 * u, cy + 1.4 * u);
            pb.line_to(cx + 2.8 * u, cy - 0.5 * u);
            pb.line_to(cx + 2.4 * u, cy - 5.2 * u);
            pb.move_to(cx, cy + 1.4 * u);
            pb.line_to(cx, cy + 6.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Ocr => {
            // Viewfinder brackets + scan line
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 6.0 * u, cy - 2.6 * u);
            pb.line_to(cx - 6.0 * u, cy - 5.6 * u);
            pb.line_to(cx - 2.6 * u, cy - 5.6 * u);
            pb.move_to(cx + 2.6 * u, cy - 5.6 * u);
            pb.line_to(cx + 6.0 * u, cy - 5.6 * u);
            pb.line_to(cx + 6.0 * u, cy - 2.6 * u);
            pb.move_to(cx + 6.0 * u, cy + 2.6 * u);
            pb.line_to(cx + 6.0 * u, cy + 5.6 * u);
            pb.line_to(cx + 2.6 * u, cy + 5.6 * u);
            pb.move_to(cx - 2.6 * u, cy + 5.6 * u);
            pb.line_to(cx - 6.0 * u, cy + 5.6 * u);
            pb.line_to(cx - 6.0 * u, cy + 2.6 * u);
            // Horizontal text scan lines inside
            pb.move_to(cx - 3.2 * u, cy - 1.4 * u);
            pb.line_to(cx + 3.2 * u, cy - 1.4 * u);
            pb.move_to(cx - 3.2 * u, cy + 1.6 * u);
            pb.line_to(cx + 1.6 * u, cy + 1.6 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::SparkleAi => {
            // Open-corner thin rounded badge + "AI" monogram + mini top-right sparkle
            let mut frame = PathBuilder::new();
            let l = cx - 6.4 * u;
            let r = cx + 6.4 * u;
            let t = cy - 5.6 * u;
            let b = cy + 5.6 * u;
            let cr = 2.6 * u;
            frame.move_to(cx + 2.1 * u, t);
            frame.line_to(l + cr, t);
            frame.quad_to(l, t, l, t + cr);
            frame.line_to(l, b - cr);
            frame.quad_to(l, b, l + cr, b);
            frame.line_to(r - cr, b);
            frame.quad_to(r, b, r, b - cr);
            frame.line_to(r, cy - 1.4 * u);
            let frame_st = Stroke {
                width: (1.05 * u).max(0.9),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            stroke_path(&mut pixmap, frame, &frame_st);

            // Crisp geometric "AI" monogram centered inside badge
            let mut ai = PathBuilder::new();
            // Letter A (x: -4.1u .. -0.3u, y: -2.4u .. +2.6u)
            ai.move_to(cx - 4.1 * u, cy + 2.6 * u);
            ai.line_to(cx - 2.2 * u, cy - 2.4 * u);
            ai.line_to(cx - 0.3 * u, cy + 2.6 * u);
            ai.move_to(cx - 3.3 * u, cy + 0.8 * u);
            ai.line_to(cx - 1.1 * u, cy + 0.8 * u);
            // Letter I (x: +2.4u, y: -2.4u .. +2.6u)
            ai.move_to(cx + 2.4 * u, cy - 2.4 * u);
            ai.line_to(cx + 2.4 * u, cy + 2.6 * u);
            let ai_st = Stroke {
                width: (1.25 * u).max(1.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            stroke_path(&mut pixmap, ai, &ai_st);

            // Mini 4-point sparkle at open top-right corner
            let sx = cx + 5.2 * u;
            let sy = cy - 4.8 * u;
            let sr = 2.3 * u;
            let mut sp = PathBuilder::new();
            sp.move_to(sx, sy - sr);
            sp.quad_to(sx + 0.32 * u, sy - 0.32 * u, sx + sr, sy);
            sp.quad_to(sx + 0.32 * u, sy + 0.32 * u, sx, sy + sr);
            sp.quad_to(sx - 0.32 * u, sy + 0.32 * u, sx - sr, sy);
            sp.quad_to(sx - 0.32 * u, sy - 0.32 * u, sx, sy - sr);
            sp.close();
            if let Some(p) = sp.finish() {
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Save => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx, cy - 5.8 * u);
            pb.line_to(cx, cy + 2.4 * u);
            pb.move_to(cx - 3.6 * u, cy - 1.0 * u);
            pb.line_to(cx, cy + 2.6 * u);
            pb.line_to(cx + 3.6 * u, cy - 1.0 * u);
            pb.move_to(cx - 5.6 * u, cy + 2.8 * u);
            pb.line_to(cx - 5.6 * u, cy + 5.6 * u);
            pb.line_to(cx + 5.6 * u, cy + 5.6 * u);
            pb.line_to(cx + 5.6 * u, cy + 2.8 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Copy => {
            // Crisp dual overlapping rounded rectangles
            if let Some(front) = rounded_rect_path(cx - 2.4 * u, cy - 2.2 * u, 8.2 * u, 8.2 * u, 1.8 * u) {
                pixmap.stroke_path(&front, &paint, &stroke, Transform::identity(), None);
            }
            let mut back = PathBuilder::new();
            back.move_to(cx - 2.6 * u, cy + 2.8 * u);
            back.line_to(cx - 4.6 * u, cy + 2.8 * u);
            back.cubic_to(cx - 5.4 * u, cy + 2.8 * u, cx - 5.8 * u, cy + 2.3 * u, cx - 5.8 * u, cy + 1.4 * u);
            back.line_to(cx - 5.8 * u, cy - 4.4 * u);
            back.cubic_to(cx - 5.8 * u, cy - 5.3 * u, cx - 5.3 * u, cy - 5.8 * u, cx - 4.4 * u, cy - 5.8 * u);
            back.line_to(cx + 1.4 * u, cy - 5.8 * u);
            back.cubic_to(cx + 2.2 * u, cy - 5.8 * u, cx + 2.7 * u, cy - 5.3 * u, cx + 2.7 * u, cy - 4.4 * u);
            back.line_to(cx + 2.7 * u, cy - 2.6 * u);
            stroke_path(&mut pixmap, back, &stroke);
        }
        IconKind::Edit => {
            // Sliders / edit frame icon (clean Shottr-like annotate trigger)
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.4 * u, cy - 3.2 * u);
            pb.line_to(cx - 2.0 * u, cy - 3.2 * u);
            pb.move_to(cx + 1.4 * u, cy - 3.2 * u);
            pb.line_to(cx + 5.4 * u, cy - 3.2 * u);
            pb.move_to(cx - 5.4 * u, cy + 3.2 * u);
            pb.line_to(cx + 0.2 * u, cy + 3.2 * u);
            pb.move_to(cx + 3.4 * u, cy + 3.2 * u);
            pb.line_to(cx + 5.4 * u, cy + 3.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
            if let Some(c1) = ellipse_path(cx - 0.3 * u, cy - 3.2 * u, 1.9 * u, 1.9 * u) {
                pixmap.stroke_path(&c1, &paint, &stroke, Transform::identity(), None);
            }
            if let Some(c2) = ellipse_path(cx + 1.8 * u, cy + 3.2 * u, 1.9 * u, 1.9 * u) {
                pixmap.stroke_path(&c2, &paint, &stroke, Transform::identity(), None);
            }
        }
        IconKind::Trash => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.6 * u, cy - 3.2 * u);
            pb.line_to(cx + 5.6 * u, cy - 3.2 * u);
            pb.move_to(cx - 2.2 * u, cy - 3.2 * u);
            pb.line_to(cx - 2.2 * u, cy - 5.2 * u);
            pb.line_to(cx + 2.2 * u, cy - 5.2 * u);
            pb.line_to(cx + 2.2 * u, cy - 3.2 * u);
            pb.move_to(cx - 4.0 * u, cy - 3.2 * u);
            pb.line_to(cx - 3.4 * u, cy + 5.4 * u);
            pb.line_to(cx + 3.4 * u, cy + 5.4 * u);
            pb.line_to(cx + 4.0 * u, cy - 3.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::FloppySave => {
            // Classic 3.5" floppy disk icon matching Shottr screenshot 6 & 7
            let mut body = PathBuilder::new();
            body.move_to(cx - 5.6 * u, cy - 5.6 * u);
            body.line_to(cx + 3.2 * u, cy - 5.6 * u);
            body.line_to(cx + 5.6 * u, cy - 3.2 * u);
            body.line_to(cx + 5.6 * u, cy + 5.6 * u);
            body.line_to(cx - 5.6 * u, cy + 5.6 * u);
            body.close();
            stroke_path(&mut pixmap, body, &stroke);

            let mut top_slot = PathBuilder::new();
            top_slot.move_to(cx - 2.8 * u, cy - 5.6 * u);
            top_slot.line_to(cx - 2.8 * u, cy - 1.6 * u);
            top_slot.line_to(cx + 2.0 * u, cy - 1.6 * u);
            top_slot.line_to(cx + 2.0 * u, cy - 5.6 * u);
            stroke_path(&mut pixmap, top_slot, &stroke);

            if let Some(lbl) = rounded_rect_path(cx - 3.4 * u, cy + 1.0 * u, 6.8 * u, 4.6 * u, 0.8 * u) {
                pixmap.stroke_path(&lbl, &paint, &stroke, Transform::identity(), None);
            }
        }
        IconKind::OcrAFrame => {
            // Corner brackets framing a crisp lowercase 'a' (exact Shottr icon)
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 6.0 * u, cy - 2.6 * u);
            pb.line_to(cx - 6.0 * u, cy - 5.8 * u);
            pb.line_to(cx - 2.8 * u, cy - 5.8 * u);
            pb.move_to(cx + 2.8 * u, cy - 5.8 * u);
            pb.line_to(cx + 6.0 * u, cy - 5.8 * u);
            pb.line_to(cx + 6.0 * u, cy - 2.6 * u);
            pb.move_to(cx + 6.0 * u, cy + 2.6 * u);
            pb.line_to(cx + 6.0 * u, cy + 5.8 * u);
            pb.line_to(cx + 2.8 * u, cy + 5.8 * u);
            pb.move_to(cx - 2.8 * u, cy + 5.8 * u);
            pb.line_to(cx - 6.0 * u, cy + 5.8 * u);
            pb.line_to(cx - 6.0 * u, cy + 2.6 * u);
            stroke_path(&mut pixmap, pb, &stroke);

            // Stylized lowercase 'a' inside frame
            if let Some(loop_p) = ellipse_path(cx - 0.5 * u, cy + 1.0 * u, 2.2 * u, 2.0 * u) {
                pixmap.stroke_path(&loop_p, &paint, &stroke, Transform::identity(), None);
            }
            let mut stem = PathBuilder::new();
            stem.move_to(cx - 2.2 * u, cy - 2.2 * u);
            stem.quad_to(cx + 1.8 * u, cy - 3.6 * u, cx + 1.9 * u, cy - 0.6 * u);
            stem.line_to(cx + 2.1 * u, cy + 3.1 * u);
            stroke_path(&mut pixmap, stem, &stroke);
        }
        IconKind::SelectPointer => {
            // Filled pointer triangle + tiny crosshair on right (exact Shottr select icon)
            let mut ptr = PathBuilder::new();
            ptr.move_to(cx - 5.2 * u, cy - 5.8 * u);
            ptr.line_to(cx - 5.2 * u, cy + 5.2 * u);
            ptr.line_to(cx - 2.2 * u, cy + 2.5 * u);
            ptr.line_to(cx + 1.8 * u, cy + 2.3 * u);
            ptr.close();
            if let Some(p) = ptr.finish() {
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let mut plus = PathBuilder::new();
            plus.move_to(cx + 3.6 * u, cy + 0.6 * u);
            plus.line_to(cx + 3.6 * u, cy + 5.4 * u);
            plus.move_to(cx + 1.2 * u, cy + 3.0 * u);
            plus.line_to(cx + 6.0 * u, cy + 3.0 * u);
            let thin = Stroke {
                width: (1.05 * u).max(0.9),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            stroke_path(&mut pixmap, plus, &thin);
        }
        IconKind::CloseX => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 4.4 * u, cy - 4.4 * u);
            pb.line_to(cx + 4.4 * u, cy + 4.4 * u);
            pb.move_to(cx + 4.4 * u, cy - 4.4 * u);
            pb.line_to(cx - 4.4 * u, cy + 4.4 * u);
            let thick = Stroke {
                width: (1.45 * u).max(1.05),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            stroke_path(&mut pixmap, pb, &thick);
        }
        IconKind::PencilEdit => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.4 * u, cy + 5.4 * u);
            pb.line_to(cx - 4.2 * u, cy + 1.5 * u);
            pb.line_to(cx + 2.8 * u, cy - 5.5 * u);
            pb.line_to(cx + 5.5 * u, cy - 2.8 * u);
            pb.line_to(cx - 1.5 * u, cy + 4.2 * u);
            pb.close();
            pb.move_to(cx + 1.2 * u, cy - 3.9 * u);
            pb.line_to(cx + 3.9 * u, cy - 1.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::RecordDot => {
            if let Some(outer) = ellipse_path(cx, cy, 5.8 * u, 5.8 * u) {
                pixmap.stroke_path(&outer, &paint, &stroke, Transform::identity(), None);
            }
            if let Some(inner) = ellipse_path(cx, cy, 2.7 * u, 2.7 * u) {
                pixmap.fill_path(&inner, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::FullscreenFrame => {
            let mut pb = PathBuilder::new();
            let d = 5.4 * u;
            let l = 2.8 * u;
            pb.move_to(cx - d, cy - d + l);
            pb.line_to(cx - d, cy - d);
            pb.line_to(cx - d + l, cy - d);
            pb.move_to(cx + d - l, cy - d);
            pb.line_to(cx + d, cy - d);
            pb.line_to(cx + d, cy - d + l);
            pb.move_to(cx + d, cy + d - l);
            pb.line_to(cx + d, cy + d);
            pb.line_to(cx + d - l, cy + d);
            pb.move_to(cx - d + l, cy + d);
            pb.line_to(cx - d, cy + d);
            pb.line_to(cx - d, cy + d - l);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Speaker => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.4 * u, cy - 2.2 * u);
            pb.line_to(cx - 2.6 * u, cy - 2.2 * u);
            pb.line_to(cx + 0.8 * u, cy - 5.0 * u);
            pb.line_to(cx + 0.8 * u, cy + 5.0 * u);
            pb.line_to(cx - 2.6 * u, cy + 2.2 * u);
            pb.line_to(cx - 5.4 * u, cy + 2.2 * u);
            pb.close();
            stroke_path(&mut pixmap, pb, &stroke);
            let mut w1 = PathBuilder::new();
            w1.move_to(cx + 3.0 * u, cy - 2.4 * u);
            w1.quad_to(cx + 4.8 * u, cy, cx + 3.0 * u, cy + 2.4 * u);
            w1.move_to(cx + 4.6 * u, cy - 4.4 * u);
            w1.quad_to(cx + 7.2 * u, cy, cx + 4.6 * u, cy + 4.4 * u);
            stroke_path(&mut pixmap, w1, &stroke);
        }
        IconKind::SpeakerOff => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.4 * u, cy - 2.2 * u);
            pb.line_to(cx - 2.6 * u, cy - 2.2 * u);
            pb.line_to(cx + 0.8 * u, cy - 5.0 * u);
            pb.line_to(cx + 0.8 * u, cy + 5.0 * u);
            pb.line_to(cx - 2.6 * u, cy + 2.2 * u);
            pb.line_to(cx - 5.4 * u, cy + 2.2 * u);
            pb.close();
            pb.move_to(cx - 5.2 * u, cy - 5.2 * u);
            pb.line_to(cx + 5.2 * u, cy + 5.2 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Mic => {
            if let Some(cap) = rounded_rect_path(cx - 2.6 * u, cy - 5.8 * u, 5.2 * u, 8.2 * u, 2.6 * u) {
                pixmap.stroke_path(&cap, &paint, &stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.0 * u, cy - 0.8 * u);
            pb.quad_to(cx - 5.0 * u, cy + 4.6 * u, cx, cy + 4.6 * u);
            pb.quad_to(cx + 5.0 * u, cy + 4.6 * u, cx + 5.0 * u, cy - 0.8 * u);
            pb.move_to(cx, cy + 4.6 * u);
            pb.line_to(cx, cy + 6.4 * u);
            pb.move_to(cx - 2.8 * u, cy + 6.4 * u);
            pb.line_to(cx + 2.8 * u, cy + 6.4 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::MicOff => {
            if let Some(cap) = rounded_rect_path(cx - 2.6 * u, cy - 5.8 * u, 5.2 * u, 8.2 * u, 2.6 * u) {
                pixmap.stroke_path(&cap, &paint, &stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 4.6 * u, cy - 0.5 * u);
            pb.quad_to(cx - 4.6 * u, cy + 4.4 * u, cx, cy + 4.4 * u);
            pb.quad_to(cx + 4.6 * u, cy + 4.4 * u, cx + 4.6 * u, cy - 0.5 * u);
            pb.move_to(cx - 5.4 * u, cy - 5.4 * u);
            pb.line_to(cx + 5.4 * u, cy + 5.4 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::MonitorScreen => {
            if let Some(scr) = rounded_rect_path(cx - 6.0 * u, cy - 5.0 * u, 12.0 * u, 8.2 * u, 1.8 * u) {
                pixmap.stroke_path(&scr, &paint, &stroke, Transform::identity(), None);
            }
            let mut stand = PathBuilder::new();
            stand.move_to(cx, cy + 3.2 * u);
            stand.line_to(cx, cy + 5.4 * u);
            stand.move_to(cx - 3.0 * u, cy + 5.4 * u);
            stand.line_to(cx + 3.0 * u, cy + 5.4 * u);
            stroke_path(&mut pixmap, stand, &stroke);
        }
        IconKind::AreaDash => {
            let mut pb = PathBuilder::new();
            let d = 5.6 * u;
            let l = 2.6 * u;
            // Four rounded-ish corner brackets + tiny mid-edge dashes
            pb.move_to(cx - d, cy - d + l);
            pb.line_to(cx - d, cy - d);
            pb.line_to(cx - d + l, cy - d);
            pb.move_to(cx + d - l, cy - d);
            pb.line_to(cx + d, cy - d);
            pb.line_to(cx + d, cy - d + l);
            pb.move_to(cx + d, cy + d - l);
            pb.line_to(cx + d, cy + d);
            pb.line_to(cx + d - l, cy + d);
            pb.move_to(cx - d + l, cy + d);
            pb.line_to(cx - d, cy + d);
            pb.line_to(cx - d, cy + d - l);
            pb.move_to(cx - 1.1 * u, cy - d);
            pb.line_to(cx + 1.1 * u, cy - d);
            pb.move_to(cx - 1.1 * u, cy + d);
            pb.line_to(cx + 1.1 * u, cy + d);
            pb.move_to(cx - d, cy - 1.1 * u);
            pb.line_to(cx - d, cy + 1.1 * u);
            pb.move_to(cx + d, cy - 1.1 * u);
            pb.line_to(cx + d, cy + 1.1 * u);
            stroke_path(&mut pixmap, pb, &stroke);
        }
        IconKind::Gear => {
            if let Some(outer) = ellipse_path(cx, cy, 4.4 * u, 4.4 * u) {
                pixmap.stroke_path(&outer, &paint, &stroke, Transform::identity(), None);
            }
            if let Some(inner) = ellipse_path(cx, cy, 1.8 * u, 1.8 * u) {
                pixmap.stroke_path(&inner, &paint, &stroke, Transform::identity(), None);
            }
            let mut teeth = PathBuilder::new();
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (s, c) = ang.sin_cos();
                teeth.move_to(cx + c * 4.4 * u, cy + s * 4.4 * u);
                teeth.line_to(cx + c * 6.0 * u, cy + s * 6.0 * u);
            }
            stroke_path(&mut pixmap, teeth, &stroke);
        }
        IconKind::Clipboard => {
            if let Some(body) = rounded_rect_path(cx - 4.8 * u, cy - 3.8 * u, 9.6 * u, 9.8 * u, 1.8 * u) {
                pixmap.stroke_path(&body, &paint, &stroke, Transform::identity(), None);
            }
            if let Some(clip) = rounded_rect_path(cx - 2.3 * u, cy - 5.6 * u, 4.6 * u, 2.8 * u, 1.0 * u) {
                pixmap.stroke_path(&clip, &paint, &stroke, Transform::identity(), None);
            }
            let mut lines = PathBuilder::new();
            lines.move_to(cx - 2.4 * u, cy + 0.2 * u);
            lines.line_to(cx + 2.4 * u, cy + 0.2 * u);
            lines.move_to(cx - 2.4 * u, cy + 2.9 * u);
            lines.line_to(cx + 1.2 * u, cy + 2.9 * u);
            stroke_path(&mut pixmap, lines, &stroke);
        }
    }
}
