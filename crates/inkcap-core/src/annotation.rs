use std::collections::VecDeque;
use std::mem::{self, size_of};
use std::sync::Mutex;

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
    Solid,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStyle {
    pub color: [u8; 4],
    pub size: StrokeSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
    Solid {
        rect: Rect,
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
    pub fn append_freehand_point(points: &mut Vec<Point>, point: Point) {
        if let Some(last) = points.last() {
            if last.distance_to(point) < 2.0 {
                return;
            }
        }
        points.push(point);
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        match self {
            Annotation::Rect { rect, .. }
            | Annotation::Ellipse { rect, .. }
            | Annotation::Solid { rect }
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
            Annotation::Solid { rect } | Annotation::Mosaic { rect, .. } | Annotation::Blur { rect, .. } => {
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

const MAX_EDITS: usize = 100;
const MAX_EDIT_BYTES: usize = 16 * 1024 * 1024;
// Fractional display coordinates can leave a rounding residual after a round trip.
const MOVE_EPSILON: f64 = 1e-9;

impl Annotation {
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Freehand { points, .. } => points.capacity() * size_of::<Point>(),
            Self::Text { text, .. } => text.capacity(),
            _ => 0,
        }
    }
}

#[derive(Debug, Clone)]
struct Translation {
    index: usize,
    dx: f64,
    dy: f64,
}

/// Each command owns only the data needed to reverse one edit.
#[derive(Debug, Clone)]
enum Edit {
    Remove(usize),
    Insert(usize, Annotation),
    Replace(usize, Annotation),
    Move(Translation),
    Clear,
    Restore(Vec<Annotation>),
}

impl Edit {
    fn bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Insert(_, item) | Self::Replace(_, item) => item.heap_bytes(),
                Self::Restore(items) => {
                    items.capacity() * size_of::<Annotation>()
                        + items.iter().map(Annotation::heap_bytes).sum::<usize>()
                }
                _ => 0,
            }
    }

    fn apply(self, items: &mut Vec<Annotation>) -> Self {
        match self {
            Self::Remove(index) => Self::Insert(index, items.remove(index)),
            Self::Insert(index, item) => {
                items.insert(index, item);
                Self::Remove(index)
            }
            Self::Replace(index, item) => {
                Self::Replace(index, mem::replace(&mut items[index], item))
            }
            Self::Move(mut delta) => {
                items[delta.index].translate(delta.dx, delta.dy);
                delta.dx = -delta.dx;
                delta.dy = -delta.dy;
                Self::Move(delta)
            }
            Self::Clear => Self::Restore(mem::take(items)),
            Self::Restore(previous) => {
                *items = previous;
                Self::Clear
            }
        }
    }
}

#[derive(Debug, Default)]
struct EditStack {
    edits: VecDeque<Edit>,
    bytes: usize,
}

impl Clone for EditStack {
    fn clone(&self) -> Self {
        // Vec and String clones can have less spare capacity than the originals.
        let edits = self.edits.clone();
        let bytes = edits.iter().map(Edit::bytes).sum();
        Self { edits, bytes }
    }
}

impl EditStack {
    fn push(&mut self, edit: Edit, available: usize) {
        self.bytes += edit.bytes();
        self.edits.push_back(edit);
        // An oversized edit also discards older commands whose indices depend on it.
        while self.edits.len() > MAX_EDITS || self.bytes > available {
            self.bytes -= self.edits.pop_front().unwrap().bytes();
        }
    }

    fn pop(&mut self) -> Option<Edit> {
        let edit = self.edits.pop_back()?;
        self.bytes -= edit.bytes();
        Some(edit)
    }
}

// Selection is a public field used directly by both editors. Observe changes
// on cache reads while keeping the scene safe to share with render workers.
#[derive(Debug, Default)]
struct Revision(Mutex<(u64, Option<usize>)>);

impl Clone for Revision {
    fn clone(&self) -> Self {
        Self(Mutex::new(*self.0.lock().unwrap()))
    }
}

#[derive(Debug, Clone, Default)]
pub struct SceneGraph {
    step_start: u32,
    items: Vec<Annotation>,
    undo_stack: EditStack,
    redo_stack: EditStack,
    pending_move: Option<Translation>,
    revision: Revision,
    pub selected_index: Option<usize>,
}

impl SceneGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    /// Per-scene cache key for annotation geometry, order and selection.
    pub fn revision(&self) -> u64 {
        let mut state = self.revision.0.lock().unwrap();
        if state.1 != self.selected_index {
            *state = (state.0.wrapping_add(1), self.selected_index);
        }
        state.0
    }

    fn changed(&mut self) {
        let state = self.revision.0.get_mut().unwrap();
        *state = (state.0.wrapping_add(1), self.selected_index);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        self.pending_move.is_some() || !self.undo_stack.edits.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.pending_move.is_none() && !self.redo_stack.edits.is_empty()
    }

    /// Move the document and its undo/redo payloads into cropped image coordinates.
    pub fn rebase(&mut self, origin: Point) {
        self.finish_move();
        let translate = |item: &mut Annotation| item.translate(-origin.x, -origin.y);
        self.items.iter_mut().for_each(translate);
        for edit in self.undo_stack.edits.iter_mut().chain(&mut self.redo_stack.edits) {
            match edit {
                Edit::Insert(_, item) | Edit::Replace(_, item) => translate(item),
                Edit::Restore(items) => items.iter_mut().for_each(translate),
                Edit::Remove(_) | Edit::Move(_) | Edit::Clear => {}
            }
        }
        self.selected_index = None;
        self.changed();
    }

    pub fn adjust_step_start(&mut self, delta: i32) {
        let next = self.next_step_number().saturating_add_signed(delta).max(1);
        if next >= self.after_last_step() {
            self.step_start = next;
        }
    }

    pub fn duplicate(&self, index: usize) -> Option<Annotation> {
        let mut copy = self.items.get(index)?.clone();
        if let Annotation::Step { number, .. } = &mut copy {
            *number = self.next_step_number();
        }
        Some(copy)
    }

    pub fn duplicate_selected(&mut self) -> bool {
        let Some(mut copy) = self.selected_index.and_then(|i| self.duplicate(i)) else {
            return false;
        };
        copy.translate(16.0, 16.0);
        self.push(copy);
        true
    }

    pub fn next_step_number(&self) -> u32 {
        self.after_last_step().max(self.step_start)
    }

    fn after_last_step(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|a| match a {
                Annotation::Step { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    fn record(&mut self, inverse: Edit) {
        self.redo_stack = EditStack::default();
        self.undo_stack.push(inverse, MAX_EDIT_BYTES);
    }

    pub fn push(&mut self, ann: Annotation) {
        self.finish_move();
        let index = self.items.len();
        self.items.push(ann);
        self.record(Edit::Remove(index));
        self.selected_index = Some(index);
        self.changed();
    }

    pub fn update_text(&mut self, index: usize, value: String) {
        let Some(Annotation::Text { text, pos, color, size }) = self.items.get(index) else {
            return;
        };
        if text == &value || value.trim().is_empty() {
            return;
        }
        let replacement = Annotation::Text {
            text: value,
            pos: *pos,
            color: *color,
            size: *size,
        };
        self.finish_move();
        let original = mem::replace(&mut self.items[index], replacement);
        self.record(Edit::Replace(index, original));
        self.changed();
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(index) = self.selected_index.take().filter(|&i| i < self.items.len()) else {
            return false;
        };
        self.finish_move();
        let removed = self.items.remove(index);
        self.record(Edit::Insert(index, removed));
        self.changed();
        true
    }

    /// Start a drag without spending an undo step or invalidating redo on click.
    pub fn snapshot_before_move(&mut self) {
        self.finish_move();
    }

    /// Commit only the net displacement. The next edit also ends a drag for
    /// callers that only signal pointer-down.
    pub fn finish_move(&mut self) {
        if let Some(delta) = self.pending_move.take() {
            self.record(Edit::Move(delta));
        }
    }

    pub fn cancel_move(&mut self) {
        if let Some(delta) = self.pending_move.take() {
            self.items[delta.index].translate(delta.dx, delta.dy);
            self.changed();
        }
    }

    pub fn translate_selected(&mut self, dx: f64, dy: f64) {
        let Some(index) = self.selected_index.filter(|&i| i < self.items.len()) else {
            return;
        };
        if !dx.is_finite() || !dy.is_finite() || dx.abs().max(dy.abs()) < MOVE_EPSILON {
            return;
        }
        if matches!(&self.items[index], Annotation::Freehand { points, .. } if points.is_empty()) {
            return;
        }
        if self.pending_move.as_ref().is_some_and(|m| m.index != index) {
            self.finish_move();
        }
        self.items[index].translate(dx, dy);
        let delta = self.pending_move.get_or_insert(Translation {
            index,
            dx: 0.0,
            dy: 0.0,
        });
        delta.dx -= dx;
        delta.dy -= dy;
        if delta.dx.abs().max(delta.dy.abs()) < MOVE_EPSILON {
            self.pending_move = None;
        }
        self.changed();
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
        self.finish_move();
        let previous = mem::take(&mut self.items);
        self.record(Edit::Restore(previous));
        self.selected_index = None;
        self.changed();
    }

    pub fn undo(&mut self) -> bool {
        self.finish_move();
        let Some(edit) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(
            edit.apply(&mut self.items),
            MAX_EDIT_BYTES - self.undo_stack.bytes,
        );
        self.selected_index = None;
        self.changed();
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_move();
        let Some(edit) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(
            edit.apply(&mut self.items),
            MAX_EDIT_BYTES - self.redo_stack.bytes,
        );
        self.selected_index = None;
        self.changed();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CaptureStateMachine;

    #[test]
    fn step_start_and_copies_follow_the_image_history() {
        let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
        let mut sm = CaptureStateMachine::new(bounds, Some(bounds));
        sm.select_tool(ToolKind::Step);
        sm.scene.adjust_step_start(-1);
        assert_eq!(sm.scene.next_step_number(), 1);
        sm.scene.adjust_step_start(6);
        for x in [80.0, 140.0] {
            sm.on_pointer_down(Point::new(x, 80.0));
            sm.on_pointer_up();
        }
        assert!(sm.scene.duplicate_selected());
        sm.select_tool(ToolKind::Step);
        sm.on_pointer_down_with_duplicate(Point::new(80.0, 80.0), true);
        sm.on_pointer_move(Point::new(200.0, 90.0));
        sm.on_pointer_up();
        for (index, item) in sm.scene.items().iter().enumerate() {
            assert!(matches!(item, Annotation::Step { number, .. } if *number == index as u32 + 7));
        }
        assert_eq!(sm.scene.next_step_number(), 11);
        assert!(sm.scene.undo());
        assert_eq!(sm.scene.next_step_number(), 10);
        sm.scene.rebase(Point::new(30.0, 20.0));
        assert!(sm.scene.redo());
        assert!(matches!(sm.scene.items()[3], Annotation::Step { center, number: 10, .. }
            if center == Point::new(170.0, 70.0)));
        sm.scene.clear();
        assert_eq!(sm.scene.next_step_number(), 7);
        assert!(sm.scene.undo());
        assert_eq!(sm.scene.next_step_number(), 11);
        sm.on_right_click();
        assert_eq!(sm.scene.next_step_number(), 1);
        assert!(!sm.scene.can_undo());
    }

    #[test]
    fn solid_drag_move_and_undo() {
        let bounds = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut sm = CaptureStateMachine::new(bounds, Some(bounds));
        sm.styles.privacy_sub = PrivacySubTool::Solid;
        sm.select_tool(ToolKind::Privacy);
        sm.on_pointer_down(Point::new(100.0, 80.0));
        sm.on_pointer_move(Point::new(20.0, 30.0));
        sm.on_pointer_up();
        sm.select_tool(ToolKind::Privacy);
        sm.on_pointer_down(Point::new(50.0, 50.0));
        sm.on_pointer_move(Point::new(60.0, 50.0));
        sm.on_pointer_up();
        assert_eq!(sm.scene.items(), &[Annotation::Solid { rect: Rect::new(30.0, 30.0, 80.0, 50.0) }]);
        assert!(sm.scene.undo());
        assert!(sm.scene.undo());
        assert!(sm.scene.is_empty());
        assert!(sm.scene.redo());
        assert_eq!(sm.scene.hit_test_top(Point::new(21.0, 40.0)), Some(0));
    }

    fn step(number: u32) -> Annotation {
        Annotation::Step {
            center: Point::new(50.0, 50.0),
            number,
            color: PRESET_COLORS[0],
            size: StrokeSize::Medium,
        }
    }

    #[test]
    fn changing_text_preserves_layer_order_and_undo() {
        let mut scene = SceneGraph::new();
        let label = Annotation::Text {
            pos: Point::new(1.0, 3.0),
            text: "旧".into(),
            color: PRESET_COLORS[2],
            size: StrokeSize::Large,
        };
        scene.push(label.clone());
        scene.push(step(1));
        scene.update_text(0, "新".into());
        let edited = scene.items().to_vec();
        assert!(scene.undo());
        assert_eq!(scene.items(), &[label, step(1)]);
        scene.update_text(0, "旧".into());
        assert!(scene.redo());
        assert_eq!(scene.items(), edited);
    }

    #[test]
    fn cancelled_move_restores_position_and_redo() {
        let mut scene = SceneGraph::new();
        scene.push(step(1));
        scene.push(step(2));
        assert!(scene.undo());
        scene.selected_index = Some(0);
        scene.translate_selected(12.0, -4.0);
        scene.cancel_move();
        assert_eq!(scene.items(), &[step(1)]);
        assert!(scene.redo());
        assert_eq!(scene.items(), &[step(1), step(2)]);
    }

    #[test]
    fn click_and_round_trip_drag_preserve_redo() {
        let bounds = Rect::new(0.0, 0.0, 200.0, 200.0);
        let mut state = CaptureStateMachine::new(bounds, Some(bounds));
        state.scene.push(step(1));
        state.scene.push(step(2));
        assert!(state.scene.undo());
        let start = Point::new(50.0, 50.0);
        state.on_pointer_down(start);
        state.on_pointer_move(start);
        state.on_pointer_up();
        assert!(state.scene.can_redo());

        state.on_pointer_down(start);
        state.on_pointer_move(Point::new(70.0, 55.0));
        assert!(!state.scene.can_redo());
        state.on_pointer_move(start);
        state.on_pointer_up();
        assert!(state.scene.redo());
        assert_eq!(state.scene.items(), &[step(1), step(2)]);
        assert!(state.scene.undo());
        assert!(state.scene.undo());
        assert!(state.scene.is_empty());
    }

    #[test]
    fn fractional_round_trip_does_not_consume_an_undo_step() {
        let mut scene = SceneGraph::new();
        scene.push(step(1));
        scene.snapshot_before_move();
        for dx in [0.1, 0.2, -0.3] {
            scene.translate_selected(dx, 0.0);
        }
        scene.finish_move();
        assert!(scene.undo());
        assert!(scene.is_empty());
    }

    #[test]
    fn revision_tracks_geometry_selection_and_successful_edits() {
        let mut scene = SceneGraph::new();
        let initial = scene.revision();
        scene.clear();
        assert!(!scene.undo());
        assert!(!scene.redo());
        assert!(!scene.delete_selected());
        assert_eq!(scene.revision(), initial);
        scene.push(step(1));
        assert_eq!(scene.revision(), initial + 1);
        scene.snapshot_before_move();
        scene.translate_selected(0.0, 0.0);
        assert_eq!(scene.revision(), initial + 1);
        scene.translate_selected(2.0, 1.0);
        assert_eq!(scene.revision(), initial + 2);
        scene.translate_selected(1.0, 2.0);
        assert_eq!(scene.revision(), initial + 3);
        let moved = scene.items()[0].clone();
        assert!(scene.undo());
        assert_eq!(scene.items(), &[step(1)]);
        assert_eq!(scene.revision(), initial + 4);
        assert!(scene.redo());
        assert_eq!(scene.items(), &[moved]);
        assert_eq!(scene.revision(), initial + 5);
        scene.selected_index = Some(0);
        assert_eq!(scene.revision(), initial + 6);
        assert_eq!(scene.revision(), initial + 6);
        assert!(scene.delete_selected());
        assert_eq!(scene.revision(), initial + 7);
        assert!(scene.undo());
        scene.clear();
        assert_eq!(scene.revision(), initial + 9);
    }

    #[test]
    fn delete_clear_and_redo_preserve_order_and_transfer_stroke_storage() {
        let mut scene = SceneGraph::new();
        let points = vec![Point::new(5.0, 6.0); 4096];
        let allocation = points.as_ptr();
        scene.push(Annotation::Freehand {
            points,
            color: PRESET_COLORS[1],
            size: StrokeSize::Small,
            highlighter: false,
        });
        scene.push(step(1));
        scene.push(step(2));
        scene.selected_index = Some(1);
        assert!(scene.delete_selected());
        assert_eq!(scene.items()[1], step(2));
        scene.clear();
        assert!(scene.undo());
        assert!(scene.undo());
        assert_eq!(&scene.items()[1..], &[step(1), step(2)]);
        let Annotation::Freehand { points, .. } = &scene.items()[0] else {
            panic!("stroke lost");
        };
        assert_eq!(allocation, points.as_ptr());
        assert!(scene.redo());
        assert_eq!(scene.items()[1], step(2));
        assert!(scene.redo());
        assert!(scene.is_empty());
        assert!(scene.undo());
        scene.push(step(3));
        assert!(!scene.can_redo());
    }

    #[test]
    fn undo_is_bounded_by_step_count_and_dynamic_payloads() {
        let mut scene = SceneGraph::new();
        for n in 0..MAX_EDITS + 3 {
            scene.push(step(n as u32));
        }
        for _ in 0..MAX_EDITS {
            assert!(scene.undo());
        }
        assert!(!scene.can_undo());
        assert_eq!(scene.items().len(), 3);
        let text = String::with_capacity(MAX_EDIT_BYTES);
        scene.push(Annotation::Text {
            pos: Point::new(5.0, 6.0),
            text,
            color: PRESET_COLORS[0],
            size: StrokeSize::Small,
        });
        assert!(scene.delete_selected());
        assert!(!scene.can_undo());
        assert!(!scene.can_redo());
        scene.push(step(4));
        assert!(scene.undo());
        assert_eq!(scene.items().len(), 3);
    }

    #[test]
    fn cloned_scene_accounts_for_its_own_undo_allocations() {
        let mut scene = SceneGraph::new();
        let mut points = Vec::with_capacity(1024);
        points.extend([Point::new(1.0, 1.0), Point::new(2.0, 2.0)]);
        scene.push(Annotation::Freehand {
            points,
            color: PRESET_COLORS[0],
            size: StrokeSize::Small,
            highlighter: false,
        });
        scene.clear();
        let mut copy = scene.clone();
        assert!(copy.undo());
        assert!(copy.undo());
        assert_eq!(copy.undo_stack.bytes, 0);
        assert_eq!(scene.revision(), 2);
        assert_eq!(copy.revision(), 4);
    }
}
