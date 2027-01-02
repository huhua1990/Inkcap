use std::num::NonZeroU32;
use std::rc::Rc;

use inkcap_core::{
    CaptureAction, CaptureMode, CaptureStateMachine, ColorCopyFormat, DisplayFrame,
    Point, PrivacySubTool, Rect, StrokeSize, ToolKind, WindowRect, PRESET_COLORS,
};
use inkcap_platform::configure_overlay_window;
use inkcap_render::{
    export_selection_rgba, render_overlay_into, rgba_to_softbuffer_u32, HudHitTarget,
    HudLayout, OverlayPurpose, TextRenderer,
};
use softbuffer::{Context, Surface};
#[cfg(not(target_os = "windows"))]
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

use inkcap_ui_web::window_native_ptr;

/// Active capture overlay across one or more displays.
/// Dropping this struct closes all overlay windows and unmaps every `MmapFrameBuffer`.
pub struct OverlaySession {
    pub displays: Vec<DisplayOverlay>,
    pub active_display: usize,
    pub last_windows: Vec<WindowRect>,
    pub purpose: OverlayPurpose,
}

pub struct DisplayOverlay {
    pub window: Rc<Window>,
    pub surface: Surface<Rc<Window>, Rc<Window>>,
    pub frame: DisplayFrame,
    pub state: CaptureStateMachine,
    pub hud_layout: HudLayout,
    pub last_click: Option<(std::time::Instant, Point)>,
    rgba: Vec<u8>,
}

impl OverlaySession {
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        frames: Vec<DisplayFrame>,
        last_selection: Option<(u32, Rect)>,
        color_fmt: ColorCopyFormat,
        show_magnifier: bool,
        text_renderer: &TextRenderer,
    ) -> Result<Self, String> {
        Self::open_with_purpose(
            event_loop,
            frames,
            last_selection,
            OverlayPurpose::Screenshot,
            color_fmt,
            show_magnifier,
            text_renderer,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_with_purpose<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        frames: Vec<DisplayFrame>,
        last_selection: Option<(u32, Rect)>,
        purpose: OverlayPurpose,
        color_fmt: ColorCopyFormat,
        show_magnifier: bool,
        text_renderer: &TextRenderer,
    ) -> Result<Self, String> {
        let mut displays = Vec::with_capacity(frames.len());
        for frame in frames {
            let logical = frame.logical_rect;
            let mut builder = WindowBuilder::new()
                .with_title("Inkcap Overlay")
                .with_decorations(false)
                .with_always_on_top(true)
                .with_resizable(false);
            #[cfg(target_os = "windows")]
            {
                let px_x = (logical.x * frame.scale_factor).round() as i32;
                let px_y = (logical.y * frame.scale_factor).round() as i32;
                builder = builder
                    .with_position(tao::dpi::PhysicalPosition::new(px_x, px_y))
                    .with_inner_size(tao::dpi::PhysicalSize::new(
                        frame.physical_width,
                        frame.physical_height,
                    ));
            }
            #[cfg(not(target_os = "windows"))]
            {
                builder = builder
                    .with_position(LogicalPosition::new(logical.x, logical.y))
                    .with_inner_size(LogicalSize::new(logical.w, logical.h));
            }
            let win = builder
                .build(event_loop)
                .map_err(|e| format!("overlay window failed: {e}"))?;

            // SAFETY: The window is owned by this UI thread and remains live for the call.
            unsafe { configure_overlay_window(window_native_ptr(&win)) };

            let win_rc = Rc::new(win);
            let ctx = Context::new(win_rc.clone()).map_err(|e| format!("softbuffer ctx: {e}"))?;
            let mut surface = Surface::new(&ctx, win_rc.clone())
                .map_err(|e| format!("softbuffer surface: {e}"))?;
            let width = NonZeroU32::new(frame.physical_width).ok_or("empty display width")?;
            let height = NonZeroU32::new(frame.physical_height).ok_or("empty display height")?;
            surface.resize(width, height).map_err(|e| format!("resize overlay: {e}"))?;

            let state = CaptureStateMachine::new(
                Rect::new(0.0, 0.0, logical.w, logical.h),
                last_selection.filter(|(id, _)| *id == frame.id).map(|(_, rect)| rect),
            );
            let mut disp = DisplayOverlay {
                window: win_rc,
                surface,
                frame,
                state,
                hud_layout: HudLayout::default(),
                last_click: None,
                rgba: Vec::new(),
            };
            disp.redraw(purpose, color_fmt, show_magnifier, text_renderer);
            displays.push(disp);
        }

        let active_display = displays.iter().position(|d| d.state.selection.is_some()).unwrap_or(0);
        if let Some(active) = displays.get(active_display) {
            active.window.set_focus();
        }

        Ok(Self {
            displays,
            active_display,
            last_windows: Vec::new(),
            purpose,
        })
    }

    pub fn index_for_window(&self, id: WindowId) -> Option<usize> {
        self.displays.iter().position(|d| d.window.id() == id)
    }

    pub fn apply_window_list(&mut self, windows: Vec<WindowRect>) {
        self.last_windows = windows;
    }

    pub fn update_hover_snap(&mut self, idx: usize, local_pt: Point) {
        if let Some(disp) = self.displays.get_mut(idx) {
            if disp.state.mode == CaptureMode::Selecting {
                let global = Point::new(
                    disp.frame.logical_rect.x + local_pt.x,
                    disp.frame.logical_rect.y + local_pt.y,
                );
                let scale = if cfg!(windows) { disp.frame.scale_factor } else { 1.0 };
                if let Some((wid, rect)) = inkcap_core::geometry::find_window_snap_scaled(
                    &self.last_windows,
                    global,
                    disp.frame.logical_rect,
                    scale,
                ) {
                    disp.state.hover_window = Some(rect);
                    disp.state.hover_window_id = Some(wid);
                } else {
                    disp.state.hover_window = None;
                    disp.state.hover_window_id = None;
                }
            }
        }
    }

    pub fn export_active(
        &mut self,
        text_renderer: &TextRenderer,
    ) -> Option<(Vec<u8>, u32, u32, Rect)> {
        let disp = self.displays.get_mut(self.active_display)?;
        disp.state.commit_text_input();
        let sel = disp.state.selection?;
        let (rgba, w, h) = export_selection_rgba(&disp.frame, sel, &disp.state.scene, text_renderer);
        Some((rgba, w, h, sel))
    }

    pub fn current_color_string(&self, fmt: ColorCopyFormat) -> Option<String> {
        let disp = self.displays.get(self.active_display)?;
        let px = disp
            .frame
            .pixel_at_logical(disp.state.cursor.x, disp.state.cursor.y)?;
        Some(fmt.format_copy([px[0], px[1], px[2]]))
    }
}

