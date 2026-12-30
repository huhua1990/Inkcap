use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use inkcap_render::{rgba_to_softbuffer_u32, EditorTheme, TextRenderer};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};

/// Keep only the small rendered message alive until its deadline.
pub struct Feedback {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    pixels: Vec<u8>,
    pub expires: Instant,
}

impl Feedback {
    pub fn show<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        text: &TextRenderer,
        message: &str,
    ) -> Option<Self> {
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
        unsafe {
            inkcap_platform::configure_thumbnail_window(inkcap_ui_web::window_native_ptr(&window))
        };
        window.set_ignore_cursor_events(true).ok()?;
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
            expires: Instant::now() + Duration::from_millis(1200),
        };
        feedback.redraw();
        feedback.window.set_visible(true);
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
