#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! V1.1/V1.3 independent native hardware recording & GIF subprocess (`inkcap-rec`).
//!
//! Runs completely outside the main `inkcap` tray process:
//! - macOS: `ScreenCaptureKit` + `AVAssetWriter` (`VideoToolbox`) + AppKit trim modal
//! - Windows: `Windows.Graphics.Capture` + `MediaFoundation` + WASAPI + pure Win32 trim modal
//! - Exits immediately after export, copy, or discard so the OS reclaims 100% of memory.

#[cfg(target_os = "windows")]
mod windows_rec;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::Local;
use inkcap_core::{RecordingCodec, RecordingQuality};

#[cfg(target_os = "macos")]
use std::ffi::{c_char, CString};

#[derive(Debug, Clone, PartialEq)]
struct CliOptions {
    display_id: u32,
    region: (f64, f64, f64, f64),
    global_rect: (f64, f64, f64, f64),
    window_id: u32,
    scale: f64,
    fps: u32,
    codec: RecordingCodec,
    quality: RecordingQuality,
    format_gif: bool,
    retina_2x: bool,
    sys_audio: bool,
    mic: bool,
    countdown: bool,
    show_cursor: bool,
    save_dir: PathBuf,
    copy_after_save: bool,
    #[cfg(feature = "lan-share")]
    lan_share: bool,
    filename_prefix: String,
}

impl Default for CliOptions {
    fn default() -> Self {
        let default_dir = dirs::picture_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Inkcap");
        Self {
            display_id: 0,
            region: (0.0, 0.0, 1280.0, 720.0),
            global_rect: (0.0, 0.0, 1280.0, 720.0),
            window_id: 0,
            scale: 1.0,
            fps: 30,
            codec: RecordingCodec::Hevc,
            quality: RecordingQuality::Balanced,
            format_gif: false,
            retina_2x: false,
            sys_audio: false,
            mic: false,
            countdown: false,
            show_cursor: true,
            save_dir: default_dir,
            copy_after_save: true,
            #[cfg(feature = "lan-share")]
            lan_share: false,
            filename_prefix: "REC".to_string(),
        }
    }
}

#[cfg(target_os = "macos")]
#[repr(C)]
struct RecLaunchParams {
    display_id: u32,
    window_id: u32,
    rx: f64,
    ry: f64,
    rw: f64,
    rh: f64,
    gx: f64,
    gy: f64,
    gw: f64,
    gh: f64,
    display_scale: f64,
    out_w: u32,
    out_h: u32,
    fps: u32,
    target_bitrate: u32,
    codec_h264: bool,
    retina_2x: bool,
    format_gif: bool,
    sys_audio: bool,
    mic: bool,
    countdown: bool,
    show_cursor: bool,
    copy_after_save: bool,
    #[cfg(feature = "lan-share")]
    lan_share: bool,
    raw_mp4_path: *const c_char,
    cache_dir: *const c_char,
    save_dir: *const c_char,
    filename_prefix: *const c_char,
}

#[cfg(target_os = "macos")]
extern "C" {
    fn inkcap_rec_run_macos(params: *const RecLaunchParams) -> i32;
}

fn even_dim(logical: f64, scale: f64) -> u32 {
    let raw = (logical * scale).round() as i32;
    (raw.max(16) & !1) as u32
}

/// Compute a compact hardware bitrate tailored for desktop UI / code screen recordings.
/// Because SCStream runs damage-driven VFR with long GOP, actual average bitrate is often
/// significantly lower than this cap during static reading/coding frames.
fn compute_target_bitrate(
    out_w: u32,
    out_h: u32,
    fps: u32,
    codec: RecordingCodec,
    quality: RecordingQuality,
) -> u32 {
    let pixels = (out_w as f64) * (out_h as f64);
    let fps_factor = (fps.max(12) as f64 / 30.0).powf(0.55);
    let q_bpp = match quality {
        RecordingQuality::Compact => 0.022,
        RecordingQuality::Balanced => 0.038,
        RecordingQuality::Crisp => 0.068,
    };
    let codec_factor = match codec {
        RecordingCodec::Hevc => 1.0,
        RecordingCodec::H264 => 1.65,
    };
    let raw_bps = pixels * fps_factor * q_bpp * 30.0 * codec_factor;
    raw_bps.clamp(350_000.0, 12_000_000.0).round() as u32
}

