use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::{ImageFormat, RgbaImage};
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Threading::{
    AttachThreadInput, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardState, MapVirtualKeyExW, SendInput, ToUnicodeEx, INPUT,
    INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    VK_BACK, VK_CONTROL, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_RETURN, VK_RIGHT, VK_RWIN, VK_TAB,
    VK_UP, VK_DOWN, VK_V,
};
use windows::Win32::UI::Shell::{DragQueryFileW, ShellExecuteW, DROPFILES, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, PostThreadMessageW, SetForegroundWindow, SetWindowsHookExW,
    ShowWindow, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, SW_RESTORE, SW_SHOWNORMAL,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN,
    WM_SYSKEYDOWN,
};

use crate::{FrontmostApp, KeyMonitorEvent, PasteboardSnapshot};

const INKCAP_EVENT_TAG: usize = 0x494E_4B43;

struct ClipboardGuard(Option<HWND>);

impl ClipboardGuard {
    fn open() -> Option<Self> {
        Self::acquire(None)
    }

    fn for_write() -> Option<Self> {
        // EmptyClipboard requires a non-null owner for SetClipboardData.
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};
        let owner = unsafe {
            CreateWindowExW(
                Default::default(), w!("STATIC"), w!("Inkcap"), Default::default(),
                0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None,
            ).ok()?
        };
        let guard = Self::acquire(Some(owner));
        if guard.is_none() {
            unsafe { let _ = DestroyWindow(owner); }
        }
        guard
    }

    fn acquire(owner: Option<HWND>) -> Option<Self> {
        for _ in 0..6 {
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Self(owner));
            }
            thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            if let Some(owner) = self.0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(owner);
            }
        }
    }
}

fn png_format_id() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("PNG")) })
}

fn exclude_monitor_format_id() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| unsafe {
        RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
    })
}

fn can_include_history_format_id() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) })
}

fn viewer_ignore_format_id() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")) })
}

pub use crate::pasteboard_change_count;

unsafe fn is_concealed_locked() -> bool {
    if IsClipboardFormatAvailable(exclude_monitor_format_id()).is_ok()
        || IsClipboardFormatAvailable(viewer_ignore_format_id()).is_ok()
    {
        return true;
    }
    let can_hist = can_include_history_format_id();
    if IsClipboardFormatAvailable(can_hist).is_ok() {
        if let Ok(handle) = GetClipboardData(can_hist) {
            let hg = HGLOBAL(handle.0);
            let size = GlobalSize(hg);
            if size >= 4 {
                let ptr = GlobalLock(hg) as *const u32;
                if !ptr.is_null() {
                    let val = *ptr;
                    let _ = GlobalUnlock(hg);
                    if val == 0 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

unsafe fn with_global_bytes<T>(
    format: u32,
    limit: usize,
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    if IsClipboardFormatAvailable(format).is_err() {
        return None;
    }
    let handle = GetClipboardData(format).ok()?;
    let hg = HGLOBAL(handle.0);
    let size = GlobalSize(hg);
    if size == 0 || size > limit || size > isize::MAX as usize {
        return None;
    }
    let ptr = GlobalLock(hg) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let result = read(std::slice::from_raw_parts(ptr, size));
    let _ = GlobalUnlock(hg);
    result
}

unsafe fn read_unicode_text_locked() -> Option<String> {
    with_global_bytes(CF_UNICODETEXT.0 as u32, usize::MAX, |raw| {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&v| v != 0)
            .collect();
        (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
    })
}

unsafe fn read_hdrop_files_locked() -> Option<Vec<String>> {
    if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_err() {
        return None;
    }
    let handle = GetClipboardData(CF_HDROP.0 as u32).ok()?;
    let hdrop = HDROP(handle.0);
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    if count == 0 {
        return None;
    }
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None);
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
        if copied > 0 {
            paths.push(String::from_utf16_lossy(&buf[..copied as usize]));
        }
    }
    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

fn fits_image(w: u32, h: u32, limits: crate::PasteboardLimits) -> bool {
    w > 0
        && h > 0
        && w <= limits.edge
        && h <= limits.edge
        && u64::from(w) * u64::from(h) <= limits.pixels as u64
}

fn read_png(bytes: &[u8], limits: crate::PasteboardLimits) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    fits_image(width, height, limits).then(|| bytes.to_vec())
}

fn dib_to_png(dib: &[u8], limits: crate::PasteboardLimits) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if header_size < 40 || dib.len() < header_size {
        return None;
    }
    let width = i32::from_le_bytes([dib[4], dib[5], dib[6], dib[7]]);
    let raw_height = i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]);
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    if width <= 0 || raw_height == 0 || (bpp != 24 && bpp != 32) {
        return None;
    }
    let top_down = raw_height < 0;
    let w = width as u32;
    let h = raw_height.unsigned_abs();
    let rgba_size = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if !fits_image(w, h, limits) || !matches!(compression, 0 | 3) {
        return None;
    }

    // BI_BITFIELDS (3) adds 12 bytes of channel masks when header_size == 40
    let palette_offset = header_size + if header_size == 40 && compression == 3 { 12 } else { 0 };
    if dib.len() < palette_offset {
        return None;
    }
    let pixels = &dib[palette_offset..];
    let bytes_per_px = (bpp / 8) as usize;
    let src_stride = ((w as usize) * bytes_per_px + 3) & !3;
    if pixels.len() < src_stride.checked_mul(h as usize)? {
        return None;
    }

    let mut rgba = vec![0u8; rgba_size];
    for y in 0..h as usize {
        let src_y = if top_down { y } else { (h as usize) - 1 - y };
        let srow = &pixels[src_y * src_stride..];
        let drow = &mut rgba[y * (w as usize) * 4..(y + 1) * (w as usize) * 4];
        for x in 0..w as usize {
            let b = srow[x * bytes_per_px];
            let g = srow[x * bytes_per_px + 1];
            let r = srow[x * bytes_per_px + 2];
            let a = if bytes_per_px == 4 {
                let av = srow[x * bytes_per_px + 3];
                if av == 0 { 255 } else { av }
            } else {
                255
            };
            drow[x * 4] = r;
            drow[x * 4 + 1] = g;
            drow[x * 4 + 2] = b;
            drow[x * 4 + 3] = a;
        }
    }

    let img = RgbaImage::from_raw(w, h, rgba)?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).ok()?;
    (out.get_ref().len() <= limits.png_bytes).then(|| out.into_inner())
}

