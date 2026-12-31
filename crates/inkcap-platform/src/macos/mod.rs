use std::borrow::Cow;
use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[cfg(feature = "clipboard")]
pub mod clipboard_ext;

use arboard::{Clipboard, ImageData};
use inkcap_core::{DisplayFrame, MmapFrameBuffer, Rect, WindowRect};
use xcap::{Monitor, Window};

use crate::{
    ClipboardContent, ClipboardService, NativeOcr, PlatformError, ScreenCapturer, SecretStore,
    WindowEnumerator,
};

extern "C" {
    fn inkcap_macos_show_error(message: *const c_char);
    fn inkcap_macos_free_str(ptr: *mut c_char);
    fn inkcap_macos_ensure_edit_menu(activate_app: bool);
    fn inkcap_macos_configure_overlay_window(ns_window_ptr: *mut c_void);
    fn inkcap_macos_configure_pin_window(ns_window_ptr: *mut c_void);
    fn inkcap_macos_set_window_alpha(ns_window_ptr: *mut c_void, alpha: f64);
    fn inkcap_macos_configure_editor_window(ns_window_ptr: *mut c_void);
    fn inkcap_macos_configure_thumbnail_window(ns_window_ptr: *mut c_void);
    fn inkcap_macos_set_window_topmost(ns_window_ptr: *mut c_void, topmost: bool);
    fn inkcap_macos_is_dark_mode() -> bool;
    fn inkcap_macos_preflight_screen_capture() -> bool;
    fn inkcap_macos_request_screen_capture() -> bool;
    fn inkcap_macos_pasteboard_change_count() -> i64;
    fn inkcap_macos_cursor_display() -> u32;
    fn inkcap_macos_active_window(logical_width: *mut f64) -> u32;
    fn inkcap_macos_vision_ocr(
        rgba: *const u8,
        width: usize,
        height: usize,
        primary_lang: *const c_char,
        error_out: *mut *mut c_char,
    ) -> *mut c_char;
    fn inkcap_macos_keychain_get(account: *const c_char, status_out: *mut c_int) -> *mut c_char;
    fn inkcap_macos_keychain_set(account: *const c_char, secret: *const c_char) -> c_int;
    fn inkcap_macos_keychain_delete(account: *const c_char) -> c_int;
}

const ERR_SEC_ITEM_NOT_FOUND: c_int = -25300;

