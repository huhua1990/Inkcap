use super::Incoming;
use std::{ffi::c_void, time::Instant};
use windows::core::{w, HSTRING};
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, SIZE, WPARAM},
    Graphics::{Dwm::DWMWCP_ROUND, Gdi::*},
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED},
        HiDpi::*,
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
        WindowsAndMessaging::*,
    },
};

const SUMMARY: u16 = 100;
const ACCEPT: u16 = 101;
const REJECT: u16 = IDCANCEL.0 as u16;
const COUNTDOWN: u16 = 102;
const TIMER: usize = 1;
const WIDTH: i32 = 376;
const HEIGHT: i32 = 204;
const SS_OWNERDRAW: u32 = 13;

// Dialog resources require DWORD-aligned controls. Keep native tab navigation,
// accessible names and modal ownership while painting each control ourselves.
#[repr(C, align(4))]
struct Control {
    item: DLGITEMTEMPLATE,
    class: [u16; 2],
    title: u16,
    creation_data_size: u16,
}

#[repr(C, align(4))]
struct Dialog {
    header: DLGTEMPLATE,
    menu: u16,
    class: u16,
    title: u16,
    controls: [Control; 4],
}

fn control(id: u16) -> Control {
    let button = matches!(id, ACCEPT | REJECT);
    Control {
        item: DLGITEMTEMPLATE {
            style: (WS_CHILD | WS_VISIBLE).0
                | if button {
                    WS_TABSTOP.0 | BS_OWNERDRAW as u32
                } else {
                    SS_OWNERDRAW
                },
            id,
            ..Default::default()
        },
        class: [0xffff, if button { 0x80 } else { 0x82 }],
        title: 0,
        creation_data_size: 0,
    }
}

struct Prompt<'a> {
    request: &'a Incoming<'a>,
    owner: Option<HWND>,
    dark: bool,
    background: HBRUSH,
}

impl Drop for Prompt<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.background.into());
        }
    }
}

fn rgb(value: u32) -> COLORREF {
    COLORREF(value.swap_bytes() >> 8)
}

impl Prompt<'_> {
    fn color(&self, light: u32, dark: u32) -> COLORREF {
        rgb(if self.dark { dark } else { light })
    }

    fn remaining(&self) -> u32 {
        self.request
            .deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .ceil() as u32
    }
}

pub(super) fn confirm(request: &Incoming<'_>, owner: Option<*mut c_void>) -> bool {
    let dark = crate::is_system_dark_mode();
    let background = unsafe { CreateSolidBrush(rgb(if dark { 0x262a32 } else { 0xffffff })) };
    if background.is_invalid() {
        return false;
    }
    let owner = owner
        .map(HWND)
        .filter(|&hwnd| unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() });
    let prompt = Prompt {
        request,
        owner,
        dark,
        background,
    };
    let dialog = Dialog {
        header: DLGTEMPLATE {
            style: (WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN).0
                | (DS_MODALFRAME | DS_SETFOREGROUND) as u32,
            cdit: 4,
            cx: 220,
            cy: 120,
            ..Default::default()
        },
        menu: 0,
        class: 0,
        title: 0,
        controls: [
            control(REJECT),
            control(ACCEPT),
            control(SUMMARY),
            control(COUNTDOWN),
        ],
    };
    // The modal call owns the entire lifetime of the dialog and its borrowed prompt.
    unsafe {
        DialogBoxIndirectParamW(
            None,
            std::ptr::from_ref(&dialog).cast(),
            owner,
            Some(dialog_proc),
            LPARAM(std::ptr::from_ref(&prompt) as isize),
        ) == ACCEPT as isize
    }
}

fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

