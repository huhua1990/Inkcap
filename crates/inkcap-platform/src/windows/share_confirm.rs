use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

const SUMMARY: u16 = 100;
const ACCEPT: u16 = 101;
const TIMER: usize = 1;

// Standard Win32 dialog resources place each control on a DWORD boundary.
// Build the fixed layout in memory so the host needs no resource or manifest.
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
    controls: [Control; 3],
}

struct Prompt {
    summary: HSTRING,
    timeout_ms: u32,
}

pub(super) fn confirm(summary: &str, timeout: Duration) -> bool {
    if summary.contains('\0') {
        return false;
    }
    let prompt = Prompt {
        summary: HSTRING::from(summary.replace("\r\n", "\n").replace('\n', "\r\n")),
        timeout_ms: timeout.as_millis() as u32,
    };
    let button = |id, x, style| Control {
        item: DLGITEMTEMPLATE {
            style: (WS_CHILD | WS_VISIBLE | WS_TABSTOP).0 | style,
            x,
            y: 83,
            cx: 50,
            cy: 15,
            id,
            ..Default::default()
        },
        class: [0xffff, 0x80], // BUTTON
        title: 0,
        creation_data_size: 0,
    };
    let dialog = Dialog {
        header: DLGTEMPLATE {
            style: (WS_CAPTION | WS_SYSMENU).0
                | (DS_CENTER | DS_MODALFRAME | DS_SETFOREGROUND) as u32,
            cdit: 3,
            cx: 240,
            cy: 106,
            ..Default::default()
        },
        menu: 0,
        class: 0,
        title: 0,
        controls: [
            button(IDCANCEL.0 as u16, 126, BS_DEFPUSHBUTTON as u32),
            button(ACCEPT, 182, 0),
            Control {
                item: DLGITEMTEMPLATE {
                    style: (WS_CHILD | WS_VISIBLE | WS_VSCROLL).0
                        | (ES_MULTILINE | ES_READONLY) as u32,
                    x: 8,
                    y: 8,
                    cx: 224,
                    cy: 68,
                    id: SUMMARY,
                    ..Default::default()
                },
                class: [0xffff, 0x81], // EDIT
                title: 0,
                creation_data_size: 0,
            },
        ],
    };
    // The modal call keeps both the template and WM_INITDIALOG data alive.
    unsafe {
        DialogBoxIndirectParamW(
            None,
            std::ptr::from_ref(&dialog).cast(),
            None,
            Some(dialog_proc),
            LPARAM(std::ptr::from_ref(&prompt) as isize),
        ) == ACCEPT as isize
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            let prompt = &*(lp.0 as *const Prompt);
            if SetWindowTextW(hwnd, w!("Inkcap 互传 · 是否接收？")).is_err()
                || SetDlgItemTextW(hwnd, SUMMARY as i32, PCWSTR(prompt.summary.as_ptr())).is_err()
                || SetDlgItemTextW(hwnd, IDCANCEL.0, w!("拒绝")).is_err()
                || SetDlgItemTextW(hwnd, ACCEPT as i32, w!("接收")).is_err()
                || SetTimer(Some(hwnd), TIMER, prompt.timeout_ms, None) == 0
            {
                let _ = EndDialog(hwnd, 0);
            }
            return 1;
        }
        WM_COMMAND if wp.0 == ACCEPT as usize || wp.0 == IDCANCEL.0 as usize => {
            let _ = EndDialog(hwnd, wp.0 as isize);
        }
        WM_TIMER if wp.0 == TIMER => {
            let _ = EndDialog(hwnd, 0);
        }
        WM_CLOSE => {
            let _ = EndDialog(hwnd, 0);
        }
        _ => return 0,
    }
    1
}