pub fn read_pasteboard_snapshot(max_image_bytes: usize) -> PasteboardSnapshot {
    snapshot(crate::PasteboardLimits::history(max_image_bytes))
}

pub(crate) fn snapshot(limits: crate::PasteboardLimits) -> PasteboardSnapshot {
    let Some(_guard) = ClipboardGuard::open() else {
        return PasteboardSnapshot::Empty;
    };
    unsafe {
        if is_concealed_locked() {
            return PasteboardSnapshot::Concealed;
        }
        if let Some(files) = read_hdrop_files_locked() {
            return PasteboardSnapshot::Files(files);
        }
        if let Some(png) = with_global_bytes(png_format_id(), limits.png_bytes, |bytes| {
            read_png(bytes, limits)
        }) {
            return PasteboardSnapshot::ImagePng(png);
        }
        for format in [CF_DIBV5, CF_DIB] {
            if let Some(png) = with_global_bytes(format.0 as u32, limits.raw_bytes, |dib| {
                dib_to_png(dib, limits)
            }) {
                return PasteboardSnapshot::ImagePng(png);
            }
        }
        if let Some(text) = read_unicode_text_locked() {
            if !text.is_empty() {
                return PasteboardSnapshot::Text(text);
            }
        }
    }
    PasteboardSnapshot::Empty
}

pub fn read_pasteboard_text_only() -> Option<String> {
    let _guard = ClipboardGuard::open()?;
    unsafe { read_unicode_text_locked() }
}

unsafe fn alloc_global_copy(bytes: &[u8]) -> Option<HGLOBAL> {
    let hg = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
    let ptr = GlobalLock(hg) as *mut u8;
    if ptr.is_null() {
        let _ = GlobalFree(Some(hg));
        return None;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    let _ = GlobalUnlock(hg);
    Some(hg)
}

// Called with ClipboardGuard held. Allocate before discarding the old
// contents. Ownership transfers to the OS only on successful publication.
fn publish_format(format: u32, bytes: &[u8], clear: bool) -> bool {
    if format == 0 || bytes.is_empty() {
        return false;
    }
    unsafe {
        let Some(hg) = alloc_global_copy(bytes) else {
            return false;
        };
        let handle = windows::Win32::Foundation::HANDLE(hg.0);
        if (clear && EmptyClipboard().is_err()) || SetClipboardData(format, Some(handle)).is_err() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        true
    }
}

pub fn write_pasteboard_text(text: &str) -> i64 {
    let Some(_guard) = ClipboardGuard::for_write() else {
        return -1;
    };
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2) };
    if !publish_format(CF_UNICODETEXT.0 as u32, bytes, true) {
        return -1;
    }
    pasteboard_change_count()
}

