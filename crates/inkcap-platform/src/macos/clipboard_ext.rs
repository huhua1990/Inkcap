use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

use crate::{FrontmostApp, KeyMonitorEvent, PasteboardSnapshot};

type KeyCallback = extern "C" fn(kind: u8, utf8_chars: *const c_char, ctx: *mut c_void);

extern "C" {
    fn inkcap_macos_free_str(ptr: *mut c_char);
    fn inkcap_macos_pasteboard_is_concealed() -> bool;
    fn inkcap_macos_frontmost_app_info(pid_out: *mut i32, bundle_id_out: *mut *mut c_char) -> *mut c_char;
    fn inkcap_macos_activate_app_by_pid(pid: i32) -> bool;
    fn inkcap_macos_pasteboard_read_files() -> *mut c_char;
    fn inkcap_macos_pasteboard_write_files(newline_paths: *const c_char) -> i64;
    fn inkcap_macos_pasteboard_read_image_png(
        limits: crate::PasteboardLimits,
        ctx: *mut c_void,
        output: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn inkcap_macos_pasteboard_write_png(bytes: *const u8, len: usize) -> i64;
    fn inkcap_macos_pasteboard_read_text() -> *mut c_char;
    fn inkcap_macos_pasteboard_write_text(utf8: *const c_char) -> i64;
    fn inkcap_macos_configure_clipboard_panel_window(ns_window_ptr: *mut c_void);
    fn inkcap_macos_is_accessibility_trusted(prompt: bool) -> bool;
    fn inkcap_macos_open_accessibility_settings();
    fn inkcap_macos_reveal_in_finder(path_utf8: *const c_char);
    fn inkcap_macos_send_paste_cmd_v();
    fn inkcap_macos_send_backspaces(count: usize);
    fn inkcap_macos_send_left_arrows(count: usize);
    fn inkcap_macos_start_key_monitor(cb: KeyCallback, ctx: *mut c_void) -> bool;
    fn inkcap_macos_stop_key_monitor();
}

type KeyHandler = Box<dyn Fn(KeyMonitorEvent) + Send + Sync + 'static>;

fn key_handler_slot() -> &'static Mutex<Option<KeyHandler>> {
    static SLOT: OnceLock<Mutex<Option<KeyHandler>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

extern "C" fn key_monitor_trampoline(kind: u8, utf8_chars: *const c_char, _ctx: *mut c_void) {
    let evt = match kind {
        0 => KeyMonitorEvent::Reset,
        1 => KeyMonitorEvent::Backspace,
        2 => {
            if utf8_chars.is_null() {
                return;
            }
            let s = unsafe { CStr::from_ptr(utf8_chars).to_string_lossy().into_owned() };
            if s.is_empty() {
                return;
            }
            KeyMonitorEvent::Chars(s)
        }
        _ => return,
    };
    if let Ok(guard) = key_handler_slot().lock() {
        if let Some(cb) = guard.as_ref() {
            cb(evt);
        }
    }
}

fn take_c_string_opt(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe {
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        inkcap_macos_free_str(ptr);
        Some(s)
    }
}

pub use crate::pasteboard_change_count;

pub fn read_pasteboard_snapshot(max_image_bytes: usize) -> PasteboardSnapshot {
    snapshot(crate::PasteboardLimits::history(max_image_bytes))
}

pub(crate) fn snapshot(limits: crate::PasteboardLimits) -> PasteboardSnapshot {
    if unsafe { inkcap_macos_pasteboard_is_concealed() } {
        return PasteboardSnapshot::Concealed;
    }

    if let Some(joined) = take_c_string_opt(unsafe { inkcap_macos_pasteboard_read_files() }) {
        let paths: Vec<String> = joined
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if !paths.is_empty() {
            return PasteboardSnapshot::Files(paths);
        }
    }

    extern "C" fn copy_png(ctx: *mut c_void, data: *const u8, len: usize) {
        // The bridge calls back synchronously with bytes borrowed from NSData.
        unsafe {
            (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, len));
        }
    }
    let mut png = Vec::<u8>::new();
    unsafe {
        inkcap_macos_pasteboard_read_image_png(limits, std::ptr::from_mut(&mut png).cast(), copy_png)
    };
    if !png.is_empty() {
        return PasteboardSnapshot::ImagePng(png);
    }

    if let Some(text) = take_c_string_opt(unsafe { inkcap_macos_pasteboard_read_text() }) {
        if !text.trim().is_empty() {
            return PasteboardSnapshot::Text(text);
        }
    }

    PasteboardSnapshot::Empty
}

