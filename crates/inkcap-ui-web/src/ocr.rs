use serde::Deserialize;
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebView, WebViewBuilder};

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum OcrIpc {
    Copy { text: String },
    Ask { text: String },
    Close,
}

pub struct OcrPanel {
    view: WebView,
    window: Window,
}

impl OcrPanel {
    pub fn open<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        original: &str,
        send: impl Fn(WindowId, OcrIpc) + 'static,
    ) -> Result<Self, String> {
        let window = WindowBuilder::new()
            .with_title("Inkcap · OCR 离线整理")
            .with_inner_size(LogicalSize::new(620.0, 440.0))
            .with_min_inner_size(LogicalSize::new(420.0, 300.0))
            .with_content_protection(true)
            .with_visible(false)
            .build(target)
            .map_err(|err| err.to_string())?;
        let id = window.id();
        let json = serde_json::to_string(original).map_err(|err| err.to_string())?;
        let view = WebViewBuilder::new()
            .with_html(include_str!("assets/ocr.html"))
            .with_initialization_script(format!("window.ocrOriginal = {json};"))
            .with_navigation_handler(|url| url == "about:blank")
            .with_ipc_handler(move |request| {
                if let Ok(action) = serde_json::from_str(request.body()) {
                    send(id, action);
                }
            })
            .build(&window)
            .map_err(|err| err.to_string())?;
        window.set_visible(true);
        window.set_focus();
        Ok(Self { view, window })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn copy_result(&self, success: bool) {
        let _ = self.view.evaluate_script(&format!("window.copyResult({success})"));
    }
}
