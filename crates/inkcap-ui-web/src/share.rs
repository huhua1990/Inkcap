use super::{send_json, window_native_ptr, UiWebError};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::fs;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{DragDropEvent, WebView, WebViewBuilder};

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ShareIpc {
    Ready,
    Rotate,
    Stop,
    Drain,
    Close,
    SwitchIp {
        value: String,
    },
    CopyUrl {
        value: String,
    },
    Paste,
    ChooseFiles,
    ChooseFolder,
    Hide,
    SaveQr,
    Remove {
        ids: Vec<String>,
    },
    Disconnect {
        id: String,
    },
    Edit {
        id: String,
    },
    ConvertPng {
        id: String,
    },
    Preview {
        id: String,
    },
    // Paths can only originate in native drop/picker callbacks.
    #[serde(skip)]
    Dropped(Vec<PathBuf>),
    Copy {
        id: String,
    },
    Pin {
        id: String,
    },
    Ocr {
        id: String,
    },
    Ai {
        id: String,
    },
    Reveal {
        id: String,
    },
    Thumbnail {
        id: String,
    },
    Resend {
        id: String,
    },
}

// Keep logical offsets relative to one display so a change in scale or origin
// cannot restore the panel between two monitors.
#[derive(Serialize, Deserialize)]
struct Placement {
    monitor: Option<String>,
    origin: (i32, i32),
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Placement {
    fn path() -> PathBuf {
        inkcap_core::AppConfig::config_path().with_file_name("share-window.json")
    }

    fn save(window: &Window) {
        if window.is_minimized() || window.is_maximized() || window.fullscreen().is_some() {
            return;
        }
        let (Some(screen), Ok(pos)) = (window.current_monitor(), window.outer_position()) else {
            return;
        };
        let scale = screen.scale_factor();
        let origin = screen.position();
        let size = window.inner_size().to_logical::<f64>(scale);
        if size.width < 1. || size.height < 1. {
            return;
        }
        let placement = Self {
            monitor: screen.name(),
            origin: (origin.x, origin.y),
            x: (f64::from(pos.x) - f64::from(origin.x)) / scale,
            y: (f64::from(pos.y) - f64::from(origin.y)) / scale,
            width: size.width,
            height: size.height,
        };
        let path = Self::path();
        if let (Some(dir), Ok(bytes)) = (path.parent(), serde_json::to_vec(&placement)) {
            if fs::create_dir_all(dir).is_ok() {
                let _ = fs::write(path, bytes);
            }
        }
    }

    fn restore<T>(target: &EventLoopWindowTarget<T>, builder: WindowBuilder) -> WindowBuilder {
        let saved = fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        let Some(saved) = saved else { return builder };
        let display = target
            .available_monitors()
            .filter(|m| m.name() == saved.monitor)
            .max_by_key(|m| (m.position().x, m.position().y) == saved.origin);
        let matched = display.is_some();
        let Some(screen) = display.or_else(|| target.primary_monitor()) else {
            return builder;
        };
        let scale = screen.scale_factor();
        let size = screen.size().to_logical::<f64>(scale);
        // Tao reports full display bounds, including the menu bar and taskbar.
        let width = saved.width.clamp(640., (size.width - 24.).max(640.));
        let height = saved.height.clamp(460., (size.height - 112.).max(460.));
        let builder = builder.with_inner_size(LogicalSize::new(width, height));
        if !matched {
            return builder;
        }
        let x = saved.x.clamp(0., (size.width - width - 16.).max(0.));
        let y = saved.y.clamp(32., (size.height - height - 80.).max(32.));
        let origin = screen.position();
        // Cocoa resolves logical desktop coordinates per screen. Windows uses
        // physical desktop coordinates even when adjacent monitors differ in DPI.
        #[cfg(target_os = "macos")]
        let position = tao::dpi::LogicalPosition::new(
            f64::from(origin.x) / scale + x,
            f64::from(origin.y) / scale + y,
        );
        #[cfg(not(target_os = "macos"))]
        let position = tao::dpi::PhysicalPosition::new(
            origin.x + (x * scale).round() as i32,
            origin.y + (y * scale).round() as i32,
        );
        builder.with_position(position)
    }
}

pub struct SharePanelHandle {
    webview: Rc<WebView>,
    window: Rc<Window>,
}

impl Drop for SharePanelHandle {
    fn drop(&mut self) {
        if self.window.is_visible() {
            Placement::save(&self.window);
        }
    }
}

impl SharePanelHandle {
    pub fn open<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        on_event: impl Fn(ShareIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let builder = WindowBuilder::new()
            .with_title("Inkcap · 局域网互传")
            .with_inner_size(LogicalSize::new(800., 560.))
            .with_min_inner_size(LogicalSize::new(640., 460.));
        let window = Placement::restore(target, builder)
            .build(target)
            .map_err(|err| UiWebError::Window(err.to_string()))?;
        let window = Rc::new(window);
        let native = Rc::downgrade(&window);
        let ipc = Rc::new(on_event);
        let view_ref = Rc::new(OnceCell::<Weak<WebView>>::new());
        let drag_view = view_ref.clone();
        let drop_handler = ipc.clone();
        let webview = WebViewBuilder::new()
            .with_html(super::unpack_html(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/share_panel.deflate"
            ))))
            .with_drag_drop_handler(move |event| {
                let entering = match &event {
                    DragDropEvent::Enter { .. } => true,
                    DragDropEvent::Leave | DragDropEvent::Drop { .. } => false,
                    _ => return true,
                };
                if let Some(view) = drag_view.get().and_then(Weak::upgrade) {
                    send_json(&view, "window.shareDrag?.(", &entering, 5);
                }
                if let DragDropEvent::Drop { paths, .. } = event {
                    if !paths.is_empty() {
                        drop_handler(ShareIpc::Dropped(paths));
                    }
                }
                true
            })
            .with_ipc_handler(move |request| {
                let message = request.body().as_str();
                if matches!(message, "window_pin" | "window_unpin") {
                    if let Some(window) = native.upgrade() {
                        window.set_always_on_top(message == "window_pin");
                    }
                    return;
                }
                if let Ok(event) = serde_json::from_str(request.body()) {
                    ipc(event);
                }
            })
            .build(&window)
            .map_err(|err| UiWebError::WebView(err.to_string()))?;
        let webview = Rc::new(webview);
        let _ = view_ref.set(Rc::downgrade(&webview));
        Ok(Self { webview, window })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn native_window_ptr(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn hide(&self) {
        Placement::save(&self.window);
        let _ = self.webview.evaluate_script("window.shareHidden?.()");
        self.window.set_visible(false);
    }

    pub fn focus(&self) {
        self.window.set_visible(true);
        let _ = self.webview.evaluate_script("window.shareShown?.()");
        self.window.set_minimized(false);
        self.window.set_focus();
    }

    pub fn update(&self, state: &serde_json::Value) {
        send_json(&self.webview, "window.updateShare?.(", state, 4096);
    }

    pub fn progress(&self, state: &serde_json::Value) {
        send_json(&self.webview, "window.shareProgress?.(", state, 512);
    }

    pub fn error(&self, message: &str) {
        send_json(
            &self.webview,
            "window.shareError?.(",
            &message,
            message.len(),
        );
    }

    pub fn thumbnail(&self, id: &str, url: &str) {
        send_json(
            &self.webview,
            "window.shareThumbnail?.(...",
            &(id, url),
            url.len() + 64,
        );
    }

    pub fn preview(&self, id: &str, value: &str) {
        send_json(
            &self.webview,
            "window.sharePreview?.(...",
            &(id, value),
            value.len() + 64,
        );
    }

    pub fn confirm_close(&self) {
        let _ = self.webview.evaluate_script("window.confirmClose?.()");
    }
}