pub fn ensure_edit_menu(activate_app: bool) {
    unsafe { inkcap_macos_ensure_edit_menu(activate_app) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_overlay_window(ns_window_ptr: *mut c_void) {
    unsafe { inkcap_macos_configure_overlay_window(ns_window_ptr) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_pin_window(ns_window_ptr: *mut c_void) {
    unsafe { inkcap_macos_configure_pin_window(ns_window_ptr) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn set_window_alpha(ns_window_ptr: *mut c_void, alpha: f64) {
    unsafe { inkcap_macos_set_window_alpha(ns_window_ptr, alpha) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_editor_window(ns_window_ptr: *mut c_void) {
    unsafe { inkcap_macos_configure_editor_window(ns_window_ptr) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_thumbnail_window(ns_window_ptr: *mut c_void) {
    unsafe { inkcap_macos_configure_thumbnail_window(ns_window_ptr) };
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn set_window_topmost(ns_window_ptr: *mut c_void, topmost: bool) {
    unsafe { inkcap_macos_set_window_topmost(ns_window_ptr, topmost) };
}

pub fn is_system_dark_mode() -> bool {
    unsafe { inkcap_macos_is_dark_mode() }
}

pub fn open_keyboard_shortcuts_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Keyboard-Settings.extension")
        .spawn();
}

pub fn show_error(message: &str) {
    let message = CString::new(message.replace('\0', " ")).unwrap();
    unsafe { inkcap_macos_show_error(message.as_ptr()) };
}

pub fn pick_folder_dialog() -> Option<String> {
    let out = std::process::Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"选择 Inkcap 截图保存目录\")",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches('/').to_string();
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

pub fn has_screen_capture_permission() -> bool {
    unsafe { inkcap_macos_preflight_screen_capture() }
}

pub fn request_screen_capture_permission() -> bool {
    unsafe { inkcap_macos_request_screen_capture() }
}

pub(crate) fn pasteboard_change_count() -> i64 {
    unsafe { inkcap_macos_pasteboard_change_count() }
}

fn take_c_string(ptr: *mut c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        inkcap_macos_free_str(ptr);
        s
    }
}

#[derive(Default, Clone, Copy)]
pub struct MacPlatform;

fn capture_error(error: xcap::XCapError) -> PlatformError {
    PlatformError::Capture(error.to_string())
}

fn monitor_under_cursor() -> Result<Monitor, PlatformError> {
    let id = unsafe { inkcap_macos_cursor_display() };
    let monitors = Monitor::all().map_err(capture_error)?;
    monitors
        .iter()
        .find(|m| m.id().ok() == Some(id))
        .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
        .cloned()
        .ok_or_else(|| PlatformError::Capture("no displays detected".into()))
}

fn capture_monitor(monitor: &Monitor) -> Result<DisplayFrame, PlatformError> {
    let id = monitor.id().map_err(capture_error)?;
    let name = monitor.name().unwrap_or_else(|_| format!("Display {id}"));
    let logical_rect = Rect::new(
        monitor.x().map_err(capture_error)? as f64,
        monitor.y().map_err(capture_error)? as f64,
        monitor.width().map_err(capture_error)? as f64,
        monitor.height().map_err(capture_error)? as f64,
    );
    let scale_factor = monitor.scale_factor().map_err(capture_error)? as f64;
    let image = monitor.capture_image().map_err(capture_error)?;
    let (physical_width, physical_height) = image.dimensions();
    let buffer = MmapFrameBuffer::from_rgba(physical_width, physical_height, scale_factor, &image)
        .map_err(PlatformError::Capture)?;
    Ok(DisplayFrame {
        id,
        name,
        logical_rect,
        physical_width,
        physical_height,
        scale_factor,
        buffer,
    })
}

impl ScreenCapturer for MacPlatform {
    fn capture_all_displays(&self) -> Result<Vec<DisplayFrame>, PlatformError> {
        let monitors = Monitor::all().map_err(capture_error)?;
        if monitors.is_empty() {
            return Err(PlatformError::Capture("no displays detected".into()));
        }
        monitors.iter().map(capture_monitor).collect()
    }

    fn capture_display_under_cursor(&self) -> Result<DisplayFrame, PlatformError> {
        capture_monitor(&monitor_under_cursor()?)
    }

    fn capture_fullscreen_rgba(&self) -> Result<(Vec<u8>, u32, u32, f64), PlatformError> {
        let monitor = monitor_under_cursor()?;
        let scale = monitor.scale_factor().map_err(capture_error)? as f64;
        let image = monitor.capture_image().map_err(capture_error)?;
        let (width, height) = image.dimensions();
        Ok((image.into_raw(), width, height, scale))
    }

    fn capture_display_by_id(&self, display_id: u32) -> Result<DisplayFrame, PlatformError> {
        let monitor = Monitor::all()
            .map_err(capture_error)?
            .into_iter()
            .find(|m| m.id().ok() == Some(display_id))
            .ok_or_else(|| PlatformError::Capture(format!("display {display_id} unavailable")))?;
        capture_monitor(&monitor)
    }

    fn capture_active_window(&self) -> Result<(Vec<u8>, u32, u32, f64), PlatformError> {
        let mut logical_width = 0.0;
        let id = unsafe { inkcap_macos_active_window(&mut logical_width) };
        if id == 0 {
            return Err(PlatformError::WindowEnum("no active window".into()));
        }
        let window = Window::all()
            .map_err(|e| PlatformError::WindowEnum(e.to_string()))?
            .into_iter()
            .find(|window| window.id().ok() == Some(id))
            .ok_or_else(|| PlatformError::Capture(format!("window {id} unavailable")))?;
        let image = window.capture_image().map_err(capture_error)?;
        let (width, height) = image.dimensions();
        let scale = width as f64 / logical_width;
        Ok((image.into_raw(), width, height, scale))
    }
}

impl WindowEnumerator for MacPlatform {
    fn list_visible_windows(&self) -> Result<Vec<WindowRect>, PlatformError> {
        let windows = Window::all().map_err(|e| PlatformError::WindowEnum(e.to_string()))?;
        let mut out = Vec::new();
        let my_pid = std::process::id();

        for win in windows {
            if win.is_minimized().unwrap_or(false) {
                continue;
            }
            if win.pid().ok() == Some(my_pid) {
                continue;
            }
            let w = win.width().unwrap_or(0) as f64;
            let h = win.height().unwrap_or(0) as f64;
            if w < 24.0 || h < 24.0 {
                continue;
            }
            let x = win.x().unwrap_or(0) as f64;
            let y = win.y().unwrap_or(0) as f64;
            let Ok(id) = win.id() else { continue };
            if id == 0 {
                continue;
            }
            let title = win.title().unwrap_or_default();
            let app_name = win.app_name().unwrap_or_default();

            out.push(WindowRect {
                id,
                title,
                app_name,
                rect: Rect::new(x, y, w, h),
            });
        }
        Ok(out)
    }
}

impl NativeOcr for MacPlatform {
    fn recognize_text(&self, rgba: &[u8], width: u32, height: u32) -> Result<String, PlatformError> {
        self.recognize_text_with_options(rgba, width, height, "zh-Hans", false)
    }

    fn recognize_text_with_options(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        primary_lang: &str,
        remove_line_breaks: bool,
    ) -> Result<String, PlatformError> {
        let rgba = crate::ocr_input(rgba, width, height)?;
        let lang_c = CString::new(primary_lang).unwrap_or_else(|_| CString::new("auto").unwrap());
        let mut err_ptr: *mut c_char = std::ptr::null_mut();
        let text_ptr = unsafe {
            inkcap_macos_vision_ocr(
                rgba.as_ptr(),
                width as usize,
                height as usize,
                lang_c.as_ptr(),
                &mut err_ptr,
            )
        };
        if !err_ptr.is_null() {
            let msg = take_c_string(err_ptr);
            return Err(PlatformError::Ocr(msg));
        }
        let mut text = take_c_string(text_ptr);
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

impl ClipboardService for MacPlatform {
    fn write_image(&self, rgba: &[u8], width: u32, height: u32) -> Result<(), PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        clipboard
            .set_image(ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Borrowed(rgba),
            })
            .map_err(|e| PlatformError::Clipboard(e.to_string()))
    }

    fn write_text(&self, text: &str) -> Result<(), PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| PlatformError::Clipboard(e.to_string()))
    }

    fn read_content(&self) -> Result<ClipboardContent, PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        if let Ok(img) = clipboard.get_image() {
            return Ok(ClipboardContent::Image {
                width: img.width as u32,
                height: img.height as u32,
                rgba: img.bytes.into_owned(),
            });
        }
        if let Ok(text) = clipboard.get_text() {
            if !text.trim().is_empty() {
                return Ok(ClipboardContent::Text(text));
            }
        }
        Ok(ClipboardContent::Empty)
    }
}

impl SecretStore for MacPlatform {
    fn get_api_key(&self, provider_id: &str) -> Result<Option<String>, PlatformError> {
        let acct = CString::new(provider_id)
            .map_err(|_| PlatformError::SecretStore("invalid provider id".into()))?;
        let mut status: c_int = 0;
        let ptr = unsafe { inkcap_macos_keychain_get(acct.as_ptr(), &mut status) };
        if status == ERR_SEC_ITEM_NOT_FOUND {
            return Ok(None);
        }
        if status != 0 {
            return Err(PlatformError::SecretStore(format!("keychain OSStatus {status}")));
        }
        if ptr.is_null() {
            Ok(None)
        } else {
            Ok(Some(take_c_string(ptr)))
        }
    }

    fn set_api_key(&self, provider_id: &str, key: &str) -> Result<(), PlatformError> {
        let acct = CString::new(provider_id)
            .map_err(|_| PlatformError::SecretStore("invalid provider id".into()))?;
        let secret = CString::new(key)
            .map_err(|_| PlatformError::SecretStore("invalid secret string".into()))?;
        let status = unsafe { inkcap_macos_keychain_set(acct.as_ptr(), secret.as_ptr()) };
        if status != 0 {
            return Err(PlatformError::SecretStore(format!(
                "keychain write OSStatus {status}"
            )));
        }
        Ok(())
    }

    fn delete_api_key(&self, provider_id: &str) -> Result<(), PlatformError> {
        let acct = CString::new(provider_id)
            .map_err(|_| PlatformError::SecretStore("invalid provider id".into()))?;
        let status = unsafe { inkcap_macos_keychain_delete(acct.as_ptr()) };
        if status != 0 {
            return Err(PlatformError::SecretStore(format!(
                "keychain delete OSStatus {status}"
            )));
        }
        Ok(())
    }
}

const LAUNCH_AGENT_LABEL: &str = "com.huhua.inkcap";

fn launch_agent_path() -> Result<std::path::PathBuf, PlatformError> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| PlatformError::Unsupported("HOME env not set".into()))?;
    Ok(std::path::PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LAUNCH_AGENT_LABEL}.plist")))
}

/// Write or remove `~/Library/LaunchAgents/com.huhua.inkcap.plist`.
pub fn sync_launch_at_login(enabled: bool) -> Result<(), PlatformError> {
    let path = launch_agent_path()?;
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| PlatformError::Unsupported(format!("current_exe failed: {e}")))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| PlatformError::Unsupported(format!("create LaunchAgents failed: {e}")))?;
        }
        let plist = crate::render_launch_agent_plist(LAUNCH_AGENT_LABEL, &exe.to_string_lossy());
        std::fs::write(&path, plist)
            .map_err(|e| PlatformError::Unsupported(format!("write plist failed: {e}")))?;
    } else if let Err(e) = std::fs::remove_file(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(PlatformError::Unsupported(format!("remove plist failed: {e}")));
        }
    }
    Ok(())
}
