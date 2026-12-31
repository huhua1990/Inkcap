use std::ffi::c_void;

use inkcap_core::{DisplayFrame, WindowRect};
use thiserror::Error;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(feature = "lan-share")]
pub mod share;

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

    /// Capture the display under the pointer, falling back to the primary display.
    fn capture_display_under_cursor(&self) -> Result<DisplayFrame, PlatformError>;

    /// Return owned RGBA pixels, physical dimensions and scale for fullscreen capture.
    fn capture_fullscreen_rgba(&self) -> Result<(Vec<u8>, u32, u32, f64), PlatformError> {
        let frame = self.capture_display_under_cursor()?;
        Ok((
            frame.buffer.as_slice().to_vec(),
            frame.physical_width,
            frame.physical_height,
            frame.scale_factor,
        ))
    }

    /// Repeat a capture on the original DisplayFrame::id. A disconnected display is an error.
    fn capture_display_by_id(&self, display_id: u32) -> Result<DisplayFrame, PlatformError>;

    /// Return the active window's RGBA bytes, physical width, physical height and scale.
    fn capture_active_window(&self) -> Result<(Vec<u8>, u32, u32, f64), PlatformError>;
}

pub trait WindowEnumerator: Send + Sync {
    fn list_visible_windows(&self) -> Result<Vec<WindowRect>, PlatformError>;

    /// Overlay snapping uses physical pixels on Windows and points on macOS.
    fn snap_windows(&self) -> Result<Vec<WindowRect>, PlatformError> {
        self.list_visible_windows()
    }
}

/// Synchronous recognition. Call from a worker to keep the UI responsive.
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn ocr_input(rgba: &[u8], width: u32, height: u32) -> Result<&[u8], PlatformError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|&len| len > 0)
        .ok_or_else(|| PlatformError::Ocr("invalid image dimensions".into()))?;
    rgba.get(..len)
        .ok_or_else(|| PlatformError::Ocr("invalid RGBA buffer".into()))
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
/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_overlay_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::configure_overlay_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_overlay_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_pin_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::configure_pin_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_pin_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn set_window_alpha(native_window_ptr: *mut c_void, alpha: f64) {
    #[cfg(target_os = "macos")]
    unsafe { macos::set_window_alpha(native_window_ptr, alpha) };
    #[cfg(target_os = "windows")]
    windows::set_window_alpha(native_window_ptr, alpha);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = (native_window_ptr, alpha);
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_editor_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::configure_editor_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_editor_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_thumbnail_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::configure_thumbnail_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_thumbnail_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_feedback_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::configure_thumbnail_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_feedback_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

pub fn configure_standard_dark_titlebar(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "windows")]
    windows::configure_standard_dark_titlebar(native_window_ptr);
    #[cfg(not(target_os = "windows"))]
    let _ = native_window_ptr;
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn set_window_topmost(native_window_ptr: *mut c_void, topmost: bool) {
    #[cfg(target_os = "macos")]
    unsafe { macos::set_window_topmost(native_window_ptr, topmost) };
    #[cfg(target_os = "windows")]
    windows::set_window_topmost(native_window_ptr, topmost);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = (native_window_ptr, topmost);
}

pub fn is_system_dark_mode() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::is_system_dark_mode()
    }
    #[cfg(target_os = "windows")]
    {
        windows::is_system_dark_mode()
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        false
    }
}

pub fn open_keyboard_shortcuts_settings() {
    #[cfg(target_os = "macos")]
    macos::open_keyboard_shortcuts_settings();
    #[cfg(target_os = "windows")]
    windows::open_keyboard_shortcuts_settings();
}

pub fn show_error(message: &str) {
    #[cfg(target_os = "macos")]
    macos::show_error(message);
    #[cfg(target_os = "windows")]
    {
        use ::windows::core::{w, HSTRING};
        use ::windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_TOPMOST};
        unsafe {
            MessageBoxW(None, &HSTRING::from(message), w!("Inkcap"), MB_ICONERROR | MB_TOPMOST);
        }
    }
}

pub fn pick_folder_dialog() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::pick_folder_dialog()
    }
    #[cfg(target_os = "windows")]
    {
        windows::pick_folder_dialog()
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        None
    }
}

pub fn acquire_single_instance() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::acquire_single_instance()
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

pub fn signal_recorder_stop(pid: u32) {
    #[cfg(target_os = "macos")]
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGUSR1);
    }
    #[cfg(target_os = "windows")]
    {
        windows::signal_recorder_stop(pid);
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = pid;
}

