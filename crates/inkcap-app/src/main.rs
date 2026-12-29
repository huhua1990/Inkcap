#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "clipboard")]
mod clipboard_ctrl;
mod editor_window;
mod hotkeys;
mod overlay_session;
mod pin_manager;
mod thumbnail_window;
mod tray;

use std::fs;
use std::io::{ErrorKind, Write};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use inkcap_ai::{build_provider, prepare_vision_image, AiRequest, AiStreamEvent};
use inkcap_core::{
    AfterCropMode, AppConfig, CaptureAction, MemoryHistory, Point, RecordingCodec,
    RecordingQuality, Rect, WindowRect,
};
use inkcap_platform::{
    acquire_single_instance, configure_standard_dark_titlebar, ensure_edit_menu,
    has_screen_capture_permission, open_keyboard_shortcuts_settings, pick_folder_dialog,
    request_screen_capture_permission, signal_recorder_stop, sync_launch_at_login,
    ClipboardContent, ClipboardService, DefaultPlatform, NativeOcr, ScreenCapturer, SecretStore,
    WindowEnumerator,
};
use inkcap_render::{
    encode_image_with_options, render_pin_text_card, OverlayPurpose, RecordOverlayOptions,
    TextRenderer, ThumbnailHit,
};
#[cfg(feature = "clipboard")]
use inkcap_platform::FrontmostApp;
#[cfg(feature = "clipboard")]
use inkcap_ui_web::{ClipboardPanelIpc};
use inkcap_ui_web::{
    AiPopoverHandle, AiPopoverInit, AiPopoverIpc, AiPresetLite, SettingsIpc, SettingsWindowHandle,
};
use muda::MenuEvent;
use tao::event::{ElementState, Event, MouseButton, MouseScrollDelta, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::keyboard::{Key, ModifiersState};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

#[cfg(feature = "clipboard")]
use crate::clipboard_ctrl::{ClipboardController, ClipboardIpcFollowup};
use crate::editor_window::{EditorAction, ShottrEditorSession};
use crate::hotkeys::{HotkeyAction, HotkeyController};
use crate::overlay_session::OverlaySession;
use crate::pin_manager::{
    PinManager, PIN_CTX_AI, PIN_CTX_CLOSE, PIN_CTX_COPY, PIN_CTX_OCR, PIN_CTX_RESET, PIN_CTX_SAVE,
};
use crate::thumbnail_window::ThumbnailSession;
#[cfg(feature = "clipboard")]
use crate::tray::{MENU_CLIPBOARD_HISTORY, MENU_CLIPBOARD_PAUSE};
use crate::tray::{
    TrayController, MENU_ACTIVE_WINDOW, MENU_CAPTURE, MENU_CLEAR_HISTORY, MENU_DELAY_3S,
    MENU_DELAY_5S, MENU_FULLSCREEN, MENU_HIST_COPY_PREFIX, MENU_HIST_PIN_PREFIX,
    MENU_INSTANT_OCR, MENU_LAUNCH_AT_LOGIN, MENU_PIN_CLIPBOARD, MENU_QUIT, MENU_RECORD,
    MENU_REPEAT_AREA, MENU_SETTINGS,
};

#[derive(Debug)]
enum AppEvent {
    StartCapture { ocr_only: bool },
    ToggleRecord,
    CaptureFullscreen,
    RepeatArea,
    CaptureActiveWindow,
    WindowsEnumerated(Vec<WindowRect>),
    AiStream { request: CancellationToken, event: AiStreamEvent },
    AiIpc(AiPopoverIpc),
    SettingsIpc(SettingsIpc),
    #[cfg(feature = "clipboard")]
    ToggleClipboardPanel,
    #[cfg(feature = "clipboard")]
    ClipboardCaptured {
        snapshot: clipboard_ctrl::CapturedContent,
        generation: i64,
        app: Option<FrontmostApp>,
    },
    #[cfg(feature = "clipboard")]
    ClipboardIpc(ClipboardPanelIpc),
    #[cfg(feature = "clipboard")]
    ExpandSnippet {
        snippet_id: String,
        keyword_char_len: usize,
    },
}

struct AiContextState {
    image_bytes: Vec<u8>,
    mime_type: &'static str,
    cancel: Option<CancellationToken>,
    #[cfg(feature = "clipboard")]
    text_context: Option<String>,
}

impl AiContextState {
    fn start_request(&mut self) -> CancellationToken {
        let request = CancellationToken::new();
        if let Some(previous) = self.cancel.replace(request.clone()) {
            previous.cancel();
        }
        request
    }
}

impl Drop for AiContextState {
    fn drop(&mut self) {
        if let Some(request) = self.cancel.take() {
            request.cancel();
        }
    }
}

fn main() {
    if !acquire_single_instance() {
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let proxy: EventLoopProxy<AppEvent> = event_loop.create_proxy();
    let rt = Runtime::new().expect("tokio runtime");
    let platform = DefaultPlatform::default();
    let text_renderer = TextRenderer::load_system();

    let mut config = AppConfig::load_or_default();
    let should_sync_login = std::env::current_exe().ok().map_or(false, |p| {
        let s = p.to_string_lossy();
        if cfg!(target_os = "macos") {
            s.contains(".app/Contents/MacOS/")
        } else if cfg!(target_os = "windows") {
            !s.to_ascii_lowercase().contains("\\target\\debug\\")
        } else {
            false
        }
    });
    if should_sync_login {
        if let Err(e) = sync_launch_at_login(config.general.launch_at_login) {
            warn!("sync launch_at_login failed: {e}");
        }
    }
    let mut history = MemoryHistory::new(config.general.memory_history_limit);
    let tray = TrayController::new(
        &history,
        &config.hotkeys,
        config.general.launch_at_login,
        #[cfg(feature = "clipboard")]
        config.clipboard.enabled,
        #[cfg(feature = "clipboard")]
        &config.clipboard.hotkey,
    )
    .expect("tray controller");
    let mut hotkeys = HotkeyController::new(
        &config.hotkeys,
        #[cfg(feature = "clipboard")]
        &config.clipboard,
    )
    .expect("global hotkey manager");
    #[cfg(feature = "clipboard")]
    let mut clipboard_ctrl = ClipboardController::default();
    #[cfg(feature = "clipboard")]
    clipboard_ctrl.apply_config(&config.clipboard, &proxy);

    let mut overlay: Option<OverlaySession> = None;
    let mut overlay_ocr_only = false;
    let mut thumbnail: Option<ThumbnailSession> = None;
    let mut editor: Option<ShottrEditorSession> = None;
    let mut pins = PinManager::default();
    let mut ai_popover: Option<AiPopoverHandle> = None;
    let mut ai_state: Option<AiContextState> = None;
    let mut settings_win: Option<SettingsWindowHandle> = None;
    let mut last_selection: Option<Rect> = None;
    let mut rec_child: Option<Child> = None;
    let mut modifiers = ModifiersState::default();
    let mut last_click_at = Instant::now() - Duration::from_secs(1);
    let mut save_seq: u32 = 1;

    let menu_rx = MenuEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    info!("Inkcap started in menu-bar accessory mode");

    event_loop.run(move |event, elwt, control_flow| {
        // Reap finished recording subprocess cleanly so tray label reverts to idle.
        if let Some(child) = rec_child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                rec_child = None;
                tray.set_recording(&history, &config.hotkeys, false);
            }
        }

        #[cfg(feature = "clipboard")]
        clipboard_ctrl.tick_housekeeping(&config.clipboard);

        let mut next_wait = thumbnail.as_ref().and_then(|t| t.expires_at);
        #[cfg(feature = "clipboard")]
        if let Some(cb_wake) = clipboard_ctrl.next_wake_deadline(&config.clipboard) {
            next_wait = Some(next_wait.map_or(cb_wake, |w| w.min(cb_wake)));
        }
        if rec_child.is_some() {
            let poll_at = Instant::now() + Duration::from_secs(1);
            next_wait = Some(next_wait.map_or(poll_at, |w| w.min(poll_at)));
        }
        *control_flow = if let Some(exp) = next_wait {
            if Instant::now() >= exp {
                if thumbnail.as_ref().and_then(|t| t.expires_at).map_or(false, |t| Instant::now() >= t) {
                    thumbnail = None;
                }
                ControlFlow::Wait
            } else {
                ControlFlow::WaitUntil(exp)
            }
        } else {
            ControlFlow::Wait
        };

        // 1. Drain global hotkey events
        while let Ok(hk_event) = hotkey_rx.try_recv() {
            if hk_event.state == HotKeyState::Pressed {
                if let Some(action) = hotkeys.action_for_id(hk_event.id) {
                    match action {
                        HotkeyAction::Fullscreen => {
                            let _ = proxy.send_event(AppEvent::CaptureFullscreen);
                        }
                        HotkeyAction::Capture => {
                            let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: false });
                        }
                        HotkeyAction::RepeatArea => {
                            let _ = proxy.send_event(AppEvent::RepeatArea);
                        }
                        HotkeyAction::ActiveWindow => {
                            let _ = proxy.send_event(AppEvent::CaptureActiveWindow);
                        }
                        HotkeyAction::InstantOcr => {
                            let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: true });
                        }
                        HotkeyAction::PinClipboard => {
                            pin_from_clipboard(&platform, &text_renderer, elwt, &mut pins);
                        }
                        HotkeyAction::DelayCapture => {
                            let p = proxy.clone();
                            rt.spawn(async move {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                                let _ = p.send_event(AppEvent::StartCapture { ocr_only: false });
                            });
                        }
                        HotkeyAction::Record => {
                            let _ = proxy.send_event(AppEvent::ToggleRecord);
                        }
                        #[cfg(feature = "clipboard")]
                        HotkeyAction::ClipboardHistory => {
                            let _ = proxy.send_event(AppEvent::ToggleClipboardPanel);
                        }
                    }
                }
            }
        }

        // 2. Drain tray & pin context menu events
        while let Ok(menu_evt) = menu_rx.try_recv() {
            let id = menu_evt.id.0.as_str();
            match id {
                MENU_FULLSCREEN => {
                    let _ = proxy.send_event(AppEvent::CaptureFullscreen);
                }
                MENU_CAPTURE => {
                    let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: false });
                }
                MENU_REPEAT_AREA => {
                    let _ = proxy.send_event(AppEvent::RepeatArea);
                }
                MENU_ACTIVE_WINDOW => {
                    let _ = proxy.send_event(AppEvent::CaptureActiveWindow);
                }
                MENU_LAUNCH_AT_LOGIN => {
                    config.general.launch_at_login = !config.general.launch_at_login;
                    let _ = config.save();
                    if let Err(e) = sync_launch_at_login(config.general.launch_at_login) {
                        warn!("sync launch_at_login failed: {e}");
                    }
                    tray.set_launch_at_login(&history, &config.hotkeys, config.general.launch_at_login);
                    if let Some(sw) = &settings_win {
                        sw.load_settings(&config, &hotkeys.conflicts);
                    }
                }
                MENU_INSTANT_OCR => {
                    let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: true });
                }
                MENU_PIN_CLIPBOARD => {
                    pin_from_clipboard(&platform, &text_renderer, elwt, &mut pins);
                }
                #[cfg(feature = "clipboard")]
                MENU_CLIPBOARD_HISTORY => {
                    let _ = proxy.send_event(AppEvent::ToggleClipboardPanel);
                }
                #[cfg(feature = "clipboard")]
                MENU_CLIPBOARD_PAUSE => {
                    let paused = clipboard_ctrl.toggle_paused();
                    tray.set_clipboard_state(
                        &history,
                        &config.hotkeys,
                        config.clipboard.enabled,
                        paused,
                        &config.clipboard.hotkey,
                    );
                }
                MENU_DELAY_3S | MENU_DELAY_5S => {
                    let secs = if id == MENU_DELAY_3S { 3 } else { 5 };
                    let p = proxy.clone();
                    rt.spawn(async move {
                        tokio::time::sleep(Duration::from_secs(secs)).await;
                        let _ = p.send_event(AppEvent::StartCapture { ocr_only: false });
                    });
                }
                MENU_RECORD => {
                    let _ = proxy.send_event(AppEvent::ToggleRecord);
                }
                MENU_CLEAR_HISTORY => {
                    history.clear();
                    tray.refresh_menu(&history, &config.hotkeys);
                }
                MENU_SETTINGS => {
                    ensure_edit_menu(true);
                    if let Some(sw) = &settings_win {
                        sw.focus();
                    } else {
                        let p = proxy.clone();
                        #[cfg(feature = "clipboard")]
                        let cb_meta = clipboard_ctrl.settings_meta();
                        match SettingsWindowHandle::open(
                            elwt,
                            &config,
                            &hotkeys.conflicts,
                            #[cfg(feature = "clipboard")]
                            Some(&cb_meta),
                            move |ipc| {
                                let _ = p.send_event(AppEvent::SettingsIpc(ipc));
                            },
                        ) {
                            Ok(h) => {
                                configure_standard_dark_titlebar(h.native_window_ptr());
                                settings_win = Some(h);
                            }
                            Err(e) => error!("open settings failed: {e}"),
                        }
                    }
                }
                MENU_QUIT => {
                    #[cfg(feature = "clipboard")]
                    clipboard_ctrl.shutdown();
                    overlay = None;
                    thumbnail = None;
                    editor = None;
                    ai_popover = None;
                    settings_win = None;
                    history.clear();
                    *control_flow = ControlFlow::Exit;
                }
                other => {
                    if let Some(rest) = other.strip_prefix(MENU_HIST_COPY_PREFIX) {
                        if let Ok(hid) = rest.parse::<u64>() {
                            if let Some(entry) = history.get(hid) {
                                let _ = platform.write_image(&entry.rgba, entry.width, entry.height);
                            }
                        }
                    } else if let Some(rest) = other.strip_prefix(MENU_HIST_PIN_PREFIX) {
                        if let Ok(hid) = rest.parse::<u64>() {
                            if let Some(entry) = history.get(hid) {
                                let lw = (entry.width as f64 * 0.5).clamp(120.0, 720.0);
                                let lh = (entry.height as f64 * 0.5).clamp(80.0, 540.0);
                                let _ = pins.add_pin(elwt, entry.rgba.clone(), entry.width, entry.height, lw, lh, false, None);
                            }
                        }
                    } else if let Some(pin_id) = pins.active_menu_pin {
                        handle_pin_context_action(
                            other,
                            pin_id,
                            &mut pins,
                            &platform,
                            &config,
                            &mut save_seq,
                            &rt,
                            &proxy,
                            elwt,
                            &mut ai_popover,
                            &mut ai_state,
                        );
                    }
                }
            }
        }

        // 3. Dispatch main event loop events
        match event {
            Event::NewEvents(tao::event::StartCause::Init) => {
                ensure_edit_menu(false);
            }
            Event::RedrawRequested(window_id) => {
                if let Some(ov) = &mut overlay {
                    if let Some(idx) = ov.index_for_window(window_id) {
                        ov.displays[idx].redraw(
                            ov.purpose,
                            config.general.color_copy_format,
                            config.general.show_magnifier,
                            &text_renderer,
                        );
                    }
                }
            }
            Event::UserEvent(AppEvent::ToggleRecord) => {
                if let Some(child) = rec_child.as_mut() {
                    if let Ok(None) = child.try_wait() {
                        signal_recorder_stop(child.id());
                        return;
                    }
                    rec_child = None;
                    tray.set_recording(&history, &config.hotkeys, false);
                }
                if !ensure_capture_permission() {
                    return;
                }
                overlay = None;
                overlay_ocr_only = false;
                match platform.capture_all_displays() {
                    Ok(frames) => {
                        let rec_opts = RecordOverlayOptions {
                            sys_audio: config.recording.capture_system_audio,
                            mic: config.recording.capture_microphone,
                            format_gif: config.recording.default_format == "gif",
                            retina_2x: config.recording.retina_2x,
                        };
                        match OverlaySession::open_with_purpose(
                            elwt,
                            frames,
                            None,
                            OverlayPurpose::Record(rec_opts),
                            config.general.color_copy_format,
                            config.general.show_magnifier,
                            &text_renderer,
                        ) {
                            Ok(session) => {
                                overlay = Some(session);
                                let p = proxy.clone();
                                std::thread::spawn(move || {
                                    let plat = DefaultPlatform::default();
                                    if let Ok(wins) = plat.list_visible_windows() {
                                        let _ = p.send_event(AppEvent::WindowsEnumerated(wins));
                                    }
                                });
                            }
                            Err(e) => error!("record overlay open failed: {e}"),
                        }
                    }
                    Err(e) => error!("record screen capture failed: {e}"),
                }
            }
            Event::UserEvent(AppEvent::StartCapture { ocr_only }) => {
                if !ensure_capture_permission() {
                    return;
                }
                overlay = None;
                overlay_ocr_only = ocr_only;
                match platform.capture_all_displays() {
                    Ok(frames) => {
                        let remember = if !ocr_only && config.general.remember_last_selection {
                            last_selection
                        } else {
                            None
                        };
                        match OverlaySession::open(
                            elwt,
                            frames,
                            remember,
                            config.general.color_copy_format,
                            config.general.show_magnifier,
                            &text_renderer,
                        ) {
                            Ok(session) => {
                                overlay = Some(session);
                                let p = proxy.clone();
                                std::thread::spawn(move || {
                                    let plat = DefaultPlatform::default();
                                    if let Ok(wins) = plat.list_visible_windows() {
                                        let _ = p.send_event(AppEvent::WindowsEnumerated(wins));
                                    }
                                });
                            }
                            Err(e) => error!("overlay open failed: {e}"),
                        }
                    }
                    Err(e) => error!("screen capture failed: {e}"),
                }
            }
            Event::UserEvent(AppEvent::CaptureFullscreen) => {
                if !ensure_capture_permission() {
                    return;
                }
                if let Ok(mut frames) = platform.capture_all_displays() {
                    if let Some(frame) = frames.pop() {
                        let rgba = frame.buffer.as_slice().to_vec();
                        let (w, h, sf) = (frame.physical_width, frame.physical_height, frame.scale_factor);
                        drop(frame);
                        present_captured(
                            rgba,
                            w,
                            h,
                            sf,
                            &config,
                            &platform,
                            &mut history,
                            &tray,
                            &mut save_seq,
                            elwt,
                            &text_renderer,
                            &mut thumbnail,
                            &mut editor,
                            None,
                        );
                    }
                }
            }
            Event::UserEvent(AppEvent::RepeatArea) => {
                let Some(sel) = last_selection else {
                    let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: false });
                    return;
                };
                if !ensure_capture_permission() {
                    return;
                }
                if let Ok(mut frames) = platform.capture_all_displays() {
                    if let Some(frame) = frames.pop() {
                        let (rgba, w, h) = frame.crop_logical_rgba(sel);
                        let sf = frame.scale_factor;
                        drop(frame);
                        present_captured(
                            rgba,
                            w,
                            h,
                            sf,
                            &config,
                            &platform,
                            &mut history,
                            &tray,
                            &mut save_seq,
                            elwt,
                            &text_renderer,
                            &mut thumbnail,
                            &mut editor,
                            None,
                        );
                    }
                }
            }
            Event::UserEvent(AppEvent::CaptureActiveWindow) => {
                if !ensure_capture_permission() {
                    return;
                }
                if let (Ok(wins), Ok(mut frames)) =
                    (platform.list_visible_windows(), platform.capture_all_displays())
                {
                    if let (Some(win), Some(frame)) = (wins.first(), frames.pop()) {
                        let local = Rect::new(
                            win.rect.x - frame.logical_rect.x,
                            win.rect.y - frame.logical_rect.y,
                            win.rect.w,
                            win.rect.h,
                        );
                        let (rgba, w, h) = frame.crop_logical_rgba(local);
                        let sf = frame.scale_factor;
                        drop(frame);
                        present_captured(
                            rgba,
                            w,
                            h,
                            sf,
                            &config,
                            &platform,
                            &mut history,
                            &tray,
                            &mut save_seq,
                            elwt,
                            &text_renderer,
                            &mut thumbnail,
                            &mut editor,
                            None,
                        );
                    }
                }
            }
            Event::UserEvent(AppEvent::WindowsEnumerated(wins)) => {
                if let Some(ov) = &mut overlay {
                    ov.apply_window_list(wins);
                }
            }
            Event::UserEvent(AppEvent::AiStream { request, event }) => {
                // Even events queued before a switch share the old request's token.
                if !request.is_cancelled() {
                    if let Some(pop) = &ai_popover {
                        pop.push_stream_event(&event);
                    }
                }
            }
            Event::UserEvent(AppEvent::AiIpc(msg)) => match msg {
                AiPopoverIpc::Close => {
                    cancel_ai(&mut ai_state);
                    ai_popover = None;
                    ai_state = None;
                }
                AiPopoverIpc::Stop => {
                    cancel_ai(&mut ai_state);
                    if let Some(pop) = &ai_popover {
                        pop.push_stream_event(&AiStreamEvent::Done { usage: None });
                    }
                }
                AiPopoverIpc::CopyText { text } => {
                    let _ = platform.write_text(&text);
                }
                AiPopoverIpc::SelectPreset { preset_id } => {
                    #[cfg(feature = "clipboard")]
                    if let Some(ctx_text) = ai_state.as_ref().and_then(|s| s.text_context.clone()) {
                        let (sys, usr) = clipboard_text_preset_prompt(&preset_id, &ctx_text);
                        spawn_ai_request(&config, &platform, &rt, &proxy, &ai_popover, &mut ai_state, sys, usr);
                        return;
                    }
                    if let Some(preset) = config.ai.presets.iter().find(|p| p.id == preset_id).cloned() {
                        spawn_ai_request(&config, &platform, &rt, &proxy, &ai_popover, &mut ai_state, preset.system_prompt, preset.user_prompt);
                    }
                }
                AiPopoverIpc::AskFollowup { prompt } => {
                    #[cfg(feature = "clipboard")]
                    let final_prompt = if let Some(ctx_text) = ai_state.as_ref().and_then(|s| s.text_context.as_ref()) {
                        format!("以下是剪贴板原文：\n```\n{ctx_text}\n```\n\n用户要求：{prompt}")
                    } else {
                        prompt
                    };
                    #[cfg(not(feature = "clipboard"))]
                    let final_prompt = prompt;
                    spawn_ai_request(
                        &config,
                        &platform,
                        &rt,
                        &proxy,
                        &ai_popover,
                        &mut ai_state,
                        "你是资深桌面效率助手，简洁准确地回答用户的问题。".to_string(),
                        final_prompt,
                    );
                }
            },
            Event::UserEvent(AppEvent::SettingsIpc(msg)) => match msg {
                SettingsIpc::SaveConfig { config: new_cfg } => {
                    let login_changed = new_cfg.general.launch_at_login != config.general.launch_at_login;
                    history.set_limit(new_cfg.general.memory_history_limit);
                    hotkeys.apply_config(
                        &new_cfg.hotkeys,
                        #[cfg(feature = "clipboard")]
                        &new_cfg.clipboard,
                    );
                    config = new_cfg;
                    let _ = config.save();
                    #[cfg(feature = "clipboard")]
                    {
                        clipboard_ctrl.apply_config(&config.clipboard, &proxy);
                        tray.set_clipboard_state(
                            &history,
                            &config.hotkeys,
                            config.clipboard.enabled,
                            clipboard_ctrl.is_paused(),
                            &config.clipboard.hotkey,
                        );
                    }
                    if login_changed {
                        if let Err(e) = sync_launch_at_login(config.general.launch_at_login) {
                            warn!("sync launch_at_login failed: {e}");
                        }
                    }
                    tray.set_launch_at_login(&history, &config.hotkeys, config.general.launch_at_login);
                    if let Some(sw) = &settings_win {
                        sw.load_settings(&config, &hotkeys.conflicts);
                        #[cfg(feature = "clipboard")]
                        sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    }
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::OpenAccessibilitySettings => {
                    inkcap_platform::open_accessibility_settings();
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::RefreshAccessibilityStatus => {
                    clipboard_ctrl.apply_config(&config.clipboard, &proxy);
                    if let Some(sw) = &settings_win {
                        sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    }
                    clipboard_ctrl.push_panel_state();
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::ClearClipboardHistory { keep_pinned } => {
                    clipboard_ctrl.clear_history(keep_pinned);
                    if let Some(sw) = &settings_win {
                        sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    }
                }
                SettingsIpc::SaveAiConfig { config: new_cfg, provider_id, api_key } => {
                    if !api_key.trim().is_empty() {
                        if let Err(e) = platform.set_api_key(&provider_id, api_key.trim()) {
                            error!("keychain save failed: {e}");
                        }
                    }
                    config = new_cfg;
                    let _ = config.save();
                }
                SettingsIpc::OpenSystemShortcuts => {
                    open_keyboard_shortcuts_settings();
                }
                SettingsIpc::PickSaveFolder => {
                    if let Some(folder) = pick_folder_dialog() {
                        config.general.save_dir = folder;
                        let _ = config.save();
                        if let Some(sw) = &settings_win {
                            sw.load_settings(&config, &hotkeys.conflicts);
                        }
                    }
                }
                SettingsIpc::ResizeHeight { height } => {
                    if let Some(sw) = &settings_win {
                        sw.set_height(height);
                    }
                }
            },
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ToggleClipboardPanel) => {
                clipboard_ctrl.toggle_panel(elwt, &proxy, &config.clipboard);
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ClipboardCaptured { snapshot, app, generation }) => {
                clipboard_ctrl.on_captured(snapshot, generation, app, &config.clipboard);
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ExpandSnippet {
                snippet_id,
                keyword_char_len,
            }) => {
                clipboard_ctrl.expand_snippet_by_id(&snippet_id, keyword_char_len, false);
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ClipboardIpc(ipc)) => {
                match clipboard_ctrl.handle_ipc(ipc, &config.clipboard) {
                    ClipboardIpcFollowup::None => {}
                    ClipboardIpcFollowup::RefreshTray => {
                        tray.set_clipboard_state(
                            &history,
                            &config.hotkeys,
                            config.clipboard.enabled,
                            clipboard_ctrl.is_paused(),
                            &config.clipboard.hotkey,
                        );
                    }
                    ClipboardIpcFollowup::SendToAi(id) => {
                        if clipboard_ctrl.entry_kind_is_image(&id) {
                            if let Some((rgba, w, h)) = clipboard_ctrl.read_image_rgba(&id) {
                                let preset_id = config
                                    .ai
                                    .presets
                                    .first()
                                    .map(|p| p.id.clone())
                                    .unwrap_or_else(|| "error".to_string());
                                open_ai_for_image(
                                    &config,
                                    &platform,
                                    &rt,
                                    &proxy,
                                    elwt,
                                    &mut ai_popover,
                                    &mut ai_state,
                                    &rgba,
                                    w,
                                    h,
                                    &preset_id,
                                );
                            }
                        } else if let Some(text) = clipboard_ctrl.read_entry_text(&id) {
                            open_ai_for_text(
                                &config,
                                &platform,
                                &rt,
                                &proxy,
                                elwt,
                                &mut ai_popover,
                                &mut ai_state,
                                text,
                                "polish",
                            );
                        }
                    }
                    ClipboardIpcFollowup::RunOcr(id) => {
                        if let Some((rgba, w, h)) = clipboard_ctrl.read_image_rgba(&id) {
                            match platform.recognize_text_with_options(
                                &rgba,
                                w,
                                h,
                                &config.general.ocr_language,
                                config.general.ocr_remove_line_breaks,
                            ) {
                                Ok(text) => {
                                    let _ = platform.write_text(&text);
                                    info!("Clipboard OCR copied {} chars", text.chars().count());
                                }
                                Err(e) => error!("Clipboard OCR failed: {e}"),
                            }
                        }
                    }
                    ClipboardIpcFollowup::PinToScreen(id) => {
                        if clipboard_ctrl.entry_kind_is_image(&id) {
                            if let Some((rgba, w, h)) = clipboard_ctrl.read_image_rgba(&id) {
                                let lw = (w as f64 * 0.5).clamp(120.0, 720.0);
                                let lh = (h as f64 * 0.5).clamp(80.0, 540.0);
                                let _ = pins.add_pin(elwt, rgba, w, h, lw, lh, false, None);
                            }
                        } else if let Some(text) = clipboard_ctrl.read_entry_text(&id) {
                            let (rgba, w, h) = render_pin_text_card(&text, 480, &text_renderer);
                            let _ = pins.add_pin(elwt, rgba, w, h, w as f64, h as f64, true, Some(text));
                        }
                    }
                }
            }
            Event::WindowEvent { window_id, event, .. } => {
                #[cfg(feature = "clipboard")]
                if clipboard_ctrl.panel_window_id() == Some(window_id) {
                    if matches!(event, WindowEvent::Focused(false) | WindowEvent::CloseRequested) {
                        clipboard_ctrl.hide_panel(&config.clipboard);
                    }
                    return;
                }
                if matches!(event, WindowEvent::CloseRequested) {
                    if editor.as_ref().map(|e| e.window_id()) == Some(window_id) {
                        editor = None;
                        return;
                    }
                    if thumbnail.as_ref().map(|t| t.window_id()) == Some(window_id) {
                        thumbnail = None;
                        return;
                    }
                    if ai_popover.as_ref().map(|p| p.window_id()) == Some(window_id) {
                        cancel_ai(&mut ai_state);
                        ai_popover = None;
                        ai_state = None;
                        return;
                    }
                    if settings_win.as_ref().map(|s| s.window_id()) == Some(window_id) {
                        settings_win = None;
                        return;
                    }
                }

                if let WindowEvent::ModifiersChanged(m) = event {
                    modifiers = m;
                    return;
                }

                // A. Stage ① Overlay
                if let Some(ov) = &mut overlay {
                    if let Some(idx) = ov.index_for_window(window_id) {
                        ov.active_display = idx;
                        let action = match event {
                            WindowEvent::CursorMoved { position, .. } => {
                                let scale = ov.displays[idx].frame.scale_factor;
                                let pt = Point::new(position.x / scale, position.y / scale);
                                ov.update_hover_snap(idx, pt);
                                let display = &mut ov.displays[idx];
                                match display.state.on_pointer_move(pt) {
                                    CaptureAction::Redraw => {
                                        display.window.request_redraw();
                                        CaptureAction::None
                                    }
                                    action => action,
                                }
                            }
                            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                                (MouseButton::Left, ElementState::Pressed) => {
                                    let now = Instant::now();
                                    let pt = ov.displays[idx].state.cursor;
                                    let act = ov.displays[idx].handle_left_down(pt);
                                    if matches!(act, CaptureAction::Redraw)
                                        && ov.displays[idx].state.active_tool.is_none()
                                        && !ov.displays[idx].hud_layout.contains_hud(pt)
                                        && now.duration_since(last_click_at) < Duration::from_millis(320)
                                    {
                                        if overlay_ocr_only {
                                            CaptureAction::RunOcr
                                        } else {
                                            CaptureAction::CopyAndExit
                                        }
                                    } else {
                                        last_click_at = now;
                                        act
                                    }
                                }
                                (MouseButton::Left, ElementState::Released) => {
                                    let was_selecting =
                                        ov.displays[idx].state.mode == inkcap_core::CaptureMode::Selecting;
                                    let act = ov.displays[idx].state.on_pointer_up();
                                    if ov.displays[idx].state.selection.is_some() {
                                        if overlay_ocr_only {
                                            CaptureAction::RunOcr
                                        } else if was_selecting
                                            && matches!(ov.purpose, OverlayPurpose::Screenshot)
                                        {
                                            if let Some((rgba, w, h, sel)) =
                                                ov.export_active(&text_renderer)
                                            {
                                                let sf = ov.displays[ov.active_display]
                                                    .frame
                                                    .scale_factor;
                                                last_selection = Some(sel);
                                                overlay = None;
                                                present_captured(
                                                    rgba,
                                                    w,
                                                    h,
                                                    sf,
                                                    &config,
                                                    &platform,
                                                    &mut history,
                                                    &tray,
                                                    &mut save_seq,
                                                    elwt,
                                                    &text_renderer,
                                                    &mut thumbnail,
                                                    &mut editor,
                                                    None,
                                                );
                                                return;
                                            }
                                            act
                                        } else {
                                            act
                                        }
                                    } else {
                                        act
                                    }
                                }
                                (MouseButton::Right, ElementState::Pressed) => {
                                    ov.displays[idx].state.on_right_click()
                                }
                                _ => CaptureAction::None,
                            },
                            WindowEvent::KeyboardInput { event: key_ev, .. }
                                if key_ev.state == ElementState::Pressed =>
                            {
                                handle_overlay_key(ov, idx, &key_ev.logical_key, modifiers)
                            }
                            _ => CaptureAction::None,
                        };

                        match action {
                            CaptureAction::None => {}
                            CaptureAction::Redraw => {
                                let purpose = ov.purpose;
                                if let Some(disp) = ov.displays.get_mut(idx) {
                                    disp.redraw(
                                        purpose,
                                        config.general.color_copy_format,
                                        config.general.show_magnifier,
                                        &text_renderer,
                                    );
                                }
                            }
                            CaptureAction::ToggleRecSysAudio
                            | CaptureAction::ToggleRecMic
                            | CaptureAction::ToggleRecFormat
                            | CaptureAction::ToggleRecRetina => {
                                if let OverlayPurpose::Record(ref mut opts) = ov.purpose {
                                    match action {
                                        CaptureAction::ToggleRecSysAudio => opts.sys_audio = !opts.sys_audio,
                                        CaptureAction::ToggleRecMic => opts.mic = !opts.mic,
                                        CaptureAction::ToggleRecFormat => opts.format_gif = !opts.format_gif,
                                        CaptureAction::ToggleRecRetina => opts.retina_2x = !opts.retina_2x,
                                        _ => {}
                                    }
                                    let purpose = ov.purpose;
                                    if let Some(disp) = ov.displays.get_mut(idx) {
                                        disp.redraw(
                                            purpose,
                                            config.general.color_copy_format,
                                            config.general.show_magnifier,
                                            &text_renderer,
                                        );
                                    }
                                }
                            }
                            CaptureAction::StartRecording { fullscreen } => {
                                let rec_opts = match ov.purpose {
                                    OverlayPurpose::Record(o) => o,
                                    OverlayPurpose::Screenshot => RecordOverlayOptions {
                                        sys_audio: config.recording.capture_system_audio,
                                        mic: config.recording.capture_microphone,
                                        format_gif: config.recording.default_format == "gif",
                                        retina_2x: config.recording.retina_2x,
                                    },
                                };
                                let disp = &ov.displays[idx];
                                let logical = disp.frame.logical_rect;
                                let local_opt = if fullscreen {
                                    Some(Rect::new(0.0, 0.0, logical.w, logical.h))
                                } else {
                                    disp.state.selection
                                };
                                let Some(local) = local_opt else {
                                    return;
                                };
                                let global = Rect::new(
                                    logical.x + local.x,
                                    logical.y + local.y,
                                    local.w,
                                    local.h,
                                );
                                let display_id = disp.frame.id;
                                let scale = disp.frame.scale_factor;
                                let window_id = if fullscreen {
                                    0
                                } else {
                                    disp.state.selected_window_id.unwrap_or(0)
                                };
                                // Immediately release MmapFrameBuffer before launching inkcap-rec
                                overlay = None;
                                match spawn_recorder_subprocess(
                                    display_id,
                                    local,
                                    global,
                                    window_id,
                                    scale,
                                    rec_opts,
                                    &config,
                                ) {
                                    Ok(child) => {
                                        rec_child = Some(child);
                                        tray.set_recording(&history, &config.hotkeys, true);
                                    }
                                    Err(e) => error!("failed to launch inkcap-rec: {e}"),
                                }
                            }
                            CaptureAction::CopyColor => {
                                if let Some(col) = ov.current_color_string(config.general.color_copy_format) {
                                    let _ = platform.write_text(&col);
                                    info!("Copied color: {col}");
                                }
                            }
                            CaptureAction::EnterEditor => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    let sf = ov.displays[ov.active_display].frame.scale_factor;
                                    last_selection = Some(sel);
                                    overlay = None;
                                    present_captured(
                                        rgba,
                                        w,
                                        h,
                                        sf,
                                        &config,
                                        &platform,
                                        &mut history,
                                        &tray,
                                        &mut save_seq,
                                        elwt,
                                        &text_renderer,
                                        &mut thumbnail,
                                        &mut editor,
                                        Some(AfterCropMode::Editor),
                                    );
                                } else {
                                    overlay = None;
                                }
                            }
                            CaptureAction::CopyAndExit => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some(sel);
                                    let _ = platform.write_image(&rgba, w, h);
                                    history.push("截图", w, h, rgba);
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                overlay = None;
                            }
                            CaptureAction::SaveAndExit => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    let sf = ov.displays[ov.active_display].frame.scale_factor;
                                    last_selection = Some(sel);
                                    if !save_screenshot(&config, &rgba, w, h, sf, &mut save_seq) {
                                        return;
                                    }
                                    history.push("已保存截图", w, h, rgba);
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                overlay = None;
                            }
                            CaptureAction::PinSelection => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some(sel);
                                    let _ = pins.add_pin(elwt, rgba, w, h, sel.w, sel.h, false, None);
                                }
                                overlay = None;
                            }
                            CaptureAction::RunOcr => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some(sel);
                                    match platform.recognize_text_with_options(
                                        &rgba,
                                        w,
                                        h,
                                        &config.general.ocr_language,
                                        config.general.ocr_remove_line_breaks,
                                    ) {
                                        Ok(text) => {
                                            let _ = platform.write_text(&text);
                                            info!("Vision OCR copied {} chars", text.chars().count());
                                        }
                                        Err(e) => error!("OCR failed: {e}"),
                                    }
                                }
                                overlay = None;
                                overlay_ocr_only = false;
                            }
                            CaptureAction::OpenAiPreset(preset_id) => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some(sel);
                                    overlay = None;
                                    open_ai_for_image(&config, &platform, &rt, &proxy, elwt, &mut ai_popover, &mut ai_state, &rgba, w, h, &preset_id);
                                } else {
                                    overlay = None;
                                }
                            }
                            CaptureAction::Cancel => {
                                overlay = None;
                                overlay_ocr_only = false;
                            }
                        }
                        return;
                    }
                }

                // B. Shottr Floating Preview Thumbnail Card (Screenshot 6)
                if let Some(th) = &mut thumbnail {
                    if th.window_id() == window_id {
                        match event {
                            WindowEvent::CursorMoved { position, .. } => {
                                th.cursor = Point::new(position.x / th.scale_factor, position.y / th.scale_factor);
                                th.redraw();
                            }
                            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                                let pt = th.cursor;
                                if let Some(hit) = th.on_left_down(pt) {
                                    let (rgba, w, h, sf) = (th.rgba.clone(), th.img_w, th.img_h, th.scale_factor);
                                    match hit {
                                        ThumbnailHit::Close => thumbnail = None,
                                        ThumbnailHit::Edit => {
                                            thumbnail = None;
                                            if let Ok(ed) = ShottrEditorSession::open(
                                                elwt,
                                                rgba,
                                                w,
                                                h,
                                                sf,
                                                config.general.prefer_100_zoom,
                                                config.general.editor_always_on_top,
                                                &config.ai.presets,
                                                &text_renderer,
                                            ) {
                                                editor = Some(ed);
                                            }
                                        }
                                        ThumbnailHit::Copy => {
                                            let _ = platform.write_image(&rgba, w, h);
                                            thumbnail = None;
                                        }
                                        ThumbnailHit::Save => {
                                            if save_screenshot(&config, &rgba, w, h, sf, &mut save_seq) {
                                                thumbnail = None;
                                            } else {
                                                th.expires_at = None;
                                            }
                                        }
                                        ThumbnailHit::Ocr => {
                                            if let Ok(text) = platform.recognize_text_with_options(
                                                &rgba,
                                                w,
                                                h,
                                                &config.general.ocr_language,
                                                config.general.ocr_remove_line_breaks,
                                            ) {
                                                let _ = platform.write_text(&text);
                                                info!("Thumbnail OCR copied {} chars", text.chars().count());
                                            }
                                        }
                                        ThumbnailHit::Pin => {
                                            let lw = (w as f64 / sf).clamp(120.0, 720.0);
                                            let lh = (h as f64 / sf).clamp(80.0, 540.0);
                                            let _ = pins.add_pin(elwt, rgba, w, h, lw, lh, false, None);
                                            thumbnail = None;
                                        }
                                        ThumbnailHit::Ai => {
                                            thumbnail = None;
                                            let preset_id = config.ai.presets.first().map(|p| p.id.clone()).unwrap_or_else(|| "error".to_string());
                                            open_ai_for_image(&config, &platform, &rt, &proxy, elwt, &mut ai_popover, &mut ai_state, &rgba, w, h, &preset_id);
                                        }
                                        ThumbnailHit::DragBar => {}
                                    }
                                }
                            }
                            WindowEvent::KeyboardInput { event: key_ev, .. }
                                if key_ev.state == ElementState::Pressed && key_ev.logical_key == Key::Escape =>
                            {
                                thumbnail = None;
                            }
                            _ => {}
                        }
                        return;
                    }
                }

                // C. Shottr 1:1 Unified Top-Toolbar Editor (Screenshot 7)
                if let Some(ed) = &mut editor {
                    if ed.window_id() == window_id {
                        let sf = ed.scale_factor;
                        let action = match event {
                            WindowEvent::CursorMoved { position, .. } => {
                                ed.on_pointer_move(Point::new(position.x / sf, position.y / sf))
                            }
                            WindowEvent::MouseWheel { delta, .. } => {
                                let dy = match delta {
                                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                                    MouseScrollDelta::PixelDelta(pos) => pos.y * 0.04,
                                    _ => 0.0,
                                };
                                if dy.abs() > 0.01 {
                                    ed.adjust_zoom(dy * 0.08);
                                    EditorAction::Redraw
                                } else {
                                    EditorAction::None
                                }
                            }
                            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                                (MouseButton::Left, ElementState::Pressed) => {
                                    let pt = ed.cursor;
                                    ed.on_left_down(pt)
                                }
                                (MouseButton::Left, ElementState::Released) => ed.on_left_up(),
                                _ => EditorAction::None,
                            },
                            WindowEvent::KeyboardInput { event: key_ev, .. }
                                if key_ev.state == ElementState::Pressed =>
                            {
                                ed.on_key(&key_ev.logical_key, modifiers)
                            }
                            WindowEvent::Resized(_) => EditorAction::Redraw,
                            _ => EditorAction::None,
                        };

                        match action {
                            EditorAction::None => {}
                            EditorAction::Redraw => ed.redraw(&config.ai.presets, &text_renderer),
                            EditorAction::CopyColor(hex) => {
                                let _ = platform.write_text(&hex);
                                info!("Copied color from editor: {hex}");
                            }
                            EditorAction::CopyAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                let _ = platform.write_image(&rgba, w, h);
                                history.push("编辑截图", w, h, rgba);
                                tray.refresh_menu(&history, &config.hotkeys);
                                editor = None;
                            }
                            EditorAction::SaveAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                if !save_screenshot(&config, &rgba, w, h, ed.scale_factor, &mut save_seq) {
                                    return;
                                }
                                history.push("已保存截图", w, h, rgba);
                                tray.refresh_menu(&history, &config.hotkeys);
                                editor = None;
                            }
                            EditorAction::PinAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                let lw = (w as f64 / ed.scale_factor).clamp(120.0, 760.0);
                                let lh = (h as f64 / ed.scale_factor).clamp(80.0, 560.0);
                                let _ = pins.add_pin(elwt, rgba, w, h, lw, lh, false, None);
                                editor = None;
                            }
                            EditorAction::RunOcr => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                match platform.recognize_text_with_options(
                                    &rgba,
                                    w,
                                    h,
                                    &config.general.ocr_language,
                                    config.general.ocr_remove_line_breaks,
                                ) {
                                    Ok(text) => {
                                        let _ = platform.write_text(&text);
                                        info!("Vision OCR copied {} chars", text.chars().count());
                                    }
                                    Err(e) => error!("OCR failed: {e}"),
                                }
                            }
                            EditorAction::OpenAiPreset(preset_id) => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                open_ai_for_image(&config, &platform, &rt, &proxy, elwt, &mut ai_popover, &mut ai_state, &rgba, w, h, &preset_id);
                            }
                            EditorAction::Minimize => {
                                ed.window.set_minimized(true);
                            }
                            EditorAction::ToggleMaximize => {
                                ed.window.set_maximized(!ed.window.is_maximized());
                            }
                            EditorAction::Close => {
                                // Honor Shottr Advanced "Action when hiding with Esc"
                                if config.general.esc_copy_image || config.general.esc_save_image {
                                    let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                    if config.general.esc_copy_image {
                                        let _ = platform.write_image(&rgba, w, h);
                                    }
                                    if config.general.esc_save_image
                                        && !save_screenshot(&config, &rgba, w, h, ed.scale_factor, &mut save_seq)
                                    {
                                        return;
                                    }
                                    history.push("编辑截图", w, h, rgba);
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                editor = None;
                            }
                        }
                        return;
                    }
                }

                // D. Floating Pin windows
                if let Some(pidx) = pins.index_for_window(window_id) {
                    match event {
                        WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                            let _ = pins.items[pidx].window.drag_window();
                        }
                        WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                            pins.active_menu_pin = Some(pins.items[pidx].id);
                            pins.items[pidx].show_context_menu();
                        }
                        WindowEvent::MouseWheel { delta, .. } => {
                            let dy = match delta {
                                MouseScrollDelta::LineDelta(_, y) => y as f64,
                                MouseScrollDelta::PixelDelta(pos) => pos.y * 0.05,
                                _ => 0.0,
                            };
                            if dy.abs() > 0.01 {
                                if modifiers.alt_key() {
                                    pins.items[pidx].adjust_alpha(dy * 0.08);
                                } else {
                                    let ns = pins.items[pidx].scale + dy * 0.08;
                                    pins.items[pidx].set_scale(ns);
                                }
                            }
                        }
                        WindowEvent::Resized(_) => pins.items[pidx].render(),
                        WindowEvent::KeyboardInput { event: key_ev, .. }
                            if key_ev.state == ElementState::Pressed && key_ev.logical_key == Key::Escape =>
                        {
                            let id = pins.items[pidx].id;
                            pins.remove_by_id(id);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    });
}

