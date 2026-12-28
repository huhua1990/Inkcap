use std::num::NonZeroU32;
use std::rc::Rc;

use inkcap_core::{
    AiPreset, Annotation, PenSubTool, Point, PrivacySubTool, Rect, SceneGraph, ShapeSubTool,
    ToolKind, ToolStyleMemory, PRESET_COLORS,
};
use inkcap_platform::{configure_editor_window, is_system_dark_mode, set_window_topmost};
use inkcap_render::{
    export_editor_rgba, render_editor_window, rgba_to_softbuffer_u32, EditorHitTarget,
    EditorLayout, EditorRenderState, TextRenderer,
};
use softbuffer::{Context, Surface};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::{Key, ModifiersState};
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "macos")]
use tao::platform::macos::WindowExtMacOS;
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorAction {
    None,
    Redraw,
    CopyAndClose,
    CopyColor(String),
    SaveAndClose,
    PinAndClose,
    RunOcr,
    OpenAiPreset(String),
    Minimize,
    ToggleMaximize,
    Close,
}

#[derive(Debug, Clone)]
enum EditorDrag {
    Drawing { start: Point },
    Moving { last: Point },
}

/// 1:1 Shottr Stage ② unified top-toolbar editor window.
pub struct ShottrEditorSession {
    pub window: Rc<Window>,
    pub surface: Surface<Rc<Window>, Rc<Window>>,
    pub base_rgba: Vec<u8>,
    pub img_w: u32,
    pub img_h: u32,
    pub img_logical_w: f64,
    pub img_logical_h: f64,
    pub scale_factor: f64,
    pub zoom: f64,
    pub hovered_color: Option<[u8; 4]>,
    pub scene: SceneGraph,
    pub styles: ToolStyleMemory,
    pub active_tool: Option<ToolKind>,
    pub draft: Option<Annotation>,
    pub text_input: Option<(Point, String)>,
    pub ai_menu_open: bool,
    pub cursor: Point,
    pub layout: EditorLayout,
    drag: Option<EditorDrag>,
    scratch_u32: Vec<u32>,
}

