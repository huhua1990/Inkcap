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
    pub fn open<T: 'static>(
        event_loop: &EventLoopWindowTarget<T>,
        config: &AppConfig,
        hotkey_conflicts: &HashMap<String, String>,
        on_ipc: impl Fn(SettingsIpc) + 'static,
    ) -> Result<Self, UiWebError> {
        let window = WindowBuilder::new()
            .with_title("Settings")
            .with_inner_size(LogicalSize::new(520.0, 395.0))
            .with_resizable(false)
            .build(event_loop)
            .map_err(|e| UiWebError::Window(e.to_string()))?;

        let init_script = match (
            serde_json::to_string(config),
            serde_json::to_string(hotkey_conflicts),
        ) {
            (Ok(cfg_json), Ok(c_json)) => {
                format!(
                    "window.__INKCAP_SETTINGS_INIT__ = {{\"config\": {cfg_json}, \"conflicts\": {c_json}}};"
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

    pub fn focus(&self) {
        self.window.set_focus();
    }

    pub fn set_height(&self, height: f64) {
        self.window
            .set_inner_size(LogicalSize::new(520.0, height.clamp(230.0, 580.0)));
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
}
