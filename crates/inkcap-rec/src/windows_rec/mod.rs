//! Pure Win32 + WGC + D3D11 + MediaFoundation + WASAPI recording & trim pipeline.

mod audio;
mod capture;
mod encoder;
mod overlay_ui;
mod trim_modal;

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};
use windows::core::w;

use crate::CliOptions;

pub struct SharedRecState {
    pub paused: AtomicBool,
    pub sys_audio: AtomicBool,
    pub mic: AtomicBool,
    pub stop_requested: AtomicBool,
    pub written_bytes: AtomicU64,
    pub active_100ns: AtomicI64,
    pub paused_since_100ns: AtomicI64,
    pub paused_accum_100ns: AtomicI64,
    pub start: Instant,
    pub use_hevc: AtomicBool,
}

impl SharedRecState {
    pub fn new(sys_audio: bool, mic: bool, is_hevc: bool) -> Self {
        Self {
            paused: AtomicBool::new(false),
            sys_audio: AtomicBool::new(sys_audio),
            mic: AtomicBool::new(mic),
            stop_requested: AtomicBool::new(false),
            written_bytes: AtomicU64::new(0),
            active_100ns: AtomicI64::new(0),
            paused_since_100ns: AtomicI64::new(-1),
            paused_accum_100ns: AtomicI64::new(0),
            start: Instant::now(),
            use_hevc: AtomicBool::new(is_hevc),
        }
    }

    pub fn raw_elapsed_100ns(&self) -> i64 {
        (self.start.elapsed().as_nanos() / 100) as i64
    }

    /// Current contiguous media timestamp in 100ns units (excluding paused intervals).
    pub fn media_time_100ns(&self) -> i64 {
        let now = self.raw_elapsed_100ns();
        let accum = self.paused_accum_100ns.load(Ordering::Relaxed);
        let paused_since = self.paused_since_100ns.load(Ordering::Relaxed);
        let cur_pause = if paused_since >= 0 {
            (now - paused_since).max(0)
        } else {
            0
        };
        let t = (now - accum - cur_pause).max(0);
        self.active_100ns.store(t, Ordering::Relaxed);
        t
    }

    pub fn toggle_pause(&self) -> bool {
        let now = self.raw_elapsed_100ns();
        let next = !self.paused.load(Ordering::Relaxed);
        if next {
            self.paused_since_100ns.store(now, Ordering::Relaxed);
            self.paused.store(true, Ordering::Relaxed);
        } else {
            let since = self.paused_since_100ns.swap(-1, Ordering::Relaxed);
            if since >= 0 {
                self.paused_accum_100ns
                    .fetch_add((now - since).max(0), Ordering::Relaxed);
            }
            self.paused.store(false, Ordering::Relaxed);
        }
        next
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

pub fn run(
    opts: &CliOptions,
    raw_mp4: &Path,
    _cache_dir: &Path,
    out_w: u32,
    out_h: u32,
    target_bitrate: u32,
) -> i32 {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
            CoUninitialize();
            return 1;
        }
    }

    let exit_code = run_inner(opts, raw_mp4, out_w, out_h, target_bitrate);

    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    exit_code
}

fn run_inner(
    opts: &CliOptions,
    raw_mp4: &Path,
    out_w: u32,
    out_h: u32,
    target_bitrate: u32,
) -> i32 {
    let want_audio = opts.sys_audio || opts.mic;
    let phys_rect = capture::resolve_capture_phys_rect(opts);

    // Optional 3-2-1 countdown overlay (Esc cancels cleanly before creating raw MP4).
    if opts.countdown {
        if !overlay_ui::run_countdown(phys_rect) {
            return 0;
        }
    }

    let state = Arc::new(SharedRecState::new(
        opts.sys_audio,
        opts.mic,
        opts.codec == inkcap_core::RecordingCodec::Hevc,
    ));

    let enc = match encoder::MfEncoder::create(
        raw_mp4,
        out_w,
        out_h,
        opts.fps,
        opts.codec,
        target_bitrate,
        want_audio,
    ) {
        Ok(e) => {
            state.use_hevc.store(e.is_hevc(), Ordering::Relaxed);
            Arc::new(Mutex::new(e))
        }
        Err(_) => return 1,
    };

    let capture_handle = match capture::start_wgc_capture(
        opts,
        phys_rect,
        out_w,
        out_h,
        state.clone(),
        enc.clone(),
    ) {
        Ok(h) => h,
        Err(error) => {
            eprintln!("Recording start failed: {error}");
            drop(enc);
            let _ = fs::remove_file(raw_mp4);
            return 3;
        }
    };

    let audio_handle = if want_audio {
        Some(audio::start_wasapi_audio(
            opts.sys_audio,
            opts.mic,
            state.clone(),
            enc.clone(),
        ))
    } else {
        None
    };

    // Blocks in pure Win32 message loop until Stop button, Esc, or Named Event `Local\InkcapRecStop_<pid>`.
    overlay_ui::run_recording_ui(phys_rect, state.clone(), raw_mp4.to_path_buf(), want_audio);

    // Stop capture & audio cleanly before finalizing MP4.
    state.stop_requested.store(true, Ordering::SeqCst);
    capture_handle.stop();
    if let Some(ah) = audio_handle {
        ah.stop();
    }

    let (finalize_ok, encoded_dur) = if let Ok(mut e) = enc.lock() {
        let ok = e.finalize().is_ok();
        let dur = e.recorded_duration_sec();
        (ok, dur)
    } else {
        (false, 0.0)
    };
    drop(enc);

    if !finalize_ok || !raw_mp4.exists() {
        let _ = fs::remove_file(raw_mp4);
        return 1;
    }

    // Open pure Win32 zero-letterbox start/end trim & export modal.
    // Prefer the encoder's actual video timeline duration over wall-clock elapsed time
    // (which includes WGC startup and Finalize latency).
    let duration_sec = if encoded_dur > 0.05 {
        encoded_dur
    } else {
        state.media_time_100ns() as f64 / 10_000_000.0
    }
    .max(0.2);
    if !trim_modal::run_trim_modal(raw_mp4, out_w, out_h, duration_sec, opts) {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
        let message = HSTRING::from(format!("无法打开快剪，原片保留在\n{}", raw_mp4.display()));
        unsafe {
            let _ = MessageBoxW(None, &message, w!("Inkcap"), MB_ICONERROR);
        }
        return 1;
    }

    let _ = fs::remove_file(raw_mp4);
    0
}
