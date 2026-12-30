use std::ffi::c_void;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HWND,
    LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenEventW, SetEvent, EVENT_MODIFY_STATE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_RESULTSTR,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, FileOpenDialog, IFileOpenDialog, RemoveWindowSubclass, SetWindowSubclass,
    ShellExecuteW, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowRect, IsZoomed, SetLayeredWindowAttributes, SetWindowLongW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST,
    LWA_ALPHA, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WM_CHAR, WM_IME_COMPOSITION, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_NCHITTEST, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};

use crate::PlatformError;

const EDITOR_SUBCLASS_ID: usize = 0x494E_4B01;
const RESIZE_BORDER_PX: i32 = 6;

// Keep single-instance mutex handle alive for the entire process lifetime.
static SINGLE_INSTANCE_HANDLE: OnceLock<isize> = OnceLock::new();

type EditorTextHandler = Box<dyn Fn(String) + Send + Sync + 'static>;
static EDITOR_TEXT_HANDLER: OnceLock<Mutex<Option<EditorTextHandler>>> = OnceLock::new();
static PENDING_HIGH_SURROGATE: AtomicU16 = AtomicU16::new(0);

pub fn set_editor_text_handler(handler: impl Fn(String) + Send + Sync + 'static) {
    let slot = EDITOR_TEXT_HANDLER.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(Box::new(handler));
    }
}

fn emit_editor_text(text: String) {
    if text.is_empty() {
        return;
    }
    if let Some(slot) = EDITOR_TEXT_HANDLER.get() {
        if let Ok(guard) = slot.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(text);
            }
        }
    }
}

fn decode_wm_char(unit: u16, pending_surrogate: &AtomicU16) -> Option<String> {
    if (0xD800..=0xDBFF).contains(&unit) {
        pending_surrogate.store(unit, Ordering::Relaxed);
        return None;
    }
    if (0xDC00..=0xDFFF).contains(&unit) {
        let hi = pending_surrogate.swap(0, Ordering::Relaxed);
        if hi == 0 {
            return None;
        }
        return char::decode_utf16([hi, unit])
            .next()
            .and_then(Result::ok)
            .map(|c| c.to_string());
    }
    pending_surrogate.store(0, Ordering::Relaxed);
    if unit >= 0x20 && unit != 0x7F {
        char::from_u32(unit as u32).map(|c| c.to_string())
    } else {
        None
    }
}

unsafe fn read_ime_result_string(hwnd: HWND) -> Option<String> {
    let himc = ImmGetContext(hwnd);
    if himc.is_invalid() {
        return None;
    }
    let bytes = ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0);
    let result = if bytes > 0 {
        let mut buf = vec![0u16; (bytes as usize) / 2];
        let written = ImmGetCompositionStringW(
            himc,
            GCS_RESULTSTR,
            Some(buf.as_mut_ptr() as *mut c_void),
            (buf.len() * 2) as u32,
        );
        if written > 0 {
            buf.truncate((written as usize) / 2);
            let s: String = String::from_utf16_lossy(&buf)
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            (!s.is_empty()).then_some(s)
        } else {
            None
        }
    } else {
        None
    };
    let _ = ImmReleaseContext(hwnd, himc);
    result
}

#[inline]
fn to_hwnd(ptr: *mut c_void) -> Option<HWND> {
    if ptr.is_null() {
        None
    } else {
        Some(HWND(ptr))
    }
}