fn parse_rect(s: &str) -> Result<(f64, f64, f64, f64), String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(format!("invalid rect '{s}', expected x,y,w,h"));
    }
    let vals: Result<Vec<f64>, _> = parts.iter().map(|p| p.parse::<f64>()).collect();
    let v = vals.map_err(|_| format!("invalid numeric rect '{s}'"))?;
    if v[2] < 16.0 || v[3] < 16.0 {
        return Err(format!("rect too small: {s}"));
    }
    Ok((v[0], v[1], v[2], v[3]))
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

fn print_help() {
    println!(
        "inkcap-rec v{} - native macOS hardware screen recorder subprocess\n\
         \n\
         Usage:\n\
           inkcap-rec [OPTIONS]\n\
         \n\
         Options:\n\
           --display-id <u32>         Target CGDisplay ID\n\
           --region <x,y,w,h>         Display-local logical capture rect\n\
           --global-rect <x,y,w,h>    Global CG logical rect (top-left origin)\n\
           --window-id <u32>          Optional CGWindowID for window-locked capture\n\
           --scale <f64>              Display backing scale factor (default: 1.0)\n\
           --fps <u32>                Max frame rate for VFR capture (default: 30)\n\
           --codec <hevc|h264>        Hardware codec (default: hevc)\n\
           --quality <compact|balanced|crisp>  Size/quality tier (default: balanced)\n\
           --format <mp4|gif>         Default export format in trim modal (default: mp4)\n\
           --retina-2x                Keep native Retina 2x resolution instead of 1x\n\
           --sys-audio                Arm ScreenCaptureKit system audio (AAC 64kbps)\n\
           --mic                      Arm microphone capture (AAC 64kbps)\n\
           --countdown                Show 3-2-1 countdown before recording\n\
           --no-cursor                Hide mouse cursor in recording\n\
           --save-dir <path>          Default directory for Save & Exit\n\
           --copy-after-save          Also copy saved file URL to clipboard\n\
           --filename-prefix <str>    Export filename prefix (default: REC)\n\
           -h, --help                 Show this help message",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_args(args: &[String]) -> Result<Option<CliOptions>, String> {
    let mut opts = CliOptions::default();
    let mut saw_global = false;
    let mut i = 0;

    let need_val = |idx: usize, flag: &str| -> Result<&str, String> {
        args.get(idx + 1)
            .map(String::as_str)
            .ok_or_else(|| format!("missing value for {flag}"))
    };

    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(None),
            "--display-id" => {
                opts.display_id = need_val(i, arg)?
                    .parse()
                    .map_err(|_| "invalid --display-id".to_string())?;
                i += 2;
            }
            "--window-id" => {
                opts.window_id = need_val(i, arg)?
                    .parse()
                    .map_err(|_| "invalid --window-id".to_string())?;
                i += 2;
            }
            "--region" => {
                opts.region = parse_rect(need_val(i, arg)?)?;
                i += 2;
            }
            "--global-rect" => {
                opts.global_rect = parse_rect(need_val(i, arg)?)?;
                saw_global = true;
                i += 2;
            }
            "--scale" => {
                let s: f64 = need_val(i, arg)?
                    .parse()
                    .map_err(|_| "invalid --scale".to_string())?;
                opts.scale = s.clamp(1.0, 4.0);
                i += 2;
            }
            "--fps" => {
                let f: u32 = need_val(i, arg)?
                    .parse()
                    .map_err(|_| "invalid --fps".to_string())?;
                opts.fps = f.clamp(12, 60);
                i += 2;
            }
            "--codec" => {
                opts.codec = match need_val(i, arg)?.to_ascii_lowercase().as_str() {
                    "hevc" | "h265" | "hvc1" => RecordingCodec::Hevc,
                    "h264" | "avc" | "avc1" => RecordingCodec::H264,
                    other => return Err(format!("unsupported --codec '{other}'")),
                };
                i += 2;
            }
            "--quality" => {
                opts.quality = match need_val(i, arg)?.to_ascii_lowercase().as_str() {
                    "compact" | "small" => RecordingQuality::Compact,
                    "balanced" | "medium" => RecordingQuality::Balanced,
                    "crisp" | "high" => RecordingQuality::Crisp,
                    other => return Err(format!("unsupported --quality '{other}'")),
                };
                i += 2;
            }
            "--format" => {
                opts.format_gif = match need_val(i, arg)?.to_ascii_lowercase().as_str() {
                    "mp4" => false,
                    "gif" => true,
                    other => return Err(format!("unsupported --format '{other}'")),
                };
                i += 2;
            }
            "--retina-2x" => {
                opts.retina_2x = true;
                i += 1;
            }
            "--sys-audio" => {
                opts.sys_audio = true;
                i += 1;
            }
            "--mic" => {
                opts.mic = true;
                i += 1;
            }
            "--countdown" => {
                opts.countdown = true;
                i += 1;
            }
            "--no-cursor" => {
                opts.show_cursor = false;
                i += 1;
            }
            "--save-dir" => {
                opts.save_dir = expand_tilde(need_val(i, arg)?);
                i += 2;
            }
            #[cfg(feature = "lan-share")]
            "--lan-share" => {
                opts.lan_share = true;
                i += 1;
            }
            "--copy-after-save" => {
                opts.copy_after_save = true;
                i += 1;
            }
            "--filename-prefix" => {
                let p = need_val(i, arg)?.trim();
                if !p.is_empty() {
                    opts.filename_prefix = p.to_string();
                }
                i += 2;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if !saw_global {
        opts.global_rect = opts.region;
    }
    Ok(Some(opts))
}

fn prepare_cache_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("inkcap-rec-cache");
    let _ = fs::create_dir_all(&dir);
    prune_stale_files(&dir, Duration::from_secs(24 * 3600));
    dir
}

fn prune_stale_files(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if !meta.is_file() {
                continue;
            }
            if let Ok(modified) = meta.modified() {
                if now.duration_since(modified).unwrap_or_default() > max_age {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

/// Reserve a unique destination before invoking the Windows encoder. Only
/// this attempt's output may be removed if the encoder fails partway.
#[cfg(any(windows, test))]
fn export_recording(
    dir: &Path,
    stem: &str,
    extension: &str,
    encode: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for index in 0..=u32::MAX {
        let name = if index == 0 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{index}.{extension}")
        };
        let path = dir.join(name);
        match fs::File::create_new(&path) {
            Ok(file) => drop(file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
        let result = encode(&path).and_then(|_| {
            if fs::metadata(&path).map_err(|e| e.to_string())?.len() == 0 {
                return Err("empty export".into());
            }
            Ok(())
        });
        if let Err(error) = result {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err("无法分配录屏文件名".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match parse_args(&args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print_help();
            return;
        }
        Err(e) => {
            eprintln!("inkcap-rec error: {e}");
            std::process::exit(2);
        }
    };

    let cache_dir = prepare_cache_dir();
    let _ = fs::create_dir_all(&opts.save_dir);
    let ts = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let raw_mp4 = cache_dir.join(format!(".raw-{}-{}.mp4", std::process::id(), ts));

    let out_scale = if opts.retina_2x { opts.scale } else { 1.0 };
    let out_w = even_dim(opts.region.2, out_scale);
    let out_h = even_dim(opts.region.3, out_scale);
    let target_bitrate = compute_target_bitrate(out_w, out_h, opts.fps, opts.codec, opts.quality);

    #[cfg(target_os = "macos")]
    {
        let raw_c = CString::new(raw_mp4.to_string_lossy().as_ref()).expect("raw path");
        let cache_c = CString::new(cache_dir.to_string_lossy().as_ref()).expect("cache path");
        let save_c = CString::new(opts.save_dir.to_string_lossy().as_ref()).expect("save path");
        let prefix_c = CString::new(opts.filename_prefix.as_str()).expect("prefix");

        let params = RecLaunchParams {
            display_id: opts.display_id,
            window_id: opts.window_id,
            rx: opts.region.0,
            ry: opts.region.1,
            rw: opts.region.2,
            rh: opts.region.3,
            gx: opts.global_rect.0,
            gy: opts.global_rect.1,
            gw: opts.global_rect.2,
            gh: opts.global_rect.3,
            display_scale: opts.scale,
            out_w,
            out_h,
            fps: opts.fps,
            target_bitrate,
            codec_h264: opts.codec == RecordingCodec::H264,
            retina_2x: opts.retina_2x,
            format_gif: opts.format_gif,
            sys_audio: opts.sys_audio,
            mic: opts.mic,
            countdown: opts.countdown,
            show_cursor: opts.show_cursor,
            copy_after_save: opts.copy_after_save,
            #[cfg(feature = "lan-share")]
            lan_share: opts.lan_share,
            raw_mp4_path: raw_c.as_ptr(),
            cache_dir: cache_c.as_ptr(),
            save_dir: save_c.as_ptr(),
            filename_prefix: prefix_c.as_ptr(),
        };

        let code = unsafe { inkcap_rec_run_macos(&params) };
        std::process::exit(code);
    }

    #[cfg(target_os = "windows")]
    {
        let code = windows_rec::run(&opts, &raw_mp4, &cache_dir, out_w, out_h, target_bitrate);
        std::process::exit(code);
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = (raw_mp4, out_w, out_h, target_bitrate);
        println!("inkcap-rec: hardware recording is supported on macOS and Windows.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_export_preserves_previous_file_and_allows_retry() {
        let dir = std::env::temp_dir().join(format!("inkcap-export-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("clip.mp4"), b"previous").unwrap();
        let failed = export_recording(&dir, "clip", "mp4", |path| {
            fs::write(path, b"partial").unwrap();
            Err("encoder failed".into())
        });
        assert!(failed.is_err());
        assert!(!dir.join("clip-1.mp4").exists());
        assert!(export_recording(&dir, "clip", "mp4", |_| Ok(())).is_err());
        let path = export_recording(&dir, "clip", "mp4", |path| {
            fs::write(path, b"selected").map_err(|e| e.to_string())
        }).unwrap();
        assert_eq!(path, dir.join("clip-1.mp4"));
        assert_eq!(fs::read(path).unwrap(), b"selected");
        assert_eq!(fs::read(dir.join("clip.mp4")).unwrap(), b"previous");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn share_requires_both_build_support_and_explicit_opt_in() {
        let args = ["--lan-share".to_string()];
        #[cfg(feature = "lan-share")]
        {
            assert!(!CliOptions::default().lan_share);
            assert!(parse_args(&args).unwrap().unwrap().lan_share);
        }
        #[cfg(not(feature = "lan-share"))]
        assert!(parse_args(&args).is_err());
    }

    #[test]
    fn parse_cli_args_and_defaults() {
        let args: Vec<String> = [
            "--display-id",
            "2",
            "--region",
            "100,120,801,451",
            "--scale",
            "2.0",
            "--fps",
            "30",
            "--codec",
            "hevc",
            "--quality",
            "compact",
            "--format",
            "gif",
            "--sys-audio",
            "--countdown",
            "--copy-after-save",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let opts = parse_args(&args).unwrap().unwrap();
        assert_eq!(opts.display_id, 2);
        assert_eq!(opts.region, (100.0, 120.0, 801.0, 451.0));
        assert_eq!(opts.global_rect, opts.region);
        assert_eq!(opts.scale, 2.0);
        assert_eq!(opts.codec, RecordingCodec::Hevc);
        assert_eq!(opts.quality, RecordingQuality::Compact);
        assert!(opts.format_gif);
        assert!(opts.sys_audio);
        assert!(!opts.mic);
        assert!(opts.countdown);
        assert!(opts.show_cursor);
        assert!(opts.copy_after_save);
    }

    #[test]
    fn even_dims_and_compact_bitrate() {
        assert_eq!(even_dim(801.0, 1.0), 800);
        assert_eq!(even_dim(451.0, 2.0), 902);
        assert_eq!(even_dim(5.0, 1.0), 16);

        let hevc_bal = compute_target_bitrate(1280, 720, 30, RecordingCodec::Hevc, RecordingQuality::Balanced);
        let h264_bal = compute_target_bitrate(1280, 720, 30, RecordingCodec::H264, RecordingQuality::Balanced);
        let hevc_cmp = compute_target_bitrate(1280, 720, 30, RecordingCodec::Hevc, RecordingQuality::Compact);
        assert!(hevc_cmp < hevc_bal);
        assert!(hevc_bal < h264_bal);
        assert!(hevc_bal <= 2_500_000);
    }
}
