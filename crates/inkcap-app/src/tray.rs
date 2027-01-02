use std::cell::Cell;

use inkcap_core::{HotkeyConfig, MemoryHistory};
use inkcap_platform::is_system_dark_mode;
use inkcap_render::{draw_icon, IconKind};
use muda::accelerator::Accelerator;
use muda::{CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub const MENU_FULLSCREEN: &str = "fullscreen";
pub const MENU_CAPTURE: &str = "capture";
pub const MENU_ACTIVE_WINDOW: &str = "active_window";
pub const MENU_REPEAT_AREA: &str = "repeat_area";
pub const MENU_AI_TEXT: &str = "ai_text";
pub const MENU_INSTANT_OCR: &str = "instant_ocr";
pub const MENU_HIST_EDIT_PREFIX: &str = "hist_edit:";
pub const MENU_PIN_CLIPBOARD: &str = "pin_clipboard";
pub const MENU_DELAY_3S: &str = "delay_3s";
pub const MENU_DELAY_5S: &str = "delay_5s";
pub const MENU_RECORD: &str = "record_v11";
pub const MENU_HIST_PREVIOUS: &str = "history_previous";
pub const MENU_HIST_NEXT: &str = "history_next";
pub const MENU_CLEAR_HISTORY: &str = "clear_history";
pub const MENU_LAUNCH_AT_LOGIN: &str = "launch_at_login";
pub const MENU_SETTINGS: &str = "settings";
pub const MENU_QUIT: &str = "quit";
pub const MENU_HIST_COPY_PREFIX: &str = "hist_copy:";
pub const MENU_HIST_PIN_PREFIX: &str = "hist_pin:";
#[cfg(feature = "clipboard")]
pub const MENU_CLIPBOARD_HISTORY: &str = "clipboard_history";
#[cfg(feature = "clipboard")]
pub const MENU_CLIPBOARD_PAUSE: &str = "clipboard_pause";

#[cfg(feature = "lan-share")]
pub const MENU_LAN_SHARE: &str = "lan_share";
#[cfg(feature = "lan-share")]
pub const MENU_SHARE_CLIPBOARD: &str = "share_clipboard";

pub struct TrayController {
    tray: TrayIcon,
    recording: Cell<bool>,
    launch_at_login: Cell<bool>,
    #[cfg(feature = "clipboard")]
    clipboard_enabled: Cell<bool>,
    #[cfg(feature = "clipboard")]
    clipboard_paused: Cell<bool>,
    #[cfg(feature = "clipboard")]
    clipboard_hotkey: std::cell::RefCell<String>,
    #[cfg(feature = "lan-share")]
    lan_share_hotkey: std::cell::RefCell<Option<String>>,
    #[cfg(feature = "lan-share")]
    share_running: Cell<bool>,
}

impl TrayController {
    pub fn new(
        history: &MemoryHistory,
        hotkeys: &HotkeyConfig,
        launch_at_login: bool,
        #[cfg(feature = "clipboard")] clipboard_enabled: bool,
        #[cfg(feature = "clipboard")] clipboard_hotkey: &str,
        #[cfg(feature = "lan-share")] lan_share_enabled: bool,
        #[cfg(feature = "lan-share")] lan_share_hotkey: &str,
    ) -> Result<Self, String> {
        let icon = build_tray_icon()?;
        let menu = build_tray_menu(
            history,
            hotkeys,
            false,
            launch_at_login,
            #[cfg(feature = "clipboard")]
            clipboard_enabled,
            #[cfg(feature = "clipboard")]
            false,
            #[cfg(feature = "clipboard")]
            clipboard_hotkey,
            #[cfg(feature = "lan-share")]
            lan_share_enabled.then_some((lan_share_hotkey, false)),
        );
        let builder = TrayIconBuilder::new()
            .with_tooltip("Inkcap")
            .with_menu(Box::new(menu));
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        let tray = builder
            .build()
            .map_err(|e| format!("failed to create tray icon: {e}"))?;
        Ok(Self {
            tray,
            recording: Cell::new(false),
            launch_at_login: Cell::new(launch_at_login),
            #[cfg(feature = "clipboard")]
            clipboard_enabled: Cell::new(clipboard_enabled),
            #[cfg(feature = "clipboard")]
            clipboard_paused: Cell::new(false),
            #[cfg(feature = "clipboard")]
            clipboard_hotkey: std::cell::RefCell::new(clipboard_hotkey.to_string()),
            #[cfg(feature = "lan-share")]
            share_running: Cell::new(false),
            #[cfg(feature = "lan-share")]
            lan_share_hotkey: std::cell::RefCell::new(
                lan_share_enabled.then(|| lan_share_hotkey.to_owned()),
            ),
        })
    }

    pub fn refresh_menu(&self, history: &MemoryHistory, hotkeys: &HotkeyConfig) {
        let menu = build_tray_menu(
            history,
            hotkeys,
            self.recording.get(),
            self.launch_at_login.get(),
            #[cfg(feature = "clipboard")]
            self.clipboard_enabled.get(),
            #[cfg(feature = "clipboard")]
            self.clipboard_paused.get(),
            #[cfg(feature = "clipboard")]
            &self.clipboard_hotkey.borrow(),
            #[cfg(feature = "lan-share")]
            self.lan_share_hotkey
                .borrow()
                .as_deref()
                .map(|key| (key, self.share_running.get())),
        );
        self.tray.set_menu(Some(Box::new(menu)));
    }

    #[cfg(feature = "clipboard")]
    pub fn set_clipboard_state(
        &self,
        history: &MemoryHistory,
        hotkeys: &HotkeyConfig,
        enabled: bool,
        paused: bool,
        hotkey: &str,
    ) {
        self.clipboard_enabled.set(enabled);
        self.clipboard_paused.set(paused);
        *self.clipboard_hotkey.borrow_mut() = hotkey.to_string();
        self.refresh_menu(history, hotkeys);
    }

    #[cfg(feature = "lan-share")]
    pub fn set_share_running(&self, history: &MemoryHistory, hotkeys: &HotkeyConfig, running: bool) {
        if self.share_running.replace(running) != running {
            self.refresh_menu(history, hotkeys);
        }
    }

    #[cfg(feature = "lan-share")]
    pub fn set_lan_share_state(
        &self,
        history: &MemoryHistory,
        hotkeys: &HotkeyConfig,
        enabled: bool,
        hotkey: &str,
    ) {
        *self.lan_share_hotkey.borrow_mut() = enabled.then(|| hotkey.to_owned());
        self.refresh_menu(history, hotkeys);
    }

    pub fn set_recording(&self, history: &MemoryHistory, hotkeys: &HotkeyConfig, is_recording: bool) {
        self.recording.set(is_recording);
        self.refresh_menu(history, hotkeys);
    }

    pub fn set_launch_at_login(&self, history: &MemoryHistory, hotkeys: &HotkeyConfig, enabled: bool) {
        self.launch_at_login.set(enabled);
        self.refresh_menu(history, hotkeys);
    }
}

fn parse_accelerator(spec: &str) -> Option<Accelerator> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<Accelerator>().ok()
}

