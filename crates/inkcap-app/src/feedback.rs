use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use inkcap_render::{rgba_to_softbuffer_u32, EditorTheme, TextRenderer};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

use crate::image_jobs::OcrResult;
pub struct Feedback {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    pixels: Vec<u8>,
    pub expires: Instant,
    pub ocr: Option<OcrResult>,
    ai_start: f64,
    pub over_ai: bool,
}

impl Feedback {
    pub fn cursor_moved(&mut self, x: f64) {
        self.over_ai = x / self.window.scale_factor() >= self.ai_start;
    }

    pub fn show<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        text: &TextRenderer,
        message: &str,
    ) -> Option<Self> {
        Self::build(target, text, message, None)
    }

    pub fn show_ocr<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        text: &TextRenderer,
        result: OcrResult,
        copied: bool,
    ) -> Option<Self> {
        let status = if copied { "已复制" } else { "已识别" };
        let message = format!("{status} {} 个字符   ·   整理文字 ›   |   AI 处理 ›", result.quick_text().chars().count());
        Self::build(target, text, &message, Some(result))
    }

    fn build<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        text: &TextRenderer,
        message: &str,
        ocr: Option<OcrResult>,
    ) -> Option<Self> {
        let interactive = ocr.is_some();
        let monitor = target.primary_monitor()?;
        let scale = monitor.scale_factor();
        let pos = monitor.position().to_logical::<f64>(scale);
        let size = monitor.size().to_logical::<f64>(scale);
        let width = text.measure_width(message, 13.0).ceil() as f64 + 36.0;
        let window = WindowBuilder::new()
            .with_title("Inkcap")
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_content_protection(true)
            .with_focusable(false)
            .with_focused(false)
            .with_visible(false)
            .with_position(LogicalPosition::new(
                pos.x + (size.width - width) / 2.0,
                pos.y + size.height - 125.0,
            ))
            .with_inner_size(LogicalSize::new(width, 36.0))
            .build(target)
            .ok()?;
        // SAFETY: the window is live on the event loop thread.
        #[cfg(target_os = "windows")]
        unsafe {
            let ptr = inkcap_ui_web::window_native_ptr(&window);
            if interactive {
                inkcap_platform::configure_thumbnail_window(ptr);
            } else {
                inkcap_platform::configure_feedback_window(ptr);
            }
        };
        #[cfg(not(target_os = "windows"))]
        {
            unsafe {
                inkcap_platform::configure_thumbnail_window(inkcap_ui_web::window_native_ptr(
                    &window,
                ))
            };
            if !interactive {
                window.set_ignore_cursor_events(true).ok()?;
            }
        }
        let window = Rc::new(window);
        let context = Context::new(window.clone()).ok()?;
        let mut surface = Surface::new(&context, window.clone()).ok()?;
        let size = window.inner_size();
        let (w, h) = (size.width, size.height);
        surface
            .resize(NonZeroU32::new(w)?, NonZeroU32::new(h)?)
            .ok()?;
        let mut pixels = vec![0; w as usize * h as usize * 4];
        let theme = EditorTheme::for_dark_mode(inkcap_platform::is_system_dark_mode());
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&theme.card_bg);
        }
        #[cfg(target_os = "windows")]
        if w > 1 && h > 1 {
            let blend = |bg: u8, fg: u8, a: u8| -> u8 {
                let a = a as u16;
                ((fg as u16 * a + bg as u16 * (255 - a)) / 255) as u8
            };
            let border = [
                blend(theme.card_bg[0], theme.hairline[0], theme.hairline[3]),
                blend(theme.card_bg[1], theme.hairline[1], theme.hairline[3]),
                blend(theme.card_bg[2], theme.hairline[2], theme.hairline[3]),
                255,
            ];
            for x in 0..w as usize {
                pixels[x * 4..x * 4 + 4].copy_from_slice(&border);
                let bottom = ((h - 1) as usize * w as usize + x) * 4;
                pixels[bottom..bottom + 4].copy_from_slice(&border);
            }
            for y in 0..h as usize {
                let left = y * w as usize * 4;
                pixels[left..left + 4].copy_from_slice(&border);
                let right = (y * w as usize + (w - 1) as usize) * 4;
                pixels[right..right + 4].copy_from_slice(&border);
            }
        }
        text.draw_text_centered_rgba(
            &mut pixels,
            w,
            h,
            w as f32 / 2.0,
            h as f32 / 2.0,
            message,
            13.0 * window.scale_factor() as f32,
            theme.text,
        );
        let mut feedback = Self {
            window,
            surface,
            pixels,
            expires: Instant::now() + Duration::from_millis(if interactive { 5000 } else { 1200 }),
            ocr,
            ai_start: if interactive {
                width - 18.0 - text.measure_width("   AI 处理 ›", 13.0) as f64
            } else {
                width
            },
            over_ai: false,
        };
        feedback.redraw();
        #[cfg(target_os = "windows")]
        feedback.window.request_redraw();
        if interactive || !cfg!(windows) {
            feedback.window.set_visible(true);
        }
        Some(feedback)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn redraw(&mut self) {
        if let Ok(mut target) = self.surface.buffer_mut() {
            rgba_to_softbuffer_u32(&self.pixels, &mut target);
            let _ = target.present();
        }
    }
}