impl ShottrEditorSession {
    #[allow(clippy::too_many_arguments)]
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        base_rgba: Vec<u8>,
        img_w: u32,
        img_h: u32,
        scale_factor: f64,
        prefer_100_zoom: bool,
        always_on_top: bool,
        presets: &[AiPreset],
        text_renderer: &TextRenderer,
    ) -> Result<Self, String> {
        let img_logical_w = (img_w as f64 / scale_factor.max(1.0)).max(80.0);
        let img_logical_h = (img_h as f64 / scale_factor.max(1.0)).max(60.0);
        let win_w = (img_logical_w + 88.0).clamp(880.0, 1220.0);
        let win_h = (img_logical_h + 132.0).clamp(460.0, 780.0);

        let initial_zoom = if prefer_100_zoom {
            1.0
        } else {
            let avail_w = (win_w - 48.0).max(120.0);
            let avail_h = (win_h - 90.0).max(120.0);
            (avail_w / img_logical_w).min(avail_h / img_logical_h).min(1.0)
        };

        #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
        let mut builder = WindowBuilder::new()
            .with_title("Inkcap")
            .with_inner_size(LogicalSize::new(win_w, win_h))
            .with_min_inner_size(LogicalSize::new(860.0, 400.0))
            .with_resizable(true);
        #[cfg(target_os = "windows")]
        {
            builder = builder.with_decorations(false);
        }
        let win = builder
            .build(event_loop)
            .map_err(|e| format!("editor window failed: {e}"))?;

        #[cfg(target_os = "macos")]
        {
            configure_editor_window(win.ns_window());
            set_window_topmost(win.ns_window(), always_on_top);
        }
        #[cfg(target_os = "windows")]
        {
            configure_editor_window(win.hwnd() as *mut std::ffi::c_void);
            set_window_topmost(win.hwnd() as *mut std::ffi::c_void, always_on_top);
        }

        let win_rc = Rc::new(win);
        let ctx = Context::new(win_rc.clone()).map_err(|e| format!("editor softbuffer ctx: {e}"))?;
        let surface = Surface::new(&ctx, win_rc.clone())
            .map_err(|e| format!("editor softbuffer surface: {e}"))?;

        let mut session = Self {
            window: win_rc,
            surface,
            base_rgba,
            img_w,
            img_h,
            img_logical_w,
            img_logical_h,
            scale_factor: scale_factor.max(1.0),
            zoom: initial_zoom,
            hovered_color: Some([248, 249, 250, 255]),
            scene: SceneGraph::new(),
            styles: ToolStyleMemory::default(),
            active_tool: None,
            draft: None,
            text_input: None,
            ai_menu_open: false,
            cursor: Point::new(0.0, 0.0),
            layout: EditorLayout::default(),
            drag: None,
            scratch_u32: Vec::new(),
        };
        session.redraw(presets, text_renderer);
        session.window.set_focus();
        Ok(session)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn export_rgba(&self, text_renderer: &TextRenderer) -> (Vec<u8>, u32, u32) {
        let out = export_editor_rgba(
            &self.base_rgba,
            self.img_w,
            self.img_h,
            self.scale_factor,
            &self.scene,
            text_renderer,
        );
        (out, self.img_w, self.img_h)
    }

    pub fn current_hex(&self) -> String {
        let c = self.hovered_color.unwrap_or([248, 249, 250, 255]);
        format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
    }

    pub fn adjust_zoom(&mut self, delta: f64) {
        self.zoom = (self.zoom + delta).clamp(0.25, 4.0);
    }

    pub fn redraw(&mut self, presets: &[AiPreset], text_renderer: &TextRenderer) {
        let phys = self.window.inner_size();
        let sf = self.window.scale_factor().max(1.0);
        self.scale_factor = sf;
        let win_w = (phys.width as f64 / sf).max(1.0);
        let win_h = (phys.height as f64 / sf).max(1.0);

        let state = EditorRenderState {
            win_w,
            win_h,
            scale_factor: sf,
            base_rgba: &self.base_rgba,
            img_w: self.img_w,
            img_h: self.img_h,
            img_logical_w: self.img_logical_w,
            img_logical_h: self.img_logical_h,
            zoom: self.zoom,
            hovered_color: self.hovered_color,
            scene: &self.scene,
            draft: self.draft.as_ref(),
            active_tool: self.active_tool,
            styles: &self.styles,
            ai_menu_open: self.ai_menu_open,
            presets,
            text_input: self.text_input.as_ref().map(|(p, s)| (*p, s.as_str())),
            cursor: self.cursor,
            dark_mode: is_system_dark_mode(),
        };

        let (rgba, layout) = render_editor_window(&state, text_renderer);
        self.layout = layout;

        let pw = (win_w * sf).round().max(1.0) as u32;
        let ph = (win_h * sf).round().max(1.0) as u32;
        if let (Some(nz_w), Some(nz_h)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) {
            let _ = self.surface.resize(nz_w, nz_h);
        }
        let needed = (pw as usize) * (ph as usize);
        if self.scratch_u32.len() != needed {
            self.scratch_u32.resize(needed, 0);
        }
        rgba_to_softbuffer_u32(&rgba, &mut self.scratch_u32);
        if let Ok(mut buf) = self.surface.buffer_mut() {
            let copy_len = buf.len().min(self.scratch_u32.len());
            buf[..copy_len].copy_from_slice(&self.scratch_u32[..copy_len]);
            let _ = buf.present();
        }
    }

    pub fn on_pointer_move(&mut self, pt: Point) -> EditorAction {
        self.cursor = pt;

        // Live Shottr color readout sampling over screenshot area
        let mut color_changed = false;
        if self.layout.image_rect.contains(pt) {
            let ip = self.layout.window_to_image(pt);
            let px = (ip.x * self.scale_factor).round().max(0.0) as u32;
            let py = (ip.y * self.scale_factor).round().max(0.0) as u32;
            if px < self.img_w && py < self.img_h {
                let idx = (py * self.img_w + px) as usize * 4;
                let col = [
                    self.base_rgba[idx],
                    self.base_rgba[idx + 1],
                    self.base_rgba[idx + 2],
                    255,
                ];
                if self.hovered_color != Some(col) {
                    self.hovered_color = Some(col);
                    color_changed = true;
                }
            }
        }

        let Some(drag) = self.drag.clone() else {
            return if color_changed
                || self.layout.is_toolbar_area(pt)
                || self.layout.ai_menu_rect.map_or(false, |r| r.contains(pt))
            {
                EditorAction::Redraw
            } else {
                EditorAction::None
            };
        };

        let img_pt = self.clamp_to_image(self.layout.window_to_image(pt));
        match drag {
            EditorDrag::Drawing { start } => {
                if let Some(tool) = self.active_tool {
                    if let Some(Annotation::Freehand { points, .. }) = self.draft.as_mut() {
                        if points.last().map_or(true, |last| last.distance_to(img_pt) >= 2.0) {
                            points.push(img_pt);
                        }
                    } else {
                        self.draft = Some(self.make_draft(tool, start, img_pt));
                    }
                }
                EditorAction::Redraw
            }
            EditorDrag::Moving { last } => {
                self.scene.translate_selected(img_pt.x - last.x, img_pt.y - last.y);
                self.drag = Some(EditorDrag::Moving { last: img_pt });
                EditorAction::Redraw
            }
        }
    }

    pub fn on_left_down(&mut self, pt: Point) -> EditorAction {
        self.cursor = pt;
        if let Some(target) = self.layout.hit_test(pt) {
            return self.handle_target(target);
        }
        if self.ai_menu_open {
            self.ai_menu_open = false;
            return EditorAction::Redraw;
        }
        if self.layout.is_toolbar_area(pt) {
            let _ = self.window.drag_window();
            return EditorAction::None;
        }

        self.commit_text_input();
        if !self.layout.image_rect.contains(pt) {
            self.scene.selected_index = None;
            return EditorAction::Redraw;
        }

        let img_pt = self.clamp_to_image(self.layout.window_to_image(pt));
        if let Some(tool) = self.active_tool {
            match tool {
                ToolKind::Step => {
                    let style = self.styles.step;
                    let num = self.scene.next_step_number();
                    self.scene.push(Annotation::Step {
                        center: img_pt,
                        number: num,
                        color: style.color,
                        size: style.size,
                    });
                    EditorAction::Redraw
                }
                ToolKind::Text => {
                    self.text_input = Some((img_pt, String::new()));
                    EditorAction::Redraw
                }
                _ => {
                    self.draft = Some(self.make_draft(tool, img_pt, img_pt));
                    self.drag = Some(EditorDrag::Drawing { start: img_pt });
                    EditorAction::Redraw
                }
            }
        } else if let Some(idx) = self.scene.hit_test_top(img_pt) {
            self.scene.selected_index = Some(idx);
            self.scene.snapshot_before_move();
            self.drag = Some(EditorDrag::Moving { last: img_pt });
            EditorAction::Redraw
        } else {
            self.scene.selected_index = None;
            EditorAction::Redraw
        }
    }

    pub fn on_left_up(&mut self) -> EditorAction {
        let Some(drag) = self.drag.take() else {
            return EditorAction::None;
        };
        if matches!(drag, EditorDrag::Drawing { .. }) {
            if let Some(draft) = self.draft.take() {
                let valid = match &draft {
                    Annotation::Freehand { points, .. } => points.len() >= 2,
                    Annotation::Arrow { start, end, .. } => start.distance_to(*end) >= 4.0,
                    Annotation::Rect { rect, .. }
                    | Annotation::Ellipse { rect, .. }
                    | Annotation::Mosaic { rect, .. }
                    | Annotation::Blur { rect, .. } => rect.w >= 4.0 && rect.h >= 4.0,
                    _ => true,
                };
                if valid {
                    self.scene.push(draft);
                }
            }
        }
        EditorAction::Redraw
    }

    pub fn on_key(&mut self, key: &Key, mods: ModifiersState) -> EditorAction {
        if let Some((_, ref mut text)) = self.text_input {
            return match key {
                Key::Escape => {
                    self.text_input = None;
                    EditorAction::Redraw
                }
                Key::Enter => {
                    self.commit_text_input();
                    EditorAction::Redraw
                }
                Key::Backspace => {
                    text.pop();
                    EditorAction::Redraw
                }
                Key::Character(s) => {
                    text.push_str(s);
                    EditorAction::Redraw
                }
                _ => EditorAction::None,
            };
        }

        match key {
            Key::Tab => EditorAction::CopyColor(self.current_hex()),
            Key::Escape => {
                if self.ai_menu_open {
                    self.ai_menu_open = false;
                    EditorAction::Redraw
                } else if self.active_tool.is_some() {
                    self.active_tool = None;
                    EditorAction::Redraw
                } else {
                    EditorAction::Close
                }
            }
            Key::Enter => EditorAction::CopyAndClose,
            Key::Backspace | Key::Delete => {
                if self.scene.delete_selected() {
                    EditorAction::Redraw
                } else {
                    EditorAction::None
                }
            }
            Key::Character(ch) => {
                let lower = ch.to_lowercase();
                if lower == "z" && (mods.super_key() || mods.control_key()) {
                    if mods.shift_key() {
                        self.scene.redo();
                    } else {
                        self.scene.undo();
                    }
                    EditorAction::Redraw
                } else if lower == "c" && (mods.super_key() || mods.control_key()) {
                    EditorAction::CopyAndClose
                } else if lower == "c" && !mods.super_key() && !mods.control_key() {
                    EditorAction::CopyColor(self.current_hex())
                } else if lower == "s" && (mods.super_key() || mods.control_key()) {
                    EditorAction::SaveAndClose
                } else {
                    EditorAction::None
                }
            }
            _ => EditorAction::None,
        }
    }

    fn handle_target(&mut self, target: EditorHitTarget) -> EditorAction {
        match target {
            EditorHitTarget::SelectMode => {
                self.commit_text_input();
                self.active_tool = None;
                self.ai_menu_open = false;
                EditorAction::Redraw
            }
            EditorHitTarget::Tool(t) => {
                self.commit_text_input();
                self.ai_menu_open = false;
                self.active_tool = if self.active_tool == Some(t) { None } else { Some(t) };
                self.scene.selected_index = None;
                EditorAction::Redraw
            }
            EditorHitTarget::Undo => {
                self.scene.undo();
                EditorAction::Redraw
            }
            EditorHitTarget::Redo => {
                self.scene.redo();
                EditorAction::Redraw
            }
            EditorHitTarget::Pin => EditorAction::PinAndClose,
            EditorHitTarget::Ocr => EditorAction::RunOcr,
            EditorHitTarget::AiToggle => {
                self.ai_menu_open = !self.ai_menu_open;
                EditorAction::Redraw
            }
            EditorHitTarget::Save => EditorAction::SaveAndClose,
            EditorHitTarget::CopyDone => EditorAction::CopyAndClose,
            EditorHitTarget::ColorReadout => EditorAction::CopyColor(self.current_hex()),
            EditorHitTarget::SubShape(s) => {
                self.styles.shape_sub = s;
                EditorAction::Redraw
            }
            EditorHitTarget::SubPen(s) => {
                self.styles.pen_sub = s;
                EditorAction::Redraw
            }
            EditorHitTarget::SubPrivacy(s) => {
                self.styles.privacy_sub = s;
                EditorAction::Redraw
            }
            EditorHitTarget::Color(idx) => {
                if let (Some(tool), Some(col)) = (self.active_tool, PRESET_COLORS.get(idx)) {
                    self.styles.style_mut_for(tool).color = *col;
                }
                EditorAction::Redraw
            }
            EditorHitTarget::Size(sz) => {
                if let Some(tool) = self.active_tool {
                    self.styles.style_mut_for(tool).size = sz;
                }
                EditorAction::Redraw
            }
            EditorHitTarget::ClearAnnotations => {
                self.scene.clear();
                EditorAction::Redraw
            }
            EditorHitTarget::AiPreset(id) => {
                self.ai_menu_open = false;
                EditorAction::OpenAiPreset(id)
            }
            EditorHitTarget::WindowMinimize => EditorAction::Minimize,
            EditorHitTarget::WindowMaximize => EditorAction::ToggleMaximize,
            EditorHitTarget::WindowClose => EditorAction::Close,
        }
    }

    fn commit_text_input(&mut self) {
        if let Some((pos, text)) = self.text_input.take() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let st = self.styles.text;
                self.scene.push(Annotation::Text {
                    pos,
                    text: trimmed.to_string(),
                    color: st.color,
                    size: st.size,
                });
            }
        }
    }

    fn clamp_to_image(&self, p: Point) -> Point {
        Point::new(
            p.x.clamp(0.0, self.img_logical_w),
            p.y.clamp(0.0, self.img_logical_h),
        )
    }

    fn make_draft(&self, tool: ToolKind, start: Point, end: Point) -> Annotation {
        let style = self.styles.style_for(tool);
        let rect = Rect::from_points(start, end);
        match tool {
            ToolKind::Shape => match self.styles.shape_sub {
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
                highlighter: self.styles.pen_sub == PenSubTool::Highlighter,
            },
            ToolKind::Privacy => match self.styles.privacy_sub {
                PrivacySubTool::Mosaic => Annotation::Mosaic {
                    rect,
                    block: style.size.mosaic_block(),
                },
                PrivacySubTool::Blur => Annotation::Blur {
                    rect,
                    radius: style.size.mosaic_block(),
                },
            },
            ToolKind::Text => Annotation::Text {
                pos: start,
                text: String::new(),
                color: style.color,
                size: style.size,
            },
            ToolKind::Step => Annotation::Step {
                center: start,
                number: self.scene.next_step_number(),
                color: style.color,
                size: style.size,
            },
        }
    }
}