pub fn read_pasteboard_text_only() -> Option<String> {
    take_c_string_opt(unsafe { inkcap_macos_pasteboard_read_text() })
}

pub fn write_pasteboard_text(text: &str) -> i64 {
    let Ok(c) = CString::new(text) else {
        return pasteboard_change_count();
    };
    unsafe { inkcap_macos_pasteboard_write_text(c.as_ptr()) }
}

pub fn write_pasteboard_png(png_bytes: &[u8]) -> i64 {
    if png_bytes.is_empty() {
        return pasteboard_change_count();
    }
    unsafe { inkcap_macos_pasteboard_write_png(png_bytes.as_ptr(), png_bytes.len()) }
}

pub fn write_pasteboard_files(paths: &[String]) -> i64 {
    let joined = paths.join("\n");
    let Ok(c) = CString::new(joined) else {
        return pasteboard_change_count();
    };
    unsafe { inkcap_macos_pasteboard_write_files(c.as_ptr()) }
}

pub fn frontmost_app() -> Option<FrontmostApp> {
    let mut pid: i32 = 0;
    let mut bundle_ptr: *mut c_char = std::ptr::null_mut();
    let name_opt = take_c_string_opt(unsafe {
        inkcap_macos_frontmost_app_info(&mut pid, &mut bundle_ptr)
    });
    let bundle_id = take_c_string_opt(bundle_ptr).unwrap_or_default();
    let name = name_opt?;
    if pid <= 0 && name.is_empty() {
        return None;
    }
    Some(FrontmostApp {
        pid,
        name,
        bundle_id,
    })
}

pub fn activate_app_by_pid(pid: i32) -> bool {
    unsafe { inkcap_macos_activate_app_by_pid(pid) }
}

/// # Safety
/// The handle must belong to a live native window on the calling UI thread.
pub unsafe fn configure_clipboard_panel_window(ns_window_ptr: *mut c_void) {
    unsafe { inkcap_macos_configure_clipboard_panel_window(ns_window_ptr) };
}

pub fn is_accessibility_trusted(prompt: bool) -> bool {
    unsafe { inkcap_macos_is_accessibility_trusted(prompt) }
}

pub fn open_accessibility_settings() {
    unsafe { inkcap_macos_open_accessibility_settings() };
}

pub fn reveal_in_finder(path: &str) {
    if let Ok(c) = CString::new(path) {
        unsafe { inkcap_macos_reveal_in_finder(c.as_ptr()) };
    }
}

pub fn send_paste_cmd_v() {
    unsafe { inkcap_macos_send_paste_cmd_v() };
}

pub fn send_backspaces(count: usize) {
    if count > 0 {
        unsafe { inkcap_macos_send_backspaces(count) };
    }
}

pub fn send_left_arrows(count: usize) {
    if count > 0 {
        unsafe { inkcap_macos_send_left_arrows(count) };
    }
}

pub fn start_global_key_monitor(
    handler: impl Fn(KeyMonitorEvent) + Send + Sync + 'static,
) -> bool {
    if let Ok(mut guard) = key_handler_slot().lock() {
        *guard = Some(Box::new(handler));
    }
    let ok = unsafe { inkcap_macos_start_key_monitor(key_monitor_trampoline, std::ptr::null_mut()) };
    if !ok {
        if let Ok(mut guard) = key_handler_slot().lock() {
            *guard = None;
        }
    }
    ok
}

pub fn stop_global_key_monitor() {
    unsafe { inkcap_macos_stop_key_monitor() };
    if let Ok(mut guard) = key_handler_slot().lock() {
        *guard = None;
    }
}
