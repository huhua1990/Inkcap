use super::{Annotation, Point, Rect, SceneGraph, StrokeSize};
use crate::geometry::point_to_segment_distance;

struct Transform {
    crop: Rect,
    scale: f64,
    turns: i32,
}

impl Transform {
    fn point(&self, p: Point) -> Point {
        let x = p.x - self.crop.x;
        let y = p.y - self.crop.y;
        let (x, y) = match self.turns {
            1 => (self.crop.h - y, x),
            2 => (self.crop.w - x, self.crop.h - y),
            3 => (y, self.crop.w - x),
            _ => (x, y),
        };
        Point::new(x * self.scale, y * self.scale)
    }

    fn rect(&self, r: Rect) -> Rect {
        if self.turns == 0 {
            let origin = self.point(Point::new(r.x, r.y));
            return Rect::new(origin.x, origin.y, r.w * self.scale, r.h * self.scale);
        }
        // Rotate the corner that becomes the new origin. Carry the extents
        // directly so repeated turns don't lose precision by subtraction.
        let (corner, w, h) = match self.turns {
            1 => (Point::new(r.x, r.bottom()), r.h, r.w),
            2 => (Point::new(r.right(), r.bottom()), r.w, r.h),
            _ => (Point::new(r.right(), r.y), r.h, r.w),
        };
        let origin = self.point(corner);
        Rect::new(origin.x, origin.y, w * self.scale, h * self.scale)
    }
}

impl SceneGraph {
    /// Crop in original logical coordinates, then rotate clockwise and scale.
    pub fn transformed(&self, crop: Rect, scale: f64, turns: i32) -> Self {
        self.transform_scene(crop, scale, turns, true)
    }

    /// Rotate or scale the entire canvas, including off-canvas geometry.
    pub fn transformed_uncropped(&self, bounds: Rect, scale: f64, turns: i32) -> Self {
        self.transform_scene(bounds, scale, turns, false)
    }

    fn transform_scene(&self, bounds: Rect, scale: f64, turns: i32, clip: bool) -> Self {
        let bounds = bounds.normalized();
        if !scale.is_finite() || scale <= 0.0 || bounds.w <= 0.0 || bounds.h <= 0.0 {
            return Self::new();
        }
        let transform = Transform {
            crop: bounds,
            scale,
            turns: turns.rem_euclid(4),
        };
        let mut scene = if clip {
            self.filtered(|item| item.intersects(bounds, false))
        } else {
            self.snapshot()
        };
        for item in &mut scene.items {
            if let (true, Annotation::Lens { source, .. }) = (clip, &mut *item) {
                // Only the sampling region loses geometry at the crop boundary.
                *source = source.intersect(bounds).unwrap();
            }
            item.map_geometry(&transform);
        }
        scene
    }
}

impl Annotation {
    pub fn translate(&mut self, dx: f64, dy: f64) {
        self.map_geometry(&Transform {
            crop: Rect::new(-dx, -dy, 0.0, 0.0),
            scale: 1.0,
            turns: 0,
        });
    }

    fn map_geometry(&mut self, t: &Transform) {
        match self {
            Self::Rect {
                rect, size, radius, ..
            } => {
                *rect = t.rect(*rect);
                *size = size.scaled(t.scale);
                *radius *= t.scale as f32;
            }
            Self::Ellipse { rect, size, .. } | Self::Filled { rect, size, .. } => {
                *rect = t.rect(*rect);
                *size = size.scaled(t.scale);
            }
            Self::Spotlight { rect, .. } | Self::Solid { rect } => *rect = t.rect(*rect),
            Self::Lens { source, mirror, .. } => {
                *source = t.rect(*source);
                *mirror = t.rect(*mirror);
            }
            Self::Blur {
                rect,
                radius: amount,
            }
            | Self::Mosaic {
                rect,
                block: amount,
            } => {
                *rect = t.rect(*rect);
                if t.scale != 1.0 {
                    *amount = (f64::from(*amount) * t.scale).round().max(1.0) as u32;
                }
            }
            Self::Arrow {
                start, end, size, ..
            }
            | Self::Curve {
                start, end, size, ..
            } => {
                *start = t.point(*start);
                *end = t.point(*end);
                *size = size.scaled(t.scale);
                if let Self::Curve {
                    control: Some(control),
                    ..
                } = self
                {
                    *control = t.point(*control);
                }
            }
            Self::Freehand { points, size, .. } => {
                for p in points {
                    *p = t.point(*p);
                }
                *size = size.scaled(t.scale);
            }
            Self::Text { pos, size, .. }
            | Self::Bubble { pos, size, .. }
            | Self::Step {
                center: pos, size, ..
            } => {
                *pos = t.point(*pos);
                *size = size.scaled(t.scale);
                if let Self::Bubble { tip, .. } = self {
                    *tip = t.point(*tip);
                }
            }
        }
    }

