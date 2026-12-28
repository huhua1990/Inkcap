use std::ffi::c_void;

use inkcap_core::{DisplayFrame, WindowRect};
use thiserror::Error;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("screen capture failed: {0}")]
    Capture(String),
    #[error("window enumeration failed: {0}")]
    WindowEnum(String),
    #[error("OCR failed: {0}")]
    Ocr(String),
    #[error("clipboard failed: {0}")]
    Clipboard(String),
    #[error("secret store failed: {0}")]
    SecretStore(String),
    #[error("not implemented on this platform yet: {0}")]
    Unsupported(String),
}

pub enum ClipboardContent {
    Image { width: u32, height: u32, rgba: Vec<u8> },
    Text(String),
    Empty,
}

pub trait ScreenCapturer: Send + Sync {
    fn capture_all_displays(&self) -> Result<Vec<DisplayFrame>, PlatformError>;
}

pub trait WindowEnumerator: Send + Sync {
    fn list_visible_windows(&self) -> Result<Vec<WindowRect>, PlatformError>;
}

pub trait NativeOcr: Send + Sync {
    fn recognize_text(&self, rgba: &[u8], width: u32, height: u32) -> Result<String, PlatformError>;

    fn recognize_text_with_options(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        _primary_lang: &str,
        remove_line_breaks: bool,
    ) -> Result<String, PlatformError> {
        let mut text = self.recognize_text(rgba, width, height)?;
        if remove_line_breaks {
            text = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        Ok(text)
    }
}

pub trait ClipboardService: Send + Sync {
    fn write_image(&self, rgba: &[u8], width: u32, height: u32) -> Result<(), PlatformError>;
    fn write_text(&self, text: &str) -> Result<(), PlatformError>;
    fn read_content(&self) -> Result<ClipboardContent, PlatformError>;
}

pub trait SecretStore: Send + Sync {
    fn get_api_key(&self, provider_id: &str) -> Result<Option<String>, PlatformError>;
    fn set_api_key(&self, provider_id: &str, key: &str) -> Result<(), PlatformError>;
    fn delete_api_key(&self, provider_id: &str) -> Result<(), PlatformError>;
}

pub fn ensure_edit_menu(activate_app: bool) {
    #[cfg(target_os = "macos")]
    macos::ensure_edit_menu(activate_app);
    #[cfg(not(target_os = "macos"))]
    let _ = activate_app;
}

/// Platform-specific native window styling hooks (no-op on unsupported platforms).
pub fn configure_overlay_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    macos::configure_overlay_window(native_window_ptr);
    #[cfg(not(target_os = "macos"))]
    let _ = native_window_ptr;
}

pub fn configure_pin_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    macos::configure_pin_window(native_window_ptr);
    #[cfg(not(target_os = "macos"))]
    let _ = native_window_ptr;
}

pub fn set_window_alpha(native_window_ptr: *mut c_void, alpha: f64) {
    #[cfg(target_os = "macos")]
    macos::set_window_alpha(native_window_ptr, alpha);
    #[cfg(not(target_os = "macos"))]
    let _ = (native_window_ptr, alpha);
}

pub fn configure_editor_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    macos::configure_editor_window(native_window_ptr);
    #[cfg(not(target_os = "macos"))]
    let _ = native_window_ptr;
}

pub fn configure_thumbnail_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    macos::configure_thumbnail_window(native_window_ptr);
    #[cfg(not(target_os = "macos"))]
    let _ = native_window_ptr;
}

pub fn set_window_topmost(native_window_ptr: *mut c_void, topmost: bool) {
    #[cfg(target_os = "macos")]
    macos::set_window_topmost(native_window_ptr, topmost);
    #[cfg(not(target_os = "macos"))]
    let _ = (native_window_ptr, topmost);
}

pub fn is_system_dark_mode() -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::is_system_dark_mode();
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn open_keyboard_shortcuts_settings() {
    #[cfg(target_os = "macos")]
    macos::open_keyboard_shortcuts_settings();
}

pub fn pick_folder_dialog() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        return macos::pick_folder_dialog();
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn has_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::has_screen_capture_permission();
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn request_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::request_screen_capture_permission();
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Render a clean macOS LaunchAgent plist for login auto-start.
pub fn render_launch_agent_plist(label: &str, exe_path: &str) -> String {
    let label = escape_xml(label);
    let exe = escape_xml(exe_path);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
    )
}

