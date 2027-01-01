use std::collections::HashMap;
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::GlobalHotKeyManager;
#[cfg(feature = "clipboard")]
use inkcap_core::ClipboardConfig;
use inkcap_core::HotkeyConfig;
#[cfg(feature = "lan-share")]
use inkcap_core::LanShareConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Fullscreen,
    Capture,
    RepeatArea,
    ActiveWindow,
    PinClipboard,
    EditClipboard,
    DelayCapture,
    InstantOcr,
    AiText,
    Record,
    #[cfg(feature = "clipboard")]
    ClipboardHistory,
    #[cfg(feature = "lan-share")]
    LanShare,
    #[cfg(feature = "lan-share")]
    ShareClipboard,
}

pub struct HotkeyController {
    manager: GlobalHotKeyManager,
    registered: Vec<(&'static str, HotKey)>,
    id_map: HashMap<u32, HotkeyAction>,
    pub conflicts: HashMap<String, String>,
}

impl HotkeyController {
    pub fn new(
        cfg: &HotkeyConfig,
        #[cfg(feature = "clipboard")] clipboard_cfg: &ClipboardConfig,
        #[cfg(feature = "lan-share")] share_cfg: &LanShareConfig,
    ) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| format!("failed to init global hotkey manager: {e}"))?;
        let mut ctrl = Self {
            manager,
            registered: Vec::new(),
            id_map: HashMap::new(),
            conflicts: HashMap::new(),
        };
        ctrl.apply_config(
            cfg,
            #[cfg(feature = "clipboard")]
            clipboard_cfg,
            #[cfg(feature = "lan-share")]
            share_cfg,
        );
        Ok(ctrl)
    }

    pub fn apply_config(
        &mut self,
        cfg: &HotkeyConfig,
        #[cfg(feature = "clipboard")] clipboard_cfg: &ClipboardConfig,
        #[cfg(feature = "lan-share")] share_cfg: &LanShareConfig,
    ) {
        self.conflicts.clear();

        #[cfg_attr(not(any(feature = "clipboard", feature = "lan-share")), allow(unused_mut))]
        let mut entries: Vec<(&'static str, &str, HotkeyAction)> = vec![
            ("fullscreen", &cfg.fullscreen, HotkeyAction::Fullscreen),
            ("capture", &cfg.capture, HotkeyAction::Capture),
            ("repeat_area", &cfg.repeat_area, HotkeyAction::RepeatArea),
            (
                "active_window",
                &cfg.active_window,
                HotkeyAction::ActiveWindow,
            ),
            (
                "pin_clipboard",
                &cfg.pin_clipboard,
                HotkeyAction::PinClipboard,
            ),
            (
                "delay_capture",
                &cfg.delay_capture,
                HotkeyAction::DelayCapture,
            ),
            ("instant_ocr", &cfg.instant_ocr, HotkeyAction::InstantOcr),
            ("record", &cfg.record, HotkeyAction::Record),
            ("ai_text", &cfg.ai_text, HotkeyAction::AiText),
            ("edit_clipboard", &cfg.edit_clipboard, HotkeyAction::EditClipboard),
        ];

        #[cfg(feature = "clipboard")]
        if clipboard_cfg.enabled {
            entries.push((
                "clipboard_history",
                &clipboard_cfg.hotkey,
                HotkeyAction::ClipboardHistory,
            ));
        }

        #[cfg(feature = "lan-share")]
        if share_cfg.enabled {
            entries.push(("lan_share", &share_cfg.hotkey, HotkeyAction::LanShare));
            entries.push((
                "share_clipboard",
                &share_cfg.quick_paste_hotkey,
                HotkeyAction::ShareClipboard,
            ));
        }

        let mut desired = Vec::with_capacity(entries.len());
        for (name, spec, action) in entries {
            let spec = spec.trim();
            if spec.is_empty() {
                continue;
            }
            match HotKey::from_str(spec) {
                Ok(key) => desired.push((name, key, action)),
                Err(e) => {
                    self.conflicts
                        .insert(name.to_string(), format!("格式无效 ({e})"));
                }
            }
        }

        release_obsolete(&mut self.registered, &desired, &mut self.conflicts, |key| {
            self.manager.unregister(key)
        });
        self.id_map.clear();
        for (name, key, action) in desired {
            if self.id_map.contains_key(&key.id()) {
                self.conflicts
                    .insert(name.to_string(), "已分配给其他 Inkcap 操作".into());
                continue;
            }
            if !self.registered.iter().any(|(_, old)| old.id() == key.id()) {
                if let Err(e) = self.manager.register(key) {
                    self.conflicts
                        .insert(name.to_string(), format!("已被占用 ({e})"));
                    continue;
                }
                self.registered.push((name, key));
            }
            self.id_map.insert(key.id(), action);
        }
    }

    pub fn action_for_id(&self, id: u32) -> Option<HotkeyAction> {
        self.id_map.get(&id).copied()
    }
}

fn release_obsolete<E: std::fmt::Display>(
    registered: &mut Vec<(&'static str, HotKey)>,
    desired: &[(&'static str, HotKey, HotkeyAction)],
    conflicts: &mut HashMap<String, String>,
    unregister: impl Fn(HotKey) -> Result<(), E>,
) {
    // Keep OS registrations intact even when two actions trade shortcuts.
    registered.retain_mut(|(name, key)| {
        if let Some((owner, _, _)) = desired.iter().find(|(_, next, _)| next.id() == key.id()) {
            *name = owner;
            return true;
        }
        if let Err(e) = unregister(*key) {
            tracing::warn!("Could not unregister shortcut {name}: {e}");
            conflicts.insert(
                (*name).to_owned(),
                "旧快捷键释放失败，请重启应用后重试".into(),
            );
            // The macOS backend consumes its handle even on failure.
            // Windows keeps the handle, so retry on the next update.
            return cfg!(windows);
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_shortcut_survives_and_failed_release_is_reported() {
        let old = HotKey::from_str("Control+Shift+A").unwrap();
        let kept = HotKey::from_str("Control+Shift+B").unwrap();
        let mut keys = vec![("capture", old), ("record", kept)];
        let mut conflicts = HashMap::new();
        release_obsolete(
            &mut keys,
            &[("capture", kept, HotkeyAction::Capture)],
            &mut conflicts,
            |key| {
                assert_eq!(key.id(), old.id());
                Err("busy")
            },
        );
        assert!(conflicts.contains_key("capture"));
        assert_eq!(keys.last().unwrap().0, "capture");
        assert_eq!(keys.len(), if cfg!(windows) { 2 } else { 1 });
    }
}