    pub fn hit_test(&self, p: Point) -> bool {
        self.intersects(Rect::new(p.x, p.y, 0.0, 0.0), true)
    }

    fn intersects(&self, area: Rect, picking: bool) -> bool {
        let p = Point::new(area.x, area.y);
        let overlaps = |rect: Rect| {
            if picking {
                rect.contains(p)
            } else {
                rect.intersect(area).is_some()
            }
        };
        let shape = |rect: Rect, ellipse: bool| {
            let rect = rect.normalized();
            overlaps(rect) && (!ellipse || ellipse_intersects(rect, area))
        };
        let outline = |rect: Rect, ellipse: bool, size: StrokeSize| {
            let pad = (size.line_width() as f64 / 2.0).max(if picking { 6.0 } else { 0.0 });
            let outer = expand(rect.normalized(), pad);
            let inner = expand(rect.normalized(), -pad);
            shape(outer, ellipse)
                && (inner.w <= 0.0
                    || inner.h <= 0.0
                    || corners(area).iter().any(|&c| !inside(inner, ellipse, c)))
        };
        let stroke = |a, b, radius: f64| {
            if picking {
                point_to_segment_distance(p, a, b) <= radius.max(8.0)
            } else {
                crosses(expand(area, radius), a, b)
            }
        };
        match self {
            Self::Rect { rect, size, .. } => outline(*rect, false, *size),
            Self::Ellipse { rect, size, .. } => outline(*rect, true, *size),
            Self::Filled {
                rect,
                ellipse,
                fill,
                size,
                ..
            } => (fill[3] != 0 && shape(*rect, *ellipse)) || outline(*rect, *ellipse, *size),
            Self::Solid { rect } | Self::Mosaic { rect, .. } | Self::Blur { rect, .. } => {
                overlaps(*rect)
            }
            Self::Spotlight { rect, ellipse, .. } => shape(*rect, *ellipse),
            Self::Lens {
                source,
                mirror,
                round,
            } => {
                if picking {
                    shape(*mirror, *round) || shape(*source, *round)
                } else {
                    overlaps(*source) && shape(*mirror, *round)
                }
            }
            Self::Arrow {
                start, end, size, ..
            }
            | Self::Curve {
                start, end, size, ..
            } => {
                let radius = size.line_width() as f64 / 2.0;
                let (control, double) = match self {
                    Self::Curve {
                        control, double, ..
                    } => (*control, *double),
                    _ => (None, false),
                };
                let shaft = match control {
                    Some(c) => quadratic(*start, c, *end, 0, &|a, b| stroke(a, b, radius)),
                    None => stroke(*start, *end, radius),
                };
                let head = |tip: Point, other: Point| {
                    let from = control.filter(|c| *c != tip).unwrap_or(other);
                    if from == tip {
                        return false;
                    }
                    let angle = (tip.y - from.y).atan2(tip.x - from.x);
                    let width = f64::from(size.line_width());
                    let length = 9.0 * width / f64::from(size.preset().line_width()) + 2.2 * width;
                    let wing =
                        |a: f64| Point::new(tip.x - length * a.cos(), tip.y - length * a.sin());
                    triangle_intersects(area, tip, wing(angle - 0.45), wing(angle + 0.45))
                };
                shaft || head(*end, *start) || (double && head(*start, *end))
            }
            Self::Freehand {
                points,
                size,
                highlighter,
                ..
            } => {
                let width = size.line_width() as f64;
                let radius = if *highlighter {
                    width * 2.25
                } else {
                    width / 2.0
                };
                points
                    .windows(2)
                    .any(|pair| stroke(pair[0], pair[1], radius))
            }
            Self::Text {
                pos, text, size, ..
            }
            | Self::Bubble {
                pos, text, size, ..
            } => {
                let em = size.font_size() as f64;
                let width = text
                    .lines()
                    .map(|line| {
                        line.chars()
                            .map(|c| if c.is_ascii() { 0.72 } else { 1.0 })
                            .sum::<f64>()
                    })
                    .fold(0.0, f64::max);
                let lines = text.lines().count().max(1) as f64;
                if let Self::Bubble { tip, .. } = self {
                    let body = Rect::new(
                        pos.x - em * 0.5,
                        pos.y - em * 0.35,
                        em * (width.max(1.0) + 1.0),
                        em * (0.5 + 1.3 * lines),
                    );
                    let c = center(body);
                    let angle = (tip.y - c.y).atan2(tip.x - c.x);
                    let dx = -angle.sin() * em * 0.58;
                    let dy = angle.cos() * em * 0.58;
                    overlaps(body)
                        || stroke(*tip, c, 0.0)
                        || triangle_intersects(
                            area,
                            *tip,
                            Point::new(c.x - dx, c.y - dy),
                            Point::new(c.x + dx, c.y + dy),
                        )
                } else {
                    overlaps(Rect::new(
                        pos.x,
                        pos.y,
                        (width * em + 8.0).max(24.0),
                        em * 1.4 * lines,
                    ))
                }
            }
            Self::Step { center, size, .. } => {
                let radius = size.step_radius() as f64 + if picking { 4.0 } else { 0.0 };
                nearest(area, *center).distance_to(*center) <= radius
            }
        }
    }
}

