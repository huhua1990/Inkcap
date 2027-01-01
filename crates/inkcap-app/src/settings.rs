use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use inkcap_core::{AiConfig, AppConfig};
use inkcap_platform::{sync_launch_at_login, DefaultPlatform, SecretStore};
use tao::event_loop::EventLoopProxy;
use tracing::{error, warn};

use crate::AppEvent;

pub(super) enum Change {
    Styles(inkcap_core::ToolStyleMemory),
    General {
        config: Box<AppConfig>,
        revision: u64,
        login_changed: bool,
    },
    Ai {
        ai: AiConfig,
        provider: String,
        key: String,
    },
    #[cfg(feature = "clipboard")]
    OcrSearch { enabled: bool, image: Option<inkcap_clipboard::ClipboardImageLoader> },
    Folder(String),
    ToggleLogin,
    Open,
    Stop,
}

#[derive(Debug)]
pub(super) enum Saved {
    Styles,
    General(u64),
    Ai { key_changed: bool },
    #[cfg(feature = "clipboard")]
    OcrSearch { image: Option<inkcap_clipboard::ClipboardImageLoader> },
    Folder,
    Login,
}

pub(super) struct SettingsWriter {
    tx: mpsc::Sender<Change>,
    worker: Option<thread::JoinHandle<()>>,
}

impl SettingsWriter {
    pub fn new(mut current: AppConfig, proxy: EventLoopProxy<AppEvent>) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("inkcap-settings".into())
            .spawn(move || {
                let mut pending = None;
                while let Some(mut change) = pending.take().or_else(|| rx.recv().ok()) {
                    // Coalesce adjacent snapshots of the same kind. A different command
                    // is a barrier, including opening a new window or quitting.
                    if matches!(change, Change::General { .. } | Change::Styles(_)) {
                        let deadline = Instant::now() + Duration::from_millis(150);
                        while let Some(remaining) = deadline.checked_duration_since(Instant::now())
                        {
                            let Ok(newer) =
                                rx.recv_timeout(remaining.min(Duration::from_millis(35)))
                            else {
                                break;
                            };
                            if let Some(other) = change.merge(newer) {
                                pending = Some(other);
                                break;
                            }
                        }
                    }
                    match change {
                        Change::Stop => break,
                        Change::Open => {
                            let _ = proxy.send_event(AppEvent::OpenSettings);
                        }
                        change => {
                            let (kind, result) = persist(change, &current);
                            if let Ok(next) = &result {
                                current = next.clone();
                            }
                            let _ = proxy
                                .send_event(AppEvent::SettingsSaved(kind, result.map(Box::new)));
                        }
                    }
                }
            })
            .expect("start settings writer");
        Self {
            tx,
            worker: Some(worker),
        }
    }

    pub fn submit(&self, change: Change) {
        if self.tx.send(change).is_err() {
            inkcap_platform::show_error("设置写入线程已停止，请重启应用");
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.tx.send(Change::Stop);
            if worker.join().is_err() {
                error!("settings writer failed during shutdown");
            }
        }
    }
}

impl Change {
    fn merge(&mut self, mut newer: Self) -> Option<Self> {
        if let (Self::Styles(current), Self::Styles(latest)) = (&mut *self, &newer) {
            *current = *latest;
            return None;
        }
        if let (
            Self::General {
                login_changed: first,
                ..
            },
            Self::General {
                login_changed: last,
                ..
            },
        ) = (&*self, &mut newer)
        {
            *last |= *first;
            *self = newer;
            None
        } else {
            Some(newer)
        }
    }
}

fn persist(change: Change, current: &AppConfig) -> (Saved, Result<AppConfig, &'static str>) {
    let (kind, next) = match change {
        Change::General {
            mut config,
            revision,
            login_changed,
        } => {
            config.annotation_styles = current.annotation_styles;
            config.ai.clone_from(&current.ai);
            #[cfg(feature = "clipboard")]
            {
                config.clipboard.ocr_search_enabled = current.clipboard.ocr_search_enabled;
                config.clipboard.ocr_search_prompted = current.clipboard.ocr_search_prompted;
            }
            config
                .general
                .save_dir
                .clone_from(&current.general.save_dir);
            if !login_changed {
                config.general.launch_at_login = current.general.launch_at_login;
            }
            (Saved::General(revision), *config)
        }
        Change::Ai { ai, provider, key } => {
            let mut next = current.clone();
            next.ai = ai;
            let key = key.trim();
            let result = save_ai_preferences(&next, &DefaultPlatform::default(), &provider, key);
            return (
                Saved::Ai {
                    key_changed: !key.is_empty(),
                },
                result.map(|_| next),
            );
        }
        #[cfg(feature = "clipboard")]
        Change::OcrSearch { enabled, image } => {
            let mut next = current.clone();
            next.clipboard.ocr_search_enabled = enabled;
            next.clipboard.ocr_search_prompted = true;
            (Saved::OcrSearch { image }, next)
        }
        Change::Styles(styles) => {
            let mut next = current.clone();
            next.annotation_styles = styles;
            (Saved::Styles, next)
        }
        Change::Folder(path) => {
            let mut next = current.clone();
            next.general.save_dir = path;
            (Saved::Folder, next)
        }
        Change::ToggleLogin => {
            let mut next = current.clone();
            next.general.launch_at_login = !next.general.launch_at_login;
            (Saved::Login, next)
        }
        Change::Open | Change::Stop => unreachable!(),
    };
    (kind, save_preferences(current, &next).map(|_| next))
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
        let previous = platform
            .get_api_key(provider)
            .map_err(|_| "读取现有 API Key 失败，请检查系统凭据权限")?;
        platform
            .set_api_key(provider, key)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_styles_coalesce_without_swallowing_form_saves() {
        let mut pending = Change::Styles(Default::default());
        let latest = inkcap_core::ToolStyleMemory {
            privacy_sub: inkcap_core::PrivacySubTool::Solid,
            ..Default::default()
        };
        assert!(pending.merge(Change::Styles(latest)).is_none());
        let form = Change::General {
            config: Box::default(),
            revision: 1,
            login_changed: false,
        };
        assert!(matches!(pending.merge(form), Some(Change::General { .. })));
        assert!(matches!(pending, Change::Styles(styles) if styles == latest));
    }

    #[test]
    fn coalescing_keeps_login_intent_and_respects_ordering_barriers() {
        let general = |revision, login_changed| Change::General {
            config: Box::default(),
            revision,
            login_changed,
        };
        let mut pending = general(1, true);
        assert!(pending.merge(general(2, false)).is_none());
        assert!(matches!(pending.merge(Change::Open), Some(Change::Open)));
        assert!(matches!(
            pending.merge(Change::ToggleLogin),
            Some(Change::ToggleLogin)
        ));
        assert!(matches!(
            pending,
            Change::General {
                revision: 2,
                login_changed: true,
                ..
            }
        ));
    }
}
