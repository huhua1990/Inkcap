use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::thread;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FillRect, GetMonitorInfoW, InvalidateRect, LineTo, MonitorFromRect, MoveToEx,
    RoundRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, PS_DASH, PS_SOLID, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    PostMessageW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes, SetTimer,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST,
    LWA_ALPHA, LWA_COLORKEY, MSG, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::windows_rec::SharedRecState;

const WM_APP_STOP: u32 = WM_APP + 11;
const TIMER_HUD_TICK: usize = 1;
const TIMER_COUNTDOWN_TICK: usize = 2;
const KEY_TRANSPARENT: COLORREF = COLORREF(0x00FF_00FF); // magenta chroma key

static HUD_CTX: OnceLock<Arc<HudContext>> = OnceLock::new();

struct HudContext {
    state: Arc<SharedRecState>,
    raw_mp4: PathBuf,
    has_audio: bool,
    scale: f64,
    btn_sys: RECT,
    btn_mic: RECT,
    btn_pause: RECT,
    btn_stop: RECT,
}

#[inline]
fn scale_px(logical: i32, scale: f64) -> i32 {
    (logical as f64 * scale).round() as i32
}

/// Place the recording HUD centered on `phys_rect`, clamped inside `work_area` (excluding taskbar).
/// Prefers above `phys_rect`, then below it; for full-screen or tall captures that leave no room
/// outside, docks inside the visible bottom edge of `work_area`.
fn compute_hud_position(
    phys_rect: RECT,
    work_area: RECT,
    hud_w: i32,
    hud_h: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work_area.left + margin;
    let max_x = (work_area.right - hud_w - margin).max(min_x);
    let raw_x = phys_rect.left + ((phys_rect.right - phys_rect.left) - hud_w) / 2;
    let hx = raw_x.clamp(min_x, max_x);

    let min_y = work_area.top + margin;
    let max_y = (work_area.bottom - hud_h - margin).max(min_y);
    let above_y = phys_rect.top - hud_h - margin;
    let below_y = phys_rect.bottom + margin;
    let hy = if above_y >= min_y {
        above_y
    } else if below_y + hud_h <= work_area.bottom - margin {
        below_y
    } else {
        max_y
    };
    (hx, hy.clamp(min_y, max_y))
}

fn loword(v: usize) -> i32 {
    (v & 0xFFFF) as i16 as i32
}