fn make_menu_icon(kind: IconKind, color: [u8; 4]) -> Option<MenuIcon> {
    let size = 32u32;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    draw_icon(&mut buf, size, size, 16.0, 16.0, 26.0, kind, color);
    MenuIcon::from_rgba(buf, size, size).ok()
}

fn build_tray_menu(
    history: &MemoryHistory,
    hotkeys: &HotkeyConfig,
    is_recording: bool,
    launch_at_login: bool,
    #[cfg(feature = "clipboard")] clipboard_enabled: bool,
    #[cfg(feature = "clipboard")] clipboard_paused: bool,
    #[cfg(feature = "clipboard")] clipboard_hotkey: &str,
    #[cfg(feature = "lan-share")] lan_share: Option<(&str, bool)>,
) -> Menu {
    let fg = if is_system_dark_mode() {
        [235, 237, 242, 255]
    } else {
        [58, 58, 64, 255]
    };
    let rec_fg = if is_recording {
        [255, 59, 48, 255]
    } else {
        fg
    };

    let menu = Menu::new();

    // Group 1 — Core Capture (Shottr hierarchy with native right-aligned accelerators)
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_FULLSCREEN,
        "全屏截图",
        true,
        make_menu_icon(IconKind::MonitorScreen, fg),
        parse_accelerator(&hotkeys.fullscreen),
    ));
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_CAPTURE,
        "区域截图",
        true,
        make_menu_icon(IconKind::AreaDash, fg),
        parse_accelerator(&hotkeys.capture),
    ));
    let rec_label = if is_recording { "停止录制" } else { "屏幕录制" };
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_RECORD,
        rec_label,
        true,
        make_menu_icon(IconKind::RecordDot, rec_fg),
        parse_accelerator(&hotkeys.record),
    ));
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_INSTANT_OCR,
        "文字识别 OCR",
        true,
        make_menu_icon(IconKind::OcrAFrame, fg),
        parse_accelerator(&hotkeys.instant_ocr),
    ));
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_AI_TEXT,
        "AI 文本处理",
        true,
        make_menu_icon(IconKind::SparkleAi, fg),
        parse_accelerator(&hotkeys.ai_text),
    ));
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_PIN_CLIPBOARD,
        "剪贴板贴图",
        true,
        make_menu_icon(IconKind::Pin, fg),
        parse_accelerator(&hotkeys.pin_clipboard),
    ));
    #[cfg(feature = "clipboard")]
    if clipboard_enabled {
        let _ = menu.append(&IconMenuItem::with_id(
            MENU_CLIPBOARD_HISTORY,
            "剪贴板历史",
            true,
            make_menu_icon(IconKind::Clipboard, fg),
            parse_accelerator(clipboard_hotkey),
        ));
    }

    #[cfg(feature = "lan-share")]
    if let Some((hotkey, running)) = lan_share {
        let _ = menu.append(&IconMenuItem::with_id(
            MENU_LAN_SHARE,
            if running { "局域网互传（运行中）" } else { "局域网互传" },
            true,
            make_menu_icon(IconKind::Share, fg),
            parse_accelerator(hotkey),
        ));
    }

    let more_sub = Submenu::new("更多方式", true);
    let _ = more_sub.append(&MenuItem::with_id(
        MENU_REPEAT_AREA,
        "重复上次选区",
        true,
        parse_accelerator(&hotkeys.repeat_area),
    ));
    let _ = more_sub.append(&MenuItem::with_id(
        MENU_ACTIVE_WINDOW,
        "活动窗口截图",
        true,
        parse_accelerator(&hotkeys.active_window),
    ));
    let _ = more_sub.append(&PredefinedMenuItem::separator());
    let _ = more_sub.append(&MenuItem::with_id(
        MENU_DELAY_3S,
        "延迟 3 秒截图",
        true,
        parse_accelerator(&hotkeys.delay_capture),
    ));
    let _ = more_sub.append(&MenuItem::with_id(MENU_DELAY_5S, "延迟 5 秒截图", true, None));
    #[cfg(any(feature = "clipboard", feature = "lan-share"))]
    {
        let mut separated = false;
        let mut ensure_separator = || {
            if !separated {
                let _ = more_sub.append(&PredefinedMenuItem::separator());
                separated = true;
            }
        };
        #[cfg(feature = "clipboard")]
        if clipboard_enabled {
            ensure_separator();
            let _ = more_sub.append(&CheckMenuItem::with_id(
                MENU_CLIPBOARD_PAUSE,
                "暂停剪贴板监听",
                true,
                clipboard_paused,
                None,
            ));
        }
        #[cfg(feature = "lan-share")]
        if lan_share.is_some() {
            ensure_separator();
            let _ = more_sub.append(&MenuItem::with_id(
                MENU_SHARE_CLIPBOARD,
                "发送剪贴板到局域网",
                true,
                None,
            ));
        }
    }
    let _ = menu.append(&more_sub);

    let _ = menu.append(&PredefinedMenuItem::separator());

    // Group 2 — Memory History
    let hist_title = format!("最近历史 ({}/{})", history.len(), history.limit());
    let hist_sub = Submenu::new(&hist_title, true);
    if history.is_empty() {
        let _ = hist_sub.append(&MenuItem::new("暂无内存历史", false, None));
    } else {
        let _ = hist_sub.append(&MenuItem::with_id(MENU_HIST_PREVIOUS, "上一张 (Page Up)", true, None));
        let _ = hist_sub.append(&MenuItem::with_id(MENU_HIST_NEXT, "下一张 (Page Down)", true, None));
        let _ = hist_sub.append(&PredefinedMenuItem::separator());
        for entry in history.iter() {
            let item_sub = Submenu::new(format!("{}  {}", entry.title, entry.summary()), true);
            let _ = item_sub.append(&MenuItem::with_id(format!("{MENU_HIST_COPY_PREFIX}{}", entry.id), "复制图片", true, None));
            let _ = item_sub.append(&MenuItem::with_id(format!("{MENU_HIST_PIN_PREFIX}{}", entry.id), "贴图 (Pin)", true, None));
            let _ = item_sub.append(&MenuItem::with_id(format!("{MENU_HIST_EDIT_PREFIX}{}", entry.id), "编辑图片", true, None));
            let _ = hist_sub.append(&item_sub);
        }
        let _ = hist_sub.append(&PredefinedMenuItem::separator());
        let _ = hist_sub.append(&MenuItem::with_id(MENU_CLEAR_HISTORY, "清空内存历史", true, None));
    }
    let _ = menu.append(&hist_sub);

    let _ = menu.append(&PredefinedMenuItem::separator());

    // Group 3 — App & Preferences
    let _ = menu.append(&CheckMenuItem::with_id(
        MENU_LAUNCH_AT_LOGIN,
        "开机自启",
        true,
        launch_at_login,
        None,
    ));
    let _ = menu.append(&IconMenuItem::with_id(
        MENU_SETTINGS,
        "偏好设置…",
        true,
        make_menu_icon(IconKind::Gear, fg),
        parse_accelerator(if cfg!(target_os = "macos") { "Super+Comma" } else { "Control+Comma" }),
    ));
    let _ = menu.append(&MenuItem::with_id(
        MENU_QUIT,
        "退出 Inkcap",
        true,
        parse_accelerator(if cfg!(target_os = "macos") { "Super+Q" } else { "Control+Q" }),
    ));
    menu
}

