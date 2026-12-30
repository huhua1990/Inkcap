use super::{send_json, window_native_ptr, UiWebError};
use serde::Deserialize;
use std::path::PathBuf;
use std::rc::Rc;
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

pub struct SharePanelHandle {
    webview: WebView,
    window: Window,
}

impl SharePanelHandle {
    pub fn open<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        on_event: impl Fn(ShareIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let window = WindowBuilder::new()
            .with_title("Inkcap · 局域网互传")
            .with_inner_size(LogicalSize::new(640., 460.))
            .with_min_inner_size(LogicalSize::new(640., 460.))
            .build(target)
            .map_err(|err| UiWebError::Window(err.to_string()))?;
        let ipc = Rc::new(on_event);
        let drop_handler = ipc.clone();
        let webview = WebViewBuilder::new()
            .with_html(super::unpack_html(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/share_panel.deflate"
            ))))
            .with_drag_drop_handler(move |event| {
                if let DragDropEvent::Drop { paths, .. } = event {
                    drop_handler(ShareIpc::Dropped(paths));
                }
                true
            })
            .with_ipc_handler(move |request| {
                if let Ok(event) = serde_json::from_str(request.body()) {
                    ipc(event);
                }
            })
            .build(&window)
            .map_err(|err| UiWebError::WebView(err.to_string()))?;
        Ok(Self { webview, window })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn native_window_ptr(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn focus(&self) {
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

    pub fn confirm_close(&self) {
        let _ = self.webview.evaluate_script("window.confirmClose?.()");
    }
}