fn hiword(v: usize) -> i32 {
    ((v >> 16) & 0xFFFF) as i16 as i32
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a 3-2-1 countdown centered inside `phys_rect`. Returns `false` if user pressed Esc.
pub fn run_countdown(phys_rect: RECT) -> bool {
    static COUNT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(3);
    static CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    COUNT.store(3, Ordering::SeqCst);
    CANCELLED.store(false, Ordering::SeqCst);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let bg = CreateSolidBrush(COLORREF(0x0022_1E1C));
                FillRect(hdc, &ps.rcPaint, bg);
                let _ = DeleteObject(bg.into());

                let font = CreateFontW(
                    64,
                    0,
                    0,
                    0,
                    700,
                    0,
                    0,
                    0,
                    FONT_CHARSET(1),
                    FONT_OUTPUT_PRECISION(0),
                    FONT_CLIP_PRECISION(0),
                    FONT_QUALITY(5),
                    0,
                    w!("Segoe UI"),
                );
                let old_font = SelectObject(hdc, font.into());
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                let val = COUNT.load(Ordering::Relaxed);
                let mut txt = to_wide(&format!("{val}"));
                let txt_len = txt.len() - 1;
                let mut rc = ps.rcPaint;
                DrawTextW(hdc, &mut txt[..txt_len], &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                let _ = SelectObject(hdc, old_font);
                let _ = DeleteObject(font.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == TIMER_COUNTDOWN_TICK {
                    let prev = COUNT.fetch_sub(1, Ordering::SeqCst);
                    if prev <= 1 {
                        let _ = KillTimer(Some(hwnd), TIMER_COUNTDOWN_TICK);
                        let _ = DestroyWindow(hwnd);
                    } else {
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 == 0x1B {
                    CANCELLED.store(true, Ordering::SeqCst);
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: w!("InkcapRecCountdown"),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let w = 112;
        let h = 112;
        let x = phys_rect.left + ((phys_rect.right - phys_rect.left) - w) / 2;
        let y = phys_rect.top + ((phys_rect.bottom - phys_rect.top) - h) / 2;

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            w!("InkcapRecCountdown"),
            w!(""),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            return true;
        };
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 220, LWA_ALPHA);
        let pref = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(Some(hwnd), TIMER_COUNTDOWN_TICK, 850, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    !CANCELLED.load(Ordering::Relaxed)
}

pub fn run_recording_ui(
    phys_rect: RECT,
    state: Arc<SharedRecState>,
    raw_mp4: PathBuf,
    has_audio: bool,
) {
    let (work_area, scale) = unsafe {
        let hmon = MonitorFromRect(&phys_rect, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            phys_rect
        };
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let s = (dpi_x as f64 / 96.0).clamp(1.0, 4.0);
        (work, s)
    };

    let s = |v: i32| scale_px(v, scale);
    let hud_w = s(if has_audio { 376 } else { 256 });
    let hud_h = s(42);
    let pad_y = s(8);
    let btn_stop = RECT {
        left: hud_w - s(64),
        top: pad_y,
        right: hud_w - s(8),
        bottom: hud_h - pad_y,
    };
    let btn_pause = RECT {
        left: btn_stop.left - s(58),
        top: pad_y,
        right: btn_stop.left - s(6),
        bottom: hud_h - pad_y,
    };
    let btn_mic = RECT {
        left: btn_pause.left - s(56),
        top: pad_y,
        right: btn_pause.left - s(6),
        bottom: hud_h - pad_y,
    };
    let btn_sys = RECT {
        left: btn_mic.left - s(56),
        top: pad_y,
        right: btn_mic.left - s(6),
        bottom: hud_h - pad_y,
    };

    let ctx = Arc::new(HudContext {
        state: state.clone(),
        raw_mp4,
        has_audio,
        scale,
        btn_sys,
        btn_mic,
        btn_pause,
        btn_stop,
    });
    let _ = HUD_CTX.set(ctx);

    unsafe extern "system" fn border_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let key = CreateSolidBrush(KEY_TRANSPARENT);
            FillRect(hdc, &ps.rcPaint, key);
            let _ = DeleteObject(key.into());

            let pen = CreatePen(PS_DASH, 2, COLORREF(0x0030_3BFF)); // #FF3B30 in BGR
            let old_pen = SelectObject(hdc, pen.into());
            let rc = ps.rcPaint;
            let _ = MoveToEx(hdc, rc.left + 1, rc.top + 1, None);
            let _ = LineTo(hdc, rc.right - 2, rc.top + 1);
            let _ = LineTo(hdc, rc.right - 2, rc.bottom - 2);
            let _ = LineTo(hdc, rc.left + 1, rc.bottom - 2);
            let _ = LineTo(hdc, rc.left + 1, rc.top + 1);
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(pen.into());
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe extern "system" fn hud_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                if let Some(ctx) = HUD_CTX.get() {
                    let bg = CreateSolidBrush(COLORREF(0x0024_1F1C));
                    FillRect(hdc, &ps.rcPaint, bg);
                    let _ = DeleteObject(bg.into());

                    let paused = ctx.state.paused.load(Ordering::Relaxed);
                    let secs = ctx.state.media_time_100ns() / 10_000_000;
                    let mb = ctx.state.written_bytes.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0);

                    // Recording status dot
                    let s = |v: i32| scale_px(v, ctx.scale);
                    let dot_brush = CreateSolidBrush(if paused {
                        COLORREF(0x000A_9FFF) // amber
                    } else {
                        COLORREF(0x0030_3BFF) // red
                    });
                    let dot_pen = CreatePen(PS_SOLID, 1, COLORREF(0x0024_1F1C));
                    let op = SelectObject(hdc, dot_pen.into());
                    let ob = SelectObject(hdc, dot_brush.into());
                    let _ = Ellipse(hdc, s(14), s(16), s(24), s(26));
                    let _ = SelectObject(hdc, op);
                    let _ = SelectObject(hdc, ob);
                    let _ = DeleteObject(dot_brush.into());
                    let _ = DeleteObject(dot_pen.into());

                    let font = CreateFontW(
                        s(15),
                        0,
                        0,
                        0,
                        600,
                        0,
                        0,
                        0,
                        FONT_CHARSET(1),
                        FONT_OUTPUT_PRECISION(0),
                        FONT_CLIP_PRECISION(0),
                        FONT_QUALITY(5),
                        0,
                        w!("Segoe UI"),
                    );
                    let of = SelectObject(hdc, font.into());
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    let _ = SetTextColor(hdc, COLORREF(0x00F5_F5F7));

                    let status_str = format!("{:02}:{:02}  ·  {:.1} MB", secs / 60, secs % 60, mb);
                    let mut wide_status = to_wide(&status_str);
                    let status_len = wide_status.len() - 1;
                    let mut trc = RECT {
                        left: s(30),
                        top: 0,
                        right: if ctx.has_audio { ctx.btn_sys.left - s(4) } else { ctx.btn_pause.left - s(4) },
                        bottom: ps.rcPaint.bottom,
                    };
                    DrawTextW(hdc, &mut wide_status[..status_len], &mut trc, DT_VCENTER | DT_SINGLELINE);

                    let corner = s(8);
                    let draw_btn = |r: RECT, label: &str, fill: COLORREF, fg: COLORREF| {
                        let b = CreateSolidBrush(fill);
                        let p = CreatePen(PS_SOLID, 1, fill);
                        let oldp = SelectObject(hdc, p.into());
                        let oldb = SelectObject(hdc, b.into());
                        let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, corner, corner);
                        let _ = SelectObject(hdc, oldp);
                        let _ = SelectObject(hdc, oldb);
                        let _ = DeleteObject(b.into());
                        let _ = DeleteObject(p.into());
                        let _ = SetTextColor(hdc, fg);
                        let mut wl = to_wide(label);
                        let wl_len = wl.len() - 1;
                        let mut rr = r;
                        DrawTextW(hdc, &mut wl[..wl_len], &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    };

                    if ctx.has_audio {
                        let sys_on = ctx.state.sys_audio.load(Ordering::Relaxed);
                        draw_btn(
                            ctx.btn_sys,
                            "系统音",
                            if sys_on { COLORREF(0x00FF_7A00) } else { COLORREF(0x003A_3634) },
                            COLORREF(0x00FF_FFFF),
                        );
                        let mic_on = ctx.state.mic.load(Ordering::Relaxed);
                        draw_btn(
                            ctx.btn_mic,
                            "麦",
                            if mic_on { COLORREF(0x00FF_7A00) } else { COLORREF(0x003A_3634) },
                            COLORREF(0x00FF_FFFF),
                        );
                    }
                    draw_btn(
                        ctx.btn_pause,
                        if paused { "继续" } else { "暂停" },
                        COLORREF(0x003E_3A38),
                        COLORREF(0x00FF_FFFF),
                    );
                    draw_btn(
                        ctx.btn_stop,
                        "停止",
                        COLORREF(0x0030_3BFF),
                        COLORREF(0x00FF_FFFF),
                    );

                    let _ = SelectObject(hdc, of);
                    let _ = DeleteObject(font.into());
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                if let Some(ctx) = HUD_CTX.get() {
                    let x = loword(lparam.0 as usize);
                    let y = hiword(lparam.0 as usize);
                    if pt_in_rect(ctx.btn_stop, x, y) {
                        ctx.state.stop_requested.store(true, Ordering::SeqCst);
                        let _ = DestroyWindow(hwnd);
                    } else if pt_in_rect(ctx.btn_pause, x, y) {
                        ctx.state.toggle_pause();
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    } else if ctx.has_audio && pt_in_rect(ctx.btn_sys, x, y) {
                        let cur = ctx.state.sys_audio.load(Ordering::Relaxed);
                        ctx.state.sys_audio.store(!cur, Ordering::Relaxed);
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    } else if ctx.has_audio && pt_in_rect(ctx.btn_mic, x, y) {
                        let cur = ctx.state.mic.load(Ordering::Relaxed);
                        ctx.state.mic.store(!cur, Ordering::Relaxed);
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == TIMER_HUD_TICK {
                    if let Some(ctx) = HUD_CTX.get() {
                        if let Ok(meta) = fs::metadata(&ctx.raw_mp4) {
                            ctx.state.written_bytes.store(meta.len(), Ordering::Relaxed);
                        }
                        if ctx.state.stop_requested.load(Ordering::Relaxed) {
                            let _ = DestroyWindow(hwnd);
                            return LRESULT(0);
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
                LRESULT(0)
            }
            WM_APP_STOP | WM_CLOSE => {
                if let Some(ctx) = HUD_CTX.get() {
                    ctx.state.stop_requested.store(true, Ordering::SeqCst);
                }
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(Some(hwnd), TIMER_HUD_TICK);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(border_proc),
            hInstance: hinst,
            lpszClassName: w!("InkcapRecBorder"),
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(hud_proc),
            hInstance: hinst,
            lpszClassName: w!("InkcapRecHud"),
            ..Default::default()
        });

        let bw = (phys_rect.right - phys_rect.left) + 6;
        let bh = (phys_rect.bottom - phys_rect.top) + 6;
        let border_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("InkcapRecBorder"),
            w!(""),
            WS_POPUP,
            phys_rect.left - 3,
            phys_rect.top - 3,
            bw,
            bh,
            None,
            None,
            Some(hinst),
            None,
        )
        .ok();
        if let Some(bhwnd) = border_hwnd {
            let _ = SetWindowDisplayAffinity(bhwnd, WDA_EXCLUDEFROMCAPTURE);
            let _ = SetLayeredWindowAttributes(bhwnd, KEY_TRANSPARENT, 255, LWA_COLORKEY);
            let _ = ShowWindow(bhwnd, SW_SHOWNOACTIVATE);
        }

        let margin = s(10);
        let (hx, hy) = compute_hud_position(phys_rect, work_area, hud_w, hud_h, margin);
        let Ok(hud_hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
            w!("InkcapRecHud"),
            w!("Inkcap Recording"),
            WS_POPUP,
            hx,
            hy,
            hud_w,
            hud_h,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            if let Some(b) = border_hwnd {
                let _ = DestroyWindow(b);
            }
            return;
        };

        let _ = SetWindowDisplayAffinity(hud_hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = SetLayeredWindowAttributes(hud_hwnd, COLORREF(0), 238, LWA_ALPHA);
        let pref = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hud_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = SetWindowPos(
            hud_hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        let _ = ShowWindow(hud_hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(Some(hud_hwnd), TIMER_HUD_TICK, 250, None);

        // Listen for cross-process stop signal from `inkcap.exe` (`Local\InkcapRecStop_<pid>`).
        let event_name = to_wide(&format!("Local\\InkcapRecStop_{}", std::process::id()));
        let event_handle = CreateEventW(None, true, false, PCWSTR(event_name.as_ptr())).ok();
        let hud_raw = hud_hwnd.0 as isize;
        let watcher_handle = event_handle.map(|ev| {
            let ev_raw = ev.0 as isize;
            let st_watch = state.clone();
            thread::spawn(move || {
                let ev_h = windows::Win32::Foundation::HANDLE(ev_raw as *mut c_void);
                let _ = WaitForSingleObject(ev_h, INFINITE);
                let was_stopped = st_watch.stop_requested.swap(true, Ordering::SeqCst);
                if !was_stopped {
                    let _ = PostMessageW(Some(HWND(hud_raw as *mut c_void)), WM_APP_STOP, WPARAM(0), LPARAM(0));
                }
            })
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        state.stop_requested.store(true, Ordering::SeqCst);
        if let Some(b) = border_hwnd {
            let _ = DestroyWindow(b);
        }
        // Wake the watcher thread before joining, and close the event handle only after join
        // returns so we never close a handle while WaitForSingleObject is still blocking on it.
        if let Some(ev) = event_handle {
            let _ = SetEvent(ev);
        }
        if let Some(jh) = watcher_handle {
            let _ = jh.join();
        }
        if let Some(ev) = event_handle {
            let _ = CloseHandle(ev);
        }
    }
}
