#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "clipboard")]
mod clipboard_ctrl;
mod editor_window;
mod feedback;
mod hotkeys;
mod image_jobs;
mod overlay_session;
mod pin_manager;
mod thumbnail_window;
mod tray;

use std::fs;
use std::io::{ErrorKind, Write};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use inkcap_ai::{build_provider, AiRequest, AiStreamEvent, PreparedImage};
use inkcap_core::{
    AfterCropMode, AppConfig, CaptureAction, MemoryHistory, Point, RecordingCodec,
    RecordingQuality, Rect, WindowRect,
};
use inkcap_platform::{
    acquire_single_instance, configure_standard_dark_titlebar, ensure_edit_menu,
    has_screen_capture_permission, open_keyboard_shortcuts_settings, pick_folder_dialog,
    request_screen_capture_permission, signal_recorder_stop, sync_launch_at_login,
    ClipboardContent, ClipboardService, DefaultPlatform, ScreenCapturer, SecretStore,
    WindowEnumerator,
};
use inkcap_render::{
    encode_image_with_options, render_pin_text_card, OverlayPurpose, RecordOverlayOptions,
    TextRenderer, ThumbnailHit,
};
#[cfg(feature = "clipboard")]
use inkcap_platform::FrontmostApp;
#[cfg(feature = "clipboard")]
use inkcap_ui_web::ClipboardPanelIpc;
use inkcap_ui_web::{
    AiPopoverHandle, AiPopoverInit, AiPopoverIpc, AiPresetLite, SettingsIpc, SettingsWindowHandle,
};
use muda::MenuEvent;
use tao::event::{ElementState, Event, MouseButton, MouseScrollDelta, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::keyboard::{Key, ModifiersState};
use tao::window::WindowId;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

#[cfg(feature = "clipboard")]
use crate::clipboard_ctrl::{ClipboardController, ClipboardIpcFollowup};
use crate::editor_window::{EditorAction, ShottrEditorSession};
use crate::feedback::Feedback;
use crate::hotkeys::{HotkeyAction, HotkeyController};
use crate::image_jobs::{ImageAction, ImageJobs, ImageResult, ImageSource, SaveTarget, Screenshot};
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
    WindowsEnumerated(WindowId, Vec<WindowRect>),
    AiStream { request: CancellationToken, event: AiStreamEvent },
    Saved(Result<std::path::PathBuf, String>),
    ImageReady {
        request: CancellationToken,
        change_count: Option<i64>,
        history_id: Option<u64>,
        #[cfg(feature = "clipboard")]
        loader: Option<inkcap_clipboard::ClipboardImageLoader>,
        result: Result<ImageResult, String>,
    },
    AiIpc(CancellationToken, AiPopoverIpc),
    SettingsIpc(Box<SettingsIpc>),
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
    ClipboardPreviewReady(clipboard_ctrl::ClipboardPreview),
    #[cfg(feature = "clipboard")]
    ExpandSnippet {
        snippet_id: String,
        keyword_char_len: usize,
    },
}

