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

    cmd.spawn()
        .map_err(|e| format!("spawn {} failed: {e}", bin_path.display()))
}
