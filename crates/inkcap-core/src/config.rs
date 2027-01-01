use std::fs;
use std::path::PathBuf;

use chrono::Local;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_ocr_lang() -> String {
    "zh-Hans".to_string()
}

fn default_fullscreen_hotkey() -> String {
    if cfg!(target_os = "macos") {
        "Shift+Super+1".to_string()
    } else {
        "Control+Shift+1".to_string()
    }
}

fn default_edit_clipboard_hotkey() -> String {
    if cfg!(target_os = "macos") {
        "Control+Alt+Super+E".to_string()
    } else {
        "Control+Alt+E".to_string()
    }
}

fn default_ai_text_hotkey() -> String {
    if cfg!(target_os = "macos") {
        "Control+Alt+Super+T".to_string()
    } else {
        "Control+Alt+T".to_string()
    }
}

fn default_instant_ocr_hotkey() -> String {
    if cfg!(target_os = "macos") {
        "Control+Alt+Super+O".to_string()
    } else {
        "Control+Alt+O".to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AfterCropMode {
    Thumbnail,
    #[default]
    Editor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SaveFormat {
    #[default]
    Png,
    Auto,
}

#[cfg(feature = "clipboard")]
fn default_clipboard_hotkey() -> String {
    if cfg!(target_os = "macos") {
        "Shift+Super+V".to_string()
    } else {
        "Control+Shift+V".to_string()
    }
}

#[cfg(feature = "clipboard")]
fn default_max_history() -> usize {
    200
}

#[cfg(feature = "clipboard")]
fn default_max_images() -> usize {
    30
}

#[cfg(feature = "clipboard")]
fn default_max_image_mb() -> usize {
    10
}

#[cfg(feature = "clipboard")]
fn default_panel_idle_ttl_secs() -> u64 {
    20
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_clipboard_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_max_history")]
    pub max_history: usize,
    #[serde(default = "default_max_images")]
    pub max_images: usize,
    #[serde(default = "default_max_image_mb")]
    pub max_image_mb: usize,
    #[serde(default = "default_true")]
    pub snippet_auto_expand: bool,
    #[serde(default)]
    pub ocr_search_enabled: bool,
    #[serde(default)]
    pub ocr_search_prompted: bool,
    #[serde(default = "default_panel_idle_ttl_secs")]
    pub panel_idle_ttl_secs: u64,
}

#[cfg(feature = "clipboard")]
impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: default_clipboard_hotkey(),
            max_history: default_max_history(),
            max_images: default_max_images(),
            max_image_mb: default_max_image_mb(),
            snippet_auto_expand: true,
            ocr_search_enabled: false,
            ocr_search_prompted: false,
            panel_idle_ttl_secs: default_panel_idle_ttl_secs(),
        }
    }
}

#[cfg(feature = "lan-share")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanShareConfig {
    pub enabled: bool,
    pub hotkey: String,
    pub quick_paste_hotkey: String,
    pub preferred_port: u16,
    pub idle_timeout_secs: u64,
    /// -2 disables discovery, -1 lasts for the session, 0 follows panel visibility.
    pub discovery_minutes: i32,
    pub save_dir: String,
    pub max_file_size_mb: u64,
    pub auto_copy_received_text: bool,
    pub auto_copy_received_image: bool,
    pub save_received_image_to_disk: bool,
}