/// Synchronize the OS login auto-start entry with user preference.
pub fn sync_launch_at_login(enabled: bool) -> Result<(), PlatformError> {
    #[cfg(target_os = "macos")]
    {
        return macos::sync_launch_at_login(enabled);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = enabled;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub type DefaultPlatform = macos::MacPlatform;

#[cfg(target_os = "windows")]
pub type DefaultPlatform = windows::WindowsPlatform;

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone)]
pub enum PasteboardSnapshot {
    Files(Vec<String>),
    ImagePng(Vec<u8>),
    Text(String),
    Concealed,
    Empty,
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone)]
pub struct FrontmostApp {
    pub pid: i32,
    pub name: String,
    pub bundle_id: String,
}

#[cfg(feature = "clipboard")]
#[derive(Debug, Clone)]
pub enum KeyMonitorEvent {
    Reset,
    Backspace,
    Chars(String),
}

#[cfg(feature = "clipboard")]
pub fn pasteboard_change_count() -> i64 {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::pasteboard_change_count();
    }
    #[cfg(not(target_os = "macos"))]
    0
}

#[cfg(feature = "clipboard")]
pub fn read_pasteboard_snapshot(max_image_bytes: usize) -> PasteboardSnapshot {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::read_pasteboard_snapshot(max_image_bytes);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = max_image_bytes;
        PasteboardSnapshot::Empty
    }
}

#[cfg(feature = "clipboard")]
pub fn read_pasteboard_text_only() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::read_pasteboard_text_only();
    }
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_text(text: &str) -> i64 {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::write_pasteboard_text(text);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = text;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_png(png_bytes: &[u8]) -> i64 {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::write_pasteboard_png(png_bytes);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = png_bytes;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_files(paths: &[String]) -> i64 {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::write_pasteboard_files(paths);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = paths;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn frontmost_app() -> Option<FrontmostApp> {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::frontmost_app();
    }
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(feature = "clipboard")]
pub fn activate_app_by_pid(pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::activate_app_by_pid(pid);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        false
    }
}

#[cfg(feature = "clipboard")]
pub fn configure_clipboard_panel_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::configure_clipboard_panel_window(native_window_ptr);
    #[cfg(not(target_os = "macos"))]
    let _ = native_window_ptr;
}

#[cfg(feature = "clipboard")]
pub fn is_accessibility_trusted(prompt: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::is_accessibility_trusted(prompt);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = prompt;
        false
    }
}

#[cfg(feature = "clipboard")]
pub fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::open_accessibility_settings();
}

#[cfg(feature = "clipboard")]
pub fn open_url_or_path(target: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(target).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = target;
}

#[cfg(feature = "clipboard")]
pub fn reveal_in_finder(path: &str) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::reveal_in_finder(path);
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

#[cfg(feature = "clipboard")]
pub fn send_paste_cmd_v() {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_paste_cmd_v();
}

#[cfg(feature = "clipboard")]
pub fn send_backspaces(count: usize) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_backspaces(count);
    #[cfg(not(target_os = "macos"))]
    let _ = count;
}

#[cfg(feature = "clipboard")]
pub fn send_left_arrows(count: usize) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_left_arrows(count);
    #[cfg(not(target_os = "macos"))]
    let _ = count;
}

#[cfg(feature = "clipboard")]
pub fn start_global_key_monitor(
    handler: impl Fn(KeyMonitorEvent) + Send + Sync + 'static,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        return macos::clipboard_ext::start_global_key_monitor(handler);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = handler;
        false
    }
}

#[cfg(feature = "clipboard")]
pub fn stop_global_key_monitor() {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::stop_global_key_monitor();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_plist_escapes_xml_and_sets_run_at_load() {
        let plist = render_launch_agent_plist(
            "com.huhua.inkcap",
            "/Applications/Inkcap & Tools.app/Contents/MacOS/inkcap",
        );
        assert!(plist.contains("<string>com.huhua.inkcap</string>"));
        assert!(plist.contains("Inkcap &amp; Tools.app/Contents/MacOS/inkcap"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<true/>"));
        assert!(plist.contains("<key>KeepAlive</key>"));
        assert!(plist.contains("<false/>"));
    }
}
