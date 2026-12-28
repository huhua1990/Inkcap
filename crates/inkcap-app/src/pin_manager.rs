use std::num::NonZeroU32;
use std::rc::Rc;

use inkcap_platform::{configure_pin_window, set_window_alpha};
use inkcap_render::rgba_to_softbuffer_u32;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use softbuffer::{Context, Surface};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "macos")]
use tao::platform::macos::WindowExtMacOS;
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;

pub const PIN_CTX_COPY: &str = "pin_ctx_copy";
pub const PIN_CTX_SAVE: &str = "pin_ctx_save";
pub const PIN_CTX_OCR: &str = "pin_ctx_ocr";
pub const PIN_CTX_AI: &str = "pin_ctx_ai";
pub const PIN_CTX_RESET: &str = "pin_ctx_reset";
pub const PIN_CTX_CLOSE: &str = "pin_ctx_close";

pub struct PinItem {
    pub id: u64,
    pub window: Rc<Window>,
    pub surface: Surface<Rc<Window>, Rc<Window>>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub base_logical_w: f64,
    pub base_logical_h: f64,
    pub scale: f64,
    pub alpha: f64,
    pub is_text: bool,
    pub text_content: Option<String>,
}

impl PinItem {
    pub fn render(&mut self) {
        let size = self.window.inner_size();
        let tw = size.width.max(1);
        let th = size.height.max(1);
        if let (Some(nz_w), Some(nz_h)) = (NonZeroU32::new(tw), NonZeroU32::new(th)) {
            let _ = self.surface.resize(nz_w, nz_h);
        }

        let mut scaled = vec![0u8; (tw as usize) * (th as usize) * 4];
        for y in 0..th {
            let sy = ((y as f64 / th as f64) * self.height as f64) as u32;
            let sy = sy.min(self.height.saturating_sub(1));
            for x in 0..tw {
                let sx = ((x as f64 / tw as f64) * self.width as f64) as u32;
                let sx = sx.min(self.width.saturating_sub(1));
                let sidx = (sy * self.width + sx) as usize * 4;
                let didx = (y * tw + x) as usize * 4;
                scaled[didx..didx + 4].copy_from_slice(&self.rgba[sidx..sidx + 4]);
            }
        }

        if let Ok(mut buf) = self.surface.buffer_mut() {
            rgba_to_softbuffer_u32(&scaled, &mut buf);
            let _ = buf.present();
        }
    }

    pub fn set_scale(&mut self, new_scale: f64) {
        self.scale = new_scale.clamp(0.4, 3.0);
        let lw = (self.base_logical_w * self.scale).max(80.0);
        let lh = (self.base_logical_h * self.scale).max(60.0);
        self.window.set_inner_size(LogicalSize::new(lw, lh));
        self.render();
    }

    pub fn adjust_alpha(&mut self, delta: f64) {
        self.alpha = (self.alpha + delta).clamp(0.2, 1.0);
        #[cfg(target_os = "macos")]
        set_window_alpha(self.window.ns_window(), self.alpha);
        #[cfg(target_os = "windows")]
        set_window_alpha(self.window.hwnd() as *mut std::ffi::c_void, self.alpha);
    }

    pub fn reset_alpha(&mut self) {
        self.alpha = 1.0;
        #[cfg(target_os = "macos")]
        set_window_alpha(self.window.ns_window(), 1.0);
        #[cfg(target_os = "windows")]
        set_window_alpha(self.window.hwnd() as *mut std::ffi::c_void, 1.0);
    }

    pub fn show_context_menu(&self) {
        let menu = Menu::new();
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_COPY, "复制内容", true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_SAVE, "另存为…", true, None));
        if !self.is_text {
            let _ = menu.append(&MenuItem::with_id(PIN_CTX_OCR, "系统 OCR 提取", true, None));
            let _ = menu.append(&MenuItem::with_id(PIN_CTX_AI, "✦ 问 AI", true, None));
        }
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_RESET, "重置为 100%", true, None));
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_CLOSE, "关闭贴图", true, None));

        #[cfg(target_os = "macos")]
        unsafe {
            use muda::ContextMenu;
            let ns_win = self.window.ns_window();
            let _ = menu.show_context_menu_for_nsview(
                raw_window_handle_view(&self.window),
                None,
            );
            let _ = ns_win;
        }
        #[cfg(target_os = "windows")]
        unsafe {
            use muda::ContextMenu;
            let _ = menu.show_context_menu_for_hwnd(self.window.hwnd() as isize, None);
        }
    }
}

#[cfg(target_os = "macos")]
fn raw_window_handle_view(window: &Window) -> *mut std::ffi::c_void {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = window.window_handle() {
        if let RawWindowHandle::AppKit(ak) = h.as_raw() {
            return ak.ns_view.as_ptr();
        }
    }
    std::ptr::null_mut()
}

pub struct PinManager {
    next_id: u64,
    pub items: Vec<PinItem>,
    pub active_menu_pin: Option<u64>,
}

impl Default for PinManager {
    fn default() -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
            active_menu_pin: None,
        }
    }
}

impl PinManager {
    pub fn add_pin<T: 'static>(
        &mut self,
        event_loop: &EventLoopWindowTarget<T>,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
        base_logical_w: f64,
        base_logical_h: f64,
        is_text: bool,
        text_content: Option<String>,
    ) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;

        let win = WindowBuilder::new()
            .with_title("Inkcap Pin")
            .with_decorations(false)
            .with_always_on_top(true)
            .with_inner_size(LogicalSize::new(base_logical_w.max(80.0), base_logical_h.max(60.0)))
            .build(event_loop)
            .map_err(|e| format!("pin window failed: {e}"))?;

        #[cfg(target_os = "macos")]
        configure_pin_window(win.ns_window());
        #[cfg(target_os = "windows")]
        configure_pin_window(win.hwnd() as *mut std::ffi::c_void);

        let win_rc = Rc::new(win);
        let ctx = Context::new(win_rc.clone()).map_err(|e| format!("pin softbuffer ctx: {e}"))?;
        let surface = Surface::new(&ctx, win_rc.clone())
            .map_err(|e| format!("pin softbuffer surface: {e}"))?;

        let mut item = PinItem {
            id,
            window: win_rc,
            surface,
            rgba,
            width,
            height,
            base_logical_w,
            base_logical_h,
            scale: 1.0,
            alpha: 1.0,
            is_text,
            text_content,
        };
        item.render();
        self.items.push(item);
        Ok(id)
    }

    pub fn index_for_window(&self, id: WindowId) -> Option<usize> {
        self.items.iter().position(|p| p.window.id() == id)
    }

    pub fn remove_by_id(&mut self, id: u64) {
        self.items.retain(|p| p.id != id);
    }

    pub fn find_by_id(&self, id: u64) -> Option<&PinItem> {
        self.items.iter().find(|p| p.id == id)
    }

    pub fn find_by_id_mut(&mut self, id: u64) -> Option<&mut PinItem> {
        self.items.iter_mut().find(|p| p.id == id)
    }
}
