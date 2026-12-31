use std::collections::HashMap;

use inkcap_ai::AiStreamEvent;
use inkcap_core::AppConfig;
use serde::{Deserialize, Serialize};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use thiserror::Error;
use wry::{WebView, WebViewBuilder};

#[cfg(feature = "lan-share")]
pub mod share;
pub mod text_pin;

const AI_POPOVER_HTML: &str = include_str!("assets/ai_popover.html");
const SETTINGS_HTML: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/settings.deflate"));

// Allocate once and hand the resulting string directly to WebViewBuilder.
// Length and payload are both produced by build.rs at compile time.
fn unpack_html(data: &[u8]) -> String {
    let (length, payload) = data.split_at(4);
    let mut html = vec![0; u32::from_le_bytes(length.try_into().unwrap()) as usize];
    let written = miniz_oxide::inflate::decompress_slice_iter_to_slice(
        &mut html, std::iter::once(payload), false, true,
    ).expect("embedded HTML");
    assert_eq!(written, html.len());
    String::from_utf8(html).expect("embedded HTML is UTF-8")
}

#[cfg(feature = "clipboard")]
const CLIPBOARD_PANEL_HTML: &str = include_str!("assets/clipboard_panel.html");

#[derive(Debug, Error)]
pub enum UiWebError {
    #[error("window creation failed: {0}")]
    Window(String),
    #[error("webview creation failed: {0}")]
    WebView(String),
    #[error("script evaluation failed: {0}")]
    Eval(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AiPopoverIpc {
    Close,
    Stop,
    SelectPreset { preset_id: String },
    RunText { preset_id: String, text: String },
    AskFollowup { prompt: String },
    CopyText { text: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SettingsIpc {
    SaveConfig {
        config: AppConfig,
        revision: u64,
        #[serde(default)]
        login_changed: Option<bool>,
    },
    SaveAiConfig {
        config: AppConfig,
        provider_id: String,
        api_key: String,
    },
    OpenSystemShortcuts,
    PickSaveFolder,
    ResizeHeight { height: f64 },
    #[cfg(feature = "clipboard")]
    OpenAccessibilitySettings,
    #[cfg(feature = "clipboard")]
    RefreshAccessibilityStatus,
    #[cfg(feature = "clipboard")]
    RequestClipboardStats,
    #[cfg(feature = "clipboard")]
    SetOcrSearch { enabled: bool, clear: bool },
    #[cfg(feature = "clipboard")]
    ClearOcrText,
    #[cfg(feature = "clipboard")]
    PrepareClearHistory { keep_pinned: bool },
    #[cfg(feature = "clipboard")]
    ClearClipboardHistory { keep_pinned: bool, ids: Vec<String> },
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone, Serialize)]
pub struct ClipboardSettingsMeta {
    pub accessibility_trusted: bool,
    pub disk_bytes: Option<u64>,
    pub history_count: usize,
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClipboardPanelIpc {
    Hide,
    PasteEntry { id: String, edited_text: Option<String> },
    CopyEntry { id: String, edited_text: Option<String> },
    TogglePin { id: String },
    UpdateEntryText { id: String, text: String },
    DeleteEntry { id: String },
    ClearHistory { keep_pinned: bool, ids: Vec<String> },
    TogglePause,
    SaveAsSnippet { name: String, keyword: String, content: String },
    UpsertSnippet { id: Option<String>, name: String, keyword: String, content: String },
    DeleteSnippet { id: String },
    InsertSnippet { id: String },
    UpsertQuicklink { id: Option<String>, name: String, template: String },
    DeleteQuicklink { id: String },
    OpenQuicklink { id: String },
    #[cfg(feature = "lan-share")]
    ShareEntry { id: String },
    SendToAi { id: String },
    RunOcr { id: String },
    OcrChoice { id: String, enable: bool },
    PinToScreen { id: String },
    RevealFile { path: String },
    OpenUrl { url: String },
    OpenAccessibilitySettings,
    RequestThumbnail { id: String },
    RequestImagePreview { id: String },
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone, Serialize)]
pub struct ClipboardPanelState {
    pub ocr_search_enabled: bool,
    pub ocr_search_prompted: bool,
    pub entries: serde_json::Value,
    pub snippets: serde_json::Value,
    pub quicklinks: serde_json::Value,
    pub paused: bool,
    pub accessibility_trusted: bool,
    pub clipboard_preview: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiPopoverInit {
    pub is_text: bool,
    pub initial_text: Option<String>,
    pub is_local: bool,
    pub provider_label: String,
    pub model: String,
    pub active_preset: String,
    pub presets: Vec<AiPresetLite>,
}

impl AiPopoverInit {
    fn automatic_preset(&self) -> Option<String> {
        (!self.is_text).then(|| self.active_preset.clone())
    }

    fn script_payload(&self) -> String {
        serde_json::to_string(self)
            .expect("AI popover fields are JSON serializable")
            .replace('<', "\\u003c")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
    }
}

#[cfg(test)]
#[test]
fn ai_text_init_is_inert_and_run_text_round_trips() {
    let text = "</script><img onerror=alert(1)>\n\"\\\u{2028}\u{2029}";
    let mut init = AiPopoverInit {
        is_text: true,
        initial_text: Some(text.into()),
        is_local: false,
        provider_label: "Cloud".into(),
        model: "model".into(),
        active_preset: "translate".into(),
        presets: vec![],
    };
    assert_eq!(init.automatic_preset(), None);
    let payload = init.script_payload();
    assert!(!payload.contains(['<', '\u{2028}', '\u{2029}']));
    let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(value["initial_text"], text);
    let ipc = serde_json::json!({"action":"run_text","preset_id":"translate","text":text});
    assert!(matches!(serde_json::from_value(ipc).unwrap(),
        AiPopoverIpc::RunText { preset_id, text: body } if preset_id == "translate" && body == text));
    init.is_text = false;
    assert_eq!(init.automatic_preset().as_deref(), Some("translate"));
}

#[derive(Debug, Clone, Serialize)]
pub struct AiPresetLite {
    pub id: String,
    pub title: String,
}

// Serialize directly into the script so large payloads (especially image data
// URLs) don't need a second full-sized String for the JavaScript call.
fn send_json(webview: &WebView, prefix: &str, value: &impl Serialize, size_hint: usize) {
    let mut script = Vec::with_capacity(prefix.len() + size_hint + 2);
    script.extend_from_slice(prefix.as_bytes());
    if serde_json::to_writer(&mut script, value).is_err() {
        return;
    }
    script.extend_from_slice(b");");
    if let Ok(script) = std::str::from_utf8(&script) {
        let _ = webview.evaluate_script(script);
    }
}

/// On-demand WebView floating window for streaming external AI responses.
/// Dropping this handle destroys both the WebView and native window (0 MB idle).
pub struct AiPopoverHandle {
    window: Window,
    webview: WebView,
}

impl AiPopoverHandle {
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        init: &AiPopoverInit,
        on_ipc: impl Fn(AiPopoverIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let window = WindowBuilder::new()
            .with_title("Inkcap AI")
            .with_inner_size(LogicalSize::new(640.0, 520.0))
            .with_min_inner_size(LogicalSize::new(360.0, 320.0))
            .with_always_on_top(true)
            .with_resizable(true)
            .build(event_loop)
            .map_err(|e| UiWebError::Window(e.to_string()))?;

        let init_script = format!("window.__INKCAP_AI_INIT__ = {};", init.script_payload());

        // A fast local model can reply before the WebView installs its stream handlers.
        // Start the preset once, after the initial document has loaded.
        let on_ipc = std::rc::Rc::new(on_ipc);
        let on_ready = on_ipc.clone();
        let preset = std::cell::Cell::new(init.automatic_preset());
        let webview = WebViewBuilder::new()
            .with_on_page_load_handler(move |event, _| {
                if matches!(event, wry::PageLoadEvent::Finished) {
                    if let Some(preset_id) = preset.take() {
                        on_ready(AiPopoverIpc::SelectPreset { preset_id });
                    }
                }
            })
            .with_initialization_script(&init_script)
            .with_html(AI_POPOVER_HTML)
            .with_ipc_handler(move |req| {
                if let Ok(msg) = serde_json::from_str::<AiPopoverIpc>(req.body()) {
                    on_ipc(msg);
                }
            })
            .build(&window)
            .map_err(|e| UiWebError::WebView(e.to_string()))?;

        let handle = Self { window, webview };
        Ok(handle)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn native_window_ptr(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn send_init(&self, init: &AiPopoverInit) {
        let script = format!("window.__inkcapInit?.({});", init.script_payload());
        let _ = self.webview.evaluate_script(&script);
    }

    pub fn start_prompt(&self, question: &str) {
        send_json(
            &self.webview,
            "window.__inkcapStartPrompt?.(",
            &question,
            question.len() + 2,
        );
    }

    pub fn push_stream_event(&self, event: &AiStreamEvent) {
        send_json(&self.webview, "window.__inkcapPushEvent?.(", event, 128);
    }
}

/// On-demand WebView preferences window. Dropping destroys the WebView (0 MB idle).
pub struct SettingsWindowHandle {
    window: Window,
    webview: WebView,
}

impl SettingsWindowHandle {
    fn base_width() -> f64 {
        let mut width = 520.0;
        if cfg!(feature = "clipboard") {
            width += 65.0;
        }
        if cfg!(feature = "lan-share") {
            width += 82.0;
        }
        width
    }

    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        config: &AppConfig,
        hotkey_conflicts: &HashMap<String, String>,
        #[cfg(feature = "clipboard")] clipboard_meta: Option<&ClipboardSettingsMeta>,
        on_ipc: impl Fn(SettingsIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let width = Self::base_width();
        let window = WindowBuilder::new()
            .with_title("Settings")
            .with_inner_size(LogicalSize::new(width, 395.0))
            .with_resizable(false)
            .build(event_loop)
            .map_err(|e| UiWebError::Window(e.to_string()))?;

        let has_cb = cfg!(feature = "clipboard");
        #[cfg(feature = "clipboard")]
        let cb_meta_json = serde_json::to_string(&clipboard_meta).unwrap_or_else(|_| "null".into());
        #[cfg(not(feature = "clipboard"))]
        let cb_meta_json = "null".to_string();

        let platform_name = if cfg!(target_os = "macos") { "macos" } else { "windows" };
        let init_script = match (
            serde_json::to_string(config),
            serde_json::to_string(hotkey_conflicts),
        ) {
            (Ok(cfg_json), Ok(c_json)) => {
                format!(
                    "window.__INKCAP_SETTINGS_INIT__ = {{\"platform\": \"{platform_name}\", \"config\": {cfg_json}, \"conflicts\": {c_json}, \"has_clipboard_feature\": {has_cb}, \"clipboard_meta\": {cb_meta_json}}};"
                )
            }
            _ => String::new(),
        };

        let webview = WebViewBuilder::new()
            .with_initialization_script(&init_script)
            .with_html(unpack_html(SETTINGS_HTML))
            .with_ipc_handler(move |req| {
                if let Ok(msg) = serde_json::from_str::<SettingsIpc>(req.body()) {
                    on_ipc(msg);
                }
            })
            .build(&window)
            .map_err(|e| UiWebError::WebView(e.to_string()))?;

        let handle = Self { window, webview };
        Ok(handle)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn native_window_ptr(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn focus(&self) {
        self.window.set_focus();
    }

    pub fn set_height(&self, height: f64) {
        self.window
            .set_inner_size(LogicalSize::new(Self::base_width(), height.clamp(230.0, 680.0)));
    }

    pub fn settings_result(&self, action: &str, value: impl Serialize, error: Option<&str>) {
        send_json(
            &self.webview,
            "window.__inkcapSettingsResult?.(",
            &(action, value, error),
            128,
        );
    }

    #[cfg(feature = "clipboard")]
    pub fn update_clipboard_meta(&self, meta: &ClipboardSettingsMeta) {
        if let Ok(json) = serde_json::to_string(meta) {
            let script = format!(
                "if (window.__inkcapUpdateClipboardMeta) window.__inkcapUpdateClipboardMeta({json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
    }
}

#[cfg(feature = "clipboard")]
pub struct ClipboardPanelHandle {
    window: Window,
    webview: WebView,
    visible: bool,
}

#[cfg(feature = "clipboard")]
impl ClipboardPanelHandle {
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        state: &ClipboardPanelState,
        on_ipc: impl Fn(ClipboardPanelIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let panel_w = 740.0;
        let panel_h = 480.0;
        // On Windows, install the deactivation handler before showing the WebView.
        let visible = !cfg!(windows);
        let mut builder = WindowBuilder::new()
            .with_title("Inkcap Clipboard")
            .with_visible(visible)
            .with_inner_size(LogicalSize::new(panel_w, panel_h))
            .with_decorations(false)
            .with_always_on_top(true)
            .with_transparent(true)
            .with_resizable(false);

        if let Some(monitor) = event_loop.primary_monitor() {
            let sf = monitor.scale_factor();
            let size = monitor.size();
            let pos = monitor.position();
            let mon_w = size.width as f64 / sf;
            let mon_h = size.height as f64 / sf;
            let lx = (pos.x as f64 / sf) + (mon_w - panel_w) * 0.5;
            let ly = (pos.y as f64 / sf) + (mon_h - panel_h) * 0.30;
            builder = builder.with_position(tao::dpi::LogicalPosition::new(lx.max(0.0), ly.max(24.0)));
        }

        let window = builder
            .build(event_loop)
            .map_err(|e| UiWebError::Window(e.to_string()))?;

        let platform_name = if cfg!(target_os = "macos") { "macos" } else { "windows" };
        let init_script = serde_json::to_string(state)
            .map(|json| {
                format!(
                    "window.__INKCAP_CLIPBOARD_PLATFORM__ = \"{platform_name}\"; window.__INKCAP_CLIPBOARD_INIT__ = {json};"
                )
            })
            .unwrap_or_default();

        #[cfg(feature = "lan-share")]
        let init_script = init_script + "window.__INKCAP_LAN_SHARE__ = true;";

        let webview = WebViewBuilder::new()
            .with_transparent(true)
            .with_focused(visible)
            .with_initialization_script(&init_script)
            .with_html(CLIPBOARD_PANEL_HTML)
            .with_ipc_handler(move |req| {
                if let Ok(msg) = serde_json::from_str::<ClipboardPanelIpc>(req.body()) {
                    on_ipc(msg);
                }
            })
            .build(&window)
            .map_err(|e| UiWebError::WebView(e.to_string()))?;

        Ok(Self {
            window,
            webview,
            visible,
        })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    #[cfg(target_os = "macos")]
    pub fn ns_window(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn native_window_ptr(&self) -> *mut std::ffi::c_void {
        window_native_ptr(&self.window)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn show_and_focus(&mut self) {
        self.window.set_visible(true);
        self.window.set_focus();
        #[cfg(windows)]
        let _ = self.webview.focus();
        self.visible = true;
        self.focus_search();
    }

    pub fn hide(&mut self) {
        self.window.set_visible(false);
        self.visible = false;
    }

    pub fn focus_search(&self) {
        let _ = self
            .webview
            .evaluate_script("if (window.__inkcapClipboardFocusSearch) window.__inkcapClipboardFocusSearch();");
    }

    pub fn push_state(&self, state: &ClipboardPanelState) {
        send_json(&self.webview, "window.__inkcapClipboardSetState?.(", state, 1024);
    }

    pub fn push_history_change(&self, change: &serde_json::Value) {
        send_json(
            &self.webview,
            "window.__inkcapClipboardHistoryChange?.(",
            change,
            1024,
        );
    }

    pub fn push_thumbnail(&self, id: &str, url: Option<&str>) {
        #[derive(Serialize)]
        struct Thumbnail<'a> {
            id: &'a str,
            url: Option<&'a str>,
        }
        send_json(
            &self.webview,
            "window.__inkcapClipboardThumbnail?.(",
            &Thumbnail { id, url },
            id.len() + url.map_or(0, str::len) + 32,
        );
    }

    pub fn push_image_preview(&self, id: &str, data_url: &str) {
        if let Ok(id_json) = serde_json::to_string(id) {
            send_json(
                &self.webview,
                &format!("window.__inkcapClipboardSetImagePreview?.({id_json},"),
                &data_url,
                data_url.len() + 2,
            );
        }
    }
}

pub fn window_native_ptr(window: &Window) -> *mut std::ffi::c_void {
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowExtMacOS;
        window.ns_window()
    }
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        window.hwnd() as *mut std::ffi::c_void
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = window;
        std::ptr::null_mut()
    }
}

#[cfg(test)]
mod settings_tests {
    use super::SETTINGS_HTML;

    #[cfg(feature = "clipboard")]
    #[test]
    fn clipboard_share_ipc_requires_lan_share() {
        let message = serde_json::from_str::<super::ClipboardPanelIpc>(
            r#"{"action":"share_entry","id":"item-42"}"#,
        );
        #[cfg(feature = "lan-share")]
        assert!(matches!(message, Ok(super::ClipboardPanelIpc::ShareEntry { id }) if id == "item-42"));
        #[cfg(not(feature = "lan-share"))]
        assert!(message.is_err());
    }

    #[test]
    fn settings_embed_only_enabled_tabs_and_handlers() {
        let html = super::unpack_html(SETTINGS_HTML);
        for marker in ["pane-lan-share", "cfg.lan_share", "data-share="] {
            assert_eq!(html.contains(marker), cfg!(feature = "lan-share"), "{marker}");
        }
        for marker in ["pane-clipboard", "cfg.clipboard", "request_clipboard_stats"] {
            assert_eq!(html.contains(marker), cfg!(feature = "clipboard"), "{marker}");
        }
    }
}