struct AiContextState {
    session: CancellationToken,
    image_bytes: Arc<Vec<u8>>,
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
        self.session.cancel();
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
    let should_sync_login = std::env::current_exe().ok().is_some_and(|p| {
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
    let mut last_selection: Option<(u32, Rect)> = None;
    let mut rec_child: Option<Child> = None;
    let mut modifiers = ModifiersState::default();
    let mut jobs = ImageJobs::new(rt.handle().clone(), proxy.clone());
    let mut quitting = false;
    let mut feedback: Option<Feedback> = None;

    let menu_rx = MenuEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    info!("Inkcap started in menu-bar accessory mode");

    event_loop.run(move |event, elwt, control_flow| {
        if quitting {
            *control_flow = jobs.saves.shutdown(event);
            return;
        }
        // Reap finished recording subprocess cleanly so tray label reverts to idle.
        if let Some(child) = rec_child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                rec_child = None;
                tray.set_recording(&history, &config.hotkeys, false);
            }
        }

        #[cfg(feature = "clipboard")]
        clipboard_ctrl.tick_housekeeping(&config.clipboard);

        let now = Instant::now();
        if feedback.as_ref().is_some_and(|f| f.expires <= now) {
            feedback = None;
        }
        if thumbnail.as_ref().and_then(|t| t.expires_at).is_some_and(|t| t <= now) {
            thumbnail = None;
        }
        let mut next_wait = thumbnail.as_ref().and_then(|t| t.expires_at)
            .into_iter().chain(feedback.as_ref().map(|f| f.expires)).min();
        #[cfg(feature = "clipboard")]
        if let Some(cb_wake) = clipboard_ctrl.next_wake_deadline(&config.clipboard) {
            next_wait = Some(next_wait.map_or(cb_wake, |w| w.min(cb_wake)));
        }
        if rec_child.is_some() {
            let poll_at = Instant::now() + Duration::from_secs(1);
            next_wait = Some(next_wait.map_or(poll_at, |w| w.min(poll_at)));
        }
        *control_flow = next_wait.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);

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
                    let mut next = config.clone();
                    next.general.launch_at_login = !config.general.launch_at_login;
                    match save_preferences(&config, &next) {
                        Ok(()) => config = next,
                        Err(message) => inkcap_platform::show_error(message),
                    }
                    tray.set_launch_at_login(&history, &config.hotkeys, config.general.launch_at_login);
                    if let Some(sw) = &settings_win {
                        sw.settings_result("login", config.general.launch_at_login, None);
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
                    jobs.saves.forget_history();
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
                                let _ = p.send_event(AppEvent::SettingsIpc(Box::new(ipc)));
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
                    quitting = true;
                    *control_flow = jobs.saves.shutdown(event);
                    return;
                }
                other => {
                    let history_action = other.strip_prefix(MENU_HIST_COPY_PREFIX)
                        .map(|id| (id, ImageAction::Copy))
                        .or_else(|| other.strip_prefix(MENU_HIST_PIN_PREFIX).map(|id| (id, ImageAction::Pin)));
                    if let Some((id, action)) = history_action {
                        if let Some(entry) = id.parse().ok().and_then(|id| history.get(id)).cloned() {
                            jobs.load(&config, action, ImageSource::History(entry));
                        }
                    } else if let Some(pin_id) = pins.active_menu_pin {
                        if let Some(message) = handle_pin_context_action(
                            other,
                            pin_id,
                            &mut pins,
                            &platform,
                            &config,
                            &mut jobs,
                        ) {
                            feedback = Feedback::show(elwt, &text_renderer, message);
                        }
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
                if let Some(f) = feedback.as_mut().filter(|f| f.window_id() == window_id) {
                    f.redraw();
                    return;
                }
                if let Some(ed) = editor.as_mut().filter(|ed| ed.window_id() == window_id) {
                    ed.redraw(&config.ai.presets, &text_renderer);
                } else if let Some(th) = thumbnail.as_mut().filter(|th| th.window_id() == window_id) {
                    th.redraw();
                } else if let Some(index) = pins.index_for_window(window_id) {
                    pins.items[index].render();
                }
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
                feedback = None;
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
                                enumerate_windows(&session, &rt, &proxy);
                                overlay = Some(session);
                            }
                            Err(e) => error!("record overlay open failed: {e}"),
                        }
                    }
                    Err(e) => error!("record screen capture failed: {e}"),
                }
            }
            Event::UserEvent(AppEvent::StartCapture { ocr_only }) => {
                feedback = None;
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
                                enumerate_windows(&session, &rt, &proxy);
                                overlay = Some(session);
                            }
                            Err(e) => error!("overlay open failed: {e}"),
                        }
                    }
                    Err(e) => error!("screen capture failed: {e}"),
                }
            }
            Event::UserEvent(action @ (AppEvent::CaptureFullscreen | AppEvent::RepeatArea | AppEvent::CaptureActiveWindow)) => {
                feedback = None;
                if !ensure_capture_permission() {
                    return;
                }
                let captured = match action {
                    AppEvent::CaptureFullscreen => platform.capture_fullscreen_rgba(),
                    AppEvent::RepeatArea => {
                        let Some((id, selection)) = last_selection else {
                            let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: false });
                            return;
                        };
                        let Ok(frame) = platform.capture_display_by_id(id) else {
                            last_selection = None;
                            let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: false });
                            return;
                        };
                        let bounds = Rect::new(0.0, 0.0, frame.logical_rect.w, frame.logical_rect.h);
                        let (rgba, w, h) = frame.crop_logical_rgba(selection.clamp_within(bounds));
                        Ok((rgba, w, h, frame.scale_factor))
                    }
                    AppEvent::CaptureActiveWindow => platform.capture_active_window(),
                    _ => unreachable!(),
                };
                match captured {
                    Ok((rgba, w, h, sf)) => present_captured(
                        rgba, w, h, sf, &config, &platform, &mut history, &tray, &mut jobs,
                        elwt, &text_renderer, &mut thumbnail, &mut editor, &mut feedback, None,
                    ),
                    Err(e) => error!("Screen capture failed: {e}"),
                }
            }
            Event::UserEvent(AppEvent::Saved(result)) => {
                let (save, success) = jobs.saves.complete(result);
                if success && overlay.is_none() {
                    feedback = Feedback::show(elwt, &text_renderer, "截图已保存");
                }
                let Screenshot { rgba, width, height, scale } = save.image;
                let history_title = match save.target {
                    SaveTarget::Editor(id, title) => {
                        if editor.as_ref().is_some_and(|ed| ed.window_id() == id) {
                            if !success {
                                return;
                            }
                            editor = None;
                        }
                        Some(title)
                    }
                    SaveTarget::Overlay(id) => {
                        if overlay.as_ref().is_some_and(|ov| ov.index_for_window(id).is_some()) {
                            if !success {
                                return;
                            }
                            overlay = None;
                            feedback = Feedback::show(elwt, &text_renderer, "截图已保存");
                        }
                        Some("已保存截图")
                    }
                    SaveTarget::Thumbnail(id) => {
                        if success && thumbnail.as_ref().is_some_and(|th| th.window_id() == id) {
                            thumbnail = None;
                        }
                        None
                    }
                    SaveTarget::Automatic => None,
                    SaveTarget::Pin => return,
                };
                if !save.keep_history {
                    return;
                }
                // A later capture can replace the source window while encoding.
                // Keep displaced edits available for retry without closing the new window.
                if let Some(title) = history_title {
                    let title = if success { title } else { "待保存截图" };
                    history.push_with_scale(title, width, height, rgba.clone(), scale);
                    tray.refresh_menu(&history, &config.hotkeys);
                }
                if !success {
                    if let Some(th) = thumbnail.as_mut().filter(|th| Arc::ptr_eq(&th.rgba, &rgba)) {
                        th.expires_at = None;
                    } else if editor.is_none() && thumbnail.is_none() && overlay.is_none() {
                        match ThumbnailSession::open(elwt, rgba, width, height, scale, 0) {
                            Ok(th) => thumbnail = Some(th),
                            Err(e) => error!("Could not reopen thumbnail: {e}"),
                        }
                    }
                }
            }
            Event::UserEvent(AppEvent::ImageReady {
                request, change_count, history_id, result,
                #[cfg(feature = "clipboard")]
                loader,
            }) => {
                if request.is_cancelled()
                    || change_count.is_some_and(|count| count != inkcap_platform::pasteboard_change_count())
                    || history_id.is_some_and(|id| history.get(id).is_none())
                {
                    return;
                }
                #[cfg(feature = "clipboard")]
                if loader.is_some_and(|loader| !clipboard_ctrl.is_current_image(&loader)) {
                    return;
                }
                match result {
                    Ok(ImageResult::Copy(image)) => {
                        if copied(platform.write_image(&image.rgba, image.width, image.height)) {
                            feedback = Feedback::show(elwt, &text_renderer, "图片已复制");
                        }
                    }
                    Ok(ImageResult::Ocr(text)) => {
                        if text.trim().is_empty() {
                            feedback = Feedback::show(elwt, &text_renderer, "未识别到文字");
                        } else if copied(platform.write_text(&text)) {
                            let message = format!("已复制 {} 个字符", text.chars().count());
                            feedback = Feedback::show(elwt, &text_renderer, &message);
                        }
                    }
                    Ok(ImageResult::Vision(prepared, preset)) => {
                        open_ai(&config, &proxy, elwt, &mut ai_popover, &mut ai_state,
                            AiInput::Image(prepared), preset);
                    }
                    Ok(ImageResult::Pin(image)) => {
                        let lw = (image.width as f64 * 0.5).clamp(120.0, 720.0);
                        let lh = (image.height as f64 * 0.5).clamp(80.0, 540.0);
                        let _ = pins.add_pin(elwt, image, lw, lh, None);
                    }
                    Err(reason) => inkcap_platform::show_error(&format!("图片处理失败：{reason}")),
                }
            }
            Event::UserEvent(AppEvent::WindowsEnumerated(id, wins)) => {
                if let Some(ov) = overlay.as_mut().filter(|ov| ov.index_for_window(id).is_some()) {
                    ov.apply_window_list(wins);
                }
            }
            // Events queued before a switch still carry the old request's token.
            Event::UserEvent(AppEvent::AiStream { request, event }) if !request.is_cancelled() => {
                if let Some(pop) = &ai_popover {
                    pop.push_stream_event(&event);
                }
            }
            Event::UserEvent(AppEvent::AiIpc(session, _)) if session.is_cancelled() => {}
            Event::UserEvent(AppEvent::AiIpc(_, msg)) => match msg {
                AiPopoverIpc::Close => {
                    jobs.cancel_vision();
                    cancel_ai(&mut ai_state);
                    ai_popover = None;
                    ai_state = None;
                }
                AiPopoverIpc::Stop => {
                    jobs.cancel_vision();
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
                    if let Some(ctx_text) = ai_state.as_ref().and_then(|s| s.text_context.as_deref()) {
                        let (sys, usr) = clipboard_text_preset_prompt(&preset_id, ctx_text);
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
            Event::UserEvent(AppEvent::SettingsIpc(msg)) => match *msg {
                SettingsIpc::SaveConfig { config: mut next, revision } => {
                    // AI and folder changes have their own save actions.
                    next.ai = config.ai.clone();
                    next.general.save_dir.clone_from(&config.general.save_dir);
                    if let Err(message) = save_preferences(&config, &next) {
                        if let Some(sw) = &settings_win {
                            sw.settings_result("rollback", (revision, &config, &hotkeys.conflicts), Some(message));
                        }
                        return;
                    }
                    let login_changed = next.general.launch_at_login != config.general.launch_at_login;
                    let limit_changed = next.general.memory_history_limit != config.general.memory_history_limit;
                    let shortcuts_changed = next.hotkeys != config.hotkeys;
                    #[cfg(feature = "clipboard")]
                    let shortcuts_changed = shortcuts_changed
                        || next.clipboard.enabled != config.clipboard.enabled
                        || next.clipboard.hotkey != config.clipboard.hotkey;
                    if limit_changed {
                        history.set_limit(next.general.memory_history_limit);
                    }
                    if shortcuts_changed {
                        hotkeys.apply_config(
                            &next.hotkeys,
                            #[cfg(feature = "clipboard")]
                            &next.clipboard,
                        );
                        if let Some(sw) = &settings_win {
                            sw.settings_result("conflicts", &hotkeys.conflicts, None);
                        }
                    }
                    #[cfg(feature = "clipboard")]
                    if next.clipboard != config.clipboard {
                        clipboard_ctrl.apply_config(&next.clipboard, &proxy);
                        tray.set_clipboard_state(
                            &history, &next.hotkeys, next.clipboard.enabled,
                            clipboard_ctrl.is_paused(), &next.clipboard.hotkey,
                        );
                        if let Some(sw) = &settings_win {
                            sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                        }
                    }
                    if login_changed {
                        tray.set_launch_at_login(&history, &next.hotkeys, next.general.launch_at_login);
                    } else if limit_changed || next.hotkeys != config.hotkeys {
                        tray.refresh_menu(&history, &next.hotkeys);
                    }
                    config = next;
                    if let Some(sw) = &settings_win {
                        let conflict = shortcuts_changed && !hotkeys.conflicts.is_empty();
                        let warning = conflict.then_some("设置已保存，部分快捷键存在冲突");
                        sw.settings_result("saved", revision, warning);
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
                SettingsIpc::PrepareClearHistory { keep_pinned } => {
                    if let Some(sw) = &settings_win {
                        let ids: Vec<_> = clipboard_ctrl.history_ids(keep_pinned).collect();
                        let pinned = clipboard_ctrl.history_ids(false).count() - clipboard_ctrl.history_ids(true).count();
                        sw.settings_result("confirmClear", (keep_pinned, ids, pinned), None);
                    }
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::ClearClipboardHistory { keep_pinned, ids } => {
                    let result = clipboard_ctrl.clear_history(keep_pinned, &ids);
                    if let Some(sw) = &settings_win {
                        sw.settings_result("cleared", ids.len(), result.err());
                        sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    }
                }
                SettingsIpc::SaveAiConfig { config: new_cfg, provider_id, api_key } => {
                    let mut next = config.clone();
                    next.ai = new_cfg.ai;
                    let key = api_key.trim();
                    let result = save_ai_preferences(&next, &platform, &provider_id, key);
                    if result.is_ok() {
                        if !key.is_empty() || config.active_provider().map(|p| (&p.id, &p.base_url))
                            != next.active_provider().map(|p| (&p.id, &p.base_url))
                        {
                            jobs.cancel_vision();
                        }
                        config = next;
                    }
                    if let Some(sw) = &settings_win {
                        sw.settings_result("ai", (), result.err());
                    }
                }
                SettingsIpc::OpenSystemShortcuts => {
                    open_keyboard_shortcuts_settings();
                }
                SettingsIpc::PickSaveFolder => {
                    if let Some(folder) = pick_folder_dialog() {
                        let mut next = config.clone();
                        next.general.save_dir = folder;
                        let result = save_preferences(&config, &next);
                        if result.is_ok() {
                            config = next;
                        }
                        if let Some(sw) = &settings_win {
                            sw.settings_result("folder", &config.general.save_dir, result.err());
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
            Event::UserEvent(AppEvent::ClipboardPreviewReady(preview)) => {
                clipboard_ctrl.on_preview_ready(preview);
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
                            if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                                let Some(preset) = config.ai.presets.first() else { return };
                                jobs.load(&config, ImageAction::Vision(preset.id.clone()), ImageSource::Clipboard(loader));
                            }
                        } else if let Some(text) = clipboard_ctrl.read_entry_text(&id) {
                            jobs.cancel_vision();
                            open_ai(&config, &proxy, elwt, &mut ai_popover, &mut ai_state,
                                AiInput::Text(text), "polish".into());
                        }
                    }
                    ClipboardIpcFollowup::RunOcr(id) => {
                        if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                            jobs.load(&config, ImageAction::Ocr, ImageSource::Clipboard(loader));
                        }
                    }
                    ClipboardIpcFollowup::PinToScreen(id) => {
                        if clipboard_ctrl.entry_kind_is_image(&id) {
                            if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                                jobs.load(&config, ImageAction::Pin, ImageSource::Clipboard(loader));
                            }
                        } else if let Some(text) = clipboard_ctrl.read_entry_text(&id) {
                            let (rgba, w, h) = render_pin_text_card(&text, 480, &text_renderer);
                            let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, 1.0), w as f64, h as f64, Some(text));
                        }
                    }
                }
            }
            Event::WindowEvent { window_id, event, .. } => {
                if let WindowEvent::ModifiersChanged(m) = event {
                    let shift_changed = modifiers.shift_key() != m.shift_key();
                    modifiers = m;
                    if shift_changed {
                        if let Some(ed) = editor.as_mut().filter(|ed| ed.window_id() == window_id) {
                            ed.update_constraint(m.shift_key());
                            ed.window.request_redraw();
                        }
                        if let Some(display) = overlay.as_mut().and_then(|ov| {
                            ov.displays.iter_mut().find(|d| d.window.id() == window_id)
                        }) {
                            if display.state.update_square_constraint(m.shift_key()) {
                                display.window.request_redraw();
                            }
                        }
                    }
                    return;
                }
                if jobs.saves.saving_window(window_id)
                    || (jobs.saves.saving_overlay() && overlay.as_ref().is_some_and(|ov| ov.index_for_window(window_id).is_some()))
                {
                    return;
                }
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
                        jobs.cancel_vision();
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
                                if display.last_click.is_some_and(|(_, start)| start.distance_to(pt) > 4.0) {
                                    display.last_click = None;
                                }
                                match display.state.drag_to(pt, modifiers.shift_key()) {
                                    CaptureAction::Redraw => {
                                        display.window.request_redraw();
                                        CaptureAction::None
                                    }
                                    action => action,
                                }
                            }
                            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                                (MouseButton::Left, ElementState::Pressed) => {
                                    let display = &mut ov.displays[idx];
                                    let pt = display.state.cursor;
                                    let can_finish = matches!(ov.purpose, OverlayPurpose::Screenshot)
                                        && display.state.active_tool.is_none()
                                        && !display.hud_layout.contains_hud(pt)
                                        && display.state.selection.is_some_and(|sel| {
                                            sel.contains(pt) && sel.hit_test_handle(pt, 9.0).is_none()
                                        });
                                    if display.double_click(pt, can_finish) {
                                        if overlay_ocr_only {
                                            CaptureAction::RunOcr
                                        } else {
                                            CaptureAction::CopyAndExit
                                        }
                                    } else {
                                        display.handle_left_down(pt)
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
                                                last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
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
                                                    &mut jobs,
                                                    elwt,
                                                    &text_renderer,
                                                    &mut thumbnail,
                                                    &mut editor,
                                                    &mut feedback,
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
                                if key_ev.logical_key == Key::Space && ov.displays[idx].state
                                    .set_selection_move(key_ev.state == ElementState::Pressed) =>
                            {
                                CaptureAction::None
                            }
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
                                ov.displays[idx].window.request_redraw();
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
                                    ov.displays[idx].window.request_redraw();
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
                                    if copied(platform.write_text(&col)) {
                                        feedback = Feedback::show(elwt, &text_renderer, &format!("已复制 {col}"));
                                    }
                                }
                            }
                            CaptureAction::EnterEditor => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    let sf = ov.displays[ov.active_display].frame.scale_factor;
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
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
                                        &mut jobs,
                                        elwt,
                                        &text_renderer,
                                        &mut thumbnail,
                                        &mut editor,
                                        &mut feedback,
                                        Some(AfterCropMode::Editor),
                                    );
                                } else {
                                    overlay = None;
                                }
                            }
                            CaptureAction::CopyAndExit => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    if !copied(platform.write_image(&rgba, w, h)) {
                                        return;
                                    }
                                    feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                    history.push_with_scale("截图", w, h, rgba, ov.displays[idx].frame.scale_factor);
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                overlay = None;
                            }
                            CaptureAction::SaveAndExit => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    let sf = ov.displays[ov.active_display].frame.scale_factor;
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    jobs.saves.enqueue(&config, Screenshot::new(rgba, w, h, sf), SaveTarget::Overlay(window_id));
                                }
                            }
                            CaptureAction::PinSelection => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, ov.displays[idx].frame.scale_factor), sel.w, sel.h, None);
                                }
                                overlay = None;
                            }
                            CaptureAction::RunOcr => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    jobs.process(&config, ImageAction::Ocr, Screenshot::new(rgba, w, h, ov.displays[idx].frame.scale_factor));
                                }
                                overlay = None;
                                overlay_ocr_only = false;
                            }
                            CaptureAction::OpenAiPreset(preset_id) => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    overlay = None;
                                    jobs.process(&config, ImageAction::Vision(preset_id), Screenshot::new(rgba, w, h, 1.0));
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
                                let sf = th.window.scale_factor();
                                let pt = Point::new(position.x / sf, position.y / sf);
                                if th.layout.hit_test(pt) != th.layout.hit_test(th.cursor) {
                                    th.window.request_redraw();
                                }
                                th.cursor = pt;
                            }
                            WindowEvent::CursorLeft { .. } => {
                                th.cursor = Point::new(-1.0, -1.0);
                                th.window.request_redraw();
                            }
                            WindowEvent::ScaleFactorChanged { .. } => th.window.request_redraw(),
                            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                                let pt = th.cursor;
                                if let Some(hit) = th.on_left_down(pt) {
                                    let (rgba, w, h, sf) = (th.rgba.clone(), th.img_w, th.img_h, th.image_scale);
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
                                            if !copied(platform.write_image(&rgba, w, h)) {
                                                return;
                                            }
                                            feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                            thumbnail = None;
                                        }
                                        ThumbnailHit::Save => {
                                            th.expires_at = None;
                                            jobs.saves.enqueue(&config, Screenshot::new(rgba, w, h, sf), SaveTarget::Thumbnail(window_id));
                                        }
                                        ThumbnailHit::Ocr => {
                                            jobs.process(&config, ImageAction::Ocr, Screenshot::new(rgba, w, h, sf));
                                        }
                                        ThumbnailHit::Pin => {
                                            let lw = (w as f64 / sf).clamp(120.0, 720.0);
                                            let lh = (h as f64 / sf).clamp(80.0, 540.0);
                                            let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, sf), lw, lh, None);
                                            thumbnail = None;
                                        }
                                        ThumbnailHit::Ai => {
                                            thumbnail = None;
                                            let preset_id = config.ai.presets.first().map(|p| p.id.clone()).unwrap_or_else(|| "error".to_string());
                                            jobs.process(&config, ImageAction::Vision(preset_id), Screenshot::new(rgba, w, h, 1.0));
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
                        let sf = ed.window.scale_factor();
                        let action = match event {
                            WindowEvent::CursorMoved { position, .. } => {
                                ed.on_pointer_move(Point::new(position.x / sf, position.y / sf), modifiers.shift_key())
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
                                    ed.on_left_down(pt, modifiers.alt_key(), &text_renderer)
                                }
                                (MouseButton::Left, ElementState::Released) => ed.on_left_up(),
                                _ => EditorAction::None,
                            },
                            WindowEvent::KeyboardInput { event: key_ev, .. }
                                if key_ev.state == ElementState::Pressed =>
                            {
                                ed.on_key(&key_ev.logical_key, modifiers)
                            }
                            WindowEvent::KeyboardInput { event: key_ev, .. } => ed.on_key_up(&key_ev.logical_key),
                            WindowEvent::Focused(false) => ed.on_focus_lost(),
                            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => EditorAction::Redraw,
                            _ => EditorAction::None,
                        };

                        match action {
                            EditorAction::None => {}
                            EditorAction::Redraw => ed.window.request_redraw(),
                            EditorAction::CopyColor(hex) => {
                                if copied(platform.write_text(&hex)) {
                                    feedback = Feedback::show(elwt, &text_renderer, &format!("已复制 {hex}"));
                                }
                            }
                            EditorAction::CopyAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                if !copied(platform.write_image(&rgba, w, h)) {
                                    return;
                                }
                                feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                history.push_with_scale("编辑截图", w, h, rgba, ed.image_scale);
                                tray.refresh_menu(&history, &config.hotkeys);
                                editor = None;
                            }
                            EditorAction::SaveAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                jobs.saves.enqueue(&config, Screenshot::new(rgba, w, h, ed.image_scale),
                                    SaveTarget::Editor(window_id, "已保存截图"));
                            }
                            EditorAction::PinAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                let lw = (w as f64 / ed.image_scale).clamp(120.0, 760.0);
                                let lh = (h as f64 / ed.image_scale).clamp(80.0, 560.0);
                                let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, ed.image_scale), lw, lh, None);
                                editor = None;
                            }
                            EditorAction::RunOcr => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                jobs.process(&config, ImageAction::Ocr, Screenshot::new(rgba, w, h, ed.image_scale));
                            }
                            EditorAction::OpenAiPreset(preset_id) => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                jobs.process(&config, ImageAction::Vision(preset_id), Screenshot::new(rgba, w, h, 1.0));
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
                                        if !copied(platform.write_image(&rgba, w, h)) {
                                            return;
                                        }
                                        feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                    }
                                    if config.general.esc_save_image {
                                        jobs.saves.enqueue(&config, Screenshot::new(rgba, w, h, ed.image_scale),
                                            SaveTarget::Editor(window_id, "编辑截图"));
                                        return;
                                    }
                                    history.push_with_scale("编辑截图", w, h, rgba, ed.image_scale);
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
                            pins.items[pidx].on_left_down();
                        }
                        WindowEvent::CursorMoved { position, .. } => {
                            pins.items[pidx].cursor = position;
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
                                if modifiers.alt_key() || modifiers.super_key() || modifiers.control_key() {
                                    pins.items[pidx].adjust_alpha(dy * 0.08);
                                } else {
                                    let ns = pins.items[pidx].scale + dy * 0.08;
                                    pins.items[pidx].set_scale(ns);
                                }
                            }
                        }
                        WindowEvent::Resized(_) => pins.items[pidx].window.request_redraw(),
                        WindowEvent::CloseRequested => {
                            pins.remove_by_id(pins.items[pidx].id);
                        }
                        WindowEvent::KeyboardInput { event: key_ev, .. }
                            if key_ev.state == ElementState::Pressed && !key_ev.repeat
                                && (modifiers.super_key() || modifiers.control_key()) =>
                        {
                            let Key::Character(ch) = key_ev.logical_key else { return };
                            let action = match ch.to_ascii_lowercase().as_str() {
                                "c" => PIN_CTX_COPY,
                                "s" => PIN_CTX_SAVE,
                                "0" => PIN_CTX_RESET,
                                _ => return,
                            };
                            if let Some(message) = handle_pin_context_action(
                                action, pins.items[pidx].id, &mut pins, &platform, &config, &mut jobs,
                            ) {
                                feedback = Feedback::show(elwt, &text_renderer, message);
                            }
                        }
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

