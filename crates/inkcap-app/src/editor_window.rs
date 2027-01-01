mod processing;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use inkcap_core::{
    AiPreset, Annotation, ColorCopyFormat, PenSubTool, Point, PrivacySubTool, Rect, SceneGraph,
    ShapeSubTool, ToolKind, ToolStyleMemory, PRESET_COLORS,
};
use inkcap_platform::{configure_editor_window, is_system_dark_mode, set_window_topmost};
use inkcap_render::editor::EditorRenderCache;
use inkcap_render::{
    export_editor_rgba, rgba_to_softbuffer_u32, EditorHitTarget, EditorLayout, EditorRenderState,
    TextRenderer,
};
use softbuffer::{Context, Surface};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::{Key, ModifiersState};
use tao::window::{CursorIcon, Window, WindowBuilder, WindowId};

use inkcap_ui_web::window_native_ptr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorAction {
    None,
    Redraw,
    CopyAndClose,
    CopyColor([u8; 3]),
    #[cfg(feature = "lan-share")]
    Share,
    Preview,
    SaveCopy,
    SaveAndClose,
    PinAndClose,
    RunOcr,
    OpenAiPreset(String),
    Minimize,
    ToggleMaximize,
    Close,
}

#[derive(Debug, Clone, Copy)]
enum EditorDrag {
    Drawing { start: Point },
    Moving { last: Point },
    Duplicating { index: usize, start: Point, last: Point },
    Panning { last: Point, origin: Point },
}

/// 1:1 Shottr Stage ② unified top-toolbar editor window.
pub struct ShottrEditorSession {
    pub window: Rc<Window>,
    pub surface: Surface<Rc<Window>, Rc<Window>>,
    pub base_rgba: Arc<Vec<u8>>,
    pub image_scale: f64,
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
    text_input: Option<(Point, String)>,
    editing_label: Option<usize>,
    last_label_click: Option<(Instant, Point, usize)>,
    pub ai_menu_open: bool,
    pub cursor: Point,
    pub layout: EditorLayout,
    drag: Option<EditorDrag>,
    pan: Point,
    space_down: bool,
    processing: processing::Processing,
    cache: EditorRenderCache,
    surface_size: (u32, u32),
}

fn zoom_pan(pan: Point, anchor: Point, center: Point, ratio: f64) -> Point {
    Point::new(
        pan.x + (anchor.x - center.x - pan.x) * (1.0 - ratio),
        pan.y + (anchor.y - center.y - pan.y) * (1.0 - ratio),
    )
}