unsafe fn layout(
    hwnd: HWND,
    prompt: &Prompt<'_>,
    suggested: Option<RECT>,
) -> windows::core::Result<()> {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let px = |n| scale(n, dpi);
    let mut frame = RECT {
        right: px(WIDTH),
        bottom: px(HEIGHT),
        ..Default::default()
    };
    AdjustWindowRectExForDpi(
        &mut frame,
        WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32),
        false,
        WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32),
        dpi,
    )?;
    let width = frame.right - frame.left;
    let height = frame.bottom - frame.top;
    let mut anchor = RECT::default();
    let monitor = if let Some(rect) = suggested {
        anchor = rect;
        MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST)
    } else if let Some(owner) = prompt.owner {
        GetWindowRect(owner, &mut anchor)?;
        MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST)
    } else {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let work = info.rcWork;
    if prompt.owner.is_none() && suggested.is_none() {
        anchor = work;
    }
    let x = ((anchor.left + anchor.right - width) / 2)
        .min(work.right - width)
        .max(work.left);
    let y = ((anchor.top + anchor.bottom - height) / 2)
        .min(work.bottom - height)
        .max(work.top);
    SetWindowPos(
        hwnd,
        None,
        x,
        y,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    )?;
    // Moving to the owner's monitor may synchronously trigger WM_DPICHANGED.
    // Its nested layout already positioned the children at the new scale.
    if GetDpiForWindow(hwnd).max(96) != dpi {
        return Ok(());
    }
    for (id, x, y, w, h) in [
        (SUMMARY, 0, 0, WIDTH, 148),
        (COUNTDOWN, 20, 154, 156, 34),
        (REJECT, 188, 154, 80, 34),
        (ACCEPT, 276, 154, 80, 34),
    ] {
        let child = GetDlgItem(Some(hwnd), id as i32)?;
        SetWindowPos(
            child,
            None,
            px(x),
            px(y),
            px(w),
            px(h),
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    let _ = InvalidateRect(Some(hwnd), None, true);
    Ok(())
}

unsafe fn initialize(hwnd: HWND, prompt: &Prompt<'_>) -> windows::core::Result<()> {
    crate::windows::configure_standard_dark_titlebar(hwnd.0);
    crate::windows::window_ext::set_corner_preference(hwnd, DWMWCP_ROUND.0);
    SetWindowTextW(hwnd, w!("Inkcap · 局域网互传"))?;
    SetDlgItemTextW(
        hwnd,
        SUMMARY as i32,
        &HSTRING::from(prompt.request.summary()),
    )?;
    SetDlgItemTextW(hwnd, REJECT as i32, w!("拒绝"))?;
    SetDlgItemTextW(hwnd, ACCEPT as i32, w!("接收"))?;
    layout(hwnd, prompt, None)?;
    let _ = SetFocus(Some(GetDlgItem(Some(hwnd), REJECT as i32)?));
    Ok(())
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp.0);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Prompt<'_>;
    let Some(prompt) = ptr.as_ref() else { return 0 };
    match msg {
        WM_INITDIALOG => {
            if initialize(hwnd, prompt).is_err() || !schedule_tick(hwnd, prompt) {
                let _ = EndDialog(hwnd, 0);
            }
            // Focus is explicitly set to Reject.
            return 0;
        }
        WM_CTLCOLORDLG => return prompt.background.0 as isize,
        WM_DRAWITEM if lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            paint(prompt, item, GetDpiForWindow(hwnd).max(96));
        }
        WM_DPICHANGED if lp.0 != 0 => {
            if layout(hwnd, prompt, Some(*(lp.0 as *const RECT))).is_err() {
                let _ = EndDialog(hwnd, 0);
            }
        }
        WM_COMMAND => {
            let id = wp.0 as u16;
            let accept = GetDlgItem(Some(hwnd), ACCEPT as i32).ok();
            let clicked =
                id == ACCEPT && wp.0 >> 16 == 0 && accept == Some(HWND(lp.0 as *mut c_void));
            let enter = id == IDOK.0 as u16 && accept == Some(GetFocus());
            if (clicked || enter) && prompt.remaining() > 0 {
                let _ = EndDialog(hwnd, ACCEPT as isize);
            } else if id == REJECT || id == IDOK.0 as u16 {
                let _ = EndDialog(hwnd, 0);
            } else {
                return 0;
            }
        }
        WM_TIMER if wp.0 == TIMER => {
            if !schedule_tick(hwnd, prompt) {
                let _ = EndDialog(hwnd, 0);
            }
        }
        WM_CLOSE => {
            let _ = EndDialog(hwnd, 0);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return 0;
        }
        _ => return 0,
    }
    1
}

unsafe fn schedule_tick(hwnd: HWND, prompt: &Prompt<'_>) -> bool {
    let remaining = prompt
        .request
        .deadline
        .saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return false;
    }
    let Ok(label) = GetDlgItem(Some(hwnd), COUNTDOWN as i32) else {
        return false;
    };
    let _ = InvalidateRect(Some(label), None, false);
    // Align updates with the original server deadline, including any time queued.
    let delay = (remaining.as_millis().saturating_sub(1) % 1000 + 1) as u32;
    SetTimer(Some(hwnd), TIMER, delay, None) != 0
}

struct Canvas {
    dc: HDC,
    dpi: u32,
}

impl Canvas {
    fn rect(&self, left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        let px = |n| scale(n, self.dpi);
        RECT {
            left: px(left),
            top: px(top),
            right: px(right),
            bottom: px(bottom),
        }
    }

    unsafe fn rounded(&self, rect: RECT, fill: COLORREF, radius: i32) {
        SelectObject(self.dc, GetStockObject(NULL_PEN));
        SelectObject(self.dc, GetStockObject(DC_BRUSH));
        SetDCBrushColor(self.dc, fill);
        let diameter = scale(radius * 2, self.dpi);
        let _ = RoundRect(
            self.dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter,
            diameter,
        );
    }