pub fn write_pasteboard_png(png_bytes: &[u8]) -> i64 {
    let Some(_guard) = ClipboardGuard::for_write() else {
        return -1;
    };
    let mut published = publish_format(png_format_id(), png_bytes, true);
    // Also write CF_DIB (WeChat/QQ/Office/Paint).
    if let Ok(img) = image::load_from_memory(png_bytes) {
        let rgba = img.to_rgba8();
        let w = rgba.width();
        let h = rgba.height();
        let row_bytes = (w as usize) * 4;
        let mut dib = vec![0u8; 40 + row_bytes * (h as usize)];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize
        dib[4..8].copy_from_slice(&(w as i32).to_le_bytes()); // biWidth
        dib[8..12].copy_from_slice(&(h as i32).to_le_bytes()); // biHeight (bottom-up)
        dib[12..14].copy_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib[14..16].copy_from_slice(&32u16.to_le_bytes()); // biBitCount
        dib[20..24].copy_from_slice(&((row_bytes * h as usize) as u32).to_le_bytes());
        let raw = rgba.as_raw();
        for y in 0..h as usize {
            let src_y = (h as usize) - 1 - y;
            let srow = &raw[src_y * row_bytes..(src_y + 1) * row_bytes];
            let drow = &mut dib[40 + y * row_bytes..40 + (y + 1) * row_bytes];
            for x in 0..w as usize {
                drow[x * 4] = srow[x * 4 + 2];
                drow[x * 4 + 1] = srow[x * 4 + 1];
                drow[x * 4 + 2] = srow[x * 4];
                drow[x * 4 + 3] = srow[x * 4 + 3];
            }
        }
        published |= publish_format(CF_DIB.0 as u32, &dib, !published);
    }
    if !published {
        return -1;
    }
    pasteboard_change_count()
}

pub fn write_pasteboard_files(paths: &[String]) -> i64 {
    let Some(_guard) = ClipboardGuard::for_write() else {
        return -1;
    };
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        if !p.is_empty() {
            wide_list.extend(p.encode_utf16());
            wide_list.push(0);
        }
    }
    if wide_list.is_empty() {
        return -1;
    }
    wide_list.push(0); // double null terminator

    let header_len = std::mem::size_of::<DROPFILES>();
    let mut buf = vec![0u8; header_len + wide_list.len() * 2];
    let header = DROPFILES {
        pFiles: header_len as u32,
        fWide: BOOL(1),
        ..Default::default()
    };
    unsafe {
        std::ptr::copy_nonoverlapping(&header as *const _ as *const u8, buf.as_mut_ptr(), header_len);
        std::ptr::copy_nonoverlapping(
            wide_list.as_ptr() as *const u8,
            buf.as_mut_ptr().add(header_len),
            wide_list.len() * 2,
        );
    }
    if !publish_format(CF_HDROP.0 as u32, &buf, true) {
        return -1;
    }
    pasteboard_change_count()
}

pub fn frontmost_app() -> Option<FrontmostApp> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return Some(FrontmostApp {
                pid: pid as i32,
                name: String::new(),
                bundle_id: String::new(),
            });
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        Some(FrontmostApp {
            pid: pid as i32,
            name,
            bundle_id: full,
        })
    }
}

pub fn activate_app_by_pid(target_pid: i32) -> bool {
    if target_pid <= 0 {
        return false;
    }
    struct SearchCtx {
        target_pid: u32,
        found: Option<HWND>,
    }
    let mut ctx = SearchCtx {
        target_pid: target_pid as u32,
        found: None,
    };
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut SearchCtx) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == ctx.target_pid {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
        let Some(hwnd) = ctx.found else {
            return false;
        };
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let ok = SetForegroundWindow(hwnd).as_bool();
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        ok
    }
}

pub fn open_url_or_path(target: &str) {
    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

pub fn reveal_in_explorer(path: &str) {
    let _ = Command::new("explorer.exe")
        .arg(format!("/select,{path}"))
        .spawn();
}

fn make_key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: INKCAP_EVENT_TAG,
            },
        },
    }
}