fn build_tray_icon() -> Result<Icon, String> {
    // 44x44px (2x Retina) template icon with 4x4 supersampling:
    // Shottr-style rounded squircle with a crisp cut-out lowercase 'i'.
    let size = 44usize;
    let mut rgba = vec![0u8; size * size * 4];
    let center = 22.0f64;
    let half_r = 15.2f64;

    let inside_rounded_rect = |px: f64, py: f64, x0: f64, y0: f64, x1: f64, y1: f64, r: f64| -> bool {
        if px < x0 || px > x1 || py < y0 || py > y1 {
            return false;
        }
        let cx = px.clamp(x0 + r, x1 - r);
        let cy = py.clamp(y0 + r, y1 - r);
        let dx = px - cx;
        let dy = py - cy;
        dx * dx + dy * dy <= r * r
    };

    for y in 0..size {
        for x in 0..size {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f64 + (sx as f64 + 0.5) * 0.25;
                    let py = y as f64 + (sy as f64 + 0.5) * 0.25;
                    let nx = ((px - center) / half_r).abs();
                    let ny = ((py - center) / half_r).abs();
                    let in_squircle = nx.powf(3.8) + ny.powf(3.8) <= 1.0;
                    if !in_squircle {
                        continue;
                    }
                    let ddx = px - 22.0;
                    let ddy = py - 15.0;
                    let in_dot = ddx * ddx + ddy * ddy <= 2.35 * 2.35;
                    let in_stem = inside_rounded_rect(px, py, 19.95, 20.0, 24.05, 30.8, 1.5);
                    if !in_dot && !in_stem {
                        hits += 1;
                    }
                }
            }
            let alpha = ((hits * 255 + 8) / 16).min(255) as u8;
            let idx = (y * size + x) * 4;
            if cfg!(target_os = "macos") {
                // macOS uses pure-white template alpha mask tinted by Menu Bar
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = alpha;
            } else {
                // Windows taskbar can be light or dark: crisp slate squircle with white 'i' cutout
                // backed by subtle bright interior dot/stem visibility.
                let ddx = x as f64 + 0.5 - 22.0;
                let ddy = y as f64 + 0.5 - 15.0;
                let in_dot = ddx * ddx + ddy * ddy <= 2.35 * 2.35;
                let in_stem = inside_rounded_rect(x as f64 + 0.5, y as f64 + 0.5, 19.95, 20.0, 24.05, 30.8, 1.5);
                if in_dot || in_stem {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                } else if alpha > 0 {
                    rgba[idx] = 28;
                    rgba[idx + 1] = 32;
                    rgba[idx + 2] = 42;
                    rgba[idx + 3] = alpha;
                }
            }
        }
    }

    Icon::from_rgba(rgba, size as u32, size as u32).map_err(|e| format!("tray icon error: {e}"))
}