pub(crate) fn set_corner_preference(hwnd: HWND, pref: i32) {
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn extend_shadow_frame(hwnd: HWND, px: i32) {
    let margins = MARGINS {
        cxLeftWidth: px,
        cxRightWidth: px,
        cyTopHeight: px,
        cyBottomHeight: px,
    };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

pub fn configure_standard_dark_titlebar(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    let dark: i32 = if is_system_dark_mode() { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

pub fn configure_overlay_window(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as i32 | WS_EX_TOPMOST.0 as i32);
        set_corner_preference(hwnd, DWMWCP_DONOTROUND.0);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        );
    }
}

pub fn configure_pin_window(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as i32 | WS_EX_TOPMOST.0 as i32);
        set_corner_preference(hwnd, DWMWCP_ROUND.0);
        extend_shadow_frame(hwnd, 1);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub fn configure_thumbnail_window(hwnd_ptr: *mut c_void) {
    configure_pin_window(hwnd_ptr);
}

/// Configure a click-through, non-activating toast window compatible with GDI/softbuffer BitBlt.
/// Must be called while the window is hidden; do NOT follow with `tao`'s `set_visible(true)` or
/// `set_ignore_cursor_events(true)` because `WindowFlags::apply_diff` overwrites `GWL_EXSTYLE`.
pub fn configure_feedback_window(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(
            hwnd,
            GWL_EXSTYLE,
            ex | WS_EX_TOOLWINDOW.0 as i32
                | WS_EX_TOPMOST.0 as i32
                | WS_EX_NOACTIVATE.0 as i32
                | WS_EX_LAYERED.0 as i32
                | WS_EX_TRANSPARENT.0 as i32,
        );
        // Without SetLayeredWindowAttributes, WS_EX_LAYERED windows render as uninitialized black
        // when presented via GDI BitBlt (softbuffer).
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        set_corner_preference(hwnd, DWMWCP_ROUND.0);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

#[cfg(feature = "clipboard")]
pub fn configure_clipboard_panel_window(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    configure_pin_window(hwnd_ptr);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(clipboard_subclass_proc), CLIPBOARD_SUBCLASS_ID, 0);
    }
}

#[cfg(feature = "clipboard")]
const CLIPBOARD_SUBCLASS_ID: usize = 0x494E_4B02;

#[cfg(feature = "clipboard")]
unsafe extern "system" fn clipboard_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass_id: usize,
    _ref_data: usize,
) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsWindowVisible, PostMessageW, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE,
    };
    const CHECK_DEACTIVATION: u32 = WM_APP + 0x42;

    match msg {
        // Moving focus to a WebView2 child does not deactivate the top-level window.
        WM_ACTIVATE if (wparam.0 & 0xffff) as u32 == WA_INACTIVE => {
            let _ = PostMessageW(Some(hwnd), CHECK_DEACTIVATION, WPARAM(0), LPARAM(0));
        }
        CHECK_DEACTIVATION => {
            // Ignore a delayed notification after a hide or rapid reactivation.
            if IsWindowVisible(hwnd).as_bool() && GetForegroundWindow() != hwnd {
                return DefSubclassProc(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(clipboard_subclass_proc), subclass_id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

pub fn set_window_alpha(hwnd_ptr: *mut c_void, alpha: f64) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    let byte = (alpha.clamp(0.2, 1.0) * 255.0).round() as u8;
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex & WS_EX_LAYERED.0 as i32) == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), byte, LWA_ALPHA);
    }
}

/// Borderless unified-toolbar editor window with DWM shadow, Win11 rounded corners,
/// zero native caption strip (`WM_NCCALCSIZE`), and 6px 8-direction resize (`WM_NCHITTEST`).
pub fn configure_editor_window(hwnd_ptr: *mut c_void) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let new_style = (style & !WS_CAPTION.0) | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
        SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
        configure_standard_dark_titlebar(hwnd_ptr);
        set_corner_preference(hwnd, DWMWCP_ROUND.0);
        extend_shadow_frame(hwnd, 1);
        let _ = SetWindowSubclass(hwnd, Some(editor_subclass_proc), EDITOR_SUBCLASS_ID, 0);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

