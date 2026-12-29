use std::collections::HashMap;

use inkcap_ai::AiStreamEvent;
use inkcap_core::AppConfig;
use serde::{Deserialize, Serialize};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use thiserror::Error;
use wry::{WebView, WebViewBuilder};

const AI_POPOVER_HTML: &str = include_str!("assets/ai_popover.html");
const SETTINGS_HTML: &str = include_str!("assets/settings.html");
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
    AskFollowup { prompt: String },
    CopyText { text: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SettingsIpc {
    SaveConfig { config: AppConfig },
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
    ClearClipboardHistory { keep_pinned: bool },
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone, Serialize)]
pub struct ClipboardSettingsMeta {
    pub accessibility_trusted: bool,
    pub disk_bytes: u64,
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
    ClearHistory { keep_pinned: bool },
    TogglePause,
    SaveAsSnippet { name: String, keyword: String, content: String },
    UpsertSnippet { id: Option<String>, name: String, keyword: String, content: String },
    DeleteSnippet { id: String },
    InsertSnippet { id: String },
    UpsertQuicklink { id: Option<String>, name: String, template: String },
    DeleteQuicklink { id: String },
    OpenQuicklink { id: String },
    SendToAi { id: String },
    RunOcr { id: String },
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
    pub entries: serde_json::Value,
    pub snippets: serde_json::Value,
    pub quicklinks: serde_json::Value,
    pub paused: bool,
    pub accessibility_trusted: bool,
    pub clipboard_preview: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiPopoverInit {
    pub is_local: bool,
    pub provider_label: String,
    pub model: String,
    pub active_preset: String,
    pub presets: Vec<AiPresetLite>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiPresetLite {
    pub id: String,
    pub title: String,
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
            .with_always_on_top(true)
            .with_resizable(true)
            .build(event_loop)
            .map_err(|e| UiWebError::Window(e.to_string()))?;

        let init_script = serde_json::to_string(init)
            .map(|json| format!("window.__INKCAP_AI_INIT__ = {json};"))
            .unwrap_or_default();

        let webview = WebViewBuilder::new()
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
        if let Ok(json) = serde_json::to_string(init) {
            let script = format!("if (window.__inkcapInit) window.__inkcapInit({json});");
            let _ = self.webview.evaluate_script(&script);
        }
    }

    pub fn start_prompt(&self, question: &str) {
        if let Ok(json) = serde_json::to_string(question) {
            let script = format!(
                "if (window.__inkcapStartPrompt) window.__inkcapStartPrompt({json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
    }

    pub fn push_stream_event(&self, event: &AiStreamEvent) {
        if let Ok(json) = serde_json::to_string(event) {
            let script = format!(
                "if (window.__inkcapPushEvent) window.__inkcapPushEvent({json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
    }
}

/// On-demand WebView preferences window. Dropping destroys the WebView (0 MB idle).
pub struct SettingsWindowHandle {
    window: Window,
    webview: WebView,
}

impl SettingsWindowHandle {
    fn base_width() -> f64 {
        if cfg!(feature = "clipboard") {
            585.0
        } else {
            520.0
        }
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
            .with_html(SETTINGS_HTML)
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
            .set_inner_size(LogicalSize::new(Self::base_width(), height.clamp(230.0, 580.0)));
    }

    pub fn load_settings(&self, config: &AppConfig, hotkey_conflicts: &HashMap<String, String>) {
        if let (Ok(cfg_json), Ok(c_json)) = (
            serde_json::to_string(config),
            serde_json::to_string(hotkey_conflicts),
        ) {
            let script = format!(
                "if (window.__inkcapLoadSettings) window.__inkcapLoadSettings({cfg_json}, {c_json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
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
        let mut builder = WindowBuilder::new()
            .with_title("Inkcap Clipboard")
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

        let webview = WebViewBuilder::new()
            .with_transparent(true)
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
            visible: true,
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
        if let Ok(json) = serde_json::to_string(state) {
            let script = format!(
                "if (window.__inkcapClipboardSetState) window.__inkcapClipboardSetState({json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
    }

    pub fn push_history_change(&self, change: &serde_json::Value) {
        let script = format!("window.__inkcapClipboardHistoryChange?.({change});");
        let _ = self.webview.evaluate_script(&script);
    }

    pub fn push_thumbnail(&self, id: &str, url: Option<&str>) {
        let image = serde_json::json!({ "id": id, "url": url });
        let script = format!("window.__inkcapClipboardThumbnail?.({image});");
        let _ = self.webview.evaluate_script(&script);
    }

    pub fn push_image_preview(&self, id: &str, data_url: &str) {
        if let (Ok(id_json), Ok(url_json)) = (serde_json::to_string(id), serde_json::to_string(data_url)) {
            let script = format!(
                "if (window.__inkcapClipboardSetImagePreview) window.__inkcapClipboardSetImagePreview({id_json}, {url_json});"
            );
            let _ = self.webview.evaluate_script(&script);
        }
    }
}

fn window_native_ptr(window: &Window) -> *mut std::ffi::c_void {
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowExtMacOS;
        return window.ns_window();
    }
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        return window.hwnd() as *mut std::ffi::c_void;
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = window;
        std::ptr::null_mut()
    }
}
