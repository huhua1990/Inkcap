use std::collections::HashMap;
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::GlobalHotKeyManager;
use inkcap_core::HotkeyConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Fullscreen,
    Capture,
    RepeatArea,
    ActiveWindow,
    PinClipboard,
    DelayCapture,
    InstantOcr,
    Record,
}

pub struct HotkeyController {
    manager: GlobalHotKeyManager,
    registered: Vec<HotKey>,
    id_map: HashMap<u32, HotkeyAction>,
    pub conflicts: HashMap<String, String>,
}

impl HotkeyController {
    pub fn new(cfg: &HotkeyConfig) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| format!("failed to init global hotkey manager: {e}"))?;
        let mut ctrl = Self {
            manager,
            registered: Vec::new(),
            id_map: HashMap::new(),
            conflicts: HashMap::new(),
        };
        ctrl.apply_config(cfg);
        Ok(ctrl)
    }

    pub fn apply_config(&mut self, cfg: &HotkeyConfig) {
        if !self.registered.is_empty() {
            let _ = self.manager.unregister_all(&self.registered);
            self.registered.clear();
            self.id_map.clear();
        }
        self.conflicts.clear();

        let entries = [
            ("fullscreen", &cfg.fullscreen, HotkeyAction::Fullscreen),
            ("capture", &cfg.capture, HotkeyAction::Capture),
            ("repeat_area", &cfg.repeat_area, HotkeyAction::RepeatArea),
            ("active_window", &cfg.active_window, HotkeyAction::ActiveWindow),
            ("pin_clipboard", &cfg.pin_clipboard, HotkeyAction::PinClipboard),
            ("delay_capture", &cfg.delay_capture, HotkeyAction::DelayCapture),
            ("instant_ocr", &cfg.instant_ocr, HotkeyAction::InstantOcr),
            ("record", &cfg.record, HotkeyAction::Record),
        ];

        for (key_name, spec, action) in entries {
            let spec_trim = spec.trim();
            if spec_trim.is_empty() {
                continue;
            }
            match HotKey::from_str(spec_trim) {
                Ok(hk) => match self.manager.register(hk) {
                    Ok(()) => {
                        self.id_map.insert(hk.id(), action);
                        self.registered.push(hk);
                    }
                    Err(e) => {
                        self.conflicts.insert(key_name.to_string(), format!("已被占用 ({e})"));
                    }
                },
                Err(e) => {
                    self.conflicts.insert(key_name.to_string(), format!("格式无效 ({e})"));
                }
            }
        }
    }

    pub fn action_for_id(&self, id: u32) -> Option<HotkeyAction> {
        self.id_map.get(&id).copied()
    }
}
