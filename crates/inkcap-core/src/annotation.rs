use serde::{Deserialize, Serialize};

use crate::geometry::{point_to_segment_distance, Point, Rect};

/// Six Apple / Shottr studio annotation colors.
pub const PRESET_COLORS: [[u8; 4]; 6] = [
    [255, 59, 48, 255],  // Red #FF3B30
    [255, 149, 0, 255],  // Orange #FF9500
    [255, 204, 0, 255],  // Yellow #FFCC00
    [52, 199, 89, 255],  // Green #34C759
    [0, 122, 255, 255],  // Blue #007AFF
    [29, 29, 31, 255],   // Charcoal #1D1D1F
];

/// Primary 6 drawing tools inside the compact 8-icon toolbar (plus Undo & Redo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    Shape,
    Arrow,
    Pen,
    Privacy,
    Text,
    Step,
}

impl ToolKind {
    pub const ALL: [ToolKind; 6] = [
        ToolKind::Shape,
        ToolKind::Arrow,
        ToolKind::Pen,
        ToolKind::Privacy,
        ToolKind::Text,
        ToolKind::Step,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShapeSubTool {
    Rect,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PenSubTool {
    FreePen,
    Highlighter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrivacySubTool {
    Mosaic,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeSize {
    Small,
    Medium,
    Large,
}

impl StrokeSize {
    pub const ALL: [StrokeSize; 3] = [StrokeSize::Small, StrokeSize::Medium, StrokeSize::Large];

    pub fn line_width(self) -> f32 {
        match self {
            StrokeSize::Small => 2.0,
            StrokeSize::Medium => 3.5,
            StrokeSize::Large => 5.5,
        }
    }

    pub fn font_size(self) -> f32 {
        match self {
            StrokeSize::Small => 14.0,
            StrokeSize::Medium => 18.0,
            StrokeSize::Large => 24.0,
        }
    }

    pub fn step_radius(self) -> f32 {
        match self {
            StrokeSize::Small => 11.0,
            StrokeSize::Medium => 14.0,
            StrokeSize::Large => 17.0,
        }
    }

    pub fn mosaic_block(self) -> u32 {
        match self {
            StrokeSize::Small => 6,
            StrokeSize::Medium => 10,
            StrokeSize::Large => 16,
        }
    }
}

/// Per-tool remembered style state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolStyle {
    pub color: [u8; 4],
    pub size: StrokeSize,
}

#[derive(Debug, Clone)]
pub struct ToolStyleMemory {
    pub shape_sub: ShapeSubTool,
    pub pen_sub: PenSubTool,
    pub privacy_sub: PrivacySubTool,
    pub shape: ToolStyle,
    pub arrow: ToolStyle,
    pub pen: ToolStyle,
    pub highlighter: ToolStyle,
    pub privacy: ToolStyle,
    pub text: ToolStyle,
    pub step: ToolStyle,
}

impl Default for ToolStyleMemory {
    fn default() -> Self {
        Self {
            shape_sub: ShapeSubTool::Rect,
            pen_sub: PenSubTool::FreePen,
            privacy_sub: PrivacySubTool::Mosaic,
            shape: ToolStyle {
                color: PRESET_COLORS[4],
                size: StrokeSize::Medium,
            },
            arrow: ToolStyle {
                color: PRESET_COLORS[0],
                size: StrokeSize::Medium,
            },
            pen: ToolStyle {
                color: PRESET_COLORS[4],
                size: StrokeSize::Medium,
            },
            highlighter: ToolStyle {
                color: PRESET_COLORS[2],
                size: StrokeSize::Large,
            },
            privacy: ToolStyle {
                color: PRESET_COLORS[0],
                size: StrokeSize::Medium,
            },
            text: ToolStyle {
                color: PRESET_COLORS[0],
                size: StrokeSize::Medium,
            },
            step: ToolStyle {
                color: PRESET_COLORS[0],
                size: StrokeSize::Medium,
            },
        }
    }
}

impl ToolStyleMemory {
    pub fn style_for(&self, tool: ToolKind) -> ToolStyle {
        match tool {
            ToolKind::Shape => self.shape,
            ToolKind::Arrow => self.arrow,
            ToolKind::Pen => match self.pen_sub {
                PenSubTool::FreePen => self.pen,
                PenSubTool::Highlighter => self.highlighter,
            },
            ToolKind::Privacy => self.privacy,
            ToolKind::Text => self.text,
            ToolKind::Step => self.step,
        }
    }

    pub fn style_mut_for(&mut self, tool: ToolKind) -> &mut ToolStyle {
        match tool {
            ToolKind::Shape => &mut self.shape,
            ToolKind::Arrow => &mut self.arrow,
            ToolKind::Pen => match self.pen_sub {
                PenSubTool::FreePen => &mut self.pen,
                PenSubTool::Highlighter => &mut self.highlighter,
            },
            ToolKind::Privacy => &mut self.privacy,
            ToolKind::Text => &mut self.text,
            ToolKind::Step => &mut self.step,
        }
    }
}

/// Vector annotation stored in logical display coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum Annotation {
    Rect {
        rect: Rect,
        color: [u8; 4],
        size: StrokeSize,
        radius: f32,
    },
    Ellipse {
        rect: Rect,
        color: [u8; 4],
        size: StrokeSize,
    },
    Arrow {
        start: Point,
        end: Point,
        color: [u8; 4],
        size: StrokeSize,
    },
    Freehand {
        points: Vec<Point>,
        color: [u8; 4],
        size: StrokeSize,
        highlighter: bool,
    },
    Mosaic {
        rect: Rect,
        block: u32,
    },
    Blur {
        rect: Rect,
        radius: u32,
    },
    Text {
        pos: Point,
        text: String,
        color: [u8; 4],
        size: StrokeSize,
    },
    Step {
        center: Point,
        number: u32,
        color: [u8; 4],
        size: StrokeSize,
    },
}

impl Annotation {
    pub fn translate(&mut self, dx: f64, dy: f64) {
        match self {
            Annotation::Rect { rect, .. }
            | Annotation::Ellipse { rect, .. }
            | Annotation::Mosaic { rect, .. }
            | Annotation::Blur { rect, .. } => {
                *rect = rect.translate(dx, dy);
            }
            Annotation::Arrow { start, end, .. } => {
                start.x += dx;
                start.y += dy;
                end.x += dx;
                end.y += dy;
            }
            Annotation::Freehand { points, .. } => {
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
            Annotation::Text { pos, .. } => {
                pos.x += dx;
                pos.y += dy;
            }
            Annotation::Step { center, .. } => {
                center.x += dx;
                center.y += dy;
            }
        }
    }

    pub fn hit_test(&self, p: Point) -> bool {
        match self {
            Annotation::Rect { rect, .. } | Annotation::Ellipse { rect, .. } => {
                let r = rect.normalized();
                let outer = Rect::new(r.x - 6.0, r.y - 6.0, r.w + 12.0, r.h + 12.0);
                let inner = Rect::new(r.x + 6.0, r.y + 6.0, (r.w - 12.0).max(0.0), (r.h - 12.0).max(0.0));
                outer.contains(p) && !inner.contains(p)
            }
            Annotation::Mosaic { rect, .. } | Annotation::Blur { rect, .. } => {
                rect.normalized().contains(p)
            }
            Annotation::Arrow { start, end, .. } => point_to_segment_distance(p, *start, *end) <= 8.0,
            Annotation::Freehand { points, size, highlighter, .. } => {
                let tol = if *highlighter {
                    size.line_width() as f64 * 3.0
                } else {
                    8.0
                };
                points.windows(2).any(|w| point_to_segment_distance(p, w[0], w[1]) <= tol)
            }
            Annotation::Text { pos, text, size, .. } => {
                let est_w = (text.chars().count() as f64) * (size.font_size() as f64 * 0.72) + 8.0;
                let est_h = size.font_size() as f64 * 1.4;
                Rect::new(pos.x, pos.y, est_w.max(24.0), est_h).contains(p)
            }
            Annotation::Step { center, size, .. } => {
                center.distance_to(p) <= size.step_radius() as f64 + 4.0
            }
        }
    }
}

/// Vector scene graph with full Undo / Redo history.
#[derive(Debug, Clone, Default)]
pub struct SceneGraph {
    items: Vec<Annotation>,
    redo_stack: Vec<Vec<Annotation>>,
    undo_stack: Vec<Vec<Annotation>>,
    pub selected_index: Option<usize>,
}

impl SceneGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn next_step_number(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|a| match a {
                Annotation::Step { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn push(&mut self, ann: Annotation) {
        self.undo_stack.push(self.items.clone());
        self.redo_stack.clear();
        self.items.push(ann);
        self.selected_index = Some(self.items.len() - 1);
    }

    pub fn delete_selected(&mut self) -> bool {
        if let Some(idx) = self.selected_index.take() {
            if idx < self.items.len() {
                self.undo_stack.push(self.items.clone());
                self.redo_stack.clear();
                self.items.remove(idx);
                return true;
            }
        }
        false
    }

    pub fn snapshot_before_move(&mut self) {
        self.undo_stack.push(self.items.clone());
        self.redo_stack.clear();
    }

    pub fn translate_selected(&mut self, dx: f64, dy: f64) {
        if let Some(idx) = self.selected_index {
            if let Some(ann) = self.items.get_mut(idx) {
                ann.translate(dx, dy);
            }
        }
    }

    pub fn hit_test_top(&self, p: Point) -> Option<usize> {
        self.items.iter().enumerate().rev().find_map(|(i, ann)| {
            if ann.hit_test(p) {
                Some(i)
            } else {
                None
            }
        })
    }

    pub fn clear(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.undo_stack.push(self.items.clone());
        self.redo_stack.clear();
        self.items.clear();
        self.selected_index = None;
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.items.clone());
            self.items = prev;
            self.selected_index = None;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.items.clone());
            self.items = next;
            self.selected_index = None;
            true
        } else {
            false
        }
    }
}
