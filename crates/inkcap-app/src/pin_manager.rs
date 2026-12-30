use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

use crate::image_jobs::Screenshot;

use inkcap_platform::{configure_pin_window, set_window_alpha};
use muda::{Menu, MenuItem, PredefinedMenuItem};
use softbuffer::{Context, Surface};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

use inkcap_ui_web::window_native_ptr;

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
    pub rgba: Arc<Vec<u8>>,
    pub image_scale: f64,
    pub width: u32,
    pub height: u32,
    pub base_logical_w: f64,
    pub base_logical_h: f64,
    pub scale: f64,
    pub alpha: f64,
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

        if let Ok(mut buf) = self.surface.buffer_mut() {
            let columns: Vec<_> = (0..tw)
                .map(|x| (x as usize * self.width as usize / tw as usize) * 4)
                .collect();
            for (y, row) in buf.chunks_exact_mut(tw as usize).enumerate() {
                let sy = y * self.height as usize / th as usize;
                let source = &self.rgba[sy * self.width as usize * 4..];
                for (dest, &x) in row.iter_mut().zip(&columns) {
                    *dest = u32::from_be_bytes([0, source[x], source[x + 1], source[x + 2]]);
                }
            }
            let _ = buf.present();
        }
    }

    pub fn set_scale(&mut self, new_scale: f64) {
        self.scale = new_scale.clamp(0.4, 3.0);
        let lw = (self.base_logical_w * self.scale).max(80.0);
        let lh = (self.base_logical_h * self.scale).max(60.0);
        self.window.set_inner_size(LogicalSize::new(lw, lh));
        self.window.request_redraw();
    }

    pub fn adjust_alpha(&mut self, delta: f64) {
        self.alpha = (self.alpha + delta).clamp(0.2, 1.0);
        // SAFETY: The window is owned by this UI thread and remains live for the call.
        unsafe { set_window_alpha(window_native_ptr(&self.window), self.alpha) };
    }

    pub fn reset_alpha(&mut self) {
        self.alpha = 1.0;
        // SAFETY: The window is owned by this UI thread and remains live for the call.
        unsafe { set_window_alpha(window_native_ptr(&self.window), 1.0) };
    }

    pub fn show_context_menu(&self) {
        let menu = Menu::new();
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_COPY, "复制内容", true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_SAVE, "另存为…", true, None));
        if self.text_content.is_none() {
            let _ = menu.append(&MenuItem::with_id(PIN_CTX_OCR, "系统 OCR 提取", true, None));
            let _ = menu.append(&MenuItem::with_id(PIN_CTX_AI, "✦ 问 AI", true, None));
        }
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_RESET, "重置为 100%", true, None));
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_CLOSE, "关闭贴图", true, None));

        #[cfg(target_os = "macos")]
        unsafe {
            use muda::ContextMenu;
            let _ = menu.show_context_menu_for_nsview(
                raw_window_handle_view(&self.window),
                None,
            );
        }
        #[cfg(target_os = "windows")]
        unsafe {
            use muda::ContextMenu;
            let _ = menu.show_context_menu_for_hwnd(window_native_ptr(&self.window) as isize, None);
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
        image: Screenshot,
        base_logical_w: f64,
        base_logical_h: f64,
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

        // SAFETY: The window is owned by this UI thread and remains live for the call.
        unsafe { configure_pin_window(window_native_ptr(&win)) };

        let win_rc = Rc::new(win);
        let ctx = Context::new(win_rc.clone()).map_err(|e| format!("pin softbuffer ctx: {e}"))?;
        let surface = Surface::new(&ctx, win_rc.clone())
            .map_err(|e| format!("pin softbuffer surface: {e}"))?;

        let mut item = PinItem {
            id,
            window: win_rc,
            surface,
            rgba: image.rgba,
            image_scale: image.scale,
            width: image.width,
            height: image.height,
            base_logical_w,
            base_logical_h,
            scale: 1.0,
            alpha: 1.0,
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
