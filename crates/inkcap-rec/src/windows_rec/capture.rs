use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{Interface, BOOL};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use crate::windows_rec::encoder::MfEncoder;
use crate::windows_rec::SharedRecState;
use crate::CliOptions;

pub struct MonitorMatch {
    pub hmon: HMONITOR,
    pub phys_rect: RECT,
    pub scale: f64,
}

fn stable_monitor_id(device_name: &str, hmon: HMONITOR) -> u32 {
    if device_name.is_empty() {
        return (hmon.0 as usize & 0xFFFF_FFFF) as u32;
    }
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

fn find_monitor(display_id: u32, global_rect: (f64, f64, f64, f64), scale_hint: f64) -> Option<MonitorMatch> {
    let mut mons: Vec<(u32, MonitorMatch)> = Vec::new();
    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<(u32, MonitorMatch)>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            let scale = (dpi_x as f64 / 96.0).clamp(1.0, 4.0);
            let id = stable_monitor_id(&wide_to_string(&info.szDevice), hmon);
            out.push((
                id,
                MonitorMatch {
                    hmon,
                    phys_rect: info.monitorInfo.rcMonitor,
                    scale,
                },
            ));
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut mons as *mut _ as isize));
    }
    if display_id != 0 {
        if let Some((_, m)) = mons.iter().find(|(id, _)| *id == display_id) {
            return Some(MonitorMatch {
                hmon: m.hmon,
                phys_rect: m.phys_rect,
                scale: m.scale,
            });
        }
    }
    let gx = (global_rect.0 * scale_hint).round() as i32;
    let gy = (global_rect.1 * scale_hint).round() as i32;
    mons.into_iter()
        .map(|(_, m)| m)
        .find(|m| {
            gx >= m.phys_rect.left
                && gx < m.phys_rect.right
                && gy >= m.phys_rect.top
                && gy < m.phys_rect.bottom
        })
        .or_else(|| {
            // Fall back to first monitor
            let mut first: Option<MonitorMatch> = None;
            unsafe extern "system" fn cb_first(
                hmon: HMONITOR,
                _hdc: HDC,
                _rc: *mut RECT,
                lparam: LPARAM,
            ) -> BOOL {
                let out = unsafe { &mut *(lparam.0 as *mut Option<MonitorMatch>) };
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
                    let mut dpi_x = 96u32;
                    let mut dpi_y = 96u32;
                    let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
                    *out = Some(MonitorMatch {
                        hmon,
                        phys_rect: info.monitorInfo.rcMonitor,
                        scale: (dpi_x as f64 / 96.0).clamp(1.0, 4.0),
                    });
                    return BOOL(0);
                }
                BOOL(1)
            }
            unsafe {
                let _ = EnumDisplayMonitors(None, None, Some(cb_first), LPARAM(&mut first as *mut _ as isize));
            }
            first
        })
}

pub fn resolve_capture_phys_rect(opts: &CliOptions) -> RECT {
    if let Some(mon) = find_monitor(opts.display_id, opts.global_rect, opts.scale) {
        let s = mon.scale;
        let left = mon.phys_rect.left + (opts.region.0 * s).round() as i32;
        let top = mon.phys_rect.top + (opts.region.1 * s).round() as i32;
        let right = (left + (opts.region.2 * s).round().max(16.0) as i32).min(mon.phys_rect.right);
        let bottom = (top + (opts.region.3 * s).round().max(16.0) as i32).min(mon.phys_rect.bottom);
        RECT {
            left,
            top,
            right: right.max(left + 16),
            bottom: bottom.max(top + 16),
        }
    } else {
        let s = opts.scale.max(1.0);
        let left = (opts.global_rect.0 * s).round() as i32;
        let top = (opts.global_rect.1 * s).round() as i32;
        RECT {
            left,
            top,
            right: left + (opts.global_rect.2 * s).round().max(16.0) as i32,
            bottom: top + (opts.global_rect.3 * s).round().max(16.0) as i32,
        }
    }
}

pub struct WgcCaptureHandle {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
}

