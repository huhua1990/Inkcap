use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::image_jobs::Screenshot;

use inkcap_platform::{configure_pin_window, set_window_alpha};
use muda::{Menu, MenuItem, PredefinedMenuItem};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

use inkcap_ui_web::window_native_ptr;

pub const PIN_CTX_COPY: &str = "pin_ctx_copy";
#[cfg(feature = "lan-share")]
pub const PIN_CTX_SHARE: &str = "pin_ctx_share";
pub const PIN_CTX_SAVE: &str = "pin_ctx_save";
pub const PIN_CTX_OCR: &str = "pin_ctx_ocr";
pub const PIN_CTX_AI: &str = "pin_ctx_ai";
pub const PIN_CTX_RESET: &str = "pin_ctx_reset";
pub const PIN_CTX_CLOSE: &str = "pin_ctx_close";

fn fit_image(width: f64, height: f64, max_w: f64, max_h: f64) -> (f64, f64) {
    let ratio = (max_w / width).min(max_h / height);
    ((width * ratio).max(1.0), (height * ratio).max(1.0))
}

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
    last_click: Option<(Instant, PhysicalPosition<i32>, PhysicalPosition<f64>)>,
    pub cursor: PhysicalPosition<f64>,
    surface_size: (u32, u32),
    columns: Vec<usize>,
}

impl PinItem {
    pub fn render(&mut self) {
        let size = self.window.inner_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if self.surface_size != (size.width, size.height) {
            if self.surface.resize(width, height).is_err() {
                return;
            }
            self.surface_size = (size.width, size.height);
        }
        let Ok(mut buf) = self.surface.buffer_mut() else { return };
        if self.surface_size == (self.width, self.height) {
            inkcap_render::rgba_to_softbuffer_u32(&self.rgba, &mut buf);
        } else {
            let (w, h) = fit_image(self.width as f64, self.height as f64, size.width as f64, size.height as f64);
            let (w, h) = (w.round() as usize, h.round() as usize);
            let stride = size.width as usize;
            let left = (stride - w) / 2;
            let top = (size.height as usize - h) / 2;
            if w != stride || h != size.height as usize {
                buf.fill(0x202126);
            }
            if self.columns.len() != w {
                self.columns.clear();
                self.columns.extend((0..w).map(|x| (x * self.width as usize / w) * 4));
            }
            for (y, row) in buf.chunks_exact_mut(stride).skip(top).take(h).enumerate() {
                let sy = y * self.height as usize / h;
                let source = &self.rgba[sy * self.width as usize * 4..];
                for (dest, &x) in row[left..].iter_mut().zip(&self.columns) {
                    *dest = u32::from_be_bytes([0, source[x], source[x + 1], source[x + 2]]);
                }
            }
        }
        let _ = buf.present();
    }

    pub fn on_left_down(&mut self) {
        let now = Instant::now();
        if let Ok(origin) = self.window.outer_position() {
            let tolerance = 4.0 * self.window.scale_factor();
            if self.last_click.take().is_some_and(|(time, old_origin, cursor)| {
                old_origin == origin && now.duration_since(time) <= Duration::from_millis(350)
                    && (cursor.x - self.cursor.x).hypot(cursor.y - self.cursor.y) <= tolerance
            }) {
                self.set_scale(1.0);
                return;
            }
            self.last_click = Some((now, origin, self.cursor));
        }
        let _ = self.window.drag_window();
    }

    pub fn set_scale(&mut self, new_scale: f64) {
        let scale = new_scale.clamp(0.4, 3.0);
        self.scale = scale;
        let lw = (self.base_logical_w * scale).max(1.0);
        let lh = (self.base_logical_h * scale).max(1.0);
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
        let modifier = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_COPY, format!("复制内容    {modifier}C"), true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_SAVE, format!("保存图片    {modifier}S"), true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_OCR, "系统 OCR 提取", true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_AI, "✦ 问 AI", true, None));
        #[cfg(feature = "lan-share")]
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_SHARE, "局域网互传…", true, None));
        let _ = menu.append(&MenuItem::with_id(PIN_CTX_RESET, format!("重置大小和透明度    {modifier}0"), true, None));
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
    ) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;

        let (base_logical_w, base_logical_h) = fit_image(
            image.width as f64, image.height as f64,
            base_logical_w.max(80.0), base_logical_h.max(60.0),
        );
        let win = WindowBuilder::new()
            .with_title("Inkcap Pin")
            .with_decorations(false)
            .with_always_on_top(true)
            .with_inner_size(LogicalSize::new(base_logical_w, base_logical_h))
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
            last_click: None,
            cursor: PhysicalPosition::new(0.0, 0.0),
            surface_size: (0, 0),
            columns: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_size_preserves_portrait_and_panorama_aspect_ratios() {
        assert_eq!(fit_image(400.0, 3000.0, 200.0, 540.0), (72.0, 540.0));
        assert_eq!(fit_image(3840.0, 240.0, 720.0, 120.0), (720.0, 45.0));
        assert_eq!(fit_image(320.0, 240.0, 320.0, 240.0), (320.0, 240.0));
    }
}
