use crate::annotation::{Annotation, PenSubTool, PrivacySubTool, SceneGraph, ShapeSubTool, ToolKind, ToolStyleMemory};
use crate::geometry::{Point, Rect, ResizeHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Idle,
    Selecting,
    Editing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureAction {
    None,
    Redraw,
    EnterEditor,
    CopyAndExit,
    SaveAndExit,
    PinSelection,
    RunOcr,
    OpenAiPreset(String),
    CopyColor,
    Cancel,
    StartRecording { fullscreen: bool },
    ToggleRecSysAudio,
    ToggleRecMic,
    ToggleRecFormat,
    ToggleRecRetina,
}

#[derive(Debug, Clone)]
enum DragKind {
    CreatingSelection { start: Point, moving: bool },
    MovingSelection { start: Point, orig: Rect },
    ResizingSelection { handle: ResizeHandle, orig: Rect },
    DrawingAnnotation { start: Point },
    MovingAnnotation { start: Point },
    Duplicating { start: Point, index: usize },
}

/// Pure state machine driving the Snipaste / WeChat-style capture workflow.
pub struct CaptureStateMachine {
    pub mode: CaptureMode,
    pub bounds: Rect,
    pub selection: Option<Rect>,
    pub hover_window: Option<Rect>,
    pub hover_window_id: Option<u32>,
    pub selected_window_id: Option<u32>,
    pub cursor: Point,
    pub active_tool: Option<ToolKind>,
    pub styles: ToolStyleMemory,
    pub scene: SceneGraph,
    pub draft: Option<Annotation>,
    pub ai_menu_open: bool,
    pub text_input: Option<(Point, String)>,
    drag: Option<DragKind>,
}

impl CaptureStateMachine {
    pub fn new(bounds: Rect, last_selection: Option<Rect>) -> Self {
        let clamped_last = last_selection
            .filter(|r| r.w >= 12.0 && r.h >= 12.0)
            .map(|r| r.clamp_within(bounds));
        Self {
            mode: if clamped_last.is_some() {
                CaptureMode::Editing
            } else {
                CaptureMode::Selecting
            },
            bounds,
            selection: clamped_last,
            hover_window: None,
            hover_window_id: None,
            selected_window_id: None,
            cursor: Point::new(bounds.w * 0.5, bounds.h * 0.5),
            active_tool: None,
            styles: ToolStyleMemory::default(),
            scene: SceneGraph::new(),
            draft: None,
            ai_menu_open: false,
            text_input: None,
            drag: None,
        }
    }

    pub fn select_tool(&mut self, tool: ToolKind) {
        self.commit_text_input();
        self.ai_menu_open = false;
        self.active_tool = if self.active_tool == Some(tool) {
            None
        } else {
            Some(tool)
        };
        self.scene.selected_index = None;
    }

    pub fn commit_text_input(&mut self) {
        if let Some((pos, text)) = self.text_input.take() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let mut label = self.make_draft(ToolKind::Text, pos, pos);
                if let Annotation::Text { text, .. } | Annotation::Bubble { text, .. } = &mut label {
                    *text = trimmed.to_owned();
                }
                self.scene.push(label);
            }
        }
    }

    pub fn on_pointer_down(&mut self, p: Point) -> CaptureAction {
        self.on_pointer_down_with_duplicate(p, false)
    }

    pub fn on_pointer_down_with_duplicate(&mut self, p: Point, duplicate: bool) -> CaptureAction {
        self.cursor = p;
        self.ai_menu_open = false;

        match self.mode {
            CaptureMode::Idle => CaptureAction::None,
            CaptureMode::Selecting => {
                self.drag = Some(DragKind::CreatingSelection { start: p, moving: false });
                self.selection = Some(Rect::new(p.x, p.y, 1.0, 1.0));
                CaptureAction::Redraw
            }
            CaptureMode::Editing => {
                self.commit_text_input();
                let Some(sel) = self.selection else {
                    self.mode = CaptureMode::Selecting;
                    return CaptureAction::Redraw;
                };

                if let Some(tool) = self.active_tool {
                    if !sel.contains(p) {
                        return CaptureAction::None;
                    }
                    match tool {
                        ToolKind::Step => {
                            let style = self.styles.step;
                            let num = self.scene.next_step_number();
                            self.scene.push(Annotation::Step {
                                center: p,
                                number: num,
                                color: style.color,
                                size: style.size,
                            });
                            CaptureAction::Redraw
                        }
                        ToolKind::Text => {
                            self.text_input = Some((p, String::new()));
                            CaptureAction::Redraw
                        }
                        _ => {
                            self.draft = Some(self.make_draft(tool, p, p));
                            self.drag = Some(DragKind::DrawingAnnotation { start: p });
                            CaptureAction::Redraw
                        }
                    }
                } else if let Some(handle) = sel.hit_test_handle(p, 9.0) {
                    self.drag = Some(DragKind::ResizingSelection {
                        handle,
                        orig: sel,
                    });
                    CaptureAction::Redraw
                } else if let Some(idx) = self.scene.hit_test_top(p) {
                    self.scene.selected_index = Some(idx);
                    if duplicate {
                        self.drag = Some(DragKind::Duplicating { start: p, index: idx });
                        return CaptureAction::Redraw;
                    }
                    self.scene.snapshot_before_move();
                    self.drag = Some(DragKind::MovingAnnotation { start: p });
                    CaptureAction::Redraw
                } else if sel.contains(p) {
                    self.scene.selected_index = None;
                    self.drag = Some(DragKind::MovingSelection {
                        start: p,
                        orig: sel,
                    });
                    CaptureAction::Redraw
                } else {
                    CaptureAction::None
                }
            }
        }
    }

    pub fn on_pointer_move(&mut self, p: Point) -> CaptureAction {
        self.drag_to(p, false)
    }

    pub fn update_square_constraint(&mut self, square: bool) -> bool {
        if matches!(self.drag, Some(DragKind::CreatingSelection { moving: false, .. })) {
            self.drag_to(self.cursor, square);
            return true;
        }
        false
    }

    pub fn set_selection_move(&mut self, pressed: bool) -> bool {
        if let Some(DragKind::CreatingSelection { moving, .. }) = &mut self.drag {
            *moving = pressed;
            return true;
        }
        false
    }

    pub fn drag_to(&mut self, p: Point, square: bool) -> CaptureAction {
        let previous = self.cursor;
        self.cursor = p;
        let Some(drag) = self.drag.clone() else {
            return CaptureAction::Redraw;
        };

        match drag {
            DragKind::CreatingSelection { start, moving } => {
                self.selected_window_id = None;
                if moving {
                    if let Some(orig) = self.selection {
                        let moved = orig.translate(p.x - previous.x, p.y - previous.y).clamp_within(self.bounds);
                        self.drag = Some(DragKind::CreatingSelection {
                            start: Point::new(start.x + moved.x - orig.x, start.y + moved.y - orig.y),
                            moving,
                        });
                        self.selection = Some(moved);
                    }
                    return CaptureAction::Redraw;
                }
                let mut end = Point::new(
                    p.x.clamp(self.bounds.x, self.bounds.right()),
                    p.y.clamp(self.bounds.y, self.bounds.bottom()),
                );
                if square {
                    end = self.bounds.square_endpoint(start, end);
                }
                self.selection = Some(Rect::from_points(start, end).clamp_within(self.bounds));
                CaptureAction::Redraw
            }
            DragKind::MovingSelection { start, orig } => {
                self.selected_window_id = None;
                let moved = orig.translate(p.x - start.x, p.y - start.y);
                self.selection = Some(moved.clamp_within(self.bounds));
                CaptureAction::Redraw
            }
            DragKind::ResizingSelection { handle, orig } => {
                self.selected_window_id = None;
                let resized = orig.resize_with_handle(handle, p, 12.0);
                self.selection = Some(resized.clamp_within(self.bounds));
                CaptureAction::Redraw
            }
            DragKind::DrawingAnnotation { start } => {
                if let Some(tool) = self.active_tool {
                    if let Some(Annotation::Freehand { points, .. }) = self.draft.as_mut() {
                        Annotation::append_freehand_point(points, p);
                    } else {
                        self.draft = Some(self.make_draft(tool, start, p));
                    }
                }
                CaptureAction::Redraw
            }
            DragKind::Duplicating { start, index } => {
                if let Some(draft) = self.draft.as_mut() {
                    draft.translate(p.x - previous.x, p.y - previous.y);
                } else if start.distance_to(p) >= 3.0 {
                    self.draft = self.scene.duplicate(index);
                    if let Some(draft) = self.draft.as_mut() {
                        draft.translate(p.x - start.x, p.y - start.y);
                    }
                }
                CaptureAction::Redraw
            }
            DragKind::MovingAnnotation { start } => {
                let dx = p.x - start.x;
                let dy = p.y - start.y;
                self.scene.translate_selected(dx, dy);
                self.drag = Some(DragKind::MovingAnnotation { start: p });
                CaptureAction::Redraw
            }
        }
    }

    pub fn on_pointer_up(&mut self) -> CaptureAction {
        let Some(drag) = self.drag.take() else {
            return CaptureAction::None;
        };

        match drag {
            DragKind::CreatingSelection { .. } => {
                if let Some(sel) = self.selection {
                    if sel.w < 6.0 || sel.h < 6.0 {
                        // Treat as click on snapped window if available.
                        if let Some(win) = self.hover_window {
                            self.selection = Some(win);
                            self.selected_window_id = self.hover_window_id;
                            self.mode = CaptureMode::Editing;
                        } else {
                            self.selection = None;
                            self.selected_window_id = None;
                            self.mode = CaptureMode::Selecting;
                        }
                    } else {
                        self.selected_window_id = None;
                        self.mode = CaptureMode::Editing;
                    }
                }
                CaptureAction::Redraw
            }
            DragKind::DrawingAnnotation { .. } | DragKind::Duplicating { .. } => {
                if let Some(draft) = self.draft.take() {
                    let valid = match &draft {
                        Annotation::Solid { rect } => rect.w > 0.0 && rect.h > 0.0,
                        Annotation::Freehand { points, .. } => points.len() >= 2,
                        Annotation::Arrow { start, end, .. }
                        | Annotation::Curve { start, end, .. } => start.distance_to(*end) >= 4.0,
                        Annotation::Rect { rect, .. }
                        | Annotation::Lens { mirror: rect, .. }
                        | Annotation::Spotlight { rect, .. }
                        | Annotation::Filled { rect, .. }
                        | Annotation::Ellipse { rect, .. }
                        | Annotation::Mosaic { rect, .. }
                        | Annotation::Blur { rect, .. } => rect.w >= 4.0 && rect.h >= 4.0,
                        _ => true,
                    };
                    if valid {
                        self.scene.push(draft);
                    }
                }
                CaptureAction::Redraw
            }
            DragKind::MovingAnnotation { .. } => {
                self.scene.finish_move();
                CaptureAction::Redraw
            }
            _ => CaptureAction::Redraw,
        }
    }

    /// Snipaste / WeChat progressive right-click unwind:
    /// 1. If AI menu open -> close menu
    /// 2. If text input active -> cancel text input
    /// 3. If active drawing tool -> exit tool back to move/resize
    /// 4. If selection exists -> clear selection back to Selecting mode
    /// 5. Otherwise -> Cancel capture and release buffers
    pub fn on_right_click(&mut self) -> CaptureAction {
        if self.ai_menu_open {
            self.ai_menu_open = false;
            return CaptureAction::Redraw;
        }
        if self.text_input.is_some() {
            self.text_input = None;
            return CaptureAction::Redraw;
        }
        if self.active_tool.is_some() {
            self.active_tool = None;
            return CaptureAction::Redraw;
        }
        if self.selection.is_some() {
            self.drag = None;
            self.selection = None;
            self.selected_window_id = None;
            self.scene = SceneGraph::new();
            self.draft = None;
            self.mode = CaptureMode::Selecting;
            return CaptureAction::Redraw;
        }
        CaptureAction::Cancel
    }

    pub fn nudge_selection(&mut self, dx: f64, dy: f64) -> CaptureAction {
        if let Some(sel) = self.selection {
            self.selected_window_id = None;
            self.selection = Some(sel.translate(dx, dy).clamp_within(self.bounds));
            return CaptureAction::Redraw;
        }
        CaptureAction::None
    }

    fn make_draft(&self, tool: ToolKind, start: Point, end: Point) -> Annotation {
        self.styles.draft(&self.scene, tool, start, end)
    }
}