unsafe extern "system" fn editor_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                // Clamp maximized window rect to monitor work area so it does not overflow behind the taskbar.
                if IsZoomed(hwnd).as_bool() {
                    let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                        params.rgrc[0] = mi.rcWork;
                    }
                }
                return LRESULT(0);
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_NCHITTEST => {
            if !IsZoomed(hwnd).as_bool() {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    let b = RESIZE_BORDER_PX;
                    let left = x >= rc.left && x < rc.left + b;
                    let right = x <= rc.right && x > rc.right - b;
                    let top = y >= rc.top && y < rc.top + b;
                    let bottom = y <= rc.bottom && y > rc.bottom - b;

                    let hit = match (left, right, top, bottom) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, _, _, _) => HTLEFT,
                        (_, true, _, _) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (_, _, _, true) => HTBOTTOM,
                        _ => HTCLIENT,
                    };
                    if hit != HTCLIENT {
                        return LRESULT(hit as isize);
                    }
                }
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_IME_COMPOSITION => {
            if (lparam.0 as u32 & GCS_RESULTSTR.0) != 0 {
                if let Some(text) = read_ime_result_string(hwnd) {
                    emit_editor_text(text);
                }
                let rest = (lparam.0 as u32) & !GCS_RESULTSTR.0;
                if rest == 0 {
                    return LRESULT(0);
                }
                return DefSubclassProc(hwnd, msg, wparam, LPARAM(rest as isize));
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_CHAR => {
            if let Some(text) = decode_wm_char(wparam.0 as u16, &PENDING_HIGH_SURROGATE) {
                emit_editor_text(text);
            }
            // Always forward WM_CHAR to tao so KeyEventBuilder pairs it with WM_KEYDOWN.
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_NCDESTROY => {
            PENDING_HIGH_SURROGATE.store(0, Ordering::Relaxed);
            let _ = RemoveWindowSubclass(hwnd, Some(editor_subclass_proc), EDITOR_SUBCLASS_ID);
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

pub fn set_window_topmost(hwnd_ptr: *mut c_void, topmost: bool) {
    let Some(hwnd) = to_hwnd(hwnd_ptr) else { return };
    unsafe {
        let insert = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(
            hwnd,
            Some(insert),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn is_system_dark_mode() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            None,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut data: u32 = 1;
        let mut data_size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut data_size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && data == 0
    }
}

pub fn open_keyboard_shortcuts_settings() {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:easeofaccess-keyboard"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

pub fn pick_folder_dialog() -> Option<String> {
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let mut opts = dialog.GetOptions().ok()?;
            opts |= FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM;
            dialog.SetOptions(opts).ok()?;
            dialog.SetTitle(w!("选择 Inkcap 截图保存目录")).ok()?;
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let pwstr: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const c_void));
            path
        })();
        if com_ok {
            CoUninitialize();
        }
        result
    }
}

pub fn sync_launch_at_login(enabled: bool) -> Result<(), PlatformError> {
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            None,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| PlatformError::Unsupported(format!("open Run key failed: {e}")))?;

        let res = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| PlatformError::Unsupported(format!("current_exe failed: {e}")))?;
            let quoted = format!("\"{}\"", exe.to_string_lossy());
            let utf16: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2);
            RegSetValueExW(hkey, w!("Inkcap"), None, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| PlatformError::Unsupported(format!("RegSetValueExW failed: {e}")))
        } else {
            let err = RegDeleteValueW(hkey, w!("Inkcap"));
            if err == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                err.ok()
                    .map_err(|e| PlatformError::Unsupported(format!("RegDeleteValueW failed: {e}")))
            }
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

pub fn acquire_single_instance() -> bool {
    if SINGLE_INSTANCE_HANDLE.get().is_some() {
        return true;
    }
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, w!("Local\\InkcapSingleInstance")) else {
            return true;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return false;
        }
        let _ = SINGLE_INSTANCE_HANDLE.set(handle.0 as isize);
        true
    }
}

pub fn signal_recorder_stop(pid: u32) {
    let name: Vec<u16> = format!("Local\\InkcapRecStop_{pid}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        if let Ok(handle) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) {
            let _ = SetEvent(handle);
            let _ = CloseHandle(handle);
        }
    }
}
