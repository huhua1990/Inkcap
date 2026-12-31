use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance_to(self, other: Point) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn from_points(a: Point, b: Point) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (b.x - a.x).abs(),
            h: (b.y - a.y).abs(),
        }
    }

    /// Constrain the opposite corner without shifting the drag anchor at an edge.
    pub fn square_endpoint(self, start: Point, end: Point) -> Point {
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let room_x = if dx < 0.0 { start.x - self.x } else { self.right() - start.x };
        let room_y = if dy < 0.0 { start.y - self.y } else { self.bottom() - start.y };
        let side = dx.abs().max(dy.abs()).min(room_x).min(room_y).max(0.0);
        Point::new(start.x + side.copysign(dx), start.y + side.copysign(dy))
    }

    pub fn normalized(self) -> Self {
        let (x, w) = if self.w < 0.0 {
            (self.x + self.w, -self.w)
        } else {
            (self.x, self.w)
        };
        let (y, h) = if self.h < 0.0 {
            (self.y + self.h, -self.h)
        } else {
            (self.y, self.h)
        };
        Self { x, y, w, h }
    }

    pub fn right(self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(self) -> f64 {
        self.y + self.h
    }

    pub fn contains(self, p: Point) -> bool {
        let r = self.normalized();
        p.x >= r.x && p.x <= r.right() && p.y >= r.y && p.y <= r.bottom()
    }

    pub fn is_empty(self) -> bool {
        self.w.abs() < 1.0 || self.h.abs() < 1.0
    }

    pub fn intersect(self, other: Rect) -> Option<Rect> {
        let a = self.normalized();
        let b = other.normalized();
        let x0 = a.x.max(b.x);
        let y0 = a.y.max(b.y);
        let x1 = a.right().min(b.right());
        let y1 = a.bottom().min(b.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    pub fn clamp_within(self, bounds: Rect) -> Rect {
        let r = self.normalized();
        let w = r.w.min(bounds.w).max(1.0);
        let h = r.h.min(bounds.h).max(1.0);
        let x = r.x.clamp(bounds.x, bounds.right() - w);
        let y = r.y.clamp(bounds.y, bounds.bottom() - h);
        Rect::new(x, y, w, h)
    }

    pub fn translate(self, dx: f64, dy: f64) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn to_physical(self, scale_factor: f64) -> (u32, u32, u32, u32) {
        let r = self.normalized();
        let x = (r.x * scale_factor).round().max(0.0) as u32;
        let y = (r.y * scale_factor).round().max(0.0) as u32;
        let w = (r.w * scale_factor).round().max(1.0) as u32;
        let h = (r.h * scale_factor).round().max(1.0) as u32;
        (x, y, w, h)
    }

    pub fn handle_position(self, handle: ResizeHandle) -> Point {
        let r = self.normalized();
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
        match handle {
            ResizeHandle::NW => Point::new(r.x, r.y),
            ResizeHandle::N => Point::new(cx, r.y),
            ResizeHandle::NE => Point::new(r.right(), r.y),
            ResizeHandle::E => Point::new(r.right(), cy),
            ResizeHandle::SE => Point::new(r.right(), r.bottom()),
            ResizeHandle::S => Point::new(cx, r.bottom()),
            ResizeHandle::SW => Point::new(r.x, r.bottom()),
            ResizeHandle::W => Point::new(r.x, cy),
        }
    }

    pub fn hit_test_handle(self, p: Point, radius: f64) -> Option<ResizeHandle> {
        ResizeHandle::ALL
            .into_iter()
            .find(|&handle| self.handle_position(handle).distance_to(p) <= radius)
    }

    pub fn resize_with_handle(self, handle: ResizeHandle, to: Point, min_size: f64) -> Rect {
        let r = self.normalized();
        let mut left = r.x;
        let mut top = r.y;
        let mut right = r.right();
        let mut bottom = r.bottom();

        match handle {
            ResizeHandle::NW => {
                left = to.x.min(right - min_size);
                top = to.y.min(bottom - min_size);
            }
            ResizeHandle::N => {
                top = to.y.min(bottom - min_size);
            }
            ResizeHandle::NE => {
                right = to.x.max(left + min_size);
                top = to.y.min(bottom - min_size);
            }
            ResizeHandle::E => {
                right = to.x.max(left + min_size);
            }
            ResizeHandle::SE => {
                right = to.x.max(left + min_size);
                bottom = to.y.max(top + min_size);
            }
            ResizeHandle::S => {
                bottom = to.y.max(top + min_size);
            }
            ResizeHandle::SW => {
                left = to.x.min(right - min_size);
                bottom = to.y.max(top + min_size);
            }
            ResizeHandle::W => {
                left = to.x.min(right - min_size);
            }
        }
        Rect::new(left, top, right - left, bottom - top)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl ResizeHandle {
    pub const ALL: [ResizeHandle; 8] = [
        ResizeHandle::NW,
        ResizeHandle::N,
        ResizeHandle::NE,
        ResizeHandle::E,
        ResizeHandle::SE,
        ResizeHandle::S,
        ResizeHandle::SW,
        ResizeHandle::W,
    ];
}

/// Top-level visible window rectangle in global logical screen coordinates (Z-order sorted).
#[derive(Debug, Clone, PartialEq)]
pub struct WindowRect {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub rect: Rect,
}

/// Find the topmost window containing `global_point`, clipped to `display_bounds`
/// and converted to display-local logical coordinates, returning `(window_id, local_rect)`.
pub fn find_window_snap(
    windows: &[WindowRect],
    global_point: Point,
    display_bounds: Rect,
) -> Option<(u32, Rect)> {
    find_window_snap_scaled(windows, global_point, display_bounds, 1.0)
}

/// Convert native bounds using the hovered display's scale before clipping.
pub fn find_window_snap_scaled(
    windows: &[WindowRect],
    global_point: Point,
    display_bounds: Rect,
    scale: f64,
) -> Option<(u32, Rect)> {
    for win in windows {
        let r = win.rect;
        let rect = Rect::new(r.x / scale, r.y / scale, r.w / scale, r.h / scale);
        if rect.w < 24.0 || rect.h < 24.0 {
            continue;
        }
        if rect.contains(global_point) {
            if let Some(clipped) = rect.intersect(display_bounds) {
                return Some((
                    win.id,
                    Rect::new(
                        clipped.x - display_bounds.x,
                        clipped.y - display_bounds.y,
                        clipped.w,
                        clipped.h,
                    ),
                ));
            }
        }
    }
    None
}

/// Find the topmost window containing `global_point`, clipped to `display_bounds`
/// and converted to display-local logical coordinates.
pub fn find_window_snap_rect(
    windows: &[WindowRect],
    global_point: Point,
    display_bounds: Rect,
) -> Option<Rect> {
    find_window_snap(windows, global_point, display_bounds).map(|(_, r)| r)
}

/// Distance from point `p` to line segment `a -> b`.
pub fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if len_sq < f64::EPSILON {
        return p.distance_to(a);
    }
    let t = (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0);
    let proj = Point::new(a.x + abx * t, a.y + aby * t);
    p.distance_to(proj)
}