impl DisplayOverlay {
    pub fn redraw(
        &mut self,
        purpose: OverlayPurpose,
        color_fmt: ColorCopyFormat,
        show_magnifier: bool,
        text_renderer: &TextRenderer,
    ) {
        self.hud_layout = render_overlay_into(
            &mut self.rgba,
            &self.frame,
            &self.state,
            purpose,
            color_fmt,
            show_magnifier,
            text_renderer,
        );
        if let Ok(mut buffer) = self.surface.buffer_mut() {
            rgba_to_softbuffer_u32(&self.rgba, &mut buffer);
            let _ = buffer.present();
        }
    }

    pub fn double_click(&mut self, pt: Point, eligible: bool) -> bool {
        let previous = self.last_click.take();
        if !eligible {
            return false;
        }
        let now = std::time::Instant::now();
        if previous.is_some_and(|(time, start)| {
            now.duration_since(time) < std::time::Duration::from_millis(320)
                && start.distance_to(pt) <= 4.0
        }) {
            return true;
        }
        self.last_click = Some((now, pt));
        false
    }

    pub fn handle_left_down(&mut self, local_pt: Point, duplicate: bool) -> CaptureAction {
        if let Some(target) = self.hud_layout.hit_test(local_pt) {
            return self.handle_hud_target(target);
        }
        if self.hud_layout.contains_hud(local_pt) {
            return CaptureAction::None;
        }
        self.state.on_pointer_down_with_duplicate(local_pt, duplicate)
    }

    fn handle_hud_target(&mut self, target: HudHitTarget) -> CaptureAction {
        match target {
            HudHitTarget::Solid => {
                self.state.styles.privacy_sub = PrivacySubTool::Solid;
                self.state.select_tool(ToolKind::Privacy);
                CaptureAction::Redraw
            }
            HudHitTarget::Step => {
                self.state.select_tool(ToolKind::Step);
                CaptureAction::Redraw
            }
            HudHitTarget::StepDelta(delta) => {
                self.state.scene.adjust_step_start(delta);
                CaptureAction::Redraw
            }
            HudHitTarget::StepColor => {
                let color = &mut self.state.styles.step.color;
                let index = PRESET_COLORS.iter().position(|c| c == color).unwrap_or(0);
                *color = PRESET_COLORS[(index + 1) % PRESET_COLORS.len()];
                CaptureAction::Redraw
            }
            HudHitTarget::StepSize => {
                let size = &mut self.state.styles.step.size;
                *size = match size.preset() {
                    StrokeSize::Small => StrokeSize::Medium,
                    StrokeSize::Medium => StrokeSize::Large,
                    StrokeSize::Large | StrokeSize::Scaled { .. } => StrokeSize::Small,
                };
                CaptureAction::Redraw
            }
            HudHitTarget::Undo => {
                self.state.scene.undo();
                CaptureAction::Redraw
            }
            HudHitTarget::Redo => {
                self.state.scene.redo();
                CaptureAction::Redraw
            }
            HudHitTarget::EnterEditor => CaptureAction::EnterEditor,
            HudHitTarget::Pin => CaptureAction::PinSelection,
            HudHitTarget::Ocr => CaptureAction::RunOcr,
            HudHitTarget::AiToggle => {
                self.state.ai_menu_open = !self.state.ai_menu_open;
                CaptureAction::Redraw
            }
            HudHitTarget::Save => CaptureAction::SaveAndExit,
            HudHitTarget::CopyDone => CaptureAction::CopyAndExit,
            HudHitTarget::RecordStart => CaptureAction::StartRecording { fullscreen: false },
            HudHitTarget::RecordFullscreen => CaptureAction::StartRecording { fullscreen: true },
            HudHitTarget::RecordToggleSysAudio => CaptureAction::ToggleRecSysAudio,
            HudHitTarget::RecordToggleMic => CaptureAction::ToggleRecMic,
            HudHitTarget::RecordToggleFormat => CaptureAction::ToggleRecFormat,
            HudHitTarget::RecordToggleRetina => CaptureAction::ToggleRecRetina,
        }
    }
}