#[cfg(feature = "lan-share")]
impl Default for LanShareConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: if cfg!(target_os = "macos") {
                "Shift+Super+L".into()
            } else {
                "Control+Shift+L".into()
            },
            quick_paste_hotkey: String::new(),
            preferred_port: 7890,
            idle_timeout_secs: 600,
            discovery_minutes: 0,
            save_dir: "~/Downloads/Inkcap-Share".into(),
            max_file_size_mb: 2048,
            auto_copy_received_text: true,
            auto_copy_received_image: false,
            save_received_image_to_disk: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub annotation_styles: crate::ToolStyleMemory,
    pub general: GeneralConfig,
    pub hotkeys: HotkeyConfig,
    pub ai: AiConfig,
    pub recording: RecordingConfig,
    #[cfg(feature = "clipboard")]
    #[serde(default)]
    pub clipboard: ClipboardConfig,
    #[cfg(feature = "lan-share")]
    #[serde(default)]
    pub lan_share: LanShareConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    #[serde(default = "default_true")]
    pub launch_at_login: bool,
    pub save_dir: String,
    pub filename_template: String,
    pub memory_history_limit: usize,
    #[serde(default)]
    pub remember_last_selection: bool,
    pub color_copy_format: ColorCopyFormat,
    // Shottr General options
    #[serde(default = "default_true")]
    pub after_show: bool,
    #[serde(default)]
    pub after_copy: bool,
    #[serde(default)]
    pub after_save: bool,
    #[serde(default)]
    pub after_crop_mode: AfterCropMode,
    #[serde(default)]
    pub show_magnifier: bool,
    #[serde(default)]
    pub hide_thumbnail_secs: u32,
    // Shottr Save options
    #[serde(default)]
    pub save_format: SaveFormat,
    #[serde(default)]
    pub downscale_retina_1x: bool,
    // Shottr Advanced options
    #[serde(default = "default_ocr_lang")]
    pub ocr_language: String,
    #[serde(default)]
    pub ocr_remove_line_breaks: bool,
    #[serde(default)]
    pub editor_always_on_top: bool,
    #[serde(default = "default_true")]
    pub prefer_100_zoom: bool,
    #[serde(default = "default_true")]
    pub esc_copy_image: bool,
    #[serde(default)]
    pub esc_save_image: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorCopyFormat {
    Hex,
    Rgb,
}

