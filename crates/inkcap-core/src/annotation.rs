use std::collections::VecDeque;
use std::mem::{self, size_of};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::geometry::{Point, Rect};

mod spatial;
#[cfg(test)]
mod v110_tests;

/// Six Apple / Shottr studio annotation colors.
pub const PRESET_COLORS: [[u8; 4]; 6] = [
    [255, 59, 48, 255],  // Red #FF3B30
    [255, 149, 0, 255],  // Orange #FF9500
    [255, 204, 0, 255],  // Yellow #FFCC00
    [52, 199, 89, 255],  // Green #34C759
    [0, 122, 255, 255],  // Blue #007AFF
    [29, 29, 31, 255],   // Charcoal #1D1D1F
];

/// Drawing tools in toolbar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    Shape,
    Arrow,
    Pen,
    Privacy,
    Text,
    Step,
    Lens,
    Spotlight,
}

impl ToolKind {
    pub const ALL: [ToolKind; 8] = [
        ToolKind::Shape,
        ToolKind::Arrow,
        ToolKind::Pen,
        ToolKind::Privacy,
        ToolKind::Text,
        ToolKind::Step,
        ToolKind::Lens,
        ToolKind::Spotlight,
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
    /// Fixed-point multiplier keeps style equality and the original three presets.
    Scaled { preset_index: u8, millionths: u32 },
}

impl StrokeSize {
    pub const ALL: [StrokeSize; 3] = [StrokeSize::Small, StrokeSize::Medium, StrokeSize::Large];

    fn parts(self) -> (usize, u32) {
        match self {
            Self::Small => (0, 1_000_000),
            Self::Medium => (1, 1_000_000),
            Self::Large => (2, 1_000_000),
            Self::Scaled { preset_index, millionths } => {
                (usize::from(preset_index.min(2)), millionths.max(1))
            }
        }
    }

    pub fn preset(self) -> Self {
        Self::ALL[self.parts().0]
    }

    pub fn scaled(self, factor: f64) -> Self {
        let (index, units) = self.parts();
        let millionths = (units as f64 * factor).round().max(1.0) as u32;
        if millionths == 1_000_000 {
            self.preset()
        } else {
            Self::Scaled { preset_index: index as u8, millionths }
        }
    }

    fn dimension(self, values: [f32; 3]) -> f32 {
        let (index, units) = self.parts();
        values[index] * (units as f32 / 1_000_000.0)
    }

    pub fn line_width(self) -> f32 {
        self.dimension([2.0, 3.5, 5.5])
    }

    pub fn font_size(self) -> f32 {
        self.dimension([14.0, 18.0, 24.0])
    }

    pub fn step_radius(self) -> f32 {
        self.dimension([11.0, 14.0, 17.0])
    }

