use std::ffi::c_void;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Local;
use gif::{Encoder as GifEncoder, Frame as GifFrame, Repeat};
use windows::core::{w, BOOL, HSTRING};
use windows::Win32::Foundation::{GlobalFree, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, StretchDIBits,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, PAINTSTRUCT,
    PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter, IMFSourceReader,
    MFCreateAttributes, MFCreateMediaType, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFVideoFormat_RGB32,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::System::Variant::VT_I8;
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    KillTimer, PostQuitMessage, RegisterClassW, SetTimer, ShowWindow, TranslateMessage, MSG,
    SW_SHOW, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_SYSMENU,
};

use crate::windows_rec::is_system_dark_mode;
use crate::CliOptions;

const TIMER_PLAYBACK: usize = 7;

struct TrimState {
    raw_mp4: PathBuf,
    save_dir: PathBuf,
    filename_prefix: String,
    copy_after_save: bool,
    duration: f64,
    trim_start: f64,
    trim_end: f64,
    playhead: f64,
    playing: bool,
    format_gif: bool,
    dark: bool,
    preview_bgra: Vec<u8>,
    preview_w: u32,
    preview_h: u32,
    drag_mode: u8, // 0=none, 1=left, 2=right, 3=scrub
    timeline_rc: RECT,
    btn_play: RECT,
    btn_mp4: RECT,
    btn_gif: RECT,
    btn_discard: RECT,
    btn_copy: RECT,
    btn_save: RECT,
    #[cfg(feature = "lan-share")]
    btn_share: Option<RECT>,
}