impl ColorCopyFormat {
    /// Clipboard string representation (HEX `#RRGGBB` or CSS `rgb(r, g, b)`).
    pub fn format_copy(self, rgb: [u8; 3]) -> String {
        match self {
            Self::Hex => format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
            Self::Rgb => format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2]),
        }
    }

    /// Compact label for narrow HUD/toolbar readouts.
    pub fn format_compact(self, rgb: [u8; 3]) -> String {
        match self {
            Self::Hex => format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
            Self::Rgb => format!("{},{},{}", rgb[0], rgb[1], rgb[2]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    #[serde(default = "default_fullscreen_hotkey")]
    pub fullscreen: String,
    pub capture: String,
    #[serde(default)]
    pub repeat_area: String,
    #[serde(default)]
    pub active_window: String,
    pub pin_clipboard: String,
    #[serde(default = "default_edit_clipboard_hotkey")]
    pub edit_clipboard: String,
    #[serde(default)]
    pub delay_capture: String,
    #[serde(default = "default_instant_ocr_hotkey")]
    pub instant_ocr: String,
    #[serde(default = "default_ai_text_hotkey")]
    pub ai_text: String,
    pub record: String,
}

/// Format a `global-hotkey` spec string (e.g. `"Alt+Super+A"`) for native display.
pub fn format_hotkey_display(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return "未绑定".to_string();
    }
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if cfg!(target_os = "macos") {
        let mut out = String::new();
        for p in parts {
            let sym = match p.to_ascii_lowercase().as_str() {
                "control" | "ctrl" => "⌃",
                "alt" | "option" | "opt" => "⌥",
                "shift" => "⇧",
                "super" | "command" | "cmd" | "meta" => "⌘",
                other => {
                    if other.len() == 1
                        || (other.starts_with('f') && other[1..].chars().all(|c| c.is_ascii_digit()))
                    {
                        out.push_str(&other.to_ascii_uppercase());
                    } else {
                        out.push_str(p);
                    }
                    continue;
                }
            };
            out.push_str(sym);
        }
        out
    } else {
        parts
            .into_iter()
            .map(|p| match p.to_ascii_lowercase().as_str() {
                "control" | "ctrl" => "Ctrl".to_string(),
                "alt" | "option" => "Alt".to_string(),
                "shift" => "Shift".to_string(),
                "super" | "meta" => "Win".to_string(),
                other => other.to_ascii_uppercase(),
            })
            .collect::<Vec<_>>()
            .join("+")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    pub active_provider: String,
    pub max_image_edge: u32,
    pub image_format: String,
    pub image_quality: u8,
    pub providers: Vec<AiProviderConfig>,
    pub presets: Vec<AiPreset>,
    #[serde(default)]
    pub text_commands: Vec<AiCommand>,
    #[serde(default)]
    pub image_commands: Vec<AiCommand>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiCommand {
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenaiCompat,
    Gemini,
    Anthropic,
}

/// External AI provider metadata. API keys are intentionally NOT stored here;
/// they live exclusively in the OS keychain (`SecretStore`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub is_local: bool,
    pub base_url: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiPreset {
    pub id: String,
    pub title: String,
    pub system_prompt: String,
    pub user_prompt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordingCodec {
    #[default]
    Hevc,
    H264,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordingQuality {
    Compact,
    #[default]
    Balanced,
    Crisp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingConfig {
    pub default_format: String,
    pub fps: u32,
    #[serde(default)]
    pub capture_system_audio: bool,
    #[serde(default)]
    pub capture_microphone: bool,
    #[serde(default)]
    pub codec: RecordingCodec,
    #[serde(default)]
    pub quality: RecordingQuality,
    #[serde(default)]
    pub retina_2x: bool,
    #[serde(default = "default_true")]
    pub countdown: bool,
    #[serde(default = "default_true")]
    pub copy_after_save: bool,
    #[serde(default = "default_true")]
    pub show_cursor: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            annotation_styles: Default::default(),
            general: GeneralConfig {
                launch_at_login: true,
                save_dir: "~/Pictures/Inkcap".to_string(),
                filename_template: "SCR-%Y%m%d-%H%M%S".to_string(),
                memory_history_limit: 10,
                remember_last_selection: false,
                color_copy_format: ColorCopyFormat::Hex,
                after_show: true,
                after_copy: false,
                after_save: false,
                after_crop_mode: AfterCropMode::Editor,
                show_magnifier: false,
                hide_thumbnail_secs: 0,
                save_format: SaveFormat::Auto,
                downscale_retina_1x: false,
                ocr_language: "zh-Hans".to_string(),
                ocr_remove_line_breaks: false,
                editor_always_on_top: false,
                prefer_100_zoom: true,
                esc_copy_image: true,
                esc_save_image: false,
            },
            hotkeys: HotkeyConfig {
                fullscreen: default_fullscreen_hotkey(),
                capture: if cfg!(target_os = "macos") {
                    "Alt+Super+A".to_string()
                } else {
                    "Control+Shift+A".to_string()
                },
                repeat_area: String::new(),
                active_window: String::new(),
                pin_clipboard: "F3".to_string(),
                edit_clipboard: default_edit_clipboard_hotkey(),
                delay_capture: String::new(),
                instant_ocr: default_instant_ocr_hotkey(),
                ai_text: default_ai_text_hotkey(),
                record: if cfg!(target_os = "macos") {
                    "Alt+Super+R".to_string()
                } else {
                    "Control+Shift+R".to_string()
                },
            },
            ai: AiConfig {
                text_commands: Vec::new(),
                image_commands: Vec::new(),
                active_provider: "ollama_local".to_string(),
                max_image_edge: 1568,
                image_format: "jpeg".to_string(),
                image_quality: 85,
                providers: vec![
                    AiProviderConfig {
                        id: "ollama_local".to_string(),
                        kind: ProviderKind::OpenaiCompat,
                        label: "本地服务".to_string(),
                        is_local: true,
                        base_url: "http://127.0.0.1:11434/v1".to_string(),
                        model: "qwen2.5-vl:7b".to_string(),
                    },
                    AiProviderConfig {
                        id: "openai_compat".to_string(),
                        kind: ProviderKind::OpenaiCompat,
                        label: "OpenAI 兼容".to_string(),
                        is_local: false,
                        base_url: "https://api.openai.com/v1".to_string(),
                        model: "gpt-4o-mini".to_string(),
                    },
                    AiProviderConfig {
                        id: "anthropic_compat".to_string(),
                        kind: ProviderKind::Anthropic,
                        label: "Anthropic 兼容".to_string(),
                        is_local: false,
                        base_url: "https://api.anthropic.com".to_string(),
                        model: "claude-3-7-sonnet-latest".to_string(),
                    },
                ],
                presets: vec![
                    AiPreset {
                        id: "translate".to_string(),
                        title: "翻译成中文".to_string(),
                        system_prompt: "你是一个准确克制的翻译助手。保留技术术语和原有排版。".to_string(),
                        user_prompt: "请将这张截图中的文字翻译成自然流畅的中文。".to_string(),
                    },
                    AiPreset {
                        id: "table".to_string(),
                        title: "提取表格与代码".to_string(),
                        system_prompt: "你是结构化信息提取助手。仅使用标准 Markdown 表格和带语言标签的代码块输出。".to_string(),
                        user_prompt: "请准确提取截图中的表格或代码内容，保留原始缩进与字段。".to_string(),
                    },
                    AiPreset {
                        id: "latex".to_string(),
                        title: "公式转 LaTeX".to_string(),
                        system_prompt: "你是数学公式 OCR 助手，输出规范的 LaTeX 代码并给出简洁说明。".to_string(),
                        user_prompt: "请识别截图中的数学公式并转换为可直接粘贴的 LaTeX。".to_string(),
                    },
                    AiPreset {
                        id: "error".to_string(),
                        title: "解释报错 / 提问".to_string(),
                        system_prompt: "你是资深研发排障助手。先指出根本原因，再给出最小可行的修复代码。".to_string(),
                        user_prompt: "请分析这张截图里的报错、代码或界面信息，并给出修复建议。".to_string(),
                    },
                ],
            },
            recording: RecordingConfig {
                default_format: "mp4".to_string(),
                fps: 30,
                capture_system_audio: false,
                capture_microphone: false,
                codec: RecordingCodec::Hevc,
                quality: RecordingQuality::Balanced,
                retina_2x: false,
                countdown: true,
                copy_after_save: true,
                show_cursor: true,
            },
            #[cfg(feature = "clipboard")]
            clipboard: ClipboardConfig::default(),
            #[cfg(feature = "lan-share")]
            lan_share: LanShareConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Inkcap")
            .join("config.toml")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = toml::from_str::<AppConfig>(&content) {
                cfg.normalize_ai_providers();
                return cfg;
            }
        }
        Self::default()
    }

    /// Migrate legacy 4-provider configs into the 3 protocol-oriented entries
    /// (Local, OpenAI-compatible, Anthropic-compatible) without losing saved URLs/keys.
    pub fn normalize_ai_providers(&mut self) {
        self.ai.providers.retain(|p| p.id != "gemini_cloud");
        if self.ai.active_provider == "gemini_cloud" {
            self.ai.active_provider = "openai_compat".to_string();
        }
        for p in &mut self.ai.providers {
            if p.id == "ollama_local" && p.label == "Ollama (本地)" {
                p.label = "本地服务".to_string();
            } else if p.id == "claude_cloud" && p.label == "Claude 3.7 Sonnet" {
                p.label = "Anthropic 兼容".to_string();
            }
        }
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        self.save_to(Self::config_path())
    }

    fn save_to(&self, path: PathBuf) -> Result<PathBuf, String> {
        use std::io::Write;
        let parent = path.parent().ok_or("missing config directory")?;
        fs::create_dir_all(parent).map_err(|e| format!("create config dir failed: {e}"))?;
        let body = toml::to_string_pretty(self)
            .map_err(|e| format!("serialize config failed: {e}"))?;
        // Keep tables owned by features absent from this build out of the
        // settings WebView, and preserve their original formatting on disk.
        let body = match fs::read_to_string(&path) {
            Ok(source) => {
                let previous = source.parse::<toml_edit::DocumentMut>()
                    .map_err(|e| format!("parse existing config failed: {e}"))?;
                let mut next = body.parse::<toml_edit::DocumentMut>()
                    .map_err(|e| format!("parse new config failed: {e}"))?;
                for (key, value) in previous.as_table() {
                    if !next.contains_key(key) {
                        next.insert(key, value.clone());
                    }
                }
                next.to_string()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => body,
            Err(e) => return Err(format!("read existing config failed: {e}")),
        };
        // Keep the previous configuration readable even if the new write fails.
        let mut file = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| format!("create temporary config failed: {e}"))?;
        file.write_all(body.as_bytes())
            .map_err(|e| format!("write config failed: {e}"))?;
        file.persist(&path)
            .map_err(|e| format!("replace config failed: {e}"))?;
        Ok(path)
    }

    pub fn expanded_save_dir(&self) -> PathBuf {
        if let Some(rest) = self
            .general
            .save_dir
            .strip_prefix("~/")
            .or_else(|| self.general.save_dir.strip_prefix("~\\"))
        {
            if let Some(home) = dirs::home_dir() {
                return home.join(rest);
            }
        }
        PathBuf::from(&self.general.save_dir)
    }

    pub fn render_filename(&self, width: u32, height: u32, ext: &str, seq: u32) -> String {
        let now = Local::now();
        let date = now.format("%Y-%m-%d").to_string();
        let time = now.format("%H-%M-%S").to_string();
        self.render_filename_with_timestamp(&date, &time, width, height, ext, seq)
    }

    /// Render filename supporting both `{date}` style and Shottr `%Y %m %d %H %M %S %w %h` tokens.
    pub fn render_filename_with_timestamp(
        &self,
        date: &str,
        time: &str,
        width: u32,
        height: u32,
        ext: &str,
        seq: u32,
    ) -> String {
        let tpl = if self.general.filename_template.trim().is_empty() {
            "SCR-%Y%m%d-%H%M%S"
        } else {
            self.general.filename_template.trim()
        };
        let d_parts: Vec<&str> = date.split('-').collect();
        let t_parts: Vec<&str> = time.split('-').collect();
        let (yyyy, mm, dd) = (
            d_parts.first().copied().unwrap_or("2026"),
            d_parts.get(1).copied().unwrap_or("01"),
            d_parts.get(2).copied().unwrap_or("01"),
        );
        let yy = if yyyy.len() >= 2 { &yyyy[yyyy.len() - 2..] } else { yyyy };
        let (hh, min, ss) = (
            t_parts.first().copied().unwrap_or("00"),
            t_parts.get(1).copied().unwrap_or("00"),
            t_parts.get(2).copied().unwrap_or("00"),
        );
        let seq_s = format!("{seq:03}");

        let stem = tpl
            .replace("{date}", date)
            .replace("{time}", time)
            .replace("{w}", &width.to_string())
            .replace("{h}", &height.to_string())
            .replace("{seq}", &seq_s)
            .replace("{ext}", ext)
            .replace("%Y", yyyy)
            .replace("%y", yy)
            .replace("%m", mm)
            .replace("%d", dd)
            .replace("%H", hh)
            .replace("%M", min)
            .replace("%S", ss)
            .replace("%w", &width.to_string())
            .replace("%h", &height.to_string())
            .replace("%seq", &seq_s);

        if stem.ends_with(&format!(".{ext}")) {
            stem
        } else {
            format!("{stem}.{ext}")
        }
    }

    pub fn active_provider(&self) -> Option<&AiProviderConfig> {
        self.ai
            .providers
            .iter()
            .find(|p| p.id == self.ai.active_provider)
            .or_else(|| self.ai.providers.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_legacy_and_custom_commands_round_trip() {
        let mut legacy = toml::Table::try_from(AppConfig::default()).unwrap();
        let ai = legacy.get_mut("ai").unwrap().as_table_mut().unwrap();
        ai.remove("text_commands");
        ai.remove("image_commands");
        ai.insert("active_provider".into(), "openai_compat".into());
        let mut config: AppConfig = legacy.try_into().unwrap();
        assert!(config.ai.text_commands.is_empty() && config.ai.image_commands.is_empty());
        assert_eq!(config.ai.active_provider, "openai_compat");
        config.ai.image_commands.push(AiCommand {
            title: "缺陷报告".into(),
            prompt: "复现步骤\n实际结果".into(),
            pinned: true,
        });
        let saved: AppConfig = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert!(saved.ai.text_commands.is_empty());
        assert!(saved.ai.image_commands[0].pinned);
        assert_eq!(saved.ai.image_commands[0].prompt, "复现步骤\n实际结果");
        assert_eq!(saved.ai.presets.len(), AppConfig::default().ai.presets.len());
    }

    #[test]
    fn annotation_styles_round_trip_and_upgrade_old_preferences() {
        let mut config = AppConfig::default();
        config.general.save_dir = "custom".into();
        config.annotation_styles.privacy_sub = crate::PrivacySubTool::Solid;
        config.annotation_styles.step.color = crate::PRESET_COLORS[3];
        config.annotation_styles.pen.size = crate::StrokeSize::Large;
        let body = toml::to_string(&config).unwrap();
        let loaded: AppConfig = toml::from_str(&body).unwrap();
        assert_eq!(loaded.annotation_styles, config.annotation_styles);
        assert!(!body.contains("step_start"));
        let mut old: toml::Table = toml::from_str(&body).unwrap();
        old.remove("annotation_styles");
        let loaded: AppConfig = old.clone().try_into().unwrap();
        assert_eq!(loaded.annotation_styles, crate::ToolStyleMemory::default());
        assert_eq!(loaded.general.save_dir, "custom");
        old.insert("annotation_styles".into(), toml::toml! { privacy_sub = "Blur" }.into());
        let partial: AppConfig = old.try_into().unwrap();
        assert_eq!(partial.annotation_styles.privacy_sub, crate::PrivacySubTool::Blur);
        assert_eq!(partial.annotation_styles.step, loaded.annotation_styles.step);
    }

    #[cfg(feature = "lan-share")]
    #[test]
    fn share_defaults_apply_to_missing_and_partial_sections() {
        let mut legacy = toml::Table::try_from(AppConfig::default()).unwrap();
        legacy.remove("lan_share");
        let config: AppConfig = legacy.try_into().unwrap();
        let share = config.lan_share;
        assert!(share.enabled && share.auto_copy_received_text && share.save_received_image_to_disk);
        assert!(!share.auto_copy_received_image);
        assert_eq!(share.preferred_port, 7890);
        assert_eq!(share.idle_timeout_secs, 600);
        assert_eq!(share.discovery_minutes, 0);
        assert_eq!(share.max_file_size_mb, 2048);
        assert_eq!(share.save_dir, "~/Downloads/Inkcap-Share");
        let partial: LanShareConfig = toml::from_str("enabled = false").unwrap();
        assert_eq!(partial, LanShareConfig { enabled: false, ..share });
    }

    #[test]
    fn missing_shortcuts_use_defaults_and_ocr_search_stays_opt_in() {
        let mut legacy = toml::Table::try_from(AppConfig::default()).unwrap();
        legacy["hotkeys"].as_table_mut().unwrap().remove("ai_text");
        legacy["hotkeys"].as_table_mut().unwrap().remove("edit_clipboard");
        #[cfg(feature = "clipboard")]
        {
            let clipboard = legacy["clipboard"].as_table_mut().unwrap();
            clipboard.remove("ocr_search_enabled");
            clipboard.remove("ocr_search_prompted");
        }
        let config: AppConfig = legacy.try_into().unwrap();
        assert_eq!(config.hotkeys.ai_text, default_ai_text_hotkey());
        assert_eq!(config.hotkeys.edit_clipboard, default_edit_clipboard_hotkey());
        #[cfg(feature = "clipboard")]
        assert!(!config.clipboard.ocr_search_enabled && !config.clipboard.ocr_search_prompted);
    }

    #[test]
    fn shortcuts_preserve_cleared_and_custom_bindings() {
        let mut hotkeys = AppConfig::default().hotkeys;
        assert_eq!(hotkeys.ai_text, default_ai_text_hotkey());
        assert_eq!(hotkeys.edit_clipboard, default_edit_clipboard_hotkey());
        for spec in ["", "Alt+F8"] {
            hotkeys.ai_text = spec.to_string();
            hotkeys.edit_clipboard = spec.to_string();
            let saved = toml::to_string(&hotkeys).unwrap();
            assert_eq!(toml::from_str::<HotkeyConfig>(&saved).unwrap(), hotkeys);
        }
    }

    #[test]
    fn saving_preferences_preserves_sections_from_other_builds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut source = toml::Table::try_from(AppConfig::default()).unwrap();
        for section in ["clipboard", "lan_share"] {
            source.insert(section.into(), toml::from_str("hotkey = 'Alt+J'").unwrap());
        }
        let body = toml::to_string(&source).unwrap();
        fs::write(&path, &body).unwrap();
        let mut config: AppConfig = toml::from_str(&body).unwrap();
        config.general.save_dir = "custom".into();
        config.save_to(path.clone()).unwrap();
        let saved: toml::Table = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved["general"]["save_dir"].as_str(), Some("custom"));
        for section in ["clipboard", "lan_share"] {
            assert_eq!(saved[section]["hotkey"].as_str(), Some("Alt+J"));
        }
    }

    #[test]
    fn color_copy_format_outputs_hex_and_rgb() {
        let rgb = [244, 247, 251];
        assert_eq!(ColorCopyFormat::Hex.format_copy(rgb), "#F4F7FB");
        assert_eq!(ColorCopyFormat::Hex.format_compact(rgb), "#F4F7FB");
        assert_eq!(ColorCopyFormat::Rgb.format_copy(rgb), "rgb(244, 247, 251)");
        assert_eq!(ColorCopyFormat::Rgb.format_compact(rgb), "244,247,251");
    }

    #[test]
    fn general_defaults_disable_magnifier_and_open_editor() {
        let defaults = AppConfig::default();
        assert!(!defaults.general.show_magnifier);
        assert_eq!(defaults.general.after_crop_mode, AfterCropMode::Editor);

        let mut legacy = toml::Table::try_from(defaults).unwrap();
        let general = legacy.get_mut("general").unwrap().as_table_mut().unwrap();
        general.remove("show_magnifier");
        general.remove("after_crop_mode");
        let parsed: AppConfig = legacy.try_into().unwrap();
        assert!(!parsed.general.show_magnifier);
        assert_eq!(parsed.general.after_crop_mode, AfterCropMode::Editor);
    }

    #[test]
    fn failed_replacement_leaves_the_previous_target_and_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("config.toml");
        fs::create_dir(&target).unwrap();
        let marker = target.join("existing");
        fs::write(&marker, "keep").unwrap();
        assert!(AppConfig::default().save_to(target).is_err());
        assert_eq!(fs::read_to_string(marker).unwrap(), "keep");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
