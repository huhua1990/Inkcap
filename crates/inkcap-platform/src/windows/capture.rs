use std::ffi::c_void;
use std::path::Path;
use std::time::{Duration, Instant};

use inkcap_core::{DisplayFrame, MmapFrameBuffer, Rect, WindowRect};
use windows::core::{Interface, BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIResource,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTPUT_DESC,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GdiFlush, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFOEXW, SRCCOPY,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetPhysicalCursorPos, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

use crate::PlatformError;

const DXGI_WAIT_BUDGET: Duration = Duration::from_millis(16);

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub phys_rect: RECT,
    pub scale_factor: f64,
}

impl MonitorInfo {
    pub fn physical_width(&self) -> u32 {
        (self.phys_rect.right - self.phys_rect.left).max(1) as u32
    }

    pub fn physical_height(&self) -> u32 {
        (self.phys_rect.bottom - self.phys_rect.top).max(1) as u32
    }

    pub fn logical_rect(&self) -> Rect {
        Rect::new(
            self.phys_rect.left as f64 / self.scale_factor,
            self.phys_rect.top as f64 / self.scale_factor,
            self.physical_width() as f64 / self.scale_factor,
            self.physical_height() as f64 / self.scale_factor,
        )
    }
}

fn stable_monitor_id(device_name: &str, hmon: HMONITOR) -> u32 {
    if device_name.is_empty() {
        return (hmon.0 as usize & 0xFFFF_FFFF) as u32;
    }
    // FNV-1a 32-bit hash of Win32 device name (e.g. `\\.\DISPLAY1`) so IDs stay consistent across processes.
    let mut hash: u32 = 0x811C_9DC5;
    for b in device_name.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    if hash == 0 {
        1
    } else {
        hash
    }
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut list: Vec<MonitorInfo> = Vec::new();
    unsafe extern "system" fn callback(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<MonitorInfo>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            let scale = (dpi_x as f64 / 96.0).clamp(1.0, 4.0);
            let name = wide_to_string(&info.szDevice);
            let id = stable_monitor_id(&name, hmon);
            out.push(MonitorInfo {
                id,
                name: if name.is_empty() {
                    format!("Display {}", out.len() + 1)
                } else {
                    name
                },
                phys_rect: info.monitorInfo.rcMonitor,
                scale_factor: scale,
            });
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    list
}

pub fn capture_all_displays() -> Result<Vec<DisplayFrame>, PlatformError> {
    let monitors = enumerate_monitors();
    if monitors.is_empty() {
        return Err(PlatformError::Capture("no displays detected".into()));
    }

    // Share one refresh interval of DXGI waiting across all displays. A
    // monitor with no fresh frame still has the synchronous GDI fallback.
    let deadline = Instant::now() + DXGI_WAIT_BUDGET;
    monitors.iter().map(|mon| capture_monitor(mon, deadline)).collect()
}

pub(super) fn capture_display_by_id(display_id: u32) -> Result<DisplayFrame, PlatformError> {
    let monitor = enumerate_monitors()
        .into_iter()
        .find(|m| m.id == display_id)
        .ok_or_else(|| PlatformError::Capture(format!("display {display_id} unavailable")))?;
    capture_monitor(&monitor, Instant::now() + DXGI_WAIT_BUDGET)
}

pub(super) fn capture_display_under_cursor() -> Result<DisplayFrame, PlatformError> {
    let monitors = enumerate_monitors();
    let mut point = POINT::default();
    let cursor = unsafe { GetPhysicalCursorPos(&mut point) }
        .ok()
        .map(|_| point);
    let at_point = |p: POINT| {
        monitors.iter().find(|m| {
            let r = m.phys_rect;
            (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
        })
    };
    let monitor = cursor
        .and_then(at_point)
        // The Windows virtual desktop places the primary monitor at (0, 0).
        .or_else(|| at_point(POINT::default()))
        .ok_or_else(|| PlatformError::Capture("no displays detected".into()))?;
    capture_monitor(monitor, Instant::now() + DXGI_WAIT_BUDGET)
}

/// DXGI Desktop Duplication, with transparent GDI `BitBlt` fallback.
fn capture_monitor(mon: &MonitorInfo, deadline: Instant) -> Result<DisplayFrame, PlatformError> {
    let buffer = capture_monitor_dxgi(mon, deadline)
        .or_else(|_| capture_monitor_gdi(mon))
        .map_err(PlatformError::Capture)?;
    Ok(DisplayFrame {
        id: mon.id,
        name: mon.name.clone(),
        logical_rect: mon.logical_rect(),
        physical_width: mon.physical_width(),
        physical_height: mon.physical_height(),
        scale_factor: mon.scale_factor,
        buffer,
    })
}

fn capture_monitor_dxgi(mon: &MonitorInfo, deadline: Instant) -> Result<MmapFrameBuffer, String> {
    unsafe {
        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1: {e}"))?;

        let mut target_adapter: Option<IDXGIAdapter1> = None;
        let mut target_output: Option<IDXGIOutput1> = None;
        let mut ai = 0u32;
        'outer: loop {
            let Ok(adapter) = factory.EnumAdapters1(ai) else {
                break;
            };
            ai += 1;
            let mut oi = 0u32;
            loop {
                let Ok(output) = adapter.EnumOutputs(oi) else {
                    break;
                };
                oi += 1;
                let desc: DXGI_OUTPUT_DESC = match output.GetDesc() {
                    Ok(d) => d,
                    Err(_) => continue,
                };
                // Desktop Duplication returns an unrotated surface. Let GDI handle rotation.
                if desc.Rotation == DXGI_MODE_ROTATION_IDENTITY
                    && desc.DesktopCoordinates.left == mon.phys_rect.left
                    && desc.DesktopCoordinates.top == mon.phys_rect.top
                    && desc.DesktopCoordinates.right == mon.phys_rect.right
                    && desc.DesktopCoordinates.bottom == mon.phys_rect.bottom
                {
                    if let Ok(out1) = output.cast::<IDXGIOutput1>() {
                        target_adapter = Some(adapter);
                        target_output = Some(out1);
                        break 'outer;
                    }
                }
            }
        }

        let (adapter, output1) = match (target_adapter, target_output) {
            (Some(a), Some(o)) => (a, o),
            _ => return Err("DXGI output not matched".into()),
        };

        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN, // Required when explicitly selecting the output's adapter.
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let device = device.ok_or_else(|| "missing D3D11 device".to_string())?;
        let context = context.ok_or_else(|| "missing D3D11 context".to_string())?;

        let dupl = output1
            .DuplicateOutput(&device)
            .map_err(|e| format!("DuplicateOutput: {e}"))?;

        let mut resource: Option<IDXGIResource> = None;
        let mut acquired = false;
        for _ in 0..5 {
            let mut frame_info = Default::default();
            resource = None;
            let wait_ms = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            match dupl.AcquireNextFrame(wait_ms, &mut frame_info, &mut resource) {
                Ok(()) => {
                    // On first acquisition or pointer-only updates, DXGI may return S_OK with
                    // LastPresentTime == 0 and an uninitialized zero surface. Release and retry
                    // so we never copy a black frame or mask the GDI fallback.
                    if frame_info.LastPresentTime == 0 {
                        resource = None;
                        let _ = dupl.ReleaseFrame();
                        continue;
                    }
                    acquired = true;
                    break;
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => break,
                Err(e) => return Err(format!("AcquireNextFrame: {e}")),
            }
        }
        if !acquired {
            return Err("AcquireNextFrame produced no desktop image update".into());
        }

        let result = (|| -> Result<MmapFrameBuffer, String> {
            let res = resource.ok_or_else(|| "null DXGI resource".to_string())?;
            let src_tex: ID3D11Texture2D = res
                .cast()
                .map_err(|e| format!("cast ID3D11Texture2D: {e}"))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            src_tex.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Err(format!("unsupported DXGI format: {:?}", desc.Format));
            }
            let pw = desc.Width;
            let ph = desc.Height;
            if pw != mon.physical_width() || ph != mon.physical_height() {
                return Err("rotated/mismatched DXGI dimensions".into());
            }

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: pw,
                Height: ph,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: desc.SampleDesc,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(|e| format!("CreateTexture2D staging: {e}"))?;
            let staging = staging.ok_or_else(|| "null staging texture".to_string())?;

            context.CopyResource(&staging, &src_tex);
            let mut frame_buf = MmapFrameBuffer::allocate(pw, ph, mon.scale_factor)?;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Map staging: {e}"))?;

            let src_ptr = mapped.pData as *const u8;
            let src_pitch = mapped.RowPitch as usize;
            let dst = frame_buf.as_mut_slice();
            let row_bytes = (pw as usize) * 4;

            for y in 0..ph as usize {
                let srow = std::slice::from_raw_parts(src_ptr.add(y * src_pitch), row_bytes);
                let drow = &mut dst[y * row_bytes..(y + 1) * row_bytes];
                bgra_to_rgba_row(srow, drow);
            }

            context.Unmap(&staging, 0);
            Ok(frame_buf)
        })();

        let _ = dupl.ReleaseFrame();
        result
    }
}

fn capture_monitor_gdi(mon: &MonitorInfo) -> Result<MmapFrameBuffer, String> {
    let mut buffer = MmapFrameBuffer::allocate(
        mon.physical_width(),
        mon.physical_height(),
        mon.scale_factor,
    )?;
    capture_region_gdi(mon.phys_rect, buffer.as_mut_slice())?;
    Ok(buffer)
}

fn capture_region_gdi(rect: RECT, rgba: &mut [u8]) -> Result<(), String> {
    let pw = rect.right - rect.left;
    let ph = rect.bottom - rect.top;
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err("GetDC(None) failed".into());
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return Err("CreateCompatibleDC failed".into());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pw,
                biHeight: -ph, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return Err(format!("CreateDIBSection failed: {e}"));
            }
        };
        if bits.is_null() {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return Err("CreateDIBSection returned null bits".into());
        }

        let old_obj = SelectObject(mem_dc, bitmap.into());
        if old_obj.is_invalid() {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return Err("SelectObject failed".into());
        }
        let blit_res = BitBlt(
            mem_dc,
            0,
            0,
            pw,
            ph,
            Some(screen_dc),
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
        let frame_res = if blit_res.is_ok() && GdiFlush().as_bool() {
            let src =
                std::slice::from_raw_parts(bits as *const u8, (pw as usize) * (ph as usize) * 4);
            bgra_to_rgba_row(src, rgba);
            Ok(())
        } else {
            Err("BitBlt failed".into())
        };

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        frame_res
    }
}