impl WgcCaptureHandle {
    pub fn stop(self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

pub fn start_wgc_capture(
    opts: &CliOptions,
    phys_rect: RECT,
    out_w: u32,
    out_h: u32,
    state: Arc<SharedRecState>,
    encoder: Arc<Mutex<MfEncoder>>,
) -> Result<WgcCaptureHandle, String> {
    unsafe {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let d3d_device = device.ok_or_else(|| "missing D3D11Device".to_string())?;
        let d3d_context = context.ok_or_else(|| "missing D3D11Context".to_string())?;

        let dxgi_device: IDXGIDevice = d3d_device
            .cast()
            .map_err(|e| format!("cast IDXGIDevice: {e}"))?;
        let inspectable = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)
            .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice: {e}"))?;
        let winrt_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| format!("cast IDirect3DDevice: {e}"))?;

        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("IGraphicsCaptureItemInterop: {e}"))?;

        let is_window_capture = opts.window_id != 0;
        let (item, crop_box) = if is_window_capture {
            let hwnd = HWND(opts.window_id as usize as *mut _);
            let item: GraphicsCaptureItem = interop
                .CreateForWindow(hwnd)
                .or_else(|_| {
                    let mon = find_monitor(opts.display_id, opts.global_rect, opts.scale)
                        .ok_or_else(|| "no monitor".to_string())?;
                    interop
                        .CreateForMonitor(mon.hmon)
                        .map_err(|e| format!("CreateForMonitor: {e}"))
                })?;
            (item, None)
        } else {
            let mon = find_monitor(opts.display_id, opts.global_rect, opts.scale)
                .ok_or_else(|| "no monitor found".to_string())?;
            let item: GraphicsCaptureItem = interop
                .CreateForMonitor(mon.hmon)
                .map_err(|e| format!("CreateForMonitor: {e}"))?;
            let bx = D3D11_BOX {
                left: (phys_rect.left - mon.phys_rect.left).max(0) as u32,
                top: (phys_rect.top - mon.phys_rect.top).max(0) as u32,
                front: 0,
                right: (phys_rect.right - mon.phys_rect.left).max(16) as u32,
                bottom: (phys_rect.bottom - mon.phys_rect.top).max(16) as u32,
                back: 1,
            };
            (item, Some(bx))
        };