fn ensure_capture_permission() -> bool {
    if !has_screen_capture_permission() {
        let granted = request_screen_capture_permission();
        if !granted {
            warn!("Screen Recording permission not granted. Enable Inkcap in System Settings -> Privacy & Security -> Screen Recording.");
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn present_captured<T: 'static>(
    rgba: Vec<u8>,
    w: u32,
    h: u32,
    sf: f64,
    config: &AppConfig,
    platform: &DefaultPlatform,
    history: &mut MemoryHistory,
    tray: &TrayController,
    save_seq: &mut u32,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    text_renderer: &TextRenderer,
    thumbnail: &mut Option<ThumbnailSession>,
    editor: &mut Option<ShottrEditorSession>,
    override_crop_mode: Option<AfterCropMode>,
) {
    if config.general.after_copy {
        let _ = platform.write_image(&rgba, w, h);
    }
    let save_failed = config.general.after_save
        && !save_screenshot(config, &rgba, w, h, sf, save_seq);
    history.push("截图", w, h, rgba.clone());
    tray.refresh_menu(history, &config.hotkeys);

    if !config.general.after_show && !save_failed {
        return;
    }

    let mode = if config.general.after_show {
        override_crop_mode.unwrap_or(config.general.after_crop_mode)
    } else {
        AfterCropMode::Thumbnail
    };
    match mode {
        AfterCropMode::Thumbnail => {
            *editor = None;
            let timeout = if save_failed { 0 } else { config.general.hide_thumbnail_secs };
            match ThumbnailSession::open(elwt, rgba, w, h, sf, timeout) {
                Ok(th) => *thumbnail = Some(th),
                Err(e) => error!("thumbnail open failed: {e}"),
            }
        }
        AfterCropMode::Editor => {
            *thumbnail = None;
            ensure_edit_menu(true);
            match ShottrEditorSession::open(
                elwt,
                rgba,
                w,
                h,
                sf,
                config.general.prefer_100_zoom,
                config.general.editor_always_on_top,
                &config.ai.presets,
                text_renderer,
            ) {
                Ok(ed) => *editor = Some(ed),
                Err(e) => error!("editor open failed: {e}"),
            }
        }
    }
}

fn handle_overlay_key(
    ov: &mut OverlaySession,
    idx: usize,
    key: &Key,
    mods: ModifiersState,
) -> CaptureAction {
    let sm = &mut ov.displays[idx].state;
    if let Some((_, ref mut text)) = sm.text_input {
        match key {
            Key::Escape => {
                sm.text_input = None;
                return CaptureAction::Redraw;
            }
            Key::Enter => {
                sm.commit_text_input();
                return CaptureAction::Redraw;
            }
            Key::Backspace => {
                text.pop();
                return CaptureAction::Redraw;
            }
            Key::Character(s) => {
                text.push_str(s);
                return CaptureAction::Redraw;
            }
            _ => return CaptureAction::None,
        }
    }

    let step = if mods.shift_key() { 10.0 } else { 1.0 };
    let is_record = matches!(ov.purpose, OverlayPurpose::Record(_));
    match key {
        Key::Escape => CaptureAction::Cancel,
        Key::Enter => {
            if is_record {
                CaptureAction::StartRecording { fullscreen: false }
            } else {
                CaptureAction::CopyAndExit
            }
        }
        Key::Space => CaptureAction::EnterEditor,
        Key::ArrowLeft => sm.nudge_selection(-step, 0.0),
        Key::ArrowRight => sm.nudge_selection(step, 0.0),
        Key::ArrowUp => sm.nudge_selection(0.0, -step),
        Key::ArrowDown => sm.nudge_selection(0.0, step),
        Key::Backspace | Key::Delete => {
            if sm.scene.delete_selected() {
                CaptureAction::Redraw
            } else {
                CaptureAction::None
            }
        }
        Key::Character(ch) => {
            let lower = ch.to_lowercase();
            if lower == "c" && !mods.super_key() && !mods.control_key() {
                CaptureAction::CopyColor
            } else if lower == "e" && !mods.super_key() && !mods.control_key() {
                CaptureAction::EnterEditor
            } else if lower == "s" && (mods.super_key() || mods.control_key()) {
                CaptureAction::SaveAndExit
            } else if lower == "z" && (mods.super_key() || mods.control_key()) {
                if mods.shift_key() {
                    sm.scene.redo();
                } else {
                    sm.scene.undo();
                }
                CaptureAction::Redraw
            } else {
                CaptureAction::None
            }
        }
        _ => CaptureAction::None,
    }
}

fn pin_from_clipboard<T: 'static>(
    platform: &DefaultPlatform,
    text_renderer: &TextRenderer,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    pins: &mut PinManager,
) {
    match platform.read_content() {
        Ok(ClipboardContent::Image { width, height, rgba }) => {
            let lw = (width as f64 * 0.5).clamp(120.0, 720.0);
            let lh = (height as f64 * 0.5).clamp(80.0, 540.0);
            let _ = pins.add_pin(elwt, rgba, width, height, lw, lh, false, None);
        }
        Ok(ClipboardContent::Text(text)) => {
            let (rgba, w, h) = render_pin_text_card(&text, 480, text_renderer);
            let _ = pins.add_pin(elwt, rgba, w, h, w as f64, h as f64, true, Some(text));
        }
        _ => info!("Clipboard empty — nothing to pin"),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_pin_context_action<T: 'static>(
    menu_id: &str,
    pin_id: u64,
    pins: &mut PinManager,
    platform: &DefaultPlatform,
    config: &AppConfig,
    save_seq: &mut u32,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    ai_popover: &mut Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
) {
    match menu_id {
        PIN_CTX_COPY => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                if let Some(t) = &pin.text_content {
                    let _ = platform.write_text(t);
                } else {
                    let _ = platform.write_image(&pin.rgba, pin.width, pin.height);
                }
            }
        }
        PIN_CTX_SAVE => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                save_screenshot(config, &pin.rgba, pin.width, pin.height, 2.0, save_seq);
            }
        }
        PIN_CTX_OCR => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                if let Ok(text) = platform.recognize_text_with_options(
                    &pin.rgba,
                    pin.width,
                    pin.height,
                    &config.general.ocr_language,
                    config.general.ocr_remove_line_breaks,
                ) {
                    let _ = platform.write_text(&text);
                }
            }
        }
        PIN_CTX_AI => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                let (rgba, w, h) = (pin.rgba.clone(), pin.width, pin.height);
                let preset_id = config.ai.presets.first().map(|p| p.id.clone()).unwrap_or_else(|| "error".to_string());
                open_ai_for_image(config, platform, rt, proxy, elwt, ai_popover, ai_state, &rgba, w, h, &preset_id);
            }
        }
        PIN_CTX_RESET => {
            if let Some(pin) = pins.find_by_id_mut(pin_id) {
                pin.set_scale(1.0);
                pin.reset_alpha();
            }
        }
        PIN_CTX_CLOSE => pins.remove_by_id(pin_id),
        _ => {}
    }
}

