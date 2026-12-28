use std::num::NonZeroU32;
use std::rc::Rc;

use inkcap_core::{
    AiPreset, CaptureAction, CaptureMode, CaptureStateMachine, ColorCopyFormat, DisplayFrame,
    Point, Rect, WindowRect,
};
use inkcap_platform::configure_overlay_window;
use inkcap_render::{
    export_selection_rgba, render_overlay_frame_for, rgba_to_softbuffer_u32, HudHitTarget,
    HudLayout, OverlayPurpose, TextRenderer,
};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "macos")]
use tao::platform::macos::WindowExtMacOS;
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;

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
    pub scratch_u32: Vec<u32>,
}

impl OverlaySession {
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        frames: Vec<DisplayFrame>,
        last_selection: Option<Rect>,
        presets: &[AiPreset],
        color_fmt: ColorCopyFormat,
        show_magnifier: bool,
        text_renderer: &TextRenderer,
    ) -> Result<Self, String> {
        Self::open_with_purpose(
            event_loop,
            frames,
            last_selection,
            OverlayPurpose::Screenshot,
            presets,
            color_fmt,
            show_magnifier,
            text_renderer,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_with_purpose<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        frames: Vec<DisplayFrame>,
        last_selection: Option<Rect>,
        purpose: OverlayPurpose,
        presets: &[AiPreset],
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

            #[cfg(target_os = "macos")]
            configure_overlay_window(win.ns_window());
            #[cfg(target_os = "windows")]
            configure_overlay_window(win.hwnd() as *mut std::ffi::c_void);

            let win_rc = Rc::new(win);
            let ctx = Context::new(win_rc.clone()).map_err(|e| format!("softbuffer ctx: {e}"))?;
            let mut surface = Surface::new(&ctx, win_rc.clone())
                .map_err(|e| format!("softbuffer surface: {e}"))?;
            if let (Some(w), Some(h)) = (
                NonZeroU32::new(frame.physical_width),
                NonZeroU32::new(frame.physical_height),
            ) {
                let _ = surface.resize(w, h);
            }

            let state = CaptureStateMachine::new(
                Rect::new(0.0, 0.0, logical.w, logical.h),
                last_selection,
            );
            let scratch_u32 =
                vec![0u32; (frame.physical_width as usize) * (frame.physical_height as usize)];

            let mut disp = DisplayOverlay {
                window: win_rc,
                surface,
                frame,
                state,
                hud_layout: HudLayout::default(),
                scratch_u32,
            };
            disp.redraw(purpose, presets, color_fmt, show_magnifier, text_renderer);
            displays.push(disp);
        }

        if let Some(first) = displays.first() {
            first.window.set_focus();
        }

        Ok(Self {
            displays,
            active_display: 0,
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
                if let Some((wid, rect)) = inkcap_core::find_window_snap(
                    &self.last_windows,
                    global,
                    disp.frame.logical_rect,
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
        &self,
        text_renderer: &TextRenderer,
    ) -> Option<(Vec<u8>, u32, u32, Rect)> {
        let disp = self.displays.get(self.active_display)?;
        let sel = disp.state.selection?;
        let (rgba, w, h) = export_selection_rgba(&disp.frame, sel, &disp.state.scene, text_renderer);
        Some((rgba, w, h, sel))
    }

    pub fn current_color_string(&self, fmt: ColorCopyFormat) -> Option<String> {
        let disp = self.displays.get(self.active_display)?;
        let px = disp
            .frame
            .pixel_at_logical(disp.state.cursor.x, disp.state.cursor.y)?;
        Some(match fmt {
            ColorCopyFormat::Hex => format!("#{:02X}{:02X}{:02X}", px[0], px[1], px[2]),
            ColorCopyFormat::Rgb => format!("{}, {}, {}", px[0], px[1], px[2]),
        })
    }
}

impl DisplayOverlay {
    pub fn redraw(
        &mut self,
        purpose: OverlayPurpose,
        presets: &[AiPreset],
        color_fmt: ColorCopyFormat,
        show_magnifier: bool,
        text_renderer: &TextRenderer,
    ) {
        let (rgba, layout) = render_overlay_frame_for(
            &self.frame,
            &self.state,
            purpose,
            presets,
            color_fmt,
            show_magnifier,
            text_renderer,
        );
        self.hud_layout = layout;

        let pw = self.frame.physical_width;
        let ph = self.frame.physical_height;
        if let (Some(nz_w), Some(nz_h)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) {
            let _ = self.surface.resize(nz_w, nz_h);
        }
        rgba_to_softbuffer_u32(&rgba, &mut self.scratch_u32);
        if let Ok(mut buffer) = self.surface.buffer_mut() {
            let copy_len = buffer.len().min(self.scratch_u32.len());
            buffer[..copy_len].copy_from_slice(&self.scratch_u32[..copy_len]);
            let _ = buffer.present();
        }
    }

    pub fn handle_left_down(&mut self, local_pt: Point) -> CaptureAction {
        if let Some(target) = self.hud_layout.hit_test(local_pt) {
            return self.handle_hud_target(target);
        }
        if self.hud_layout.contains_hud(local_pt) {
            return CaptureAction::None;
        }
        self.state.on_pointer_down(local_pt)
    }

    fn handle_hud_target(&mut self, target: HudHitTarget) -> CaptureAction {
        match target {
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