impl ShottrEditorSession {
    #[allow(clippy::too_many_arguments)]
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        base_rgba: impl Into<Arc<Vec<u8>>>,
        img_w: u32,
        img_h: u32,
        scale_factor: f64,
        prefer_100_zoom: bool,
        always_on_top: bool,
        styles: ToolStyleMemory,
        presets: &[AiPreset],
        _text_renderer: &TextRenderer,
    ) -> Result<Self, String> {
        let base_rgba = base_rgba.into();
        if img_w == 0
            || img_h == 0
            || u64::from(img_w) * u64::from(img_h) != (base_rgba.len() / 4) as u64
            || base_rgba.len() % 4 != 0
        {
            return Err("invalid editor image dimensions".into());
        }
        let image_scale = scale_factor.max(1.0);
        let img_logical_w = img_w as f64 / image_scale;
        let img_logical_h = img_h as f64 / image_scale;
        let win_w = (img_logical_w + 88.0).clamp(880.0, 1220.0);
        let win_h = (img_logical_h + 132.0).clamp(460.0, 780.0);

        let initial_zoom = if prefer_100_zoom {
            1.0
        } else {
            let avail_w = (win_w - 48.0).max(120.0);
            let avail_h = (win_h - 90.0).max(120.0);
            (avail_w / img_logical_w)
                .min(avail_h / img_logical_h)
                .min(1.0)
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

        // SAFETY: The window was just created on this UI thread.
        unsafe {
            configure_editor_window(window_native_ptr(&win));
            set_window_topmost(window_native_ptr(&win), always_on_top);
        }

        let win_rc = Rc::new(win);
        let ctx =
            Context::new(win_rc.clone()).map_err(|e| format!("editor softbuffer ctx: {e}"))?;
        let surface = Surface::new(&ctx, win_rc.clone())
            .map_err(|e| format!("editor softbuffer surface: {e}"))?;

        let scale_factor = win_rc.scale_factor().max(1.0);
        let layout = EditorLayout::compute(
            win_w,
            win_h,
            img_logical_w,
            img_logical_h,
            initial_zoom,
            None,
            false,
            presets,
        );
        let session = Self {
            window: win_rc,
            surface,
            base_rgba,
            img_w,
            img_h,
            img_logical_w,
            img_logical_h,
            scale_factor,
            image_scale,
            zoom: initial_zoom,
            hovered_color: Some([248, 249, 250, 255]),
            scene: SceneGraph::new(),
            styles,
            active_tool: None,
            draft: None,
            text_input: None,
            editing_label: None,
            last_label_click: None,
            ai_menu_open: false,
            cursor: Point::new(0.0, 0.0),
            layout,
            drag: None,
            pan: Point::new(0.0, 0.0),
            space_down: false,
            processing: processing::Processing::default(),
            cache: EditorRenderCache::default(),
            surface_size: (0, 0),
        };
        session.window.request_redraw();
        session.window.set_focus();
        Ok(session)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn export_rgba(&mut self, text_renderer: &TextRenderer) -> (Arc<Vec<u8>>, u32, u32) {
        self.commit_text_input();
        if let Some(image) = self.processing.applied_pixels(&self.scene) {
            return (image.rgba.clone(), image.width, image.height);
        }
        let out = if self.scene.is_empty() {
            Arc::clone(&self.base_rgba)
        } else {
            Arc::new(export_editor_rgba(
                &self.base_rgba,
                self.img_w,
                self.img_h,
                self.image_scale,
                &self.scene,
                text_renderer,
            ))
        };
        (out, self.img_w, self.img_h)
    }

    pub fn current_rgb(&self) -> [u8; 3] {
        let c = self.hovered_color.unwrap_or([248, 249, 250, 255]);
        [c[0], c[1], c[2]]
    }

    #[allow(dead_code)]
    pub fn current_color_string(&self, fmt: ColorCopyFormat) -> String {
        fmt.format_copy(self.current_rgb())
    }

    fn viewport(&self) -> Rect {
        let size = self.window.inner_size();
        let top = EditorLayout::TOOLBAR_H
            + if self.active_tool.is_some() {
                EditorLayout::SUBBAR_H
            } else {
                0.0
            };
        Rect::new(
            0.0,
            top,
            size.width as f64 / self.scale_factor,
            (size.height as f64 / self.scale_factor - top).max(1.0),
        )
    }

    fn fit_zoom(&self) -> f64 {
        let view = self.viewport();
        ((view.w - 48.0).max(1.0) / self.img_logical_w)
            .min((view.h - 40.0).max(1.0) / self.img_logical_h)
            .clamp(0.001, 1.0)
    }

    pub fn adjust_zoom(&mut self, delta: f64) {
        if self.processing.panel.is_some() { return; }
        let zoom = (self.zoom + delta).clamp(self.fit_zoom().min(0.25), 4.0);
        let view = self.viewport();
        let center = Point::new(view.w / 2.0, view.y + view.h / 2.0);
        let anchor = if view.contains(self.cursor) && self.layout.image_rect.contains(self.cursor) {
            self.cursor
        } else {
            center
        };
        self.pan = zoom_pan(self.pan, anchor, center, zoom / self.zoom);
        self.zoom = zoom;
        self.update_image_rect(view);
    }

    fn update_image_rect(&mut self, view: Rect) {
        let w = self.img_logical_w * self.zoom;
        let h = self.img_logical_h * self.zoom;
        // Keep a grab area visible even after resizing a panned window.
        let limit_x = ((view.w + w) * 0.5 - w.min(32.0)).max(0.0);
        let limit_y = ((view.h + h) * 0.5 - h.min(32.0)).max(0.0);
        self.pan.x = self.pan.x.clamp(-limit_x, limit_x);
        self.pan.y = self.pan.y.clamp(-limit_y, limit_y);
        self.layout.display_scale = self.zoom;
        self.layout.image_rect = Rect::new(
            (view.w - w) * 0.5 + self.pan.x,
            view.y + (view.h - h) * 0.5 + self.pan.y,
            w,
            h,
        );
    }

    pub fn redraw(
        &mut self,
        presets: &[AiPreset],
        color_copy_format: ColorCopyFormat,
        text_renderer: &TextRenderer,
    ) {
        let phys = self.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height))
        else {
            return;
        };
        if self.surface_size != (phys.width, phys.height) {
            if self.surface.resize(width, height).is_err() {
                return;
            }
            self.surface_size = (phys.width, phys.height);
        }
        let sf = self.window.scale_factor().max(1.0);
        self.scale_factor = sf;
        let win_w = phys.width as f64 / sf;
        let win_h = phys.height as f64 / sf;
        self.update_image_rect(self.viewport());
        self.sample_color(self.cursor);

        let mut state = EditorRenderState {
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
            color_copy_format,
            scene: &self.scene,
            image_undo: self.processing.can_undo(),
            draft: self.draft.as_ref(),
            active_tool: self.active_tool,
            styles: &self.styles,
            ai_menu_open: self.ai_menu_open,
            presets,
            text_input: self.text_input.as_ref().map(|(p, s)| (*p, s.as_str())),
            cursor: self.cursor,
            dark_mode: is_system_dark_mode(),
        };

        let empty = SceneGraph::new();
        let mut pan = self.pan;
        let visible_panel = self.processing.panel.as_ref().filter(|panel| panel.visible());
        if let Some(panel) = visible_panel {
            state.active_tool = None;
            if let Some(product) = &panel.preview {
                let image = &product.image;
                state.base_rgba = &image.rgba;
                state.img_w = image.width;
                state.img_h = image.height;
                state.img_logical_w = image.width as f64;
                state.img_logical_h = image.height as f64;
                state.scene = &empty;
            }
            state.zoom = ((win_w - 32.) / state.img_logical_w)
                .min((win_h - EditorLayout::TOOLBAR_H - processing::HEIGHT - 32.) / state.img_logical_h)
                .clamp(0.001, 4.0);
            pan = Point::new(0., processing::HEIGHT / 2.);
        }
        let (rgba, layout) = self.cache.render(&state, text_renderer, pan);
        self.layout = layout;
        let rgba = if let Some(panel) = visible_panel {
            let frame = self.cache.overlay_frame();
            panel.draw(frame, &state, &self.layout, text_renderer, self.image_scale);
            &*frame
        } else {
            rgba
        };
        if let Ok(mut buf) = self.surface.buffer_mut() {
            rgba_to_softbuffer_u32(rgba, &mut buf);
            let _ = buf.present();
        }
    }

    fn sample_color(&mut self, pt: Point) -> bool {
        if self.layout.is_toolbar_area(pt)
            || self.layout.ai_menu_rect.is_some_and(|r| r.contains(pt))
            || !self.layout.image_rect.contains(pt)
        {
            return false;
        }
        let ip = self.layout.window_to_image(pt);
        let px = ((ip.x * self.image_scale) as u32).min(self.img_w - 1);
        let py = ((ip.y * self.image_scale) as u32).min(self.img_h - 1);
        let idx = (py as usize * self.img_w as usize + px as usize) * 4;
        let pixel = &self.base_rgba[idx..idx + 3];
        let color = Some([pixel[0], pixel[1], pixel[2], 255]);
        let changed = self.hovered_color != color;
        self.hovered_color = color;
        changed
    }

    pub fn update_constraint(&mut self, shift: bool) {
        let Some(EditorDrag::Drawing { start }) = self.drag else { return };
        let Some(tool @ (ToolKind::Shape | ToolKind::Arrow)) = self.active_tool else { return };
        let mut end = self.clamp_to_image(self.layout.window_to_image(self.cursor));
        if shift {
            if tool == ToolKind::Shape {
                let bounds = Rect::new(0.0, 0.0, self.img_logical_w, self.img_logical_h);
                end = bounds.square_endpoint(start, end);
            } else if (end.x - start.x).abs() >= (end.y - start.y).abs() {
                end.y = start.y;
            } else {
                end.x = start.x;
            }
        }
        self.draft = Some(self.make_draft(tool, start, end));
    }

    pub fn on_pointer_move(&mut self, pt: Point, shift: bool) -> EditorAction {
        if self.last_label_click.is_some_and(|(_, pos, _)| pos.distance_to(pt) > 4.0) {
            self.last_label_click = None;
        }
        if self.processing.panel.is_some() {
            let action = self.panel_move(pt);
            self.cursor = pt;
            return action;
        }
        let previous = self.cursor;
        self.cursor = pt;
        let color_changed = self.sample_color(pt);
        let Some(drag) = self.drag else {
            let hover_changed = self.layout.hit_test(previous) != self.layout.hit_test(pt);
            return if hover_changed || (color_changed && self.layout.show_color_readout) {
                EditorAction::Redraw
            } else {
                EditorAction::None
            };
        };

        let img_pt = self.clamp_to_image(self.layout.window_to_image(pt));
        match drag {
            EditorDrag::Panning { last, origin } => {
                self.pan.x += pt.x - last.x;
                self.pan.y += pt.y - last.y;
                self.update_image_rect(self.viewport());
                self.drag = Some(EditorDrag::Panning { last: pt, origin });
                EditorAction::Redraw
            }
            EditorDrag::Drawing { start } => {
                if let Some(tool) = self.active_tool {
                    if let Some(Annotation::Freehand { points, .. }) = self.draft.as_mut() {
                        Annotation::append_freehand_point(points, img_pt);
                    } else if matches!(tool, ToolKind::Shape | ToolKind::Arrow) {
                        self.update_constraint(shift);
                    } else {
                        self.draft = Some(self.make_draft(tool, start, img_pt));
                    }
                }
                EditorAction::Redraw
            }
            EditorDrag::Duplicating { index, start, last } => {
                if let Some(draft) = &mut self.draft {
                    draft.translate(img_pt.x - last.x, img_pt.y - last.y);
                } else if start.distance_to(img_pt) * self.layout.display_scale >= 3.0 {
                    let Some(mut copy) = self.scene.duplicate(index) else {
                        return EditorAction::None;
                    };
                    copy.translate(img_pt.x - start.x, img_pt.y - start.y);
                    self.draft = Some(copy);
                }
                self.drag = Some(EditorDrag::Duplicating { index, start, last: img_pt });
                EditorAction::Redraw
            }
            EditorDrag::Moving { last } => {
                if self.last_label_click.is_some() {
                    return EditorAction::Redraw;
                }
                self.scene
                    .translate_selected(img_pt.x - last.x, img_pt.y - last.y);
                self.drag = Some(EditorDrag::Moving { last: img_pt });
                EditorAction::Redraw
            }
        }
    }

    pub fn on_left_down(&mut self, pt: Point, duplicate: bool, renderer: &TextRenderer) -> EditorAction {
        if self.processing.panel.is_some() { return self.panel_down(pt); }
        let previous = self.last_label_click.take();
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

        if self.space_down {
            self.drag = Some(EditorDrag::Panning { last: pt, origin: self.pan });
            self.window.set_cursor_icon(CursorIcon::Grabbing);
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
                    self.scene.selected_index = None;
                    self.text_input = Some((img_pt, String::new()));
                    self.sync_ime_position();
                    EditorAction::Redraw
                }
                _ => {
                    self.draft = Some(self.make_draft(tool, img_pt, img_pt));
                    self.drag = Some(EditorDrag::Drawing { start: img_pt });
                    EditorAction::Redraw
                }
            }
        } else if let Some(idx) = self.scene.items().iter().rposition(|item| {
            if let Annotation::Text { pos, text, size, .. } = item {
                let height = size.font_size() as f64 * 1.4;
                if img_pt.y < pos.y || img_pt.y > pos.y + height || img_pt.x < pos.x {
                    return false;
                }
                let width = renderer.measure_width(text, size.font_size()) as f64;
                img_pt.x <= pos.x + width.max(20.0) + 3.0
            } else {
                item.hit_test(img_pt)
            }
        }) {
            self.scene.selected_index = Some(idx);
            if duplicate {
                self.drag = Some(EditorDrag::Duplicating { index: idx, start: img_pt, last: img_pt });
                return EditorAction::Redraw;
            }
            if let Annotation::Text { pos, text, .. } = &self.scene.items()[idx] {
                let now = Instant::now();
                if previous.is_some_and(|(time, point, index)| {
                    index == idx && point.distance_to(pt) <= 4.0
                        && now.duration_since(time) <= Duration::from_millis(350)
                }) {
                    self.editing_label = Some(idx);
                    self.text_input = Some((*pos, text.clone()));
                    self.sync_ime_position();
                    return EditorAction::Redraw;
                }
                self.last_label_click = Some((now, pt, idx));
            }
            self.scene.snapshot_before_move();
            self.drag = Some(EditorDrag::Moving { last: img_pt });
            EditorAction::Redraw
        } else {
            self.scene.selected_index = None;
            EditorAction::Redraw
        }
    }

    pub fn on_left_up(&mut self) -> EditorAction {
        if let Some(panel) = &mut self.processing.panel {
            panel.start = None;
            return EditorAction::None;
        }
        let Some(drag) = self.drag.take() else {
            return EditorAction::None;
        };
        if matches!(drag, EditorDrag::Panning { .. }) {
            self.window.set_cursor_icon(if self.space_down {
                CursorIcon::Grab
            } else {
                CursorIcon::Default
            });
        } else if matches!(drag, EditorDrag::Moving { .. }) {
            self.scene.finish_move();
        } else {
            if let Some(draft) = self.draft.take() {
                let valid = match &draft {
                    Annotation::Solid { rect } => rect.w > 0.0 && rect.h > 0.0,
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
        self.last_label_click = None;
        if self.processing.panel.is_some() { return self.panel_key(key, mods); }
        if self.drag.is_some() && !matches!(key, Key::Escape) {
            return EditorAction::None;
        }
        let command = mods.super_key() || mods.control_key();
        if let Key::Character(ch) = key {
            if command || self.text_input.is_none() {
                match ch.to_ascii_lowercase().as_str() {
                    "d" if command && self.text_input.is_none() && self.scene.duplicate_selected() => {
                        return EditorAction::Redraw;
                    }
                    "c" if command => return self.handle_target(EditorHitTarget::CopyDone),
                    "s" if command => return self.handle_target(EditorHitTarget::Save),
                    #[cfg(feature = "lan-share")]
                    "l" if command && !mods.shift_key() => {
                        return self.handle_target(EditorHitTarget::Share)
                    }
                    "z" if command && !mods.shift_key() => {
                        return self.handle_target(EditorHitTarget::Undo)
                    }
                    "z" | "y" if command => return self.handle_target(EditorHitTarget::Redo),
                    "0" | "1" => {
                        self.pan = Point::new(0.0, 0.0);
                        self.zoom = if *ch == "0" { self.fit_zoom() } else { 1.0 };
                        self.update_image_rect(self.viewport());
                        return EditorAction::Redraw;
                    }
                    "+" | "=" | "-" => {
                        self.adjust_zoom(if *ch == "-" { -0.1 } else { 0.1 });
                        return EditorAction::Redraw;
                    }
                    "c" => return EditorAction::CopyColor(self.current_rgb()),
                    _ if command => return EditorAction::None,
                    _ => {}
                }
            }
        }

        if let Some((_, text)) = self.text_input.as_mut() {
            match key {
                Key::Escape => {
                    self.text_input = None;
                    self.editing_label = None;
                }
                Key::Enter => self.commit_text_input(),
                Key::Backspace => {
                    text.pop();
                }
                // On Windows, WM_CHAR + WM_IME_COMPOSITION in editor_subclass_proc is the
                // authoritative source for all printable text (physical keys, SendInput Unicode,
                // and Chinese IME) so we avoid double insertion here.
                #[cfg(not(target_os = "windows"))]
                Key::Space => text.push(' '),
                #[cfg(not(target_os = "windows"))]
                Key::Character(s) => text.push_str(s),
                _ => return EditorAction::None,
            }
            return EditorAction::Redraw;
        }

        match key {
            Key::Space => {
                if !self.space_down && self.drag.is_none() {
                    self.space_down = true;
                    self.window.set_cursor_icon(CursorIcon::Grab);
                }
                EditorAction::None
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
                if self.scene.selected_index.is_some() && self.drag.is_none() =>
            {
                let step = if mods.shift_key() { 10.0 } else { 1.0 } / self.image_scale;
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-step, 0.0),
                    Key::ArrowRight => (step, 0.0),
                    Key::ArrowUp => (0.0, -step),
                    _ => (0.0, step),
                };
                self.scene.translate_selected(dx, dy);
                self.scene.finish_move();
                EditorAction::Redraw
            }
            Key::Tab => EditorAction::CopyColor(self.current_rgb()),
            Key::Escape => {
                if self.ai_menu_open {
                    self.ai_menu_open = false;
                } else if self.drag.is_some() {
                    if let Some(EditorDrag::Panning { origin, .. }) = self.drag {
                        self.pan = origin;
                        self.update_image_rect(self.viewport());
                    } else if matches!(self.drag, Some(EditorDrag::Moving { .. })) {
                        self.scene.cancel_move();
                    }
                    self.draft = None;
                    self.on_left_up();
                } else if self.active_tool.is_some() {
                    self.active_tool = None;
                } else if self.scene.selected_index.is_some() {
                    self.scene.selected_index = None;
                } else {
                    return EditorAction::Close;
                }
                EditorAction::Redraw
            }
            Key::Enter => self.handle_target(EditorHitTarget::CopyDone),
            Key::Backspace | Key::Delete if self.scene.delete_selected() => EditorAction::Redraw,
            _ => EditorAction::None,
        }
    }

    pub fn on_key_up(&mut self, key: &Key) -> EditorAction {
        if matches!(key, Key::Space) && self.space_down {
            self.space_down = false;
            if matches!(self.drag, Some(EditorDrag::Panning { .. })) {
                self.drag = None;
            }
            self.window.set_cursor_icon(CursorIcon::Default);
        }
        EditorAction::None
    }

    pub fn on_focus_lost(&mut self) -> EditorAction {
        self.last_label_click = None;
        self.on_key_up(&Key::Space);
        self.on_left_up();
        self.ai_menu_open = false;
        self.cursor = Point::new(-1.0, -1.0);
        EditorAction::Redraw
    }

    fn handle_target(&mut self, target: EditorHitTarget) -> EditorAction {
        if !matches!(target, EditorHitTarget::Color(_) | EditorHitTarget::Size(_)) {
            self.commit_text_input();
        }
        if target != EditorHitTarget::AiToggle {
            self.ai_menu_open = false;
        }
        match target {
            EditorHitTarget::SelectMode => {
                self.active_tool = None;
                EditorAction::Redraw
            }
            EditorHitTarget::Tool(t) => {
                self.active_tool = if self.active_tool == Some(t) {
                    None
                } else {
                    Some(t)
                };
                self.scene.selected_index = None;
                EditorAction::Redraw
            }
            EditorHitTarget::Undo => {
                if !self.scene.undo() { self.undo_processing(); }
                EditorAction::Redraw
            }
            EditorHitTarget::Redo => {
                self.scene.redo();
                EditorAction::Redraw
            }
            EditorHitTarget::Pin => EditorAction::PinAndClose,
            EditorHitTarget::Ocr => {
                self.window.request_redraw();
                EditorAction::RunOcr
            }
            EditorHitTarget::AiToggle => {
                self.ai_menu_open = !self.ai_menu_open;
                EditorAction::Redraw
            }
            #[cfg(feature = "lan-share")]
            EditorHitTarget::Share => EditorAction::Share,
            EditorHitTarget::Process => {
                self.open_panel();
                EditorAction::Redraw
            }
            EditorHitTarget::Save => EditorAction::SaveAndClose,
            EditorHitTarget::CopyDone => EditorAction::CopyAndClose,
            EditorHitTarget::ColorReadout => EditorAction::CopyColor(self.current_rgb()),
            EditorHitTarget::SubShape(s) => {
                self.styles.shape_sub = s;
                EditorAction::Redraw
            }
            EditorHitTarget::SubPen(s) => {
                self.styles.pen_sub = s;
                EditorAction::Redraw
            }
            EditorHitTarget::StepDelta(delta) => {
                self.scene.adjust_step_start(delta);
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
                self.window.request_redraw();
                EditorAction::OpenAiPreset(id)
            }
            EditorHitTarget::WindowMinimize => EditorAction::Minimize,
            EditorHitTarget::WindowMaximize => EditorAction::ToggleMaximize,
            EditorHitTarget::WindowClose => EditorAction::Close,
        }
    }

    #[allow(dead_code)]
    pub fn on_text_input(&mut self, text: &str) -> EditorAction {
        let Some((_, buf)) = self.text_input.as_mut() else {
            return EditorAction::None;
        };
        let mut changed = false;
        for ch in text.chars() {
            if !ch.is_control() {
                buf.push(ch);
                changed = true;
            }
        }
        if changed {
            self.sync_ime_position();
            EditorAction::Redraw
        } else {
            EditorAction::None
        }
    }

    fn sync_ime_position(&self) {
        #[cfg(target_os = "windows")]
        if let Some((pos, _)) = &self.text_input {
            let win_w = self.window.inner_size().width as f64 / self.scale_factor;
            let win_h = self.window.inner_size().height as f64 / self.scale_factor;
            let wx = (self.layout.image_rect.x + pos.x * self.layout.display_scale)
                .clamp(6.0, (win_w - 40.0).max(6.0));
            let wy = (self.layout.image_rect.y + pos.y * self.layout.display_scale + 26.0)
                .clamp(EditorLayout::TOOLBAR_H, (win_h - 20.0).max(EditorLayout::TOOLBAR_H));
            self.window
                .set_ime_position(tao::dpi::LogicalPosition::new(wx, wy));
        }
    }

    fn commit_text_input(&mut self) {
        if let Some((pos, text)) = self.text_input.take() {
            let trimmed = text.trim();
            if let Some(index) = self.editing_label.take() {
                self.scene.update_text(index, trimmed.to_owned());
            } else if !trimmed.is_empty() {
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