impl ToolStyleMemory {
    pub fn draft(&self, scene: &SceneGraph, tool: ToolKind, start: Point, end: Point) -> Annotation {
        let style = self.style_for(tool);
        let rect = Rect::from_points(start, end);
        match tool {
            ToolKind::Lens => {
                let ratio = 10.0 / f64::from(self.lens_zoom.max(10));
                let w = rect.w * ratio;
                let h = rect.h * ratio;
                Annotation::Lens {
                    source: Rect::new(rect.x + (rect.w - w) / 2.0, rect.y + (rect.h - h) / 2.0, w, h),
                    mirror: rect,
                    round: self.lens_round,
                }
            }
            ToolKind::Spotlight => Annotation::Spotlight {
                rect,
                ellipse: self.spot_ellipse,
                opacity: self.spot_opacity,
            },
            ToolKind::Shape if self.fill[3] != 0 => Annotation::Filled {
                rect,
                ellipse: self.shape_sub == ShapeSubTool::Ellipse,
                color: style.color,
                fill: self.fill,
                size: style.size,
            },
            ToolKind::Shape => match self.shape_sub {
                ShapeSubTool::Rect => Annotation::Rect {
                    rect,
                    color: style.color,
                    size: style.size,
                    radius: 4.0,
                },
                ShapeSubTool::Ellipse => Annotation::Ellipse {
                    rect,
                    color: style.color,
                    size: style.size,
                },
            },
            ToolKind::Arrow if self.curved || self.double => Annotation::Curve {
                start,
                end,
                control: self.curved.then(|| Point::new(
                    (start.x + end.x) * 0.5 + (end.y - start.y) * 0.35,
                    (start.y + end.y) * 0.5 - (end.x - start.x) * 0.35,
                )),
                double: self.double,
                color: style.color,
                size: style.size,
            },
            ToolKind::Arrow => Annotation::Arrow {
                start,
                end,
                color: style.color,
                size: style.size,
            },
            ToolKind::Pen => Annotation::Freehand {
                points: vec![start, end],
                color: style.color,
                size: style.size,
                highlighter: self.pen_sub == PenSubTool::Highlighter,
            },
            ToolKind::Privacy => match self.privacy_sub {
                PrivacySubTool::Solid => Annotation::Solid { rect },
                PrivacySubTool::Mosaic => Annotation::Mosaic {
                    rect,
                    block: style.size.mosaic_block(),
                },
                PrivacySubTool::Blur => Annotation::Blur {
                    rect,
                    radius: style.size.mosaic_block(),
                },
            },
            ToolKind::Text if self.bubble => {
                let em = f64::from(style.size.font_size());
                Annotation::Bubble {
                    pos: start,
                    tip: Point::new(start.x - em, start.y + 2.5 * em),
                    text: String::new(),
                    color: style.color,
                    size: style.size,
                }
            }
            ToolKind::Text => Annotation::Text {
                pos: start,
                text: String::new(),
                color: style.color,
                size: style.size,
            },
            ToolKind::Step => Annotation::Step {
                center: start,
                number: scene.next_step_number(),
                color: style.color,
                size: style.size,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_while_selecting_then_resume_from_translated_anchor() {
        let mut sm = CaptureStateMachine::new(Rect::new(0.0, 0.0, 200.0, 150.0), None);
        sm.on_pointer_down(Point::new(20.0, 30.0));
        sm.drag_to(Point::new(60.0, 50.0), true);
        assert_eq!(sm.selection, Some(Rect::new(20.0, 30.0, 40.0, 40.0)));
        assert!(sm.set_selection_move(true));
        sm.drag_to(Point::new(70.0, 70.0), true);
        assert_eq!(sm.selection, Some(Rect::new(30.0, 50.0, 40.0, 40.0)));
        sm.set_selection_move(false);
        sm.drag_to(Point::new(180.0, 20.0), true);
        assert_eq!(sm.selection, Some(Rect::new(30.0, 0.0, 50.0, 50.0)));
        sm.on_pointer_up();
        assert!(!sm.set_selection_move(true));
    }
}
