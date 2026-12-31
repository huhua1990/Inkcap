use inkcap_core::{AppConfig, RecordingCodec, RecordingQuality, Rect};
use inkcap_render::RecordOverlayOptions;
use std::process::{Child, Command};

pub(super) fn spawn_recorder_subprocess(
    display_id: u32,
    local: Rect,
    global: Rect,
    window_id: u32,
    scale: f64,
    rec_opts: RecordOverlayOptions,
    config: &AppConfig,
    #[cfg(feature = "lan-share")] proxy: &tao::event_loop::EventLoopProxy<crate::AppEvent>,
) -> Result<Child, String> {
    let exe_dir = std::env::current_exe()
        .map_err(|e| format!("current_exe failed: {e}"))?
        .parent()
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| "missing exe parent directory".to_string())?;
    let bin_path = exe_dir.join(format!("inkcap-rec{}", std::env::consts::EXE_SUFFIX));
    if !bin_path.exists() {
        return Err(format!("inkcap-rec not found at {}", bin_path.display()));
    }

    let codec = match config.recording.codec {
        RecordingCodec::Hevc => "hevc",
        RecordingCodec::H264 => "h264",
    };
    let quality = match config.recording.quality {
        RecordingQuality::Compact => "compact",
        RecordingQuality::Balanced => "balanced",
        RecordingQuality::Crisp => "crisp",
    };
    let fmt = if rec_opts.format_gif { "gif" } else { "mp4" };

    let mut cmd = Command::new(&bin_path);
    cmd.arg("--display-id")
        .arg(display_id.to_string())
        .arg("--region")
        .arg(format!(
            "{:.1},{:.1},{:.1},{:.1}",
            local.x, local.y, local.w, local.h
        ))
        .arg("--global-rect")
        .arg(format!(
            "{:.1},{:.1},{:.1},{:.1}",
            global.x, global.y, global.w, global.h
        ))
        .arg("--window-id")
        .arg(window_id.to_string())
        .arg("--scale")
        .arg(format!("{scale:.3}"))
        .arg("--fps")
        .arg(config.recording.fps.to_string())
        .arg("--codec")
        .arg(codec)
        .arg("--quality")
        .arg(quality)
        .arg("--format")
        .arg(fmt)
        .arg("--save-dir")
        .arg(config.expanded_save_dir());

    if rec_opts.retina_2x {
        cmd.arg("--retina-2x");
    }
    if rec_opts.sys_audio {
        cmd.arg("--sys-audio");
    }
    if rec_opts.mic {
        cmd.arg("--mic");
    }
    if config.recording.countdown {
        cmd.arg("--countdown");
    }
    if !config.recording.show_cursor {
        cmd.arg("--no-cursor");
    }
    if config.recording.copy_after_save {
        cmd.arg("--copy-after-save");
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    #[cfg(feature = "lan-share")]
    if config.lan_share.enabled {
        cmd.arg("--lan-share").stdout(std::process::Stdio::piped());
    }

    let child = cmd.spawn()
        .map_err(|e| format!("spawn {} failed: {e}", bin_path.display()))?;
    #[cfg(feature = "lan-share")]
    let mut child = child;
    #[cfg(feature = "lan-share")]
    if let Some(stdout) = child.stdout.take() {
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            if let Some(path) = read_shared_export(stdout) {
                let action = crate::share_ctrl::Action::File(path);
                let _ = proxy.send_event(crate::AppEvent::Share(action));
            }
        });
    }
    Ok(child)
}

// The recorder writes a single UTF-8 path on successful share. EOF frames the
// message so spaces and newlines in directory names survive the round trip.
#[cfg(feature = "lan-share")]
fn read_shared_export(stdout: impl std::io::Read) -> Option<std::path::PathBuf> {
    use std::io::Read;
    let mut message = String::new();
    const LIMIT: u64 = 128 * 1024;
    if stdout.take(LIMIT + 1).read_to_string(&mut message).ok()? as u64 > LIMIT {
        return None;
    }
    let path = std::path::PathBuf::from(message.strip_prefix("INKCAP_SHARE:")?.strip_suffix('\0')?);
    let ext = path.extension()?.to_str()?;
    let metadata = path.metadata().ok()?;
    (matches!(ext, "mp4" | "gif") && metadata.is_file() && metadata.len() > 0).then_some(path)
}

#[cfg(all(test, feature = "lan-share"))]
#[test]
fn only_complete_share_messages_select_an_existing_export() {
    let path = std::env::temp_dir().join(format!("录屏 测试-{}.gif", std::process::id()));
    let file = std::fs::File::create_new(&path).unwrap();
    let message = format!("INKCAP_SHARE:{}\0", path.display());
    assert!(read_shared_export(message.as_bytes()).is_none());
    file.set_len(1).unwrap();
    assert_eq!(read_shared_export(message.as_bytes()), Some(path.clone()));
    assert!(read_shared_export(&message.as_bytes()[..message.len() - 1]).is_none());
    assert!(read_shared_export(path.to_string_lossy().as_bytes()).is_none());
    drop(file);
    std::fs::remove_file(path).unwrap();
    assert!(read_shared_export(message.as_bytes()).is_none());
}