    pub fn mosaic_block(self) -> u32 {
        self.dimension([6.0, 10.0, 16.0]).round().max(1.0) as u32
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
    pub curved: bool,
    pub double: bool,
    pub bubble: bool,
    pub fill: [u8; 4],
    pub lens_round: bool,
    pub lens_zoom: u8,
    pub spot_ellipse: bool,
    pub spot_opacity: u8,
    pub lens: ToolStyle,
    pub spotlight: ToolStyle,
}

impl Default for ToolStyleMemory {
    fn default() -> Self {
        Self {
            curved: false,
            double: false,
            bubble: false,
            fill: [0; 4],
            lens_round: true,
            lens_zoom: 20,
            spot_ellipse: true,
            spot_opacity: 128,
            lens: ToolStyle { color: PRESET_COLORS[4], size: StrokeSize::Medium },
            spotlight: ToolStyle { color: PRESET_COLORS[5], size: StrokeSize::Medium },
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
            ToolKind::Lens => self.lens,
            ToolKind::Spotlight => self.spotlight,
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
            ToolKind::Lens => &mut self.lens,
            ToolKind::Spotlight => &mut self.spotlight,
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
    Curve {
        start: Point,
        end: Point,
        control: Option<Point>,
        double: bool,
        color: [u8; 4],
        size: StrokeSize,
    },
    Bubble {
        pos: Point,
        tip: Point,
        text: String,
        color: [u8; 4],
        size: StrokeSize,
    },
    Filled {
        rect: Rect,
        ellipse: bool,
        color: [u8; 4],
        fill: [u8; 4],
        size: StrokeSize,
    },
    Lens {
        source: Rect,
        mirror: Rect,
        round: bool,
    },
    Spotlight {
        rect: Rect,
        ellipse: bool,
        opacity: u8,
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

    pub fn is_privacy(&self) -> bool {
        matches!(self, Self::Solid { .. } | Self::Mosaic { .. } | Self::Blur { .. })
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
            Self::Text { text, .. } | Self::Bubble { text, .. } => text.capacity(),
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
    Splice(usize, usize, Vec<Annotation>),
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
                Self::Restore(items) | Self::Splice(_, _, items) => {
                    items.capacity() * size_of::<Annotation>()
                        + items.iter().map(Annotation::heap_bytes).sum::<usize>()
                }
                _ => 0,
            }
    }

    fn apply(self, items: &mut Vec<Annotation>) -> Self {
        match self {
            Self::Remove(index) => Self::Insert(index, items.remove(index)),
            Self::Splice(start, count, group) => {
                let inserted = group.len();
                let removed = items.splice(start..start + count, group).collect();
                Self::Splice(start, inserted, removed)
            }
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

    pub fn snapshot(&self) -> Self {
        Self {
            step_start: self.step_start,
            items: self.items.clone(),
            ..Self::default()
        }
    }

    /// Keep visible objects in layer order, with no transient editing state.
    pub fn filtered(&self, keep: impl Fn(&Annotation) -> bool) -> Self {
        Self {
            step_start: self.step_start,
            items: self.items.iter().filter(|item| keep(item)).cloned().collect(),
            ..Self::default()
        }
    }

    /// Heap allocations retained by the document, including undo and redo.
    pub fn retained_bytes(&self) -> usize {
        let mut bytes = self.items.capacity() * size_of::<Annotation>()
            + self.items.iter().map(Annotation::heap_bytes).sum::<usize>();
        for stack in [&self.undo_stack, &self.redo_stack] {
            bytes += stack.bytes + (stack.edits.capacity() - stack.edits.len()) * size_of::<Edit>();
        }
        bytes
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
                Edit::Restore(items) | Edit::Splice(_, _, items) => items.iter_mut().for_each(translate),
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

    /// Append in layer order as one edit, selecting the topmost new object.
    pub fn push_group(&mut self, items: Vec<Annotation>) {
        if items.is_empty() {
            return;
        }
        self.finish_move();
        let start = self.items.len();
        self.items.extend(items);
        self.record(Edit::Splice(start, self.items.len() - start, Vec::new()));
        self.selected_index = Some(self.items.len() - 1);
        self.changed();
    }

    pub fn update_text(&mut self, index: usize, value: String) {
        if value.trim().is_empty() {
            return;
        }
        let object = match self.items.get(index) {
            Some(Annotation::Text { pos, color, size, .. }) => Annotation::Text {
                pos: *pos, color: *color, size: *size, text: value,
            },
            Some(Annotation::Bubble { pos, tip, color, size, .. }) => Annotation::Bubble {
                pos: *pos, tip: *tip, color: *color, size: *size, text: value,
            },
            _ => return,
        };
        self.replace(index, object);
    }

    /// Preview a drag without touching history. Restore the original through
    /// this method before committing the final value with `replace`.
    pub fn preview_replace(&mut self, index: usize, item: Annotation) {
        let Some(current) = self.items.get_mut(index) else {
            return;
        };
        if *current != item {
            *current = item;
            self.changed();
        }
    }

    pub fn replace(&mut self, index: usize, object: Annotation) {
        if !self.items.get(index).is_some_and(|old| old != &object) {
            return;
        }
        self.finish_move();
        let original = mem::replace(&mut self.items[index], object);
        self.record(Edit::Replace(index, original));
        self.changed();
    }

    /// Replace a mask and its projections in one undoable operation.
    pub fn replace_group(&mut self, index: usize, group: Vec<Annotation>) {
        if index >= self.items.len() || group.is_empty() {
            return;
        }
        if group.len() == 1 {
            self.replace(index, group.into_iter().next().unwrap());
            return;
        }
        self.finish_move();
        let last = index + group.len() - 1;
        let inverse = Edit::Splice(index, 1, group).apply(&mut self.items);
        self.record(inverse);
        self.selected_index = Some(last);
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
    fn preview_preserves_redo_and_commits_only_the_final_replacement() {
        let mut scene = SceneGraph::new();
        scene.push(step(1));
        scene.push(step(2));
        scene.push(step(3));
        assert!(scene.undo());
        scene.selected_index = Some(1);
        let revision = scene.revision();
        scene.preview_replace(9, step(4));
        scene.preview_replace(0, step(1));
        assert_eq!(scene.revision(), revision);
        scene.preview_replace(0, step(4));
        scene.preview_replace(0, step(5));
        assert_eq!(scene.items(), &[step(5), step(2)]);
        assert_eq!(scene.selected_index, Some(1));
        assert_eq!(scene.revision(), revision + 2);
        scene.preview_replace(0, step(1));
        assert!(scene.can_redo());
        scene.replace(0, step(5));
        assert!(!scene.can_redo());
        assert!(scene.undo());
        assert_eq!(scene.items(), &[step(1), step(2)]);
        assert!(scene.undo());
        assert_eq!(scene.items(), &[step(1)]);
    }

    #[test]
    fn grouped_masks_rebase_and_replay_as_one_edit() {
        let mut scene = SceneGraph::new();
        let rect = Rect::new(20., 30., 40., 50.);
        scene.push(Annotation::Solid { rect });
        let revision = scene.revision();
        scene.push_group(vec![
            Annotation::Mosaic { rect, block: 8 },
            Annotation::Blur { rect: rect.translate(60., 0.), radius: 4 },
        ]);
        assert_eq!(scene.revision(), revision + 1);
        assert_eq!(scene.selected_index, Some(2));
        let transformed = scene.transformed(Rect::new(10., 10., 130., 80.), 2., 1);
        assert_eq!(transformed.items()[2], Annotation::Blur {
            rect: Rect::new(20., 140., 100., 80.),
            radius: 8,
        });
        assert!(scene.undo());
        assert_eq!(scene.items(), &[Annotation::Solid { rect }]);
        let revision = scene.revision();
        scene.push_group(Vec::new());
        assert_eq!(scene.revision(), revision);
        scene.rebase(Point::new(10., 20.));
        assert!(scene.redo());
        let rect = rect.translate(-10., -20.);
        assert_eq!(scene.items(), &[
            Annotation::Solid { rect },
            Annotation::Mosaic { rect, block: 8 },
            Annotation::Blur { rect: rect.translate(60., 0.), radius: 4 },
        ]);
        assert!(scene.undo());
        assert_eq!(scene.items().len(), 1);
        scene.push_group(vec![step(1)]);
        assert!(!scene.can_redo());
    }

    #[test]
    fn grouped_redo_charges_vector_and_dynamic_payloads_atomically() {
        let mut scene = SceneGraph::new();
        let label = |capacity| Annotation::Text {
            pos: Point::new(0., 0.),
            text: String::with_capacity(capacity),
            color: PRESET_COLORS[0],
            size: StrokeSize::Small,
        };
        scene.push_group(vec![label(4096), step(1)]);
        assert!(scene.undo());
        assert!(scene.redo_stack.bytes >= 4096 + 2 * size_of::<Annotation>());
        assert!(scene.retained_bytes() >= scene.redo_stack.bytes);
        let mut copy = scene.clone();
        assert!(copy.redo());
        assert_eq!(copy.redo_stack.bytes, 0);
        scene.push_group(vec![step(2), label(MAX_EDIT_BYTES)]);
        assert!(scene.undo());
        assert!(scene.is_empty());
        assert!(!scene.can_redo());
        assert_eq!(scene.redo_stack.bytes, 0);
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