#[inline]
fn bgra_to_rgba_row(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = 255;
    }
}

fn process_name_for_pid(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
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
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }
}

fn rect_intersection(a: RECT, b: RECT) -> Option<RECT> {
    let rect = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

fn rect_overlap_area(a: RECT, b: RECT) -> i64 {
    rect_intersection(a, b)
        .map(|r| (r.right - r.left) as i64 * (r.bottom - r.top) as i64)
        .unwrap_or(0)
}

fn visible_window(hwnd: HWND, my_pid: u32) -> Option<(u32, RECT)> {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return None;
    }
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return None;
    }

    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == my_pid {
        return None;
    }

    // Skip cloaked UWP/virtual-desktop windows.
    let mut cloaked: u32 = 0;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloaked != 0 {
        return None;
    }

    let mut rect = RECT::default();
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
    }

    let pw = rect.right - rect.left;
    let ph = rect.bottom - rect.top;
    if pw < 24 || ph < 24 {
        return None;
    }
    Some((pid, rect))
}

fn active_window_rect() -> Option<RECT> {
    let foreground = unsafe { GetForegroundWindow() };
    if let Some((_, rect)) = visible_window(foreground, std::process::id()) {
        return Some(rect);
    }

    // A tray menu or an Inkcap window may temporarily own focus.
    unsafe extern "system" fn first_visible(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if let Some((_, rect)) = visible_window(hwnd, std::process::id()) {
            unsafe { *(lparam.0 as *mut Option<RECT>) = Some(rect) };
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut result = None;
    unsafe {
        let _ = EnumWindows(Some(first_visible), LPARAM(&mut result as *mut _ as isize));
    }
    result
}

pub(super) fn capture_active_window() -> Result<(Vec<u8>, u32, u32, f64), PlatformError> {
    let window =
        active_window_rect().ok_or_else(|| PlatformError::WindowEnum("no active window".into()))?;
    let monitors = enumerate_monitors();
    // Stay in physical coordinates across DPI boundaries. Clip offscreen edges before allocating.
    let rect = monitors
        .iter()
        .filter_map(|m| rect_intersection(window, m.phys_rect))
        .reduce(|a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .ok_or_else(|| PlatformError::Capture("active window is offscreen".into()))?;
    let scale = window_scale(window, &monitors);
    let width = (rect.right - rect.left) as u32;
    let height = (rect.bottom - rect.top) as u32;
    let mut rgba = vec![0; width as usize * height as usize * 4];
    capture_region_gdi(rect, &mut rgba).map_err(PlatformError::Capture)?;
    Ok((rgba, width, height, scale))
}

// Use the display with the largest overlap for windows spanning multiple DPI settings.
fn window_scale(rect: RECT, monitors: &[MonitorInfo]) -> f64 {
    monitors
        .iter()
        .max_by_key(|m| rect_overlap_area(rect, m.phys_rect))
        .map(|m| m.scale_factor)
        .unwrap_or(1.0)
}

/// Enumerate visible top-level windows in Z-order using `DWMWA_EXTENDED_FRAME_BOUNDS`
/// so hover snapping matches the visible frame without invisible Win10/11 drop shadow margins.
pub fn list_visible_windows() -> Result<Vec<WindowRect>, PlatformError> {
    enumerate_windows(enumerate_monitors())
}

pub(super) fn snap_windows() -> Result<Vec<WindowRect>, PlatformError> {
    // Keep physical coordinates until the overlay knows which monitor
    // contains the pointer. A single window can span different DPI scales.
    enumerate_windows(Vec::new())
}

fn enumerate_windows(monitors: Vec<MonitorInfo>) -> Result<Vec<WindowRect>, PlatformError> {
    struct EnumCtx {
        my_pid: u32,
        monitors: Vec<MonitorInfo>,
        out: Vec<WindowRect>,
    }

    let mut ctx = EnumCtx {
        my_pid: std::process::id(),
        monitors,
        out: Vec::new(),
    };

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
        let Some((pid, rect)) = visible_window(hwnd, ctx.my_pid) else {
            return BOOL(1);
        };
        let pw = rect.right - rect.left;
        let ph = rect.bottom - rect.top;

        let scale = window_scale(rect, &ctx.monitors);

        let title_len = unsafe { GetWindowTextLengthW(hwnd) };
        let title = if title_len > 0 {
            let mut buf = vec![0u16; title_len as usize + 1];
            let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
            String::from_utf16_lossy(&buf[..copied.max(0) as usize])
        } else {
            String::new()
        };

        let app_name = process_name_for_pid(pid);
        ctx.out.push(WindowRect {
            id: (hwnd.0 as usize & 0xFFFF_FFFF) as u32,
            title,
            app_name,
            rect: Rect::new(
                rect.left as f64 / scale,
                rect.top as f64 / scale,
                pw as f64 / scale,
                ph as f64 / scale,
            ),
        });
        BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut ctx as *mut _ as isize));
    }
    Ok(ctx.out)
}
