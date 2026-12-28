use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use inkcap_core::Point;
use inkcap_platform::{configure_thumbnail_window, is_system_dark_mode};
use inkcap_render::{
    render_thumbnail_card, rgba_to_softbuffer_u32, ThumbnailHit, ThumbnailLayout, THUMB_H, THUMB_W,
};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "macos")]
use tao::platform::macos::WindowExtMacOS;
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;

/// Shottr-style floating preview thumbnail card (Screenshot 6).
pub struct ThumbnailSession {
    pub window: Rc<Window>,
    pub surface: Surface<Rc<Window>, Rc<Window>>,
    pub rgba: Vec<u8>,
    pub img_w: u32,
    pub img_h: u32,
    pub scale_factor: f64,
    pub cursor: Point,
    pub layout: ThumbnailLayout,
    pub expires_at: Option<Instant>,
    scratch_u32: Vec<u32>,
}

impl ThumbnailSession {
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        rgba: Vec<u8>,
        img_w: u32,
        img_h: u32,
        scale_factor: f64,
        auto_hide_secs: u32,
    ) -> Result<Self, String> {
        // Place neatly in bottom-left area above taskbar
        let (pos_x, pos_y) = if let Some(mon) = event_loop.primary_monitor() {
            let sf = mon.scale_factor();
            let sz = mon.size();
            let pos = mon.position();
            let mon_h = sz.height as f64 / sf;
            let lx = (pos.x as f64 / sf) + 28.0;
            let ly = (pos.y as f64 / sf) + (mon_h - THUMB_H - 72.0).max(24.0);
            (lx, ly)
        } else {
            (36.0, 420.0)
        };
        let win = WindowBuilder::new()
            .with_title("Inkcap Thumbnail")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(true)
            .with_resizable(false)
            .with_position(LogicalPosition::new(pos_x, pos_y))
            .with_inner_size(LogicalSize::new(THUMB_W, THUMB_H))
            .build(event_loop)
            .map_err(|e| format!("thumbnail window failed: {e}"))?;

        #[cfg(target_os = "macos")]
        configure_thumbnail_window(win.ns_window());
        #[cfg(target_os = "windows")]
        configure_thumbnail_window(win.hwnd() as *mut std::ffi::c_void);

        let win_rc = Rc::new(win);
        let ctx = Context::new(win_rc.clone()).map_err(|e| format!("thumb ctx: {e}"))?;
        let surface = Surface::new(&ctx, win_rc.clone()).map_err(|e| format!("thumb surface: {e}"))?;
        let expires_at = if auto_hide_secs > 0 {
            Some(Instant::now() + Duration::from_secs(auto_hide_secs as u64))
        } else {
            None
        };

        let mut sess = Self {
            window: win_rc,
            surface,
            rgba,
            img_w,
            img_h,
            scale_factor: scale_factor.max(1.0),
            cursor: Point::new(-1.0, -1.0),
            layout: ThumbnailLayout::compute(),
            expires_at,
            scratch_u32: Vec::new(),
        };
        sess.redraw();
        Ok(sess)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn redraw(&mut self) {
        let sf = self.window.scale_factor().max(1.0);
        self.scale_factor = sf;
        let (buf, layout) = render_thumbnail_card(
            &self.rgba,
            self.img_w,
            self.img_h,
            sf,
            self.cursor,
            is_system_dark_mode(),
        );
        self.layout = layout;

        let pw = (THUMB_W * sf).round() as u32;
        let ph = (THUMB_H * sf).round() as u32;
        if let (Some(w), Some(h)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) {
            let _ = self.surface.resize(w, h);
        }
        let needed = (pw as usize) * (ph as usize);
        if self.scratch_u32.len() != needed {
            self.scratch_u32.resize(needed, 0);
        }
        rgba_to_softbuffer_u32(&buf, &mut self.scratch_u32);
        if let Ok(mut target) = self.surface.buffer_mut() {
            let n = target.len().min(self.scratch_u32.len());
            target[..n].copy_from_slice(&self.scratch_u32[..n]);
            let _ = target.present();
        }
    }

    pub fn on_left_down(&mut self, pt: Point) -> Option<ThumbnailHit> {
        let hit = self.layout.hit_test(pt);
        if hit == Some(ThumbnailHit::DragBar) || hit.is_none() {
            let _ = self.window.drag_window();
            return None;
        }
        hit
    }
}