pub fn send_paste_ctrl_v() {
    let inputs = [
        make_key_input(VK_CONTROL, false),
        make_key_input(VK_V, false),
        make_key_input(VK_V, true),
        make_key_input(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn send_backspaces(count: usize) {
    for _ in 0..count {
        let inputs = [make_key_input(VK_BACK, false), make_key_input(VK_BACK, true)];
        unsafe {
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        thread::sleep(Duration::from_millis(2));
    }
}

pub fn send_left_arrows(count: usize) {
    for _ in 0..count {
        let inputs = [make_key_input(VK_LEFT, false), make_key_input(VK_LEFT, true)];
        unsafe {
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        thread::sleep(Duration::from_millis(2));
    }
}

// ---------- Global Low-Level Keyboard/Mouse Hook Monitor ----------

type KeyHandler = Box<dyn Fn(KeyMonitorEvent) + Send + Sync + 'static>;

struct MonitorState {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

static MONITOR_STATE: OnceLock<Mutex<Option<MonitorState>>> = OnceLock::new();
static KEY_HANDLER: OnceLock<Mutex<Option<KeyHandler>>> = OnceLock::new();

fn emit_event(evt: KeyMonitorEvent) {
    if let Some(m) = KEY_HANDLER.get() {
        if let Ok(guard) = m.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(evt);
            }
        }
    }
}

unsafe extern "system" fn kb_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && (wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN) {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if kb.dwExtraInfo != INKCAP_EVENT_TAG {
            // Skip if Inkcap itself is foreground.
            let fg = GetForegroundWindow();
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            if fg_pid == std::process::id() {
                emit_event(KeyMonitorEvent::Reset);
                return CallNextHookEx(None, code, wparam, lparam);
            }

            let vk = VIRTUAL_KEY(kb.vkCode as u16);
            if vk == VK_CONTROL || vk == VK_LWIN || vk == VK_RWIN {
                emit_event(KeyMonitorEvent::Reset);
            } else if vk == VK_BACK {
                emit_event(KeyMonitorEvent::Backspace);
            } else if matches!(
                vk,
                VK_RETURN | VK_TAB | VK_ESCAPE | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN
            ) {
                emit_event(KeyMonitorEvent::Reset);
            } else {
                let mut state = [0u8; 256];
                if GetKeyboardState(&mut state).is_ok() {
                    let fg_tid = GetWindowThreadProcessId(fg, None);
                    let layout = GetKeyboardLayout(fg_tid);
                    let scan = MapVirtualKeyExW(kb.vkCode, MAPVK_VK_TO_VSC, Some(layout));
                    let mut buf = [0u16; 8];
                    let written = ToUnicodeEx(kb.vkCode, scan, &state, &mut buf, 0, Some(layout));
                    if written > 0 {
                        let s = String::from_utf16_lossy(&buf[..written as usize]);
                        if !s.is_empty() && !s.chars().any(|c| c.is_control()) {
                            emit_event(KeyMonitorEvent::Chars(s));
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && (wparam.0 as u32 == WM_LBUTTONDOWN || wparam.0 as u32 == WM_RBUTTONDOWN) {
        emit_event(KeyMonitorEvent::Reset);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

use windows::Win32::Foundation::LRESULT;

pub fn start_global_key_monitor(
    handler: impl Fn(KeyMonitorEvent) + Send + Sync + 'static,
) -> bool {
    let handler_lock = KEY_HANDLER.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = handler_lock.lock() {
        *g = Some(Box::new(handler));
    }
    let state_lock = MONITOR_STATE.get_or_init(|| Mutex::new(None));
    let Ok(mut state_guard) = state_lock.lock() else {
        return false;
    };
    if state_guard.is_some() {
        return true;
    }

    let (tx, rx) = std::sync::mpsc::channel::<Option<u32>>();
    let handle = thread::spawn(move || unsafe {
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let kb: Result<HHOOK, _> = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), None, 0);
        let mouse: Result<HHOOK, _> = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0);
        let (Ok(kb_hook), Ok(mouse_hook)) = (kb, mouse) else {
            let _ = tx.send(None);
            return;
        };
        let _ = tx.send(Some(tid));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Hooks fire automatically during message dispatch.
        }
        let _ = UnhookWindowsHookEx(kb_hook);
        let _ = UnhookWindowsHookEx(mouse_hook);
    });

    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Some(tid)) => {
            *state_guard = Some(MonitorState {
                thread_id: tid,
                join: Some(handle),
            });
            true
        }
        _ => {
            let _ = handle.join();
            false
        }
    }
}

pub fn stop_global_key_monitor() {
    if let Some(m) = KEY_HANDLER.get() {
        if let Ok(mut g) = m.lock() {
            *g = None;
        }
    }
    if let Some(state_lock) = MONITOR_STATE.get() {
        if let Ok(mut guard) = state_lock.lock() {
            if let Some(mut st) = guard.take() {
                unsafe {
                    let _ = PostThreadMessageW(st.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
                if let Some(j) = st.join.take() {
                    let _ = j.join();
                }
            }
        }
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn dib_and_png_check_dimensions_before_copying_pixels() {
        let mut dib = [0u8; 48];
        dib[0] = 40;
        dib[4] = 2;
        dib[8] = 1;
        dib[12] = 1;
        dib[14] = 32;
        let mut limits = crate::PasteboardLimits::history(1024);
        let png = dib_to_png(&dib, limits).unwrap();
        assert_eq!(read_png(&png, limits).unwrap(), png);
        limits.pixels = 1;
        assert!(dib_to_png(&dib, limits).is_none());
        assert!(read_png(&png, limits).is_none());
        limits.pixels = 2;
        limits.edge = 1;
        assert!(dib_to_png(&dib, limits).is_none());
        assert!(read_png(&png, limits).is_none());
    }
}
