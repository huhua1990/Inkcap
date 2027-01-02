use serde::Deserialize;
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebView, WebViewBuilder};

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum OcrIpc {
    Copy { text: String },
    Open { index: usize },
    Ask { text: String },
    Close,
}

pub struct OcrPanel {
    view: WebView,
    window: Window,
    urls: Vec<Option<url::Url>>,
}

fn http_url(text: &str) -> Option<url::Url> {
    let (scheme, rest) = text.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || rest.starts_with('/')
        || text.contains('\\')
        || text.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let parsed = url::Url::parse(text).ok()?;
    (parsed.has_host() && parsed.username().is_empty() && parsed.password().is_none())
        .then_some(parsed)
}

impl OcrPanel {
    pub fn open<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        original: &str,
        send: impl Fn(WindowId, OcrIpc) + 'static,
    ) -> Result<Self, String> {
        Self::with_codes(target, original, Vec::new(), send)
    }

    pub fn with_codes<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        original: &str,
        codes: Vec<String>,
        send: impl Fn(WindowId, OcrIpc) + 'static,
    ) -> Result<Self, String> {
        let urls: Vec<_> = codes.iter().map(|text| http_url(text)).collect();
        let links: Vec<_> = urls.iter().map(Option::is_some).collect();
        let title = if codes.is_empty() {
            "Inkcap · OCR 离线整理"
        } else {
            "Inkcap · 二维码与文字"
        };
        let window = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(620.0, 440.0))
            .with_min_inner_size(LogicalSize::new(420.0, 300.0))
            .with_content_protection(true)
            .with_visible(false)
            .build(target)
            .map_err(|err| err.to_string())?;
        let id = window.id();
        let json =
            serde_json::to_string(&(original, codes, links)).map_err(|err| err.to_string())?;
        let view = WebViewBuilder::new()
            .with_html(include_str!("assets/ocr.html"))
            .with_initialization_script(format!(
                "[window.ocrOriginal, window.codes, window.links] = {json};"
            ))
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
        Ok(Self { view, window, urls })
    }

    pub fn code_url(&self, index: usize) -> Option<&str> {
        self.urls.get(index)?.as_ref().map(url::Url::as_str)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn copy_result(&self, success: bool) {
        let _ = self
            .view
            .evaluate_script(&format!("window.copyResult({success})"));
    }
}

#[test]
fn only_complete_http_links_can_be_opened() {
    assert_eq!(
        http_url("HTTPS://example.org/a?b=1&c=2#d")
            .unwrap()
            .as_str(),
        "https://example.org/a?b=1&c=2#d"
    );
    assert!(http_url("http://127.0.0.1:8000/").is_some());
    for text in [
        "file:///tmp/a",
        "javascript:alert(1)",
        "mailto:a@b",
        "https:example.org",
        "https:///bad",
        "https://",
        "https://user@fake.com",
        "https://a\nhttps://b",
        "http://a\\b",
        "https://a\0",
        " https://a",
        "https://a bad",
    ] {
        assert!(http_url(text).is_none(), "{text:?}");
    }
}