pub fn has_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::has_screen_capture_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn request_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::request_screen_capture_permission()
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
        macos::sync_launch_at_login(enabled)
    }
    #[cfg(target_os = "windows")]
    {
        windows::sync_launch_at_login(enabled)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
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

/// Compare this value before and after background work to detect clipboard changes.
pub fn pasteboard_change_count() -> i64 {
    #[cfg(target_os = "macos")]
    {
        macos::pasteboard_change_count()
    }
    #[cfg(target_os = "windows")]
    {
        use ::windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
        unsafe { GetClipboardSequenceNumber() as i64 }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    0
}

#[cfg(feature = "clipboard")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PasteboardLimits {
    png_bytes: usize,
    raw_bytes: usize,
    pixels: usize,
    edge: u32,
}

#[cfg(feature = "clipboard")]
impl PasteboardLimits {
    fn history(max_image_bytes: usize) -> Self {
        // History can resize oversized PNGs before storage. Zero means unlimited.
        let bytes = if max_image_bytes == 0 {
            usize::MAX
        } else {
            max_image_bytes
        };
        let raw_bytes = bytes.saturating_mul(6);
        Self {
            png_bytes: bytes.saturating_mul(2),
            raw_bytes,
            pixels: raw_bytes / 4,
            edge: u32::MAX,
        }
    }
}

#[cfg(feature = "clipboard")]
pub fn read_pasteboard_snapshot(max_image_bytes: usize) -> PasteboardSnapshot {
    pasteboard_snapshot(PasteboardLimits::history(max_image_bytes))
}

#[cfg(feature = "clipboard")]
fn pasteboard_snapshot(limits: PasteboardLimits) -> PasteboardSnapshot {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::snapshot(limits)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::snapshot(limits)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = limits;
        PasteboardSnapshot::Empty
    }
}

#[cfg(feature = "clipboard")]
pub fn read_pasteboard_text_only() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::read_pasteboard_text_only()
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::read_pasteboard_text_only()
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    None
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_text(text: &str) -> i64 {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::write_pasteboard_text(text)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::write_pasteboard_text(text)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = text;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_png(png_bytes: &[u8]) -> i64 {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::write_pasteboard_png(png_bytes)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::write_pasteboard_png(png_bytes)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = png_bytes;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn write_pasteboard_files(paths: &[String]) -> i64 {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::write_pasteboard_files(paths)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::write_pasteboard_files(paths)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = paths;
        0
    }
}

#[cfg(feature = "clipboard")]
pub fn frontmost_app() -> Option<FrontmostApp> {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::frontmost_app()
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::frontmost_app()
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    None
}

#[cfg(feature = "clipboard")]
pub fn activate_app_by_pid(pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::activate_app_by_pid(pid)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::activate_app_by_pid(pid)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = pid;
        false
    }
}

#[cfg(feature = "clipboard")]
/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_clipboard_panel_window(native_window_ptr: *mut c_void) {
    #[cfg(target_os = "macos")]
    unsafe { macos::clipboard_ext::configure_clipboard_panel_window(native_window_ptr) };
    #[cfg(target_os = "windows")]
    windows::configure_clipboard_panel_window(native_window_ptr);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = native_window_ptr;
}

#[cfg(feature = "clipboard")]
pub fn is_accessibility_trusted(prompt: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::is_accessibility_trusted(prompt)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = prompt;
        true
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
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
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::open_url_or_path(target);
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = target;
}

#[cfg(feature = "clipboard")]
pub fn reveal_in_finder(path: &str) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::reveal_in_finder(path);
    #[cfg(target_os = "windows")]
    windows::clipboard_ext::reveal_in_explorer(path);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = path;
}

#[cfg(feature = "clipboard")]
pub fn send_paste_cmd_v() {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_paste_cmd_v();
    #[cfg(target_os = "windows")]
    windows::clipboard_ext::send_paste_ctrl_v();
}

#[cfg(feature = "clipboard")]
pub fn send_backspaces(count: usize) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_backspaces(count);
    #[cfg(target_os = "windows")]
    windows::clipboard_ext::send_backspaces(count);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = count;
}

#[cfg(feature = "clipboard")]
pub fn send_left_arrows(count: usize) {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::send_left_arrows(count);
    #[cfg(target_os = "windows")]
    windows::clipboard_ext::send_left_arrows(count);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = count;
}

#[cfg(feature = "clipboard")]
pub fn start_global_key_monitor(
    handler: impl Fn(KeyMonitorEvent) + Send + Sync + 'static,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_ext::start_global_key_monitor(handler)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_ext::start_global_key_monitor(handler)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = handler;
        false
    }
}

#[cfg(feature = "clipboard")]
pub fn stop_global_key_monitor() {
    #[cfg(target_os = "macos")]
    macos::clipboard_ext::stop_global_key_monitor();
    #[cfg(target_os = "windows")]
    windows::clipboard_ext::stop_global_key_monitor();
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