fn cancel_ai(ai_state: &mut Option<AiContextState>) {
    if let Some(st) = ai_state {
        if let Some(tok) = st.cancel.take() {
            tok.cancel();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn open_ai_for_image<T: 'static>(
    config: &AppConfig,
    platform: &DefaultPlatform,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    ai_popover: &mut Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    rgba: &[u8],
    width: u32,
    height: u32,
    preset_id: &str,
) {
    let prepared = match prepare_vision_image(
        rgba,
        width,
        height,
        config.ai.max_image_edge,
        config.ai.image_quality,
        config.ai.image_format == "png",
    ) {
        Ok(img) => img,
        Err(e) => {
            error!("AI image preprocess failed: {e}");
            return;
        }
    };
    let Some(provider_cfg) = config.active_provider() else { return; };
    let init = AiPopoverInit {
        is_local: provider_cfg.is_local,
        provider_label: provider_cfg.label.clone(),
        model: provider_cfg.model.clone(),
        active_preset: preset_id.to_string(),
        presets: config
            .ai
            .presets
            .iter()
            .map(|p| AiPresetLite {
                id: p.id.clone(),
                title: p.title.clone(),
            })
            .collect(),
    };

    ensure_edit_menu(true);
    let p = proxy.clone();
    match AiPopoverHandle::open(elwt, &init, move |ipc| {
        let _ = p.send_event(AppEvent::AiIpc(ipc));
    }) {
        Ok(handle) => {
            configure_standard_dark_titlebar(handle.native_window_ptr());
            *ai_popover = Some(handle);
            *ai_state = Some(AiContextState {
                image_bytes: prepared.bytes,
                mime_type: prepared.mime_type,
                cancel: None,
                #[cfg(feature = "clipboard")]
                text_context: None,
            });
            if let Some(preset) = config.ai.presets.iter().find(|pr| pr.id == preset_id) {
                spawn_ai_request(config, platform, rt, proxy, ai_popover, ai_state, preset.system_prompt.clone(), preset.user_prompt.clone());
            }
        }
        Err(e) => error!("AI popover failed: {e}"),
    }
}

#[cfg(feature = "clipboard")]
fn clipboard_text_preset_prompt(preset_id: &str, text: &str) -> (String, String) {
    let (sys, instruction) = match preset_id {
        "translate" => (
            "你是一个准确克制的翻译助手。保留技术术语和原有排版。",
            "请将以下文本翻译成自然流畅的中文；若已是中文则翻译成简洁地道的英文：",
        ),
        "summarize" => (
            "你是精炼的信息总结助手，使用简洁的项目符号输出核心要点。",
            "请总结以下内容的核心要点：",
        ),
        "structure" => (
            "你是结构化整理助手，仅输出清晰的 Markdown 列表、表格或代码块。",
            "请把以下内容整理为结构化 Markdown：",
        ),
        "explain" => (
            "你是资深研发工程师，先指出核心逻辑或根因，再给出简洁建议。",
            "请解释以下代码、命令或报错信息：",
        ),
        _ => (
            "你是克制高效的文字润色助手，直接输出润色后的结果。",
            "请润色以下文本，使其更清晰自然、无冗余：",
        ),
    };
    (sys.to_string(), format!("{instruction}\n\n```\n{text}\n```"))
}

#[cfg(feature = "clipboard")]
#[allow(clippy::too_many_arguments)]
fn open_ai_for_text<T: 'static>(
    config: &AppConfig,
    platform: &DefaultPlatform,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    ai_popover: &mut Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    text: String,
    preset_id: &str,
) {
    let Some(provider_cfg) = config.active_provider() else { return; };
    let presets = vec![
        AiPresetLite { id: "polish".into(), title: "润色精简".into() },
        AiPresetLite { id: "translate".into(), title: "中英互译".into() },
        AiPresetLite { id: "summarize".into(), title: "总结要点".into() },
        AiPresetLite { id: "structure".into(), title: "结构化整理".into() },
        AiPresetLite { id: "explain".into(), title: "解释代码/报错".into() },
    ];
    let init = AiPopoverInit {
        is_local: provider_cfg.is_local,
        provider_label: provider_cfg.label.clone(),
        model: provider_cfg.model.clone(),
        active_preset: preset_id.to_string(),
        presets,
    };

    ensure_edit_menu(true);
    let p = proxy.clone();
    match AiPopoverHandle::open(elwt, &init, move |ipc| {
        let _ = p.send_event(AppEvent::AiIpc(ipc));
    }) {
        Ok(handle) => {
            configure_standard_dark_titlebar(handle.native_window_ptr());
            *ai_popover = Some(handle);
            let (sys, usr) = clipboard_text_preset_prompt(preset_id, &text);
            *ai_state = Some(AiContextState {
                image_bytes: Vec::new(),
                mime_type: "text/plain",
                cancel: None,
                text_context: Some(text),
            });
            spawn_ai_request(config, platform, rt, proxy, ai_popover, ai_state, sys, usr);
        }
        Err(e) => error!("AI popover failed: {e}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_ai_request(
    config: &AppConfig,
    platform: &DefaultPlatform,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
    ai_popover: &Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    system_prompt: String,
    user_prompt: String,
) {
    let Some(provider_cfg) = config.active_provider().cloned() else { return; };
    let Some(state) = ai_state.as_mut() else { return; };
    let request = state.start_request();
    let api_key = if provider_cfg.is_local {
        None
    } else {
        platform.get_api_key(&provider_cfg.id).ok().flatten()
    };
    if let Some(pop) = ai_popover {
        pop.start_prompt(&user_prompt);
    }
    let provider = match build_provider(&provider_cfg, api_key) {
        Ok(p) => p,
        Err(e) => {
            let _ = proxy.send_event(AppEvent::AiStream {
                request,
                event: AiStreamEvent::Error { message: e.to_string() },
            });
            return;
        }
    };
    let req = AiRequest {
        image_bytes: state.image_bytes.clone(),
        mime_type: state.mime_type,
        system_prompt,
        user_prompt,
    };
    let p = proxy.clone();
    rt.spawn(async move {
        let response = tokio::select! {
            biased;
            _ = request.cancelled() => return,
            response = provider.stream_vision(req, request.clone()) => response,
        };
        match response {
            Ok(mut stream) => {
                while let Some(event) = stream.next().await {
                    if request.is_cancelled() {
                        break;
                    }
                    let _ = p.send_event(AppEvent::AiStream { request: request.clone(), event });
                }
            }
            Err(e) => {
                let _ = p.send_event(AppEvent::AiStream {
                    request,
                    event: AiStreamEvent::Error { message: e.to_string() },
                });
            }
        }
    });
}

fn save_screenshot(
    config: &AppConfig,
    rgba: &[u8],
    width: u32,
    height: u32,
    scale: f64,
    seq: &mut u32,
) -> bool {
    match save_rgba_file(config, rgba, width, height, scale, *seq) {
        Ok(path) => {
            *seq += 1;
            info!("Saved screenshot to {}", path.display());
            true
        }
        Err(reason) => {
            error!("Screenshot save failed: {reason}");
            inkcap_platform::show_error(&format!(
                "截图保存失败，请检查保存目录后重试。\n{}\n{reason}",
                config.expanded_save_dir().display()
            ));
            false
        }
    }
}

fn save_rgba_file(
    config: &AppConfig,
    rgba: &[u8],
    w: u32,
    h: u32,
    scale_factor: f64,
    seq: u32,
) -> Result<std::path::PathBuf, String> {
    let dir = config.expanded_save_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create save dir: {e}"))?;
    let (bytes, ext, out_w, out_h) = encode_image_with_options(
        rgba,
        w,
        h,
        scale_factor,
        config.general.save_format,
        config.general.downscale_retina_1x,
    )
    .map_err(|e| e.to_string())?;
    let name = config.render_filename(out_w, out_h, ext, seq);
    let path = dir.join(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).ok_or("invalid filename")?;
    for index in 0..=u32::MAX {
        let candidate = if index == 0 {
            path.clone()
        } else {
            path.with_file_name(format!("{stem}-{index}.{ext}"))
        };
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        };
        if let Err(e) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&candidate);
            return Err(format!("{}: {e}", candidate.display()));
        }
        return Ok(candidate);
    }
    Err("无法分配文件名".into())
}