    unsafe fn text(
        &self,
        mut rect: RECT,
        value: &str,
        color: COLORREF,
        height: i32,
        style: TextStyle,
    ) {
        let face = match style {
            TextStyle::Icon => w!("Segoe MDL2 Assets"),
            _ => w!("Segoe UI"),
        };
        let weight = if matches!(style, TextStyle::Title | TextStyle::Button) {
            600
        } else {
            400
        };
        let font = CreateFontW(
            -scale(height, self.dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            face,
        );
        let previous = SelectObject(self.dc, font.into());
        let mut flags = DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        match style {
            TextStyle::Button | TextStyle::Icon => flags |= DT_CENTER,
            TextStyle::Size => flags |= DT_RIGHT,
            _ => {}
        }
        let text = if matches!(style, TextStyle::Filename) {
            let width = rect.right - rect.left;
            super::fit_filename(value, |candidate| {
                let mut size = SIZE::default();
                let units: Vec<_> = candidate.encode_utf16().collect();
                GetTextExtentPoint32W(self.dc, &units, &mut size).as_bool() && size.cx <= width
            })
        } else {
            value.to_owned()
        };
        SetTextColor(self.dc, color);
        let mut units: Vec<_> = text.encode_utf16().collect();
        DrawTextW(self.dc, &mut units, &mut rect, flags);
        SelectObject(self.dc, previous);
        let _ = DeleteObject(font.into());
    }
}

#[derive(Clone, Copy)]
enum TextStyle {
    Normal,
    Title,
    Size,
    Icon,
    Button,
    Filename,
}

unsafe fn paint(prompt: &Prompt<'_>, item: &DRAWITEMSTRUCT, dpi: u32) {
    let canvas = Canvas { dc: item.hDC, dpi };
    let dc = item.hDC;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    SetBkMode(dc, TRANSPARENT);
    FillRect(dc, &item.rcItem, prompt.background);
    let ink = prompt.color(0x192339, 0xf3f5fc);
    let muted = prompt.color(0x606b80, 0xb8c1d2);
    let accent = prompt.color(0x1263c9, 0x84bdff);
    let soft = prompt.color(0xedf4ff, 0x253f61);
    let surface = prompt.color(0xf3f6fa, 0x323844);
    match item.CtlID as u16 {
        SUMMARY => {
            let request = prompt.request;
            canvas.text(
                canvas.rect(20, 12, 356, 40),
                "收到新的传输请求",
                ink,
                17,
                TextStyle::Title,
            );
            canvas.rounded(canvas.rect(20, 50, 58, 88), soft, 10);
            canvas.text(
                canvas.rect(20, 50, 58, 88),
                "\u{e7f8}",
                accent,
                20,
                TextStyle::Icon,
            );
            canvas.text(
                canvas.rect(70, 47, 356, 69),
                request.device(),
                ink,
                15,
                TextStyle::Title,
            );
            canvas.text(
                canvas.rect(70, 69, 356, 89),
                &request.ip.to_string(),
                muted,
                13,
                TextStyle::Normal,
            );
            canvas.rounded(canvas.rect(20, 100, 356, 140), surface, 8);
            let icon = match request.kind() {
                "文字" => "\u{e8f2}",
                "图片" => "\u{eb9f}",
                "压缩包" => "\u{e7b8}",
                _ => "\u{e7c3}",
            };
            canvas.text(
                canvas.rect(29, 100, 50, 140),
                icon,
                accent,
                16,
                TextStyle::Icon,
            );
            canvas.text(
                canvas.rect(58, 100, 253, 140),
                request.name,
                ink,
                14,
                TextStyle::Filename,
            );
            canvas.text(
                canvas.rect(258, 100, 344, 140),
                &request.size_label(),
                muted,
                13,
                TextStyle::Size,
            );
        }
        COUNTDOWN => {
            let seconds = prompt.remaining();
            let color = if seconds <= 5 {
                prompt.color(0xbb352d, 0xff9289)
            } else {
                muted
            };
            canvas.text(
                item.rcItem,
                &format!("{seconds} 秒后自动拒绝"),
                color,
                13,
                TextStyle::Normal,
            );
        }
        ACCEPT | REJECT => {
            let accepting = item.CtlID == ACCEPT as u32;
            let down = item.itemState.0 & ODS_SELECTED.0 != 0;
            let fill = match (accepting, down) {
                (true, true) => rgb(0x084ea7),
                (true, false) => rgb(0x1165d4),
                (false, true) => prompt.color(0xe0e6ef, 0x444e60),
                (false, false) => surface,
            };
            canvas.rounded(item.rcItem, fill, 7);
            let (label, color) = if accepting {
                ("接收", rgb(0xffffff))
            } else {
                ("拒绝", ink)
            };
            canvas.text(item.rcItem, label, color, 14, TextStyle::Button);
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                let _ = DrawFocusRect(dc, &canvas.rect(4, 4, 76, 30));
            }
        }
        _ => {}
    }
    let _ = RestoreDC(dc, saved);
}