fn expand(r: Rect, margin: f64) -> Rect {
    Rect::new(
        r.x - margin,
        r.y - margin,
        r.w + 2.0 * margin,
        r.h + 2.0 * margin,
    )
}

fn center(r: Rect) -> Point {
    Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn corners(r: Rect) -> [Point; 4] {
    [
        Point::new(r.x, r.y),
        Point::new(r.right(), r.y),
        Point::new(r.right(), r.bottom()),
        Point::new(r.x, r.bottom()),
    ]
}

fn nearest(r: Rect, p: Point) -> Point {
    Point::new(p.x.clamp(r.x, r.right()), p.y.clamp(r.y, r.bottom()))
}

fn inside(r: Rect, ellipse: bool, p: Point) -> bool {
    if !ellipse {
        return r.contains(p);
    }
    let c = center(r);
    ((p.x - c.x) * 2.0 / r.w).powi(2) + ((p.y - c.y) * 2.0 / r.h).powi(2) <= 1.0
}

fn ellipse_intersects(r: Rect, area: Rect) -> bool {
    inside(r, true, nearest(area, center(r)))
}

fn triangle_intersects(area: Rect, a: Point, b: Point, c: Point) -> bool {
    if crosses(area, a, b) || crosses(area, b, c) || crosses(area, c, a) {
        return true;
    }
    // A rectangle entirely inside the triangle crosses none of its edges.
    let side = |p: Point, q: Point| (q.x - p.x) * (area.y - p.y) - (q.y - p.y) * (area.x - p.x);
    let signs = [side(a, b), side(b, c), side(c, a)];
    signs.iter().all(|&s| s > 0.0) || signs.iter().all(|&s| s < 0.0)
}

// Intersect the segment's parameter interval with the two coordinate slabs.
fn crosses(r: Rect, a: Point, b: Point) -> bool {
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for (start, delta, min, max) in [
        (a.x, b.x - a.x, r.x, r.right()),
        (a.y, b.y - a.y, r.y, r.bottom()),
    ] {
        if delta == 0.0 {
            if start < min || start > max {
                return false;
            }
        } else {
            let t0 = (min - start) / delta;
            let t1 = (max - start) / delta;
            lo = lo.max(t0.min(t1));
            hi = hi.min(t0.max(t1));
        }
    }
    lo <= hi
}

// Subdivide until the control point lies within a quarter logical pixel of the chord.
fn quadratic(
    a: Point,
    c: Point,
    b: Point,
    depth: u8,
    test: &impl Fn(Point, Point) -> bool,
) -> bool {
    if depth >= 16 || point_to_segment_distance(c, a, b) <= 0.25 {
        return test(a, b);
    }
    let mid = |p: Point, q: Point| Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
    let left = mid(a, c);
    let right = mid(c, b);
    let split = mid(left, right);
    quadratic(a, left, split, depth + 1, test) || quadratic(split, right, b, depth + 1, test)
}