#[allow(clippy::too_many_arguments)]
fn spawn_recorder_subprocess(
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
        .arg(format!("{:.1},{:.1},{:.1},{:.1}", local.x, local.y, local.w, local.h))
        .arg("--global-rect")
        .arg(format!("{:.1},{:.1},{:.1},{:.1}", global.x, global.y, global.w, global.h))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_and_closing_invalidates_queued_ai_events() {
        let mut state = AiContextState {
            image_bytes: Vec::new(),
            mime_type: "text/plain",
            cancel: None,
            #[cfg(feature = "clipboard")]
            text_context: None,
        };
        let queued = state.start_request().clone();
        let current = state.start_request();
        assert!(queued.is_cancelled());
        assert!(!current.is_cancelled());
        drop(state);
        assert!(current.is_cancelled());
    }

    #[test]
    fn saving_twice_preserves_both_images_and_propagates_io_errors() {
        let dir = std::env::temp_dir().join(format!("inkcap-save-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut cfg = AppConfig::default();
        cfg.general.save_dir = dir.to_string_lossy().into_owned();
        cfg.general.filename_template = "same.name".into();
        let first = save_rgba_file(&cfg, &[0; 4], 1, 1, 1.0, 1).unwrap();
        let saved = fs::read(&first).unwrap();
        let second = save_rgba_file(&cfg, &[255; 4], 1, 1, 1.0, 2).unwrap();
        cfg.general.save_dir = first.to_string_lossy().into_owned();
        assert!(save_rgba_file(&cfg, &[255; 4], 1, 1, 1.0, 3).is_err());
        let original = fs::read(&first).unwrap();
        let next = fs::read(&second).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(saved, original);
        assert_ne!(saved, next);
    }
}