        let size = item.Size().map_err(|e| format!("item.Size: {e}"))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(|e| format!("CreateFreeThreaded: {e}"))?;

        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| format!("CreateCaptureSession: {e}"))?;
        let _ = session.SetIsCursorCaptureEnabled(opts.show_cursor);
        // Disable yellow capture border on Windows 11 (best effort; ignored on older Win10).
        let _ = session.SetIsBorderRequired(false);

        let min_interval = Duration::from_secs_f64(1.0 / opts.fps.clamp(12, 60) as f64);
        let min_interval_100ns = (min_interval.as_nanos() / 100) as i64;
        let last_emit = Arc::new(std::sync::atomic::AtomicI64::new(-min_interval_100ns));
        let staging_cell: Arc<Mutex<Option<(u32, u32, ID3D11Texture2D)>>> =
            Arc::new(Mutex::new(None));
        let scale_buf_cell: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));

        let st_cb = state.clone();
        let enc_cb = encoder.clone();
        let dev_cb = d3d_device.clone();
        let ctx_cb = d3d_context.clone();
        let last_cb = last_emit.clone();
        let staging_cb = staging_cell.clone();
        let scale_cb = scale_buf_cell.clone();

        pool.FrameArrived(&TypedEventHandler::<Direct3D11CaptureFramePool, _>::new(
            move |pool_ref, _| {
                if st_cb.stop_requested.load(Ordering::Relaxed)
                    || st_cb.paused.load(Ordering::Relaxed)
                {
                    if let Some(p) = pool_ref.as_ref() {
                        let _ = p.TryGetNextFrame().and_then(|f| f.Close());
                    }
                    return Ok(());
                }
                let Some(p) = pool_ref.as_ref() else {
                    return Ok(());
                };
                let Ok(frame) = p.TryGetNextFrame() else {
                    return Ok(());
                };

                let ts = st_cb.media_time_100ns();
                let prev = last_cb.load(Ordering::Relaxed);
                if ts - prev < min_interval_100ns {
                    let _ = frame.Close();
                    return Ok(());
                }
                last_cb.store(ts, Ordering::Relaxed);

                if let Ok(surface) = frame.Surface() {
                    if let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() {
                        if let Ok(src_tex) = access.GetInterface::<ID3D11Texture2D>() {
                            let mut desc = D3D11_TEXTURE2D_DESC::default();
                            src_tex.GetDesc(&mut desc);
                            let (bx, cw, ch) = match crop_box {
                                Some(b) => {
                                    let left = b.left.min(desc.Width.saturating_sub(1));
                                    let top = b.top.min(desc.Height.saturating_sub(1));
                                    let right = b.right.min(desc.Width).max(left + 1);
                                    let bottom = b.bottom.min(desc.Height).max(top + 1);
                                    (
                                        D3D11_BOX {
                                            left,
                                            top,
                                            front: 0,
                                            right,
                                            bottom,
                                            back: 1,
                                        },
                                        right - left,
                                        bottom - top,
                                    )
                                }
                                None => (
                                    D3D11_BOX {
                                        left: 0,
                                        top: 0,
                                        front: 0,
                                        right: desc.Width,
                                        bottom: desc.Height,
                                        back: 1,
                                    },
                                    desc.Width,
                                    desc.Height,
                                ),
                            };

                            if let Ok(mut sg) = staging_cb.lock() {
                                let need_new = sg
                                    .as_ref()
                                    .map_or(true, |(w, h, _)| *w != cw || *h != ch);
                                if need_new {
                                    let sdesc = D3D11_TEXTURE2D_DESC {
                                        Width: cw,
                                        Height: ch,
                                        MipLevels: 1,
                                        ArraySize: 1,
                                        Format: desc.Format,
                                        SampleDesc: desc.SampleDesc,
                                        Usage: D3D11_USAGE_STAGING,
                                        BindFlags: 0,
                                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                                        MiscFlags: 0,
                                    };
                                    let mut tex: Option<ID3D11Texture2D> = None;
                                    if dev_cb.CreateTexture2D(&sdesc, None, Some(&mut tex)).is_ok()
                                    {
                                        if let Some(t) = tex {
                                            *sg = Some((cw, ch, t));
                                        }
                                    }
                                }

                                if let Some((_, _, ref staging_tex)) = *sg {
                                    ctx_cb.CopySubresourceRegion(
                                        staging_tex,
                                        0,
                                        0,
                                        0,
                                        0,
                                        &src_tex,
                                        0,
                                        Some(&bx),
                                    );
                                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                                    if ctx_cb
                                        .Map(staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                                        .is_ok()
                                    {
                                        let src_ptr = mapped.pData as *const u8;
                                        let pitch = mapped.RowPitch as usize;
                                        if let Ok(mut out_buf) = scale_cb.lock() {
                                            scale_bgra_nearest(
                                                src_ptr,
                                                cw,
                                                ch,
                                                pitch,
                                                out_w,
                                                out_h,
                                                &mut out_buf,
                                            );
                                            if let Ok(mut enc) = enc_cb.lock() {
                                                let _ = enc.write_video_bgra(&out_buf, ts);
                                            }
                                        }
                                        ctx_cb.Unmap(staging_tex, 0);
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = frame.Close();
                Ok(())
            },
        ))
        .map_err(|e| format!("FrameArrived: {e}"))?;

        session
            .StartCapture()
            .map_err(|e| format!("StartCapture: {e}"))?;

        Ok(WgcCaptureHandle { session, pool })
    }
}

unsafe fn scale_bgra_nearest(
    src_ptr: *const u8,
    sw: u32,
    sh: u32,
    src_pitch: usize,
    dw: u32,
    dh: u32,
    dst: &mut Vec<u8>,
) {
    let needed = (dw as usize) * (dh as usize) * 4;
    if dst.len() != needed {
        dst.resize(needed, 0);
    }
    if sw == dw && sh == dh {
        let row_bytes = (dw as usize) * 4;
        for y in 0..dh as usize {
            std::ptr::copy_nonoverlapping(
                src_ptr.add(y * src_pitch),
                dst.as_mut_ptr().add(y * row_bytes),
                row_bytes,
            );
        }
        return;
    }

    let row_bytes = (dw as usize) * 4;
    for y in 0..dh {
        let sy = ((y as u64 * sh as u64) / dh as u64).min(sh.saturating_sub(1) as u64) as usize;
        let srow = std::slice::from_raw_parts(src_ptr.add(sy * src_pitch), (sw as usize) * 4);
        let drow = &mut dst[y as usize * row_bytes..(y as usize + 1) * row_bytes];
        for x in 0..dw {
            let sx = ((x as u64 * sw as u64) / dw as u64).min(sw.saturating_sub(1) as u64) as usize;
            let si = sx * 4;
            let di = x as usize * 4;
            drow[di..di + 4].copy_from_slice(&srow[si..si + 4]);
        }
    }
}
