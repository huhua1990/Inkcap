#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "clipboard")]
mod clipboard_ctrl;
#[cfg(feature = "lan-share")]
mod share_ctrl;
mod ai_session;
mod recording;
mod settings;
mod editor_window;
mod product;
mod feedback;
mod hotkeys;
mod image_jobs;
mod capture_history;
mod qr;
mod overlay_session;
mod pin_manager;
mod thumbnail_window;
mod tray;

use std::fs;
use std::io::{ErrorKind, Write};
use std::process::Child;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ai_session::{cancel_ai, open_ai, spawn_ai_request, AiContextState, AiInput};
use inkcap_ui_web::ocr::{OcrIpc, OcrPanel};
use inkcap_ui_web::text_pin::{TextPin, TextPinIpc};
use recording::spawn_recorder_subprocess;
use settings::{Change, Saved, SettingsWriter};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use inkcap_ai::AiStreamEvent;
use inkcap_core::{
    AfterCropMode, AppConfig, CaptureAction, MemoryHistory, Point, Rect, WindowRect,
};
use inkcap_platform::{
    acquire_single_instance, configure_standard_dark_titlebar, ensure_edit_menu,
    has_screen_capture_permission, open_keyboard_shortcuts_settings, pick_folder_dialog,
    request_screen_capture_permission, signal_recorder_stop, sync_launch_at_login,
    ClipboardContent, ClipboardService, DefaultPlatform, ScreenCapturer,
    WindowEnumerator,
};
use inkcap_render::{
    encode_image_with_options, OverlayPurpose, RecordOverlayOptions,
    TextRenderer, ThumbnailHit,
};
#[cfg(feature = "clipboard")]
use inkcap_platform::FrontmostApp;
#[cfg(feature = "clipboard")]
use inkcap_ui_web::ClipboardPanelIpc;
use inkcap_ui_web::{
    AiPopoverHandle, AiPopoverIpc, SettingsIpc, SettingsWindowHandle,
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
    #[cfg(feature = "lan-share")]
    Share(share_ctrl::Action),
    HotkeyPressed(u32),
    Menu(MenuEvent),
    StartCapture { ocr_only: bool },
    ToggleRecord,
    CaptureFullscreen,
    RepeatArea,
    CaptureActiveWindow,
    WindowsEnumerated(WindowId, Vec<WindowRect>),
    AiStream { request: CancellationToken, event: AiStreamEvent },
    NavigateHistory(bool),
    ProductReady(WindowId, CancellationToken, Result<product::Product, String>),
    Saved(Result<(std::path::PathBuf, Option<Screenshot>), String>),
    ImageReady {
        request: CancellationToken,
        change_count: Option<i64>,
        history_id: Option<u64>,
        #[cfg(feature = "clipboard")]
        loader: Option<inkcap_clipboard::ClipboardImageLoader>,
        result: Result<ImageResult, String>,
    },
    AiIpc(CancellationToken, AiPopoverIpc),
    OcrPanel(WindowId, OcrIpc),
    OpenAiText(String),
    OpenTextPin(String),
    TextPin(WindowId, TextPinIpc),
    TextSaved(Result<std::path::PathBuf, String>),
    SettingsIpc(Box<SettingsIpc>),
    OpenSettings,
    SettingsSaved(Saved, Result<Box<AppConfig>, &'static str>),
    #[cfg(target_os = "windows")]
    EditorTextInput(String),
    #[cfg(feature = "clipboard")]
    ToggleClipboardPanel,
    #[cfg(feature = "clipboard")]
    ClipboardCaptured {
        snapshot: clipboard_ctrl::CapturedContent,
        generation: i64,
        cc: i64,
        app: Option<FrontmostApp>,
    },
    #[cfg(feature = "clipboard")]
    ClipboardIpc(ClipboardPanelIpc),
    #[cfg(feature = "clipboard")]
    ClipboardPreviewReady(clipboard_ctrl::ClipboardPreview),
    #[cfg(feature = "clipboard")]
    ClipboardUsage(u64, Instant, u64),
    #[cfg(feature = "clipboard")]
    ClipboardCleared(Option<(WindowId, usize)>, bool),
    #[cfg(feature = "clipboard")]
    ExpandSnippet {
        snippet_id: String,
        keyword_char_len: usize,
    },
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
    // Native hotkey and menu messages can arrive while Tao is waiting. Forward
    // them before registering any shortcuts so even the first press wakes it.
    let hotkey_proxy = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            let _ = hotkey_proxy.send_event(AppEvent::HotkeyPressed(event.id));
        }
    }));
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = menu_proxy.send_event(AppEvent::Menu(event));
    })));
    #[cfg(target_os = "windows")]
    {
        let text_proxy = proxy.clone();
        inkcap_platform::windows::set_editor_text_handler(move |text| {
            let _ = text_proxy.send_event(AppEvent::EditorTextInput(text));
        });
    }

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
    let mut navigation = capture_history::Navigation::default();
    let mut history = MemoryHistory::new(config.general.memory_history_limit);
    let tray = TrayController::new(
        &history,
        &config.hotkeys,
        config.general.launch_at_login,
        #[cfg(feature = "clipboard")]
        config.clipboard.enabled,
        #[cfg(feature = "clipboard")]
        &config.clipboard.hotkey,
        #[cfg(feature = "lan-share")]
        config.lan_share.enabled,
        #[cfg(feature = "lan-share")]
        &config.lan_share.hotkey,
    )
    .expect("tray controller");
    let mut hotkeys = HotkeyController::new(
        &config.hotkeys,
        #[cfg(feature = "clipboard")]
        &config.clipboard,
        #[cfg(feature = "lan-share")]
        &config.lan_share,
    )
    .expect("global hotkey manager");
    #[cfg(feature = "clipboard")]
    let mut clipboard_ctrl = ClipboardController::default();
    #[cfg(feature = "clipboard")]
    clipboard_ctrl.apply_config(&config.clipboard, &proxy);

    #[cfg(feature = "lan-share")]
    let mut share = share_ctrl::ShareController::default();

    let mut overlay: Option<OverlaySession> = None;
    let mut overlay_ocr_only = false;
    let mut thumbnail: Option<ThumbnailSession> = None;
    let mut editor: Option<ShottrEditorSession> = None;
    let mut pins = PinManager::default();
    let mut text_pins = std::collections::HashMap::<WindowId, TextPin>::new();
    let mut ai_popover: Option<AiPopoverHandle> = None;
    let mut ai_state: Option<AiContextState> = None;
    let mut settings_writer = SettingsWriter::new(config.clone(), proxy.clone());
    let mut settings_win: Option<SettingsWindowHandle> = None;
    let mut last_selection: Option<(u32, Rect)> = None;
    let mut rec_child: Option<Child> = None;
    let mut modifiers = ModifiersState::default();
    let mut jobs = ImageJobs::new(rt.handle().clone(), proxy.clone());
    let mut quitting = false;
    let mut ocr_panel: Option<OcrPanel> = None;
    let mut scan = qr::PendingScan::default();
    let mut feedback: Option<Feedback> = None;

    info!("Inkcap started in menu-bar accessory mode");

    event_loop.run(move |event, elwt, control_flow| {
        if quitting {
            *control_flow = jobs.saves.shutdown(event);
            return;
        }
        // Reap finished recording subprocess cleanly so tray label reverts to idle.
        if let Some(child) = rec_child.as_mut() {
            if let Ok(Some(status)) = child.try_wait() {
                rec_child = None;
                tray.set_recording(&history, &config.hotkeys, false);
                if !status.success() {
                    error!("Recorder exited with {status}");
                    inkcap_platform::show_error(match status.code() {
                        Some(3) => "无法捕获选中的窗口或屏幕，请检查目标后重新选择。",
                        _ => "录屏未能完成，请检查录屏权限和可用磁盘空间后重试。",
                    });
                }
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

        match event {
            Event::UserEvent(AppEvent::HotkeyPressed(id)) => {
                if let Some(action) = hotkeys.action_for_id(id) {
                    match action {
                        #[cfg(feature = "lan-share")]
                        HotkeyAction::ShareClipboard => {
                            let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::QuickPaste));
                        }
                        #[cfg(feature = "lan-share")]
                        HotkeyAction::LanShare => {
                            let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::Open));
                        }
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
                        HotkeyAction::AiText => {
                            let _ = proxy.send_event(AppEvent::OpenAiText(String::new()));
                        }
                        HotkeyAction::PinClipboard => {
                            pin_from_clipboard(&platform, &proxy, elwt, &mut pins);
                        }
                        HotkeyAction::EditClipboard => {
                            jobs.load(&config, ImageAction::Edit, ImageSource::SystemClipboard);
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
            Event::UserEvent(AppEvent::Menu(ref menu_evt)) => {
                let id = menu_evt.id.0.as_str();
                match id {
                    #[cfg(feature = "lan-share")]
                    tray::MENU_SHARE_CLIPBOARD => {
                        let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::QuickPaste));
                    }
                    #[cfg(feature = "lan-share")]
                    tray::MENU_LAN_SHARE => {
                        let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::Open));
                    }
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
                    MENU_LAUNCH_AT_LOGIN => settings_writer.submit(Change::ToggleLogin),
                    MENU_INSTANT_OCR => {
                        let _ = proxy.send_event(AppEvent::StartCapture { ocr_only: true });
                    }
                    tray::MENU_AI_TEXT => {
                        let _ = proxy.send_event(AppEvent::OpenAiText(String::new()));
                    }
                    MENU_PIN_CLIPBOARD => {
                        pin_from_clipboard(&platform, &proxy, elwt, &mut pins);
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
                    tray::MENU_HIST_PREVIOUS | tray::MENU_HIST_NEXT => {
                        let _ = proxy.send_event(AppEvent::NavigateHistory(
                            id == tray::MENU_HIST_PREVIOUS,
                        ));
                    }
                    MENU_CLEAR_HISTORY => {
                        navigation.reset();
                        jobs.cancel_history_edit();
                        jobs.saves.forget_history();
                        history.clear();
                        tray.refresh_menu(&history, &config.hotkeys);
                    }
                    MENU_SETTINGS => settings_writer.submit(Change::Open),
                    MENU_QUIT => {
                        #[cfg(feature = "lan-share")]
                        share.stop();
                        settings_writer.shutdown();
                        #[cfg(feature = "clipboard")]
                        clipboard_ctrl.shutdown();
                        overlay = None;
                        thumbnail = None;
                        editor = None;
                        ai_popover = None;
                        settings_win = None;
                        jobs.saves.forget_history();
                        history.clear();
                        quitting = true;
                        *control_flow = jobs.saves.shutdown(event);
                        return;
                    }
                    other => {
                        let history_action = other.strip_prefix(MENU_HIST_COPY_PREFIX)
                            .map(|id| (id, ImageAction::Copy))
                            .or_else(|| other.strip_prefix(tray::MENU_HIST_EDIT_PREFIX).map(|id| (id, ImageAction::Edit)))
                            .or_else(|| other.strip_prefix(MENU_HIST_PIN_PREFIX).map(|id| (id, ImageAction::Pin)));
                        if let Some((id, action)) = history_action {
                            if let Some(entry) = id.parse().ok().and_then(|id| history.get(id)).cloned() {
                                jobs.load(&config, action, ImageSource::History(entry));
                            }
                        } else if let Some(pin_id) = pins.active_menu_pin {
                            #[cfg(feature = "lan-share")]
                            if other == pin_manager::PIN_CTX_SHARE {
                                if let Some(pin) = pins.find_by_id(pin_id) {
                                    let image = Screenshot::new(pin.rgba.clone(), pin.width, pin.height, pin.image_scale);
                                    let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::Image(image)));
                                }
                                return;
                            }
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
            Event::NewEvents(tao::event::StartCause::Init) => {
                ensure_edit_menu(false);
            }
            Event::RedrawRequested(window_id) => {
                if let Some(f) = feedback.as_mut().filter(|f| f.window_id() == window_id) {
                    f.redraw();
                    return;
                }
                if let Some(ed) = editor.as_mut().filter(|ed| ed.window_id() == window_id) {
                    ed.redraw(&config.ai.presets, config.general.color_copy_format, &text_renderer);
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
                            Err(e) => inkcap_platform::show_error(&format!("无法打开截屏，请重试。\n{e}")),
                        }
                    }
                    Err(e) => inkcap_platform::show_error(&format!("无法打开截屏，请重试。\n{e}")),
                }
            }
            Event::UserEvent(AppEvent::StartCapture { ocr_only }) => {
                scan.cancel();
                feedback = None;
                if !ensure_capture_permission() {
                    return;
                }
                overlay = None;
                overlay_ocr_only = ocr_only;
                let started = Instant::now();
                match platform.capture_all_displays() {
                    Ok(frames) => {
                        let capture_ms = started.elapsed().as_millis() as u64;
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
                            Ok(mut session) => {
                                for display in &mut session.displays {
                                    display.state.styles = config.annotation_styles;
                                }
                                tracing::debug!(
                                    capture_ms,
                                    total_ms = started.elapsed().as_millis() as u64,
                                    "capture overlay opened"
                                );
                                enumerate_windows(&session, &rt, &proxy);
                                overlay = Some(session);
                            }
                            Err(e) => inkcap_platform::show_error(&format!("无法打开截屏，请重试。\n{e}")),
                        }
                    }
                    Err(e) => inkcap_platform::show_error(&format!("无法打开截屏，请重试。\n{e}")),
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
                        elwt, &text_renderer, &mut thumbnail, &mut editor, &mut feedback, Default::default(),
                    ),
                    Err(e) => inkcap_platform::show_error(&format!("无法打开截屏，请重试。\n{e}")),
                }
            }
            Event::UserEvent(AppEvent::NavigateHistory(previous)) => {
                let window = editor.as_ref().map(ShottrEditorSession::window_id);
                match navigation.target(&history, window, previous) {
                    Ok(entry) => jobs.load(&config, ImageAction::Edit, ImageSource::History(entry)),
                    Err(message) => feedback = Feedback::show(elwt, &text_renderer, message),
                }
            }
            Event::UserEvent(AppEvent::ProductReady(id, token, result)) => {
                if let Some(ed) = editor.as_mut().filter(|ed| ed.window_id() == id && !token.is_cancelled()) {
                    if let Some((action, product)) = ed.finish_product(result) {
                        deliver_product(action, product, ed, &config, &mut jobs, &proxy);
                    }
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
                    SaveTarget::Copy => Some("加工图片"),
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
                    history.push_capture(title, Screenshot::new(rgba.clone(), width, height, scale), save.editable);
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
                let changed = change_count.is_some_and(|count| count != inkcap_platform::pasteboard_change_count());
                scan.finish(&request, editor.as_ref().map(|ed| ed.window_id()));
                if request.is_cancelled()
                    || (changed && !matches!(&result, Ok(ImageResult::Ocr(_))))
                    || history_id.is_some_and(|id| history.get(id).is_none())
                {
                    return;
                }
                #[cfg(feature = "clipboard")]
                if loader.as_ref().is_some_and(|loader| !clipboard_ctrl.is_current_image(loader)) {
                    return;
                }
                match result {
                    Ok(ImageResult::Edit(image, scene)) => {
                        if let Some(current) = editor.as_ref().filter(|ed| {
                            history_id.is_none() || !navigation.browsing(ed.window_id())
                        }) {
                            current.window.set_focus();
                            feedback = Feedback::show(elwt, &text_renderer, "请先完成当前图片的编辑");
                            return;
                        }
                        ensure_edit_menu(true);
                        match ShottrEditorSession::open(
                            elwt, image.rgba, image.width, image.height, image.scale,
                            config.general.prefer_100_zoom,
                            config.general.editor_always_on_top,
                            config.annotation_styles,
                            &config.ai.presets, &text_renderer,
                        ) {
                            Ok(mut ed) => {
                                if let Some(scene) = scene {
                                    ed.scene = *scene;
                                    ed.window.request_redraw();
                                }
                                navigation.opened(ed.window_id(), history_id);
                                editor = Some(ed);
                            }
                            Err(message) => inkcap_platform::show_error(&message),
                        }
                    }
                    Ok(ImageResult::Copy(image)) => {
                        if copied(platform.write_image(&image.rgba, image.width, image.height)) {
                            feedback = Feedback::show(elwt, &text_renderer, "图片已复制");
                        }
                    }
                    Ok(ImageResult::Ocr(result)) => {
                        if !result.codes.is_empty() {
                            feedback = None;
                            ensure_edit_menu(true);
                            let sender = proxy.clone();
                            match OcrPanel::with_codes(elwt, &result.original, result.codes, move |id, action| {
                                let _ = sender.send_event(AppEvent::OcrPanel(id, action));
                            }) {
                                Ok(panel) => ocr_panel = Some(panel),
                                Err(err) => inkcap_platform::show_error(&format!("二维码结果打开失败：{err}")),
                            }
                            return;
                        }
                        let text = result.quick_text();
                        if text.trim().is_empty() {
                            feedback = Feedback::show(elwt, &text_renderer, "未识别到文字");
                            return;
                        }
                        #[cfg(feature = "clipboard")]
                        if let Some(image) = loader {
                            let did_copy = clipboard_ctrl.associate_ocr(image.id(), text, !changed);
                            feedback = Feedback::show_ocr(elwt, &text_renderer, result, did_copy);
                            return;
                        }
                        let did_copy = !changed && copied(platform.write_text(text));
                        feedback = Feedback::show_ocr(elwt, &text_renderer, result, did_copy);
                    }
                    Ok(ImageResult::Vision(prepared, preset)) => {
                        open_ai(&config, &proxy, elwt, &mut ai_popover, &mut ai_state,
                            AiInput::Image(prepared), preset);
                    }
                    Ok(ImageResult::Pin(image)) => {
                        let lw = (image.width as f64 * 0.5).clamp(120.0, 720.0);
                        let lh = (image.height as f64 * 0.5).clamp(80.0, 540.0);
                        let _ = pins.add_pin(elwt, image, lw, lh);
                    }
                    Err(reason) => inkcap_platform::show_error(&format!("图片处理失败：{reason}")),
                }
            }
            Event::UserEvent(AppEvent::WindowsEnumerated(id, wins)) => {
                if let Some(ov) = overlay.as_mut().filter(|ov| ov.index_for_window(id).is_some()) {
                    ov.apply_window_list(wins);
                }
            }
            Event::UserEvent(AppEvent::OcrPanel(id, action)) => {
                let Some(panel) = ocr_panel.as_ref().filter(|p| p.id() == id) else { return };
                match action {
                    OcrIpc::Close => {
                        scan.cancel();
                        ocr_panel = None;
                    }
                    OcrIpc::Open { index } => {
                        if let Some(url) = panel.code_url(index) {
                            if !qr::open(url) {
                                inkcap_platform::show_error("无法打开浏览器，请复制网址后手动打开。");
                            }
                        }
                    }
                    OcrIpc::Copy { text } => {
                        #[cfg(feature = "clipboard")]
                        let success = clipboard_ctrl.copy_ocr(&text);
                        #[cfg(not(feature = "clipboard"))]
                        let success = copied(platform.write_text(&text));
                        panel.copy_result(success);
                    }
                    OcrIpc::Ask { text } => {
                        let _ = proxy.send_event(AppEvent::OpenAiText(text));
                    }
                }
            }
            Event::UserEvent(AppEvent::OpenAiText(text)) => {
                jobs.cancel_vision();
                open_ai(&config, &proxy, elwt, &mut ai_popover, &mut ai_state,
                    AiInput::Text(text), "polish".into());
            }
            Event::UserEvent(AppEvent::OpenTextPin(text)) => {
                ensure_edit_menu(true);
                let sender = proxy.clone();
                match TextPin::open(elwt, text, move |id, action| {
                    let _ = sender.send_event(AppEvent::TextPin(id, action));
                }) {
                    Ok(pin) => { text_pins.insert(pin.window_id(), pin); }
                    Err(err) => inkcap_platform::show_error(&format!("文字贴图打开失败：{err}")),
                }
            }
            Event::UserEvent(AppEvent::TextPin(id, action)) => {
                if !text_pins.contains_key(&id) {
                    return;
                }
                match action {
                    TextPinIpc::Close => { text_pins.remove(&id); }
                    TextPinIpc::Copy { text } => {
                        if copied(platform.write_text(&text)) {
                            feedback = Feedback::show(elwt, &text_renderer, "文字已复制");
                        }
                    }
                    #[cfg(feature = "lan-share")]
                    TextPinIpc::Share { text } => {
                        let _ = proxy.send_event(AppEvent::Share(share_ctrl::Action::Text(text)));
                    }
                    TextPinIpc::Ask { text } => {
                        let _ = proxy.send_event(AppEvent::OpenAiText(text));
                    }
                    TextPinIpc::SaveText { .. } | TextPinIpc::SaveImage { .. } => {
                        jobs.saves.export_text_pin(config.expanded_save_dir(), action);
                    }
                }
            }
            Event::UserEvent(AppEvent::TextSaved(result)) => {
                let saved = jobs.saves.finish_text_export(result);
                if saved {
                    feedback = Feedback::show(elwt, &text_renderer, "文字贴图已保存");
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
                    if copied(platform.write_text(&text)) {
                        feedback = Feedback::show(elwt, &text_renderer, "回复已复制");
                    }
                }
                AiPopoverIpc::RunText { preset_id, text } => {
                    if let Some((system, user)) = ai_state.as_mut().and_then(|state| state.run_text(&preset_id, text)) {
                        spawn_ai_request(&rt, &proxy, &ai_popover, &mut ai_state, system, user);
                    }
                }
                AiPopoverIpc::SelectPreset { preset_id } => {
                    if let Some((system, user)) = ai_state.as_mut().and_then(|state| state.run_image(&preset_id)) {
                        spawn_ai_request(&rt, &proxy, &ai_popover, &mut ai_state, system, user);
                    }
                }
                AiPopoverIpc::AskFollowup { prompt } => {
                    let Some(final_prompt) = ai_state.as_ref().and_then(|state| state.followup_prompt(prompt)) else {
                        return;
                    };
                    spawn_ai_request(
                        &rt,
                        &proxy,
                        &ai_popover,
                        &mut ai_state,
                        "你是资深桌面效率助手，简洁准确地回答用户的问题。".to_string(),
                        final_prompt,
                    );
                }
            },
            #[cfg(feature = "lan-share")]
            Event::UserEvent(AppEvent::Share(action)) => {
                let _runtime = rt.enter();
                match share.handle(action, &config, elwt, &proxy, &mut jobs) {
                    Ok(share_ctrl::Effect::Ask(text)) => {
                        let _ = proxy.send_event(AppEvent::OpenAiText(text));
                    }
                    Ok(share_ctrl::Effect::Received) => {
                        feedback = Feedback::show(elwt, &text_renderer, "已收到文件");
                    }
                    Ok(share_ctrl::Effect::Feedback(message)) => {
                        feedback = Feedback::show(elwt, &text_renderer, message);
                    }
                    Ok(share_ctrl::Effect::None) => {}
                    Err(message) => share.error(&message),
                }
                tray.set_share_running(&history, &config.hotkeys, share.running());
            }
            Event::UserEvent(AppEvent::OpenSettings) => {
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
            Event::UserEvent(AppEvent::SettingsSaved(kind, result)) => {
                let mut warning = None;
                let failure = result.as_ref().err().copied();
                if let Ok(next) = result {
                    let mut next = *next;
                    // Earlier queued saves may complete after a more recent toolbar click.
                    next.annotation_styles = config.annotation_styles;
                    if matches!(kind, Saved::Ai { key_changed: true })
                        || config.active_provider().map(|p| (&p.id, &p.base_url))
                            != next.active_provider().map(|p| (&p.id, &p.base_url))
                    {
                        jobs.cancel_vision();
                        ai_state = None;
                        ai_popover = None;
                    }
                    let login_changed = next.general.launch_at_login != config.general.launch_at_login;
                    let limit_changed = next.general.memory_history_limit != config.general.memory_history_limit;
                    let color_fmt_changed = next.general.color_copy_format != config.general.color_copy_format;
                    let shortcuts_changed = next.hotkeys != config.hotkeys;
                    #[cfg(feature = "clipboard")]
                    let shortcuts_changed = shortcuts_changed
                        || next.clipboard.enabled != config.clipboard.enabled
                        || next.clipboard.hotkey != config.clipboard.hotkey;
                    #[cfg(feature = "lan-share")]
                    let shortcuts_changed = shortcuts_changed
                        || config.lan_share.enabled != next.lan_share.enabled
                        || config.lan_share.hotkey != next.lan_share.hotkey
                        || config.lan_share.quick_paste_hotkey != next.lan_share.quick_paste_hotkey;
                    #[cfg(feature = "lan-share")]
                    if config.lan_share != next.lan_share {
                        tray.set_lan_share_state(&history, &next.hotkeys,
                            next.lan_share.enabled, &next.lan_share.hotkey);
                        share.apply_settings(&config.lan_share, &next.lan_share);
                        tray.set_share_running(&history, &next.hotkeys, share.running());
                    }
                    if limit_changed {
                        history.set_limit(next.general.memory_history_limit);
                    }
                    if shortcuts_changed {
                        hotkeys.apply_config(
                            &next.hotkeys,
                            #[cfg(feature = "clipboard")]
                            &next.clipboard,
                            #[cfg(feature = "lan-share")]
                            &next.lan_share,
                        );
                        if let Some(sw) = &settings_win {
                            sw.settings_result("conflicts", &hotkeys.conflicts, None);
                        }
                    }
                    #[cfg(feature = "clipboard")]
                    if next.clipboard != config.clipboard {
                        if next.clipboard.ocr_search_enabled != config.clipboard.ocr_search_enabled {
                            jobs.cancel_clipboard_write();
                        }
                        clipboard_ctrl.apply_config(&next.clipboard, &proxy);
                        tray.set_clipboard_state(
                            &history, &next.hotkeys, next.clipboard.enabled,
                            clipboard_ctrl.is_paused(), &next.clipboard.hotkey,
                        );
                        if let Some(sw) = &settings_win {
                            clipboard_ctrl.request_disk_usage(&proxy);
                            sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                        }
                    }
                    if login_changed {
                        tray.set_launch_at_login(&history, &next.hotkeys, next.general.launch_at_login);
                    } else if limit_changed || next.hotkeys != config.hotkeys {
                        tray.refresh_menu(&history, &next.hotkeys);
                    }
                    if shortcuts_changed && !hotkeys.conflicts.is_empty() {
                        warning = Some("设置已保存，部分快捷键存在冲突");
                    }
                    config = next;
                    if color_fmt_changed {
                        if let Some(ed) = &editor {
                            ed.window.request_redraw();
                        }
                    }
                }
                #[cfg(feature = "clipboard")]
                if let Saved::OcrSearch { image: Some(image) } = &kind {
                    if failure.is_none() && clipboard_ctrl.is_current_image(image) {
                        jobs.load(&config, ImageAction::Ocr, ImageSource::Clipboard(image.clone()));
                    } else {
                        clipboard_ctrl.push_panel_state();
                    }
                }
                if matches!(kind, Saved::Login) && failure.is_some() {
                    tray.set_launch_at_login(&history, &config.hotkeys, config.general.launch_at_login);
                }
                if let Some(sw) = &settings_win {
                    match kind {
                        Saved::General(revision) if failure.is_some() => {
                            sw.settings_result("rollback", (revision, &config, &hotkeys.conflicts), failure);
                        }
                        Saved::General(revision) => sw.settings_result("saved", (revision, config.general.launch_at_login), warning),
                        Saved::Ai { .. } => sw.settings_result("ai", (), failure),
                        #[cfg(feature = "clipboard")]
                        Saved::OcrSearch { .. } => sw.settings_result("ocrSearch", config.clipboard.ocr_search_enabled, failure),
                        Saved::Folder => sw.settings_result("folder", &config.general.save_dir, failure),
                        Saved::Styles => {
                            if let Some(message) = failure {
                                inkcap_platform::show_error(message);
                            }
                        }
                        Saved::Login => sw.settings_result("login", config.general.launch_at_login, failure),
                    }
                } else if let Some(message) = failure {
                    inkcap_platform::show_error(message);
                }
            }
            Event::UserEvent(AppEvent::SettingsIpc(msg)) => match *msg {
                #[cfg(feature = "clipboard")]
                SettingsIpc::SetOcrSearch { enabled, clear } => {
                    if !enabled && clear {
                        if let Err(err) = clipboard_ctrl.clear_ocr_text() {
                            if let Some(sw) = &settings_win {
                                sw.settings_result("ocrSearch", config.clipboard.ocr_search_enabled, Some(err));
                            } else {
                                inkcap_platform::show_error(err);
                            }
                            return;
                        }
                    }
                    settings_writer.submit(Change::OcrSearch { enabled, image: None });
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::ClearOcrText => {
                    let failure = clipboard_ctrl.clear_ocr_text().err();
                    if let Some(sw) = &settings_win {
                        clipboard_ctrl.request_disk_usage(&proxy);
                        sw.settings_result("ocrCleared", (), failure);
                    } else if let Some(err) = failure {
                        inkcap_platform::show_error(err);
                    }
                }
                SettingsIpc::SaveConfig { config: next, revision, login_changed } => {
                    let login_changed = login_changed.unwrap_or(next.general.launch_at_login != config.general.launch_at_login);
                    settings_writer.submit(Change::General { config: Box::new(next), revision, login_changed });
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::OpenAccessibilitySettings => {
                    inkcap_platform::open_accessibility_settings();
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::RequestClipboardStats => {
                    clipboard_ctrl.request_disk_usage(&proxy);
                    if let Some(sw) = &settings_win {
                        sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    }
                }
                #[cfg(feature = "clipboard")]
                SettingsIpc::RefreshAccessibilityStatus => {
                    clipboard_ctrl.apply_config(&config.clipboard, &proxy);
                    clipboard_ctrl.request_disk_usage(&proxy);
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
                    let source = settings_win.as_ref().map(|sw| (sw.window_id(), ids.len()));
                    let sender = proxy.clone();
                    if let Err(message) = clipboard_ctrl.clear_history(keep_pinned, &ids, move |ok| {
                        let _ = sender.send_event(AppEvent::ClipboardCleared(source, ok));
                    }) {
                        if let Some(sw) = &settings_win {
                            sw.settings_result("cleared", 0, Some(message));
                        }
                    }
                }
                SettingsIpc::SaveAiConfig { config: next, provider_id, api_key } => {
                    settings_writer.submit(Change::Ai { ai: next.ai, provider: provider_id, key: api_key });
                }
                SettingsIpc::OpenSystemShortcuts => {
                    open_keyboard_shortcuts_settings();
                }
                SettingsIpc::PickSaveFolder => {
                    if let Some(folder) = pick_folder_dialog() {
                        settings_writer.submit(Change::Folder(folder));
                    }
                }
                SettingsIpc::ResizeHeight { height } => {
                    if let Some(sw) = &settings_win {
                        sw.set_height(height);
                    }
                }
            },
            #[cfg(target_os = "windows")]
            Event::UserEvent(AppEvent::EditorTextInput(text)) => {
                if let Some(ed) = &mut editor {
                    if ed.on_text_input(&text) == EditorAction::Redraw {
                        navigation.reset();
                        jobs.cancel_history_edit();
                        ed.window.request_redraw();
                    }
                }
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ToggleClipboardPanel) => {
                clipboard_ctrl.toggle_panel(elwt, &proxy, &config.clipboard);
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ClipboardCaptured { snapshot, app, generation, cc }) => {
                if clipboard_ctrl.ignored_change(cc) {
                    return;
                }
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
            Event::UserEvent(AppEvent::ClipboardUsage(request, started, bytes))
                if clipboard_ctrl.accept_disk_usage(request, started, bytes, &proxy) => {
                if let Some(sw) = &settings_win {
                    sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                }
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ClipboardCleared(source, ok)) => {
                let failure = (!ok).then_some("历史已移除，写入磁盘失败，将自动重试");
                if let Some(sw) = &settings_win {
                    clipboard_ctrl.request_disk_usage(&proxy);
                    sw.update_clipboard_meta(&clipboard_ctrl.settings_meta());
                    if let Some((_, count)) = source.filter(|(id, _)| *id == sw.window_id()) {
                        sw.settings_result("cleared", count, failure);
                        return;
                    }
                }
                if let Some(message) = failure {
                    inkcap_platform::show_error(message);
                }
            }
            #[cfg(feature = "clipboard")]
            Event::UserEvent(AppEvent::ClipboardIpc(ipc)) => {
                match clipboard_ctrl.handle_ipc(ipc, &proxy, &config.clipboard) {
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
                            let _ = proxy.send_event(AppEvent::OpenAiText(text));
                        }
                    }
                    ClipboardIpcFollowup::OcrChoice { id, enable } => {
                        if let Some(image) = clipboard_ctrl.image_loader(&id) {
                            if config.clipboard.ocr_search_prompted {
                                jobs.load(&config, ImageAction::Ocr, ImageSource::Clipboard(image));
                            } else {
                                settings_writer.submit(Change::OcrSearch { enabled: enable, image: Some(image) });
                            }
                        }
                    }
                    ClipboardIpcFollowup::RunOcr(id) => {
                        if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                            jobs.load(&config, ImageAction::Ocr, ImageSource::Clipboard(loader));
                        }
                    }
                    ClipboardIpcFollowup::EditImage(id) => {
                        if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                            jobs.load(&config, ImageAction::Edit, ImageSource::Clipboard(loader));
                        }
                    }
                    ClipboardIpcFollowup::PinToScreen(id) => {
                        if clipboard_ctrl.entry_kind_is_image(&id) {
                            if let Some(loader) = clipboard_ctrl.image_loader(&id) {
                                jobs.load(&config, ImageAction::Pin, ImageSource::Clipboard(loader));
                            }
                        } else if let Some(text) = clipboard_ctrl.read_entry_text(&id) {
                            let _ = proxy.send_event(AppEvent::OpenTextPin(text));
                        }
                    }
                }
            }
            Event::WindowEvent { window_id, event, .. } => {
                if text_pins.contains_key(&window_id) {
                    if matches!(event, WindowEvent::CloseRequested) {
                        text_pins.remove(&window_id);
                    }
                    return;
                }
                if ocr_panel.as_ref().is_some_and(|p| p.id() == window_id) {
                    if matches!(event, WindowEvent::CloseRequested) {
                        scan.cancel();
                        ocr_panel = None;
                    }
                    return;
                }
                if let Some(f) = feedback.as_mut().filter(|f| f.window_id() == window_id) {
                    match event {
                        WindowEvent::CursorMoved { position, .. } => f.cursor_moved(position.x),
                        WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                            let Some(result) = f.ocr.take() else { return };
                            let ask = f.over_ai;
                            feedback = None;
                            if ask {
                                let _ = proxy.send_event(AppEvent::OpenAiText(result.into_quick_text()));
                                return;
                            }
                            ensure_edit_menu(true);
                            let sender = proxy.clone();
                            match OcrPanel::open(elwt, &result.original, move |id, action| {
                                let _ = sender.send_event(AppEvent::OcrPanel(id, action));
                            }) {
                                Ok(panel) => ocr_panel = Some(panel),
                                Err(err) => inkcap_platform::show_error(&format!("整理文字打开失败：{err}")),
                            }
                        }
                        _ => {}
                    }
                    return;
                }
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
                #[cfg(feature = "lan-share")]
                if share.window_id() == Some(window_id) {
                    if matches!(event, WindowEvent::CloseRequested) {
                        share.request_close();
                        tray.set_share_running(&history, &config.hotkeys, share.running());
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
                    // WebView2 takes keyboard focus from its Windows host. The
                    // native panel reports top-level deactivation as CloseRequested.
                    if matches!(event, WindowEvent::CloseRequested)
                        || (!cfg!(windows) && matches!(event, WindowEvent::Focused(false)))
                    {
                        clipboard_ctrl.hide_panel(&config.clipboard);
                    }
                    return;
                }
                if matches!(event, WindowEvent::CloseRequested) {
                    if editor.as_ref().map(|e| e.window_id()) == Some(window_id) {
                        jobs.cancel_history_edit();
                        navigation.reset();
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
                                        let previous = display.state.styles;
                                        let action = display.handle_left_down(pt, modifiers.alt_key());
                                        let styles = display.state.styles;
                                        if styles != previous {
                                            config.annotation_styles = styles;
                                            settings_writer.submit(Change::Styles(styles));
                                            for other in &mut ov.displays {
                                                other.state.styles = styles;
                                            }
                                            if let Some(ed) = &mut editor {
                                                ed.styles = styles;
                                                ed.window.request_redraw();
                                            }
                                        }
                                        action
                                    }
                                }
                                (MouseButton::Left, ElementState::Released) => {
                                    let was_selecting =
                                        ov.displays[idx].state.mode == inkcap_core::CaptureMode::Selecting;
                                    let act = ov.displays[idx].state.on_pointer_up();
                                    if ov.displays[idx].state.selection.is_some() {
                                        if overlay_ocr_only {
                                            CaptureAction::RunOcr
                                        } else if was_selecting && !modifiers.alt_key()
                                            && matches!(ov.purpose, OverlayPurpose::Screenshot)
                                        {
                                            if let Some((rgba, w, h, sel)) =
                                                ov.export_active(&text_renderer)
                                            {
                                                let sf = ov.displays[ov.active_display]
                                                    .frame
                                                    .scale_factor;
                                                last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                                let input = capture_history::Selection::take(ov, sel, false);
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
                                                    input,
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
                                    #[cfg(feature = "lan-share")]
                                    &proxy,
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
                                    let input = capture_history::Selection::take(ov, sel, true);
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
                                        input,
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
                                    let image = Screenshot::new(rgba, w, h, ov.displays[idx].frame.scale_factor);
                                    history.push_capture("截图", image, capture_history::selection(ov, sel));
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                overlay = None;
                            }
                            CaptureAction::SaveAndExit => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    let sf = ov.displays[ov.active_display].frame.scale_factor;
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    jobs.saves.enqueue_overlay(&config, Screenshot::new(rgba, w, h, sf),
                                        window_id, capture_history::selection(ov, sel));
                                }
                            }
                            CaptureAction::PinSelection => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    let image = Screenshot::new(rgba, w, h, ov.displays[idx].frame.scale_factor);
                                    if pins.add_pin(elwt, image.clone(), sel.w, sel.h).is_ok() {
                                        history.push_capture("截图", image, capture_history::selection(ov, sel));
                                        tray.refresh_menu(&history, &config.hotkeys);
                                    }
                                }
                                overlay = None;
                            }
                            CaptureAction::RunOcr => {
                                if let Some((rgba, w, h, sel)) = ov.export_active(&text_renderer) {
                                    last_selection = Some((ov.displays[ov.active_display].frame.id, sel));
                                    let image = Screenshot::new(rgba, w, h, ov.displays[idx].frame.scale_factor);
                                    scan.start(jobs.scan(&config, image), None);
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
                                                config.annotation_styles,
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
                                            let _ = pins.add_pin(elwt, Screenshot::new(rgba, w, h, sf), lw, lh);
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
                        let previous_styles = ed.styles;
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
                                    jobs.cancel_history_edit();
                                    let pt = ed.cursor;
                                    ed.on_left_down(pt, modifiers, &text_renderer)
                                }
                                (MouseButton::Left, ElementState::Released) => ed.on_left_up(),
                                _ => EditorAction::None,
                            },
                            WindowEvent::KeyboardInput { event: key_ev, .. }
                                if key_ev.state == ElementState::Pressed =>
                            {
                                if navigation.browsing(window_id)
                                    && matches!(key_ev.logical_key, Key::PageUp | Key::PageDown)
                                {
                                    let previous = key_ev.logical_key == Key::PageUp;
                                    let _ = proxy.send_event(AppEvent::NavigateHistory(previous));
                                    return;
                                }
                                let base = Arc::as_ptr(&ed.base_rgba);
                                let action = ed.on_key(&key_ev.logical_key, modifiers);
                                if !matches!(action, EditorAction::None | EditorAction::Redraw | EditorAction::CopyColor(_))
                                    || base != Arc::as_ptr(&ed.base_rgba)
                                    || ed.scene.can_undo() || ed.draft.is_some()
                                {
                                    navigation.reset();
                                    jobs.cancel_history_edit();
                                }
                                action
                            }
                            WindowEvent::KeyboardInput { event: key_ev, .. } => ed.on_key_up(&key_ev.logical_key),
                            WindowEvent::Focused(false) => ed.on_focus_lost(),
                            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => EditorAction::Redraw,
                            _ => EditorAction::None,
                        };

                        if navigation.browsing(window_id) && ed.has_edit_in_progress() {
                            navigation.reset();
                            jobs.cancel_history_edit();
                        }
                        if ed.styles != previous_styles {
                            config.annotation_styles = ed.styles;
                            settings_writer.submit(Change::Styles(ed.styles));
                            if let Some(ov) = &mut overlay {
                                for display in &mut ov.displays {
                                    display.state.styles = ed.styles;
                                    display.window.request_redraw();
                                }
                            }
                        }
                        match action {
                            EditorAction::None => {}
                            EditorAction::Redraw => ed.window.request_redraw(),
                            EditorAction::CopyColor(rgb) => {
                                let col = config.general.color_copy_format.format_copy(rgb);
                                if copied(platform.write_text(&col)) {
                                    feedback = Feedback::show(elwt, &text_renderer, &format!("已复制 {col}"));
                                }
                            }
                            EditorAction::Preview | EditorAction::SaveCopy | EditorAction::SaveAndClose => {
                                jobs.saves.begin_product();
                                if let Some(product) = ed.request_product(action.clone(), &config, &proxy, &rt) {
                                    deliver_product(action, product, ed, &config, &mut jobs, &proxy);
                                }
                            }
                            #[cfg(feature = "lan-share")]
                            EditorAction::Share => {
                                if let Some(product) = ed.request_product(action.clone(), &config, &proxy, &rt) {
                                    deliver_product(action, product, ed, &config, &mut jobs, &proxy);
                                }
                            }
                            EditorAction::CopyAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                if !copied(platform.write_image(&rgba, w, h)) {
                                    return;
                                }
                                feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                capture_history::record_editor(&mut history, ed, Screenshot::new(rgba, w, h, ed.image_scale));
                                tray.refresh_menu(&history, &config.hotkeys);
                                editor = None;
                            }
                            EditorAction::PinAndClose => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                let lw = (w as f64 / ed.image_scale).clamp(120.0, 760.0);
                                let lh = (h as f64 / ed.image_scale).clamp(80.0, 560.0);
                                let image = Screenshot::new(rgba, w, h, ed.image_scale);
                                if pins.add_pin(elwt, image.clone(), lw, lh).is_ok() {
                                    capture_history::record_editor(&mut history, ed, image);
                                    tray.refresh_menu(&history, &config.hotkeys);
                                }
                                editor = None;
                            }
                            EditorAction::RunOcr => {
                                let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                let image = Screenshot::new(rgba, w, h, ed.image_scale);
                                scan.start(jobs.scan(&config, image), Some(ed.window_id()));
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
                                if config.general.esc_copy_image {
                                    let (rgba, w, h) = ed.export_rgba(&text_renderer);
                                    if !copied(platform.write_image(&rgba, w, h)) {
                                        return;
                                    }
                                    feedback = Feedback::show(elwt, &text_renderer, "截图已复制");
                                    if !config.general.esc_save_image {
                                        capture_history::record_editor(&mut history, ed, Screenshot::new(rgba, w, h, ed.image_scale));
                                        tray.refresh_menu(&history, &config.hotkeys);
                                    }
                                }
                                if config.general.esc_save_image {
                                    jobs.saves.begin_product();
                                    if let Some(product) = ed.request_product(EditorAction::SaveAndClose, &config, &proxy, &rt) {
                                        deliver_product(EditorAction::SaveAndClose, product, ed, &config, &mut jobs, &proxy);
                                    }
                                    return;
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
        if let Ok(windows) = DefaultPlatform::default().snap_windows() {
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
    editor_input: capture_history::Selection,
) {
    let copy_failed = config.general.after_copy && !copied(platform.write_image(&rgba, w, h));
    let rgba = Arc::new(rgba);
    let save_failed = config.general.after_save
        && !jobs.saves.enqueue(config, Screenshot::new(rgba.clone(), w, h, sf), SaveTarget::Automatic);
    // Entering the editor is an intermediate step. The completed action
    // records the sanitized document, without a second unmasked history item.
    let opens_editor = editor_input.force_editor
        || (config.general.after_show && matches!(config.general.after_crop_mode, AfterCropMode::Editor));
    if !opens_editor {
        history.push_capture("截图", Screenshot::new(rgba.clone(), w, h, sf), editor_input.editable());
        tray.refresh_menu(history, &config.hotkeys);
    }

    if config.general.after_copy && !copy_failed && !config.general.after_save {
        *feedback = Feedback::show(elwt, text_renderer, "截图已复制");
    }
    if !editor_input.force_editor && !config.general.after_show && !save_failed && !copy_failed {
        return;
    }

    let mode = if editor_input.force_editor {
        AfterCropMode::Editor
    } else if config.general.after_show {
        config.general.after_crop_mode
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
            let original = editor_input.original.map(|base| base.rgba);
            match ShottrEditorSession::open(
                elwt,
                original.unwrap_or(rgba),
                w,
                h,
                sf,
                config.general.prefer_100_zoom,
                config.general.editor_always_on_top,
                config.annotation_styles,
                &config.ai.presets,
                text_renderer,
            ) {
                Ok(mut ed) => {
                    ed.scene = editor_input.scene;
                    *editor = Some(ed);
                }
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
    if sm.draft.is_some() && !matches!(key, Key::Escape) {
        return CaptureAction::None;
    }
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
            } else if lower == "c" && !is_record {
                CaptureAction::CopyAndExit
            } else if lower == "d" && !is_record && (mods.super_key() || mods.control_key()) {
                sm.scene.duplicate_selected();
                CaptureAction::Redraw
            } else if lower == "s" && (mods.super_key() || mods.control_key()) {
                CaptureAction::SaveAndExit
            } else if matches!(lower.as_str(), "z" | "y") && (mods.super_key() || mods.control_key()) {
                if mods.shift_key() || lower == "y" {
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
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    pins: &mut PinManager,
) {
    match platform.read_content() {
        Ok(ClipboardContent::Image { width, height, rgba }) => {
            let lw = (width as f64 * 0.5).clamp(120.0, 720.0);
            let lh = (height as f64 * 0.5).clamp(80.0, 540.0);
            let _ = pins.add_pin(elwt, Screenshot::new(rgba, width, height, 1.0), lw, lh);
        }
        Ok(ClipboardContent::Text(text)) => {
            let _ = proxy.send_event(AppEvent::OpenTextPin(text));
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
                let result = platform.write_image(&pin.rgba, pin.width, pin.height);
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

fn deliver_product(
    action: EditorAction,
    product: product::Product,
    editor: &ShottrEditorSession,
    config: &AppConfig,
    jobs: &mut ImageJobs,
    _proxy: &EventLoopProxy<AppEvent>,
) {
    match action {
        #[cfg(feature = "lan-share")]
        EditorAction::Share => {
            let _ = _proxy.send_event(AppEvent::Share(share_ctrl::Action::Product(product.file)));
        }
        EditorAction::SaveCopy => {
            jobs.saves.enqueue_product(config, product, SaveTarget::Copy, editor);
        }
        EditorAction::SaveAndClose => {
            jobs.saves.enqueue_product(config, product, SaveTarget::Editor(editor.window_id(), "已保存截图"), editor);
        }
        _ => {}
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
    write_unique_file(dir.join(name), &bytes, ext)
}

fn write_unique_file(path: std::path::PathBuf, bytes: &[u8], ext: &str) -> Result<std::path::PathBuf, String> {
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
        if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&candidate);
            return Err(format!("{}: {e}", candidate.display()));
        }
        return Ok(candidate);
    }
    Err("无法分配文件名".into())
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
mod tests {
    use super::*;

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