static TRIM_CTX: Mutex<Option<TrimState>> = Mutex::new(None);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pt_in(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn loword(v: usize) -> i32 {
    (v & 0xFFFF) as i16 as i32
}

fn hiword(v: usize) -> i32 {
    ((v >> 16) & 0xFFFF) as i16 as i32
}

pub fn run_trim_modal(
    raw_mp4: &Path,
    vid_w: u32,
    vid_h: u32,
    duration_sec: f64,
    opts: &CliOptions,
) -> bool {
    let dark = is_system_dark_mode();
    let max_prev_w = 720.0;
    let max_prev_h = 460.0;
    let aspect = (vid_w.max(1) as f64) / (vid_h.max(1) as f64);
    let mut prev_w = max_prev_w;
    let mut prev_h = prev_w / aspect;
    if prev_h > max_prev_h {
        prev_h = max_prev_h;
        prev_w = prev_h * aspect;
    }
    let prev_w_i = prev_w.round().max(460.0) as i32;
    let prev_h_i = prev_h.round().max(260.0) as i32;
    let win_w = prev_w_i + 32;
    #[cfg(feature = "lan-share")]
    let win_w = if opts.lan_share { win_w.max(560) } else { win_w };
    let win_h = prev_h_i + 150;

    let (init_bgra, iw, ih) = decode_frame_bgra(raw_mp4, 0.0).unwrap_or_else(|| (Vec::new(), vid_w, vid_h));

    if let Ok(mut guard) = TRIM_CTX.lock() {
        *guard = Some(TrimState {
            raw_mp4: raw_mp4.to_path_buf(),
            save_dir: opts.save_dir.clone(),
            filename_prefix: opts.filename_prefix.clone(),
            copy_after_save: opts.copy_after_save,
            duration: duration_sec.max(0.2),
            trim_start: 0.0,
            trim_end: duration_sec.max(0.2),
            playhead: 0.0,
            playing: false,
            format_gif: opts.format_gif,
            dark,
            preview_bgra: init_bgra,
            preview_w: iw,
            preview_h: ih,
            drag_mode: 0,
            timeline_rc: RECT::default(),
            btn_play: RECT::default(),
            btn_mp4: RECT::default(),
            btn_gif: RECT::default(),
            btn_discard: RECT::default(),
            btn_copy: RECT::default(),
            btn_save: RECT::default(),
            #[cfg(feature = "lan-share")]
            btn_share: opts.lan_share.then(RECT::default),
        });
    }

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
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                if let Ok(mut guard) = TRIM_CTX.lock() {
                    if let Some(st) = guard.as_mut() {
                        layout_and_paint(hdc, client, st);
                    }
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let x = loword(lparam.0 as usize);
                let y = hiword(lparam.0 as usize);
                let mut close_now = false;
                let mut failure = None;
                if let Ok(mut guard) = TRIM_CTX.lock() {
                    if let Some(st) = guard.as_mut() {
                        #[cfg(feature = "lan-share")]
                        if st.btn_share.is_some_and(|rect| pt_in(rect, x, y)) {
                            use std::io::Write;
                            close_now = export_output(st, ExportAction::Share)
                                .and_then(|path| {
                                    let mut stdout = std::io::stdout().lock();
                                    write!(stdout, "INKCAP_SHARE:{}\0", path.display())
                                        .and_then(|_| stdout.flush())
                                        .map_err(|err| err.to_string())
                                })
                                .is_ok();
                            if !close_now {
                                failure = Some(w!("导出或发送失败，请重试。"));
                            }
                        }
                        if pt_in(st.btn_play, x, y) {
                            st.playing = !st.playing;
                            if st.playing {
                                unsafe {
                                    let _ = SetTimer(Some(hwnd), TIMER_PLAYBACK, 100, None);
                                }
                            } else {
                                unsafe {
                                    let _ = KillTimer(Some(hwnd), TIMER_PLAYBACK);
                                }
                            }
                        } else if pt_in(st.btn_mp4, x, y) {
                            st.format_gif = false;
                        } else if pt_in(st.btn_gif, x, y) {
                            st.format_gif = true;
                        } else if pt_in(st.btn_discard, x, y) {
                            close_now = true;
                        } else if pt_in(st.btn_copy, x, y) || pt_in(st.btn_save, x, y) {
                            let copy = pt_in(st.btn_copy, x, y);
                            let action = if copy { ExportAction::Copy } else { ExportAction::Save };
                            match export_output(st, action) {
                                Ok(path) => {
                                    close_now = true;
                                    if (copy || st.copy_after_save) && !copy_file_to_clipboard(hwnd, &path) {
                                        if copy {
                                            let _ = fs::remove_file(path);
                                            close_now = false;
                                            failure = Some(w!("复制失败，请稍后重试。"));
                                        } else {
                                            failure = Some(w!("文件已保存，但未能复制到剪贴板。"));
                                        }
                                    }
                                }
                                Err(error) => {
                                    eprintln!("Export failed: {error}");
                                    failure = Some(w!("导出失败，已保留原片和裁剪范围。请检查磁盘空间及保存目录后重试。"));
                                }
                            }
                        } else if pt_in(st.timeline_rc, x, y) {
                            let tw = (st.timeline_rc.right - st.timeline_rc.left).max(1) as f64;
                            let lx = st.timeline_rc.left + ((st.trim_start / st.duration) * tw) as i32;
                            let rx = st.timeline_rc.left + ((st.trim_end / st.duration) * tw) as i32;
                            if (x - lx).abs() <= 10 {
                                st.drag_mode = 1;
                            } else if (x - rx).abs() <= 10 {
                                st.drag_mode = 2;
                            } else {
                                st.drag_mode = 3;
                                scrub_to(st, x);
                            }
                        }
                    }
                }
                // A modal message pumps window events. Release TRIM_CTX first.
                if let Some(message) = failure {
                    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
                    let _ = MessageBoxW(Some(hwnd), message, w!("Inkcap — 快速裁剪"), MB_ICONERROR);
                }
                if close_now {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                } else {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = loword(lparam.0 as usize);
                if let Ok(mut guard) = TRIM_CTX.lock() {
                    if let Some(st) = guard.as_mut() {
                        if st.drag_mode != 0 {
                            let tw = (st.timeline_rc.right - st.timeline_rc.left).max(1) as f64;
                            let ratio = ((x - st.timeline_rc.left) as f64 / tw).clamp(0.0, 1.0);
                            let t = ratio * st.duration;
                            match st.drag_mode {
                                1 => {
                                    st.trim_start = t.min(st.trim_end - 0.15).max(0.0);
                                    st.playhead = st.trim_start;
                                }
                                2 => {
                                    st.trim_end = t.max(st.trim_start + 0.15).min(st.duration);
                                    st.playhead = st.trim_end;
                                }
                                _ => {
                                    st.playhead = t.clamp(st.trim_start, st.trim_end);
                                }
                            }
                            if let Some((b, w, h)) = decode_frame_bgra(&st.raw_mp4, st.playhead) {
                                st.preview_bgra = b;
                                st.preview_w = w;
                                st.preview_h = h;
                            }
                            unsafe {
                                let _ = InvalidateRect(Some(hwnd), None, false);
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Ok(mut guard) = TRIM_CTX.lock() {
                    if let Some(st) = guard.as_mut() {
                        st.drag_mode = 0;
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == TIMER_PLAYBACK {
                    if let Ok(mut guard) = TRIM_CTX.lock() {
                        if let Some(st) = guard.as_mut() {
                            if st.playing {
                                st.playhead += 0.1;
                                if st.playhead >= st.trim_end {
                                    st.playhead = st.trim_start;
                                }
                                if let Some((b, w, h)) = decode_frame_bgra(&st.raw_mp4, st.playhead) {
                                    st.preview_bgra = b;
                                    st.preview_w = w;
                                    st.preview_h = h;
                                }
                                unsafe {
                                    let _ = InvalidateRect(Some(hwnd), None, false);
                                }
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 == 0x1B {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_PLAYBACK);
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: w!("InkcapTrimModal"),
            ..Default::default()
        });
        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            w!("InkcapTrimModal"),
            w!("Inkcap — 快速裁剪"),
            WS_CAPTION | WS_SYSMENU,
            160,
            120,
            win_w + 16,
            win_h + 38,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            return false;
        };
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let pref = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return false,
                0 => break,
                _ => {}
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Ok(mut guard) = TRIM_CTX.lock() {
        *guard = None;
    }
    true
}

fn scrub_to(st: &mut TrimState, x: i32) {
    let tw = (st.timeline_rc.right - st.timeline_rc.left).max(1) as f64;
    let ratio = ((x - st.timeline_rc.left) as f64 / tw).clamp(0.0, 1.0);
    st.playhead = (ratio * st.duration).clamp(st.trim_start, st.trim_end);
    if let Some((b, w, h)) = decode_frame_bgra(&st.raw_mp4, st.playhead) {
        st.preview_bgra = b;
        st.preview_w = w;
        st.preview_h = h;
    }
}

unsafe fn layout_and_paint(hdc: windows::Win32::Graphics::Gdi::HDC, client: RECT, st: &mut TrimState) {
    let bg_col = if st.dark { COLORREF(0x0023_1F1E) } else { COLORREF(0x00F8_F8FA) };
    let text_col = if st.dark { COLORREF(0x00F5_F5F7) } else { COLORREF(0x001D_1D1F) };
    let muted_col = if st.dark { COLORREF(0x009D_9898) } else { COLORREF(0x0073_6E6E) };
    let soft_bg = if st.dark { COLORREF(0x0034_302E) } else { COLORREF(0x00EB_E8E6) };

    let bg = CreateSolidBrush(bg_col);
    FillRect(hdc, &client, bg);
    let _ = DeleteObject(bg.into());

    let cw = client.right - client.left;
    let ch = client.bottom - client.top;
    let pad = 16;
    let prev_rect = RECT {
        left: pad,
        top: pad,
        right: cw - pad,
        bottom: ch - 118,
    };

    if !st.preview_bgra.is_empty() && st.preview_w > 0 && st.preview_h > 0 {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: st.preview_w as i32,
                biHeight: -(st.preview_h as i32), // top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let _ = StretchDIBits(
            hdc,
            prev_rect.left,
            prev_rect.top,
            prev_rect.right - prev_rect.left,
            prev_rect.bottom - prev_rect.top,
            0,
            0,
            st.preview_w as i32,
            st.preview_h as i32,
            Some(st.preview_bgra.as_ptr() as *const c_void),
            &bmi,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }

    // Timeline bar
    let tl_top = prev_rect.bottom + 14;
    st.btn_play = RECT { left: pad, top: tl_top, right: pad + 54, bottom: tl_top + 28 };
    st.timeline_rc = RECT { left: pad + 64, top: tl_top + 2, right: cw - pad, bottom: tl_top + 26 };

    let track_bg = CreateSolidBrush(soft_bg);
    FillRect(hdc, &st.timeline_rc, track_bg);
    let _ = DeleteObject(track_bg.into());

    let tw = (st.timeline_rc.right - st.timeline_rc.left).max(1) as f64;
    let lx = st.timeline_rc.left + ((st.trim_start / st.duration) * tw) as i32;
    let rx = st.timeline_rc.left + ((st.trim_end / st.duration) * tw) as i32;
    let px = st.timeline_rc.left + ((st.playhead / st.duration) * tw) as i32;

    let sel_brush = CreateSolidBrush(COLORREF(0x00FF_840A));
    FillRect(
        hdc,
        &RECT {
            left: lx,
            top: st.timeline_rc.top,
            right: rx.max(lx + 4),
            bottom: st.timeline_rc.bottom,
        },
        sel_brush,
    );
    let _ = DeleteObject(sel_brush.into());

    // Left / Right handles & playhead
    let handle_brush = CreateSolidBrush(COLORREF(0x00FF_FFFF));
    FillRect(hdc, &RECT { left: lx - 3, top: st.timeline_rc.top - 2, right: lx + 3, bottom: st.timeline_rc.bottom + 2 }, handle_brush);
    FillRect(hdc, &RECT { left: rx - 3, top: st.timeline_rc.top - 2, right: rx + 3, bottom: st.timeline_rc.bottom + 2 }, handle_brush);
    let _ = DeleteObject(handle_brush.into());

    let ph_brush = CreateSolidBrush(COLORREF(0x0030_3BFF));
    FillRect(hdc, &RECT { left: px - 1, top: st.timeline_rc.top - 3, right: px + 2, bottom: st.timeline_rc.bottom + 3 }, ph_brush);
    let _ = DeleteObject(ph_brush.into());

    let font = CreateFontW(
        14,
        0,
        0,
        0,
        500,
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

    let draw_btn = |r: RECT, label: &str, fill: COLORREF, fg: COLORREF| {
        let b = CreateSolidBrush(fill);
        let p = CreatePen(PS_SOLID, 1, fill);
        let op = SelectObject(hdc, p.into());
        let ob = SelectObject(hdc, b.into());
        let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, 7, 7);
        let _ = SelectObject(hdc, op);
        let _ = SelectObject(hdc, ob);
        let _ = DeleteObject(b.into());
        let _ = DeleteObject(p.into());
        let _ = SetTextColor(hdc, fg);
        let mut wl = to_wide(label);
        let wl_len = wl.len() - 1;
        let mut rr = r;
        DrawTextW(hdc, &mut wl[..wl_len], &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    };

    draw_btn(st.btn_play, if st.playing { "暂停" } else { "播放" }, soft_bg, text_col);

    // Info row
    let info_y = tl_top + 36;
    let clip_len = (st.trim_end - st.trim_start).max(0.0);
    let est_mb = fs::metadata(&st.raw_mp4)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
        * (clip_len / st.duration).clamp(0.05, 1.0);
    let info_txt = if st.format_gif {
        format!("{:.1}s – {:.1}s ({:.1}s) · GIF 12fps 去重", st.trim_start, st.trim_end, clip_len)
    } else {
        format!("{:.1}s – {:.1}s ({:.1}s) · 约 {:.1} MB", st.trim_start, st.trim_end, clip_len, est_mb)
    };
    let _ = SetTextColor(hdc, muted_col);
    let mut winfo = to_wide(&info_txt);
    let winfo_len = winfo.len() - 1;
    let mut irc = RECT { left: pad, top: info_y, right: cw - pad, bottom: info_y + 20 };
    DrawTextW(hdc, &mut winfo[..winfo_len], &mut irc, DT_VCENTER | DT_SINGLELINE);

    // Bottom action bar
    let by = ch - 46;
    st.btn_mp4 = RECT { left: pad, top: by, right: pad + 62, bottom: by + 30 };
    st.btn_gif = RECT { left: pad + 68, top: by, right: pad + 130, bottom: by + 30 };
    st.btn_save = RECT { left: cw - pad - 96, top: by, right: cw - pad, bottom: by + 30 };
    st.btn_copy = RECT { left: st.btn_save.left - 90, top: by, right: st.btn_save.left - 8, bottom: by + 30 };
    st.btn_discard = RECT { left: st.btn_copy.left - 70, top: by, right: st.btn_copy.left - 8, bottom: by + 30 };

    let accent = COLORREF(0x00FF_7A00);
    draw_btn(st.btn_mp4, "MP4", if !st.format_gif { accent } else { soft_bg }, if !st.format_gif { COLORREF(0x00FF_FFFF) } else { text_col });
    draw_btn(st.btn_gif, "GIF", if st.format_gif { accent } else { soft_bg }, if st.format_gif { COLORREF(0x00FF_FFFF) } else { text_col });
    #[cfg(feature = "lan-share")]
    if let Some(rect) = &mut st.btn_share {
        *rect = RECT { left: st.btn_discard.left - 100, top: by, right: st.btn_discard.left - 8, bottom: by + 30 };
        draw_btn(*rect, "局域网发送", soft_bg, text_col);
    }
    draw_btn(st.btn_discard, "丢弃", soft_bg, text_col);
    draw_btn(st.btn_copy, "复制文件", soft_bg, text_col);
    draw_btn(st.btn_save, "保存退出", accent, COLORREF(0x00FF_FFFF));

    let _ = SelectObject(hdc, of);
    let _ = DeleteObject(font.into());
}

fn create_rgb32_reader(path: &Path) -> Option<(IMFSourceReader, u32, u32)> {
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        let attrs = attrs?;
        let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        let url = HSTRING::from(path.to_string_lossy().as_ref());
        let reader = MFCreateSourceReaderFromURL(&url, &attrs).ok()?;

        let out_type: IMFMediaType = MFCreateMediaType().ok()?;
        out_type
            .SetGUID(&windows::Win32::Media::MediaFoundation::MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .ok()?;
        out_type
            .SetGUID(&windows::Win32::Media::MediaFoundation::MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .ok()?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &out_type)
            .ok()?;

        let cur = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .ok()?;
        let frame_size = cur
            .GetUINT64(&windows::Win32::Media::MediaFoundation::MF_MT_FRAME_SIZE)
            .ok()?;
        let w = (frame_size >> 32) as u32;
        let h = (frame_size & 0xFFFF_FFFF) as u32;
        Some((reader, w.max(1), h.max(1)))
    }
}

fn make_i8_propvariant(val: i64) -> PROPVARIANT {
    let mut pv = PROPVARIANT::default();
    unsafe {
        (*pv.Anonymous.Anonymous).vt = VT_I8;
        (*pv.Anonymous.Anonymous).Anonymous.hVal = val;
    }
    pv
}

fn decode_frame_bgra(path: &Path, time_sec: f64) -> Option<(Vec<u8>, u32, u32)> {
    let (reader, w, h) = create_rgb32_reader(path)?;
    unsafe {
        let pos = make_i8_propvariant((time_sec.max(0.0) * 10_000_000.0) as i64);
        let _ = reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &pos);

        let mut flags = 0u32;
        let mut sample: Option<IMFSample> = None;
        reader
            .ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
            .ok()?;
        let sample = sample?;
        let buf: IMFMediaBuffer = sample.ConvertToContiguousBuffer().ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        buf.Lock(&mut ptr, None, Some(&mut len)).ok()?;
        let need = (w as usize) * (h as usize) * 4;
        let take = (len as usize).min(need);
        let mut out = vec![0u8; need];
        std::ptr::copy_nonoverlapping(ptr, out.as_mut_ptr(), take);
        let _ = buf.Unlock();
        Some((out, w, h))
    }
}

enum ExportAction {
    Copy,
    Save,
    #[cfg(feature = "lan-share")]
    Share,
}

fn export_output(st: &TrimState, action: ExportAction) -> Result<PathBuf, String> {
    let ext = if st.format_gif { "gif" } else { "mp4" };
    let ts = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dir = if matches!(action, ExportAction::Copy) {
        std::env::temp_dir().join("inkcap-rec-cache")
    } else {
        st.save_dir.clone()
    };
    let stem = format!("{}-{ts}", st.filename_prefix);
    crate::export_recording(&dir, &stem, ext, |path| {
        if st.format_gif {
            export_gif(&st.raw_mp4, path, st.trim_start, st.trim_end)
        } else if st.trim_start == 0.0 && st.trim_end == st.duration {
            fs::copy(&st.raw_mp4, path).map(|_| ()).map_err(|e| e.to_string())
        } else {
            // Never substitute the original when the user selected a shorter clip.
            export_trimmed_mp4(&st.raw_mp4, path, st.trim_start, st.trim_end)
        }
    })
}

fn read_clip_sample(
    reader: &IMFSourceReader,
    stream: u32,
    start: i64,
    end: i64,
) -> Result<Option<(i64, IMFSample)>, String> {
    loop {
        let mut flags = 0;
        let mut ts = 0;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut ts),
                Some(&mut sample),
            )
        }
        .map_err(|e| format!("read sample: {e}"))?;
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err("media reader failed".into());
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || ts >= end {
            return Ok(None);
        }
        // Seeking can land on a keyframe before the selection.
        if ts >= start {
            if let Some(sample) = sample {
                return Ok(Some((ts, sample)));
            }
        }
    }
}

fn export_trimmed_mp4(src: &Path, dst: &Path, start_sec: f64, end_sec: f64) -> Result<(), String> {
    unsafe {
        let src_url = HSTRING::from(src.to_string_lossy().as_ref());
        let reader = MFCreateSourceReaderFromURL(&src_url, None)
            .map_err(|e| format!("reader: {e}"))?;
        let dst_url = HSTRING::from(dst.to_string_lossy().as_ref());
        let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(&dst_url, None, None)
            .map_err(|e| format!("writer: {e}"))?;

        let vid_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let native_vid = reader
            .GetNativeMediaType(vid_idx, 0)
            .map_err(|e| format!("native vid type: {e}"))?;
        // A compressed frame may depend on discarded frames. Decode through
        // the seek point so the encoder starts a fresh GOP at the first kept frame.
        let input = if start_sec > 0.0 {
            use windows::Win32::Media::MediaFoundation::{
                MFVideoFormat_NV12, MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_SUBTYPE,
            };
            let decoded = MFCreateMediaType().map_err(|e| e.to_string())?;
            decoded.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .and_then(|_| decoded.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12))
                .and_then(|_| reader.SetCurrentMediaType(vid_idx, None, &decoded))
                .map_err(|e| format!("decode video: {e}"))?;
            native_vid.DeleteItem(&MF_MT_MPEG_SEQUENCE_HEADER).map_err(|e| e.to_string())?;
            reader.GetCurrentMediaType(vid_idx).map_err(|e| e.to_string())?
        } else {
            native_vid.clone()
        };
        let out_vid = writer
            .AddStream(&native_vid)
            .map_err(|e| format!("add vid stream: {e}"))?;
        writer
            .SetInputMediaType(out_vid, &input, None)
            .map_err(|e| format!("set vid input: {e}"))?;
        // Inkcap records at most one AAC stream. Preserve its original timing.
        use windows::Win32::Media::MediaFoundation::{
            MF_E_INVALIDSTREAMNUMBER, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
        };
        let aud_idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let out_audio = match reader.GetNativeMediaType(aud_idx, 0) {
            Ok(audio) => {
                let output = writer.AddStream(&audio).map_err(|e| format!("audio stream: {e}"))?;
                writer.SetInputMediaType(output, &audio, None)
                    .map_err(|e| format!("audio input: {e}"))?;
                Some(output)
            }
            Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => None,
            Err(e) => return Err(format!("audio type: {e}")),
        };
        writer
            .BeginWriting()
            .map_err(|e| format!("begin writing: {e}"))?;

        let start_100ns = (start_sec.max(0.0) * 10_000_000.0) as i64;
        let end_100ns = (end_sec.max(start_sec + 0.1) * 10_000_000.0) as i64;
        let pos = make_i8_propvariant(start_100ns);
        reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &pos)
            .map_err(|e| format!("seek video: {e}"))?;

        let next = |stream| read_clip_sample(&reader, stream, start_100ns, end_100ns);
        let mut video = next(vid_idx)?;
        if video.is_none() {
            return Err("no video frames in selection".into());
        }
        let mut audio = out_audio.map(|_| next(aud_idx)).transpose()?.flatten();
        let write = |output, ts: i64, sample: &IMFSample| -> Result<(), String> {
            sample.SetSampleTime(ts - start_100ns).map_err(|e| format!("timestamp: {e}"))?;
            writer.WriteSample(output, sample).map_err(|e| format!("write sample: {e}"))
        };
        // Keep at most one pending sample per stream, including the audio tail.
        while video.is_some() || audio.is_some() {
            if let (Some(output), Some((ts, sample))) = (out_audio, &audio) {
                if video.as_ref().map_or(true, |(time, _)| ts <= time) {
                    write(output, *ts, sample)?;
                    audio = next(aud_idx)?;
                    continue;
                }
            }
            if let Some((time, sample)) = video.take() {
                write(out_vid, time, &sample)?;
                video = next(vid_idx)?;
            }
        }
        writer.Finalize().map_err(|e| format!("finalize: {e}"))
    }
}

fn mean_frame_diff(a: &[u8], b: &[u8], w: u32, h: u32) -> f64 {
    if a.len() != b.len() || w == 0 || h == 0 {
        return 255.0;
    }
    let sx = (w / 32).max(1) as usize;
    let sy = (h / 32).max(1) as usize;
    let mut sum: u64 = 0;
    let mut cnt: u64 = 0;
    let stride = (w as usize) * 4;
    for y in (0..h as usize).step_by(sy) {
        let row = y * stride;
        for x in (0..w as usize).step_by(sx) {
            let o = row + x * 4;
            sum += (a[o] as i32 - b[o] as i32).unsigned_abs() as u64;
            sum += (a[o + 1] as i32 - b[o + 1] as i32).unsigned_abs() as u64;
            sum += (a[o + 2] as i32 - b[o + 2] as i32).unsigned_abs() as u64;
            cnt += 3;
        }
    }
    if cnt == 0 { 255.0 } else { sum as f64 / cnt as f64 }
}

/// Convert a real time span in seconds into one or more GIF frame delays (centiseconds),
/// accumulating fractional rounding residual so total duration stays accurate across many frames.
fn split_delay_cs(span_sec: f64, remainder_cs: &mut f64, min_cs: u16) -> Vec<u16> {
    const MAX_CHUNK_CS: u64 = 60_000;
    let exact_cs = span_sec.max(0.0) * 100.0 + *remainder_cs;
    let mut total = (exact_cs.round() as i64).max(i64::from(min_cs)) as u64;
    *remainder_cs = exact_cs - total as f64;
    let mut out = Vec::new();
    while total > MAX_CHUNK_CS {
        out.push(MAX_CHUNK_CS as u16);
        total -= MAX_CHUNK_CS;
    }
    if total > 0 {
        out.push(total as u16);
    }
    out
}

fn write_gif_span(
    enc: &mut GifEncoder<File>,
    gw: u16,
    gh: u16,
    rgba: &mut [u8],
    span_sec: f64,
    remainder_cs: &mut f64,
) -> Result<(), String> {
    let delays = split_delay_cs(span_sec, remainder_cs, 2);
    if delays.len() == 1 {
        let mut frame = GifFrame::from_rgba_speed(gw, gh, rgba, 12);
        frame.delay = delays[0];
        enc.write_frame(&frame).map_err(|e| format!("write GIF: {e}"))?;
    } else {
        for delay in delays {
            let mut copy = rgba.to_vec();
            let mut frame = GifFrame::from_rgba_speed(gw, gh, &mut copy, 12);
            frame.delay = delay;
            enc.write_frame(&frame).map_err(|e| format!("write GIF: {e}"))?;
        }
    }
    Ok(())
}

fn export_gif(src: &Path, dst: &Path, start_sec: f64, end_sec: f64) -> Result<(), String> {
    let (reader, w, h) = create_rgb32_reader(src).ok_or_else(|| "open reader for GIF failed".to_string())?;
    let max_edge = 800.0;
    let scale = (max_edge / (w.max(h) as f64)).min(1.0);
    let gw = ((w as f64 * scale).round() as u32).max(16);
    let gh = ((h as f64 * scale).round() as u32).max(16);

    let file = File::create(dst).map_err(|e| format!("create gif: {e}"))?;
    let mut enc = GifEncoder::new(file, gw as u16, gh as u16, &[])
        .map_err(|e| format!("gif encoder: {e}"))?;
    enc.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;

    let target_step = 1.0 / 12.0; // 12 fps sampling grid
    let start_100ns = (start_sec.max(0.0) * 10_000_000.0) as i64;
    let end_100ns = (end_sec.max(start_sec + 0.1) * 10_000_000.0) as i64;
    unsafe {
        let pos = make_i8_propvariant(start_100ns);
        reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &pos)
            .map_err(|e| format!("seek GIF: {e}"))?;
    }

    let mut next_sample_t = start_sec;
    let mut prev_rgba: Option<Vec<u8>> = None;
    let mut prev_start_sec = start_sec;
    let mut remainder_cs = 0.0f64;

    while let Some((ts, s)) = read_clip_sample(&reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, start_100ns, end_100ns)? {
        let sec = ts as f64 / 10_000_000.0;
        if prev_rgba.is_some() && sec + 0.005 < next_sample_t {
            continue;
        }
        // Advance on a fixed 12fps grid to avoid drifting with source frame cadence.
        while next_sample_t <= sec + 0.005 {
            next_sample_t += target_step;
        }

        let buf = unsafe { s.ConvertToContiguousBuffer() }.map_err(|e| e.to_string())?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        unsafe { buf.Lock(&mut ptr, None, Some(&mut len)) }.map_err(|e| e.to_string())?;
        if ptr.is_null() || u64::from(len) < u64::from(w) * u64::from(h) * 4 {
            unsafe { buf.Unlock() }.map_err(|e| e.to_string())?;
            return Err("incomplete GIF frame".into());
        }
        let mut rgba = vec![0u8; (gw as usize) * (gh as usize) * 4];
        let src_slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        let src_stride = (w as usize) * 4;
        for y in 0..gh as usize {
            let sy = (y * h as usize) / gh as usize;
            for x in 0..gw as usize {
                let sx = (x * w as usize) / gw as usize;
                let si = sy * src_stride + sx * 4;
                let di = (y * gw as usize + x) * 4;
                if si + 3 < src_slice.len() {
                    rgba[di] = src_slice[si + 2];
                    rgba[di + 1] = src_slice[si + 1];
                    rgba[di + 2] = src_slice[si];
                    rgba[di + 3] = 255;
                }
            }
        }
        unsafe { buf.Unlock() }.map_err(|e| e.to_string())?;

        // Deduplicate near-identical static frames while preserving their real elapsed duration.
        if let Some(ref mut prev) = prev_rgba {
            if mean_frame_diff(prev, &rgba, gw, gh) < 1.8 {
                continue;
            }
            let span = (sec - prev_start_sec).max(0.0);
            write_gif_span(&mut enc, gw as u16, gh as u16, prev, span, &mut remainder_cs)?;
            prev_rgba = Some(rgba);
            prev_start_sec = sec;
        } else {
            prev_rgba = Some(rgba);
            prev_start_sec = start_sec.min(sec);
        }
    }

    if let Some(mut last) = prev_rgba {
        let span = (end_sec - prev_start_sec).max(target_step);
        write_gif_span(&mut enc, gw as u16, gh as u16, &mut last, span, &mut remainder_cs)?;
    } else {
        return Err("no GIF frames in selection".into());
    }
    enc.into_inner().map_err(|e| format!("finalize GIF: {e}"))?;
    Ok(())
}

fn copy_file_to_clipboard(hwnd: HWND, path: &Path) -> bool {
    let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    wide.push(0);
    wide.push(0);
    let header_len = std::mem::size_of::<DROPFILES>();
    let mut buf = vec![0u8; header_len + wide.len() * 2];
    let header = DROPFILES {
        pFiles: header_len as u32,
        fWide: BOOL(1),
        ..Default::default()
    };
    unsafe {
        std::ptr::copy_nonoverlapping(&header as *const _ as *const u8, buf.as_mut_ptr(), header_len);
        std::ptr::copy_nonoverlapping(
            wide.as_ptr() as *const u8,
            buf.as_mut_ptr().add(header_len),
            wide.len() * 2,
        );
        let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, buf.len()) else {
            return false;
        };
        let ptr = GlobalLock(hg) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        std::ptr::copy_nonoverlapping(buf.as_ptr(), ptr, buf.len());
        let _ = GlobalUnlock(hg);
        let result = OpenClipboard(Some(hwnd)).and_then(|_| {
            let result = EmptyClipboard().and_then(|_| {
                SetClipboardData(CF_HDROP.0 as u32, Some(windows::Win32::Foundation::HANDLE(hg.0)))
            });
            let _ = CloseClipboard();
            result
        });
        if result.is_err() {
            let _ = GlobalFree(Some(hg));
        }
        result.is_ok()
    }
}