fn enumerate_windows(
    session: &OverlaySession,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
) {
    let Some(display) = session.displays.first() else { return };
    let id = display.window.id();
    let proxy = proxy.clone();
    rt.spawn_blocking(move || {
        if let Ok(windows) = DefaultPlatform::default().list_visible_windows() {
            let _ = proxy.send_event(AppEvent::WindowsEnumerated(id, windows));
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

fn copied(result: Result<(), inkcap_platform::PlatformError>) -> bool {
    if let Err(error) = result {
        inkcap_platform::show_error(&format!("复制失败，请重试。\n{error}"));
        return false;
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
    jobs: &mut ImageJobs,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    text_renderer: &TextRenderer,
    thumbnail: &mut Option<ThumbnailSession>,
    editor: &mut Option<ShottrEditorSession>,
    feedback: &mut Option<Feedback>,
    override_crop_mode: Option<AfterCropMode>,
) {
    let copy_failed = config.general.after_copy && !copied(platform.write_image(&rgba, w, h));
    let rgba = Arc::new(rgba);
    let save_failed = config.general.after_save
        && !jobs.saves.enqueue(config, Screenshot::new(rgba.clone(), w, h, sf), SaveTarget::Automatic);
    history.push_with_scale("截图", w, h, rgba.clone(), sf);
    tray.refresh_menu(history, &config.hotkeys);

    if config.general.after_copy && !copy_failed && !config.general.after_save {
        *feedback = Feedback::show(elwt, text_renderer, "截图已复制");
    }
    if !config.general.after_show && !save_failed && !copy_failed {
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
            let timeout = if save_failed || copy_failed { 0 } else { config.general.hide_thumbnail_secs };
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

fn save_ai_preferences(
    next: &AppConfig,
    platform: &impl SecretStore,
    provider: &str,
    key: &str,
) -> Result<(), &'static str> {
    if next.active_provider().map(|p| p.id.as_str()) != Some(provider) {
        return Err("请选择有效的 AI 服务");
    }
    let previous = if key.is_empty() {
        None
    } else {
        let previous = platform.get_api_key(provider)
            .map_err(|_| "读取现有 API Key 失败，请检查系统凭据权限")?;
        platform.set_api_key(provider, key)
            .map_err(|_| "API Key 写入失败，请检查系统凭据权限后重试")?;
        previous
    };
    if let Err(e) = next.save() {
        error!("AI settings save failed: {e}");
        if !key.is_empty() {
            let restored = match previous {
                Some(old) => platform.set_api_key(provider, &old),
                None => platform.delete_api_key(provider),
            };
            if restored.is_err() {
                return Err("AI 配置写入失败，原 API Key 恢复失败，请重新设置");
            }
        }
        return Err("AI 配置写入失败，请检查配置目录权限");
    }
    Ok(())
}

fn save_preferences(current: &AppConfig, next: &AppConfig) -> Result<(), &'static str> {
    let login_changed = current.general.launch_at_login != next.general.launch_at_login;
    if login_changed {
        sync_launch_at_login(next.general.launch_at_login).map_err(|e| {
            warn!("sync launch_at_login failed: {e}");
            "开机启动设置失败，请检查系统权限"
        })?;
    }
    if let Err(e) = next.save() {
        error!("settings save failed: {e}");
        if login_changed && sync_launch_at_login(current.general.launch_at_login).is_err() {
            return Err("配置写入失败，请检查系统开机启动项");
        }
        return Err("设置保存失败，请检查配置目录权限和磁盘空间");
    }
    Ok(())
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
        Key::Space if !is_record && sm.selection.is_some() => CaptureAction::EnterEditor,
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
            let _ = pins.add_pin(elwt, Screenshot::new(rgba, width, height, 1.0), lw, lh, None);
        }
        Ok(ClipboardContent::Text(text)) => {
            let (rgba, w, h) = render_pin_text_card(&text, 480, text_renderer);
            let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, 1.0), w as f64, h as f64, Some(text));
        }
        _ => info!("Clipboard empty — nothing to pin"),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_pin_context_action(
    menu_id: &str,
    pin_id: u64,
    pins: &mut PinManager,
    platform: &DefaultPlatform,
    config: &AppConfig,
    jobs: &mut ImageJobs,
) -> Option<&'static str> {
    match menu_id {
        PIN_CTX_COPY => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                let result = if let Some(t) = &pin.text_content {
                    platform.write_text(t)
                } else {
                    platform.write_image(&pin.rgba, pin.width, pin.height)
                };
                return copied(result).then_some("贴图内容已复制");
            }
        }
        PIN_CTX_SAVE | PIN_CTX_OCR | PIN_CTX_AI => {
            if let Some(pin) = pins.find_by_id(pin_id) {
                let image = Screenshot::new(pin.rgba.clone(), pin.width, pin.height, pin.image_scale);
                match menu_id {
                    PIN_CTX_SAVE => {
                        jobs.saves.enqueue(config, image, SaveTarget::Pin);
                    }
                    PIN_CTX_OCR => jobs.process(config, ImageAction::Ocr, image),
                    _ => {
                        if let Some(preset) = config.ai.presets.first() {
                            jobs.process(config, ImageAction::Vision(preset.id.clone()), image);
                        }
                    }
                }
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
    None
}

fn cancel_ai(ai_state: &mut Option<AiContextState>) {
    if let Some(st) = ai_state {
        if let Some(tok) = st.cancel.take() {
            tok.cancel();
        }
    }
}

enum AiInput {
    Image(PreparedImage),
    #[cfg(feature = "clipboard")]
    Text(String),
}

fn open_ai<T: 'static>(
    config: &AppConfig,
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    ai_popover: &mut Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    input: AiInput,
    preset_id: String,
) {
    let Some(provider) = config.active_provider() else { return };
    let session = CancellationToken::new();
    let mut state = AiContextState {
        session: session.clone(),
        image_bytes: Arc::default(),
        mime_type: "text/plain",
        cancel: None,
        #[cfg(feature = "clipboard")]
        text_context: None,
    };
    let presets = match input {
        AiInput::Image(image) => {
            state.image_bytes = Arc::new(image.bytes);
            state.mime_type = image.mime_type;
            config.ai.presets.iter().map(|preset| AiPresetLite {
                id: preset.id.clone(),
                title: preset.title.clone(),
            }).collect()
        }
        #[cfg(feature = "clipboard")]
        AiInput::Text(text) => {
            state.text_context = Some(text);
            vec![
                AiPresetLite { id: "polish".into(), title: "润色精简".into() },
                AiPresetLite { id: "translate".into(), title: "中英互译".into() },
                AiPresetLite { id: "summarize".into(), title: "总结要点".into() },
                AiPresetLite { id: "structure".into(), title: "结构化整理".into() },
                AiPresetLite { id: "explain".into(), title: "解释代码/报错".into() },
            ]
        }
    };
    let init = AiPopoverInit {
        is_local: provider.is_local,
        provider_label: provider.label.clone(),
        model: provider.model.clone(),
        active_preset: preset_id,
        is_text: state.mime_type == "text/plain",
        presets,
    };
    ensure_edit_menu(true);
    let proxy = proxy.clone();
    match AiPopoverHandle::open(elwt, &init, move |ipc| {
        let _ = proxy.send_event(AppEvent::AiIpc(session.clone(), ipc));
    }) {
        Ok(handle) => {
            configure_standard_dark_titlebar(handle.native_window_ptr());
            *ai_popover = Some(handle);
            *ai_state = Some(state);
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
    let image = state.image_bytes.clone();
    let mime_type = state.mime_type;
    let p = proxy.clone();
    rt.spawn(async move {
        if request.is_cancelled() {
            return;
        }
        let req = AiRequest {
            image_bytes: image.as_ref().clone(),
            mime_type,
            system_prompt,
            user_prompt,
        };
        let response = tokio::select! {
            biased;
            _ = request.cancelled() => return,
            response = provider.stream_vision(req, request.clone()) => response,
        };
        match response {
            Ok(stream) => {
                forward_ai_stream(stream, &request, |event| {
                    let _ = p.send_event(AppEvent::AiStream { request: request.clone(), event });
                }).await;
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

async fn forward_ai_stream(
    mut stream: inkcap_ai::AiEventStream,
    request: &CancellationToken,
    mut emit: impl FnMut(AiStreamEvent),
) {
    let mut pending = String::new();
    let mut deadline = tokio::time::Instant::now();
    loop {
        let event = tokio::select! {
            biased;
            _ = request.cancelled() => return,
            _ = tokio::time::sleep_until(deadline), if !pending.is_empty() => {
                emit(AiStreamEvent::DeltaText { text: std::mem::take(&mut pending) });
                continue;
            }
            event = stream.next() => event,
        };
        match event {
            Some(AiStreamEvent::DeltaText { text }) => {
                if pending.is_empty() {
                    deadline = tokio::time::Instant::now() + Duration::from_millis(20);
                }
                pending.push_str(&text);
            }
            terminal => {
                if !pending.is_empty() {
                    emit(AiStreamEvent::DeltaText { text: pending });
                }
                emit(terminal.unwrap_or(AiStreamEvent::Done { usage: None }));
                return;
            }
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

    #[tokio::test]
    async fn ai_stream_flushes_before_terminal_events_and_drops_cancelled_output() {
        for terminal in [AiStreamEvent::Done { usage: None }, AiStreamEvent::Error { message: "failed".into() }] {
            let deltas = ["片", "段"].map(|text| AiStreamEvent::DeltaText { text: text.into() });
            let stream = futures_util::stream::iter(deltas.into_iter().chain([terminal.clone()]));
            let mut output = Vec::new();
            forward_ai_stream(Box::pin(stream), &CancellationToken::new(), |e| output.push(e)).await;
            assert!(matches!(&output[..], [AiStreamEvent::DeltaText { text }, end]
                if text == "片段" && std::mem::discriminant(end) == std::mem::discriminant(&terminal)));
        }
        let token = CancellationToken::new();
        token.cancel();
        let stream = futures_util::stream::iter([AiStreamEvent::Done { usage: None }]);
        forward_ai_stream(Box::pin(stream), &token, |_| panic!("cancelled event delivered")).await;
    }

    #[test]
    fn switching_and_closing_invalidates_queued_ai_events() {
        let mut state = AiContextState {
            session: CancellationToken::new(),
            image_bytes: Arc::default(),
            mime_type: "text/plain",
            cancel: None,
            #[cfg(feature = "clipboard")]
            text_context: None,
        };
        let queued = state.start_request().clone();
        let current = state.start_request();
        assert!(queued.is_cancelled());
        assert!(!current.is_cancelled());
        let popup = state.session.clone();
        drop(state);
        assert!(current.is_cancelled());
        assert!(popup.is_cancelled());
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
