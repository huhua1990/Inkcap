use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use image::ImageEncoder;
use inkcap_core::{AppConfig, LanShareConfig};
use inkcap_platform::{ClipboardService, DefaultPlatform, PasteboardSnapshot};
use inkcap_share::{Event, Prepared, Session};
use inkcap_ui_web::share::{Destination, ShareIpc, SharePanelHandle};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::WindowId;
use tokio_util::sync::CancellationToken;

use crate::{AppEvent, ImageAction, ImageJobs, ImageSource, Screenshot};

#[derive(Debug)]
pub enum Action {
    Open,
    QuickPaste,
    File(PathBuf),
    #[cfg(feature = "clipboard")]
    Files(Vec<PathBuf>),
    Image(Screenshot),
    Product(crate::product::Encoded),
    #[cfg(feature = "clipboard")]
    ClipboardImage(inkcap_clipboard::ClipboardImageLoader),
    Text(String),
    Prepared(u64, Result<VecDeque<Prepared>, String>),
    Ipc(u64, ShareIpc),
    Server(u64, Event),
    Added(u64, Result<(), String>, bool),
    Converted(u64, Result<(), String>),
}

pub enum Effect {
    None,
    Ask(String),
    Received,
    Feedback(&'static str),
}

#[derive(Default)]
pub struct ShareController {
    generation: u64,
    panel: Option<SharePanelHandle>,
    panel_generation: u64,
    target_unavailable: bool,
    private_text_change: Option<i64>,
    private_image_copy: bool,
    draining: bool,
    session: Option<Session>,
    cancelled: CancellationToken,
    refresh_pending: Arc<AtomicBool>,
    adding: bool,
    revision: u64,
    draft: Option<Draft>,
    converting: bool,
}

impl ShareController {
    pub fn running(&self) -> bool {
        self.session.is_some() && !self.draining
    }

    fn hide(&mut self) {
        if let Some(session) = &self.session {
            session.set_visible(false);
        }
        self.panel_generation += 1;
        self.panel = None;
    }

    pub fn window_id(&self) -> Option<WindowId> {
        self.panel.as_ref().map(SharePanelHandle::window_id)
    }

    pub fn error(&self, message: &str) {
        if let Some(panel) = &self.panel {
            panel.error(message);
        } else {
            inkcap_platform::show_error(message);
        }
    }

    pub fn apply_settings(&mut self, previous: &LanShareConfig, config: &LanShareConfig) {
        if !config.enabled {
            self.stop();
            return;
        }
        if let Some(session) = &self.session {
            if previous.discovery_minutes != config.discovery_minutes {
                session.set_receive_minutes(config.discovery_minutes);
            }
        }
        if previous.preferred_port != config.preferred_port
            || previous.save_dir != config.save_dir
            || previous.save_received_image_to_disk != config.save_received_image_to_disk
            || previous.max_file_size_mb != config.max_file_size_mb
            || previous.idle_timeout_secs != config.idle_timeout_secs
        {
            if let Some(panel) = &self.panel {
                panel.error("端口、存储和传输限制将在下一次会话生效");
            }
        }
    }

    pub fn request_close(&mut self) {
        if self.session.as_ref().is_some_and(Session::has_transfers) {
            if let Some(panel) = &self.panel {
                panel.confirm_close();
            }
        } else {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        self.generation += 1;
        self.cancelled.cancel();
        self.target_unavailable = false;
        self.private_text_change = None;
        self.private_image_copy = false;
        self.adding = false;
        self.draft = None;
        self.converting = false;
        self.draining = false;
        if let Some(session) = self.session.take() {
            session.stop();
        }
        self.hide();
    }

    fn open(
        &mut self,
        config: &LanShareConfig,
        target: &EventLoopWindowTarget<AppEvent>,
        proxy: &EventLoopProxy<AppEvent>,
    ) -> Result<(), String> {
        if let Some(panel) = &self.panel {
            panel.focus();
            return Ok(());
        }
        if self.draining {
            return Err("正在等待后台传输完成，请稍后再试".into());
        }
        let starting = self.session.is_none();
        if starting {
            self.generation += 1;
            let generation = self.generation;
            self.cancelled = CancellationToken::new();
            let events = proxy.clone();
            self.refresh_pending = Arc::default();
            let pending = self.refresh_pending.clone();
            let session = Session::start(config.clone(), None, move |event| {
                // A burst of additions needs only one pending snapshot, even when
                // the desktop is busy. Received events still run once per item.
                if matches!(event, Event::Changed) && pending.swap(true, Ordering::AcqRel) {
                    return;
                }
                let _ = events.send_event(AppEvent::Share(Action::Server(generation, event)));
            })?;
            self.session = Some(session);
        }
        // A hidden panel can be recreated without invalidating server events.
        self.panel_generation += 1;
        let generation = self.panel_generation;
        inkcap_platform::ensure_edit_menu(true);
        let ipc = proxy.clone();
        let panel = SharePanelHandle::open(target, move |message| {
            let _ = ipc.send_event(AppEvent::Share(Action::Ipc(generation, message)));
        })
        .map_err(|err| {
            if starting {
                self.stop();
            }
            err.to_string()
        })?;
        inkcap_platform::configure_standard_dark_titlebar(panel.native_window_ptr());
        if !starting {
            if let Some(session) = &self.session {
                session.set_visible(true);
            }
        }
        self.panel = Some(panel);
        Ok(())
    }

    // Only explicit user actions may start a session. An event left in Tao's
    // queue after close or IP selection belongs to the previous generation.
    pub fn handle(
        &mut self,
        action: Action,
        config: &AppConfig,
        target: &EventLoopWindowTarget<AppEvent>,
        proxy: &EventLoopProxy<AppEvent>,
        jobs: &mut ImageJobs,
    ) -> Result<Effect, String> {
        let settings = &config.lan_share;
        match &action {
            Action::Ipc(generation, _) => {
                if self.panel_generation != *generation || self.panel.is_none() {
                    return Ok(Effect::None);
                }
            }
            Action::Server(generation, _)
            | Action::Prepared(generation, _)
            | Action::Added(generation, ..)
            | Action::Converted(generation, _) => {
                if self.generation != *generation || self.session.is_none() {
                    return Ok(Effect::None);
                }
            }
            _ if !settings.enabled => return Err("请先在设置中开启局域网互传".into()),
            Action::QuickPaste if self.running() => {}
            _ => self.open(settings, target, proxy)?,
        }
        let Some(session) = &self.session else {
            return Ok(Effect::None);
        };
        match &action {
            Action::Ipc(
                _,
                ShareIpc::ChooseFiles { target }
                | ShareIpc::ChooseFolder { target }
                | ShareIpc::Paste { target }
                | ShareIpc::Resend { target, .. },
            ) => {
                if self.target_unavailable || session.target() != target {
                    return Err("发送目标已变更，请重新选择".into());
                }
            }
            _ => {}
        }
        match action {
            Action::Open => {}
            Action::QuickPaste => {
                let change = inkcap_platform::pasteboard_change_count();
                if session.target().is_empty() && self.private_text_change == Some(change) {
                    return Err("请先选择设备，或选择「会话共享」后手动粘贴".into());
                }
                self.add(
                    Input::QuickPaste {
                        change,
                        private_image: self.private_image_copy,
                    },
                    proxy,
                )?;
            }
            Action::File(path) => self.prepare(Input::File(path), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::Files(paths) => self.prepare(Input::Files(paths), proxy)?,
            Action::Text(text) => self.prepare(Input::Text(text), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::ClipboardImage(loader) => self.prepare(Input::Stored(loader), proxy)?,
            Action::Image(image) => self.prepare(Input::Pixels(image), proxy)?,
            Action::Product(file) => self.prepare(Input::Encoded(file), proxy)?,
            Action::Prepared(_, result) => {
                self.adding = false;
                self.revision += 1;
                match result {
                    Ok(items) => {
                        self.draft = Some(Draft {
                            items,
                            ..Draft::default()
                        })
                    }
                    Err(reason) => {
                        self.draft = None;
                        self.refresh();
                        return Err(reason);
                    }
                }
                self.refresh();
            }
            Action::Ipc(_, ShareIpc::DiscardSend { revision }) => {
                if self.ready(revision) {
                    self.draft = None;
                    self.refresh();
                }
            }
            Action::Ipc(
                _,
                ShareIpc::ConfirmSend {
                    revision,
                    destination,
                },
            ) => {
                if !self.ready(revision) {
                    return Err("待发送内容已变更或正在发送".into());
                }
                if self.target_unavailable || !matches_target(&destination, session.target()) {
                    return Err("请重新选择发送目标".into());
                }
                return self.advance(destination);
            }
            Action::Converted(_, result) => {
                self.converting = false;
                result?;
                return Ok(Effect::Feedback("PNG 已保存到接收目录"));
            }
            Action::Added(_, result, quick) => {
                self.adding = false;
                result?;
                if quick {
                    return Ok(Effect::Feedback("剪贴板内容已发送"));
                }
            }
            Action::Server(
                _,
                Event::Incoming {
                    sender: device,
                    ip,
                    name,
                    size,
                    text,
                    deadline,
                    reply,
                },
            ) => {
                let sender = reply.lock().unwrap_or_else(|err| err.into_inner()).take();
                if let Some(sender) = sender.filter(|sender| !sender.is_closed()) {
                    let request = inkcap_platform::share::Incoming {
                        sender: &device,
                        ip,
                        name: &name,
                        size,
                        text,
                        deadline,
                    };
                    let owner = self.panel.as_ref().map(|panel| panel.native_window_ptr());
                    let accepted = inkcap_platform::share::confirm_incoming(&request, owner);
                    let _ = sender.send(accepted);
                }
            }
            Action::Server(_, Event::DirectSent(id)) => {
                if let Some(draft) = self.draft.as_mut().filter(|d| d.owns(&id)) {
                    draft.items.pop_front();
                    let (_, destination) = draft.active.take().unwrap();
                    return self.advance(destination);
                }
                return Ok(Effect::Feedback("直传完成"));
            }
            Action::Server(_, Event::DirectError(id, message)) => {
                if self.draft.as_ref().is_some_and(|d| d.owns(&id)) {
                    self.failed(&message);
                }
                return Err(message);
            }
            Action::Server(_, Event::Stopped) => self.stop(),
            Action::Server(_, Event::Progress) => {
                if let Some(panel) = &self.panel {
                    panel.progress(&session.progress());
                }
            }
            Action::Ipc(_, ShareIpc::Ready) | Action::Server(_, Event::Changed) => {
                self.refresh_pending.store(false, Ordering::Release);
                self.refresh();
            }
            Action::Server(_, Event::Received(id)) => {
                let private = session.is_private(&id);
                let image = session.is_image(&id);
                if let Some(path) = session.path(&id) {
                    if !image {
                        return Ok(Effect::Received);
                    }
                    if settings.auto_copy_received_image && image_fits(&path) {
                        self.private_image_copy |= private;
                        jobs.load(
                            config,
                            ImageAction::Copy,
                            ImageSource::Shared(path, self.cancelled.clone()),
                        );
                    }
                } else if settings.auto_copy_received_text {
                    if let Some(text) = session.text(&id) {
                        self.private_text_change = copy_item_text(&text, private)?;
                    }
                }
                if private && self.panel.is_none() {
                    return Ok(Effect::Feedback(if image {
                        "已收到图片"
                    } else {
                        "已收到文本"
                    }));
                }
            }
            Action::Ipc(_, ShareIpc::SwitchIp { value }) => {
                if let Err(message) = session.rebind(value) {
                    self.refresh();
                    return Err(message);
                }
            }
            Action::Ipc(_, ShareIpc::Close) => self.request_close(),
            Action::Ipc(_, ShareIpc::Stop) => self.stop(),
            Action::Ipc(_, ShareIpc::Drain) => {
                // Draining shuts down discovery. Keep it alive until the last
                // confirmed file has been queued and acknowledged.
                if !self.draft.as_ref().is_some_and(|d| d.active.is_some()) {
                    session.drain();
                }
                self.draining = true;
                self.hide();
            }
            Action::Ipc(_, ShareIpc::Hide) => self.hide(),
            Action::Ipc(_, ShareIpc::Remove { ids }) => session.remove(&ids)?,
            Action::Ipc(_, ShareIpc::Disconnect { id }) => session.disconnect(&id)?,
            Action::Ipc(_, ShareIpc::SaveQr) => {
                let folders = inkcap_platform::share::pick_folders();
                if !folders.is_empty() {
                    let snapshot = session.snapshot();
                    let svg = snapshot["qr"].as_str().ok_or("二维码不可用")?;
                    for folder in folders {
                        save_qr(&folder, svg)?;
                    }
                    return Ok(Effect::Feedback("二维码已保存"));
                }
            }
            Action::Ipc(_, ShareIpc::RefreshPeers) => session.refresh_peers()?,
            Action::Ipc(_, ShareIpc::AddPeer { address }) => {
                if session.add_peer(&address)? {
                    return Ok(Effect::Feedback("设备已在列表中，点击设备卡片即可直传"));
                }
            }
            Action::Ipc(_, ShareIpc::TargetPeer { id }) => self.select_peer(id)?,
            Action::Ipc(_, ShareIpc::DropTarget { id, paths, .. }) => {
                self.select_peer(id)?;
                self.add(Input::Files(paths), proxy)?;
            }
            Action::Ipc(_, ShareIpc::CancelDirect { id }) => session.cancel_direct(&id),
            Action::Ipc(_, ShareIpc::ChooseFolder { .. }) => {
                self.add(Input::Files(inkcap_platform::share::pick_folders()), proxy)?;
            }
            Action::Ipc(_, ShareIpc::ConvertPng { id }) => {
                if self.converting {
                    return Err("正在转换上一张图片，请稍后再试".into());
                }
                let session = session.clone();
                let cancelled = self.cancelled.clone();
                let generation = self.generation;
                let proxy = proxy.clone();
                self.converting = true;
                tokio::task::spawn_blocking(move || {
                    let result = convert_received_image(&session, &id, &cancelled);
                    let _ =
                        proxy.send_event(AppEvent::Share(Action::Converted(generation, result)));
                });
            }
            Action::Ipc(_, ShareIpc::Rotate) => session.rotate(),
            Action::Ipc(_, ShareIpc::CopyUrl { value }) => copy_text(&value)?,
            Action::Ipc(_, ShareIpc::ChooseFiles { .. }) => {
                self.add(Input::Files(inkcap_platform::share::pick_files()), proxy)?
            }
            Action::Ipc(_, ShareIpc::Paste { .. }) => self.add(Input::Paste, proxy)?,
            Action::Ipc(_, ShareIpc::Resend { id, target }) => {
                if target.is_empty() && session.is_private(&id) {
                    return Err("请先选择设备，再次发送私密内容".into());
                }
                if let Some(text) = session.text(&id) {
                    session.add_text(text)?;
                } else {
                    self.add(Input::Files(vec![item_path(session, &id)?]), proxy)?;
                }
            }
            Action::Ipc(_, ShareIpc::Reveal { id }) => {
                inkcap_platform::reveal_in_finder(&item_path(session, &id)?.to_string_lossy());
            }
            Action::Ipc(_, message) => {
                let (id, action) = match message {
                    ShareIpc::Copy { id } => {
                        let private = session.is_private(&id);
                        if let Some(text) = session.text(&id) {
                            self.private_text_change = copy_item_text(&text, private)?;
                            return Ok(Effect::None);
                        }
                        if !session.is_image(&id) {
                            let path = item_path(session, &id)?;
                            self.private_text_change =
                                copy_item_text(&path.to_string_lossy(), private)?;
                            return Ok(Effect::None);
                        }
                        // ImageJobs writes asynchronously, so there is no clipboard
                        // sequence number yet. Require explicit public image paste.
                        self.private_image_copy |= private;
                        (id, ImageAction::Copy)
                    }
                    ShareIpc::Edit { id } => (id, ImageAction::Edit),
                    ShareIpc::Pin { id } => (id, ImageAction::Pin),
                    ShareIpc::Ocr { id } => (id, ImageAction::Ocr),
                    ShareIpc::Ai { id } => {
                        if let Some(text) = session.text(&id) {
                            return Ok(Effect::Ask(text));
                        }
                        let preset = config.ai.presets.first().ok_or("请先配置 AI 预设")?;
                        (id, ImageAction::Vision(preset.id.clone()))
                    }
                    _ => return Ok(Effect::None),
                };
                if !session.is_image(&id) {
                    return Err("请选择图片".into());
                }
                let path = item_path(session, &id)?;
                jobs.load(
                    config,
                    action,
                    ImageSource::Shared(path, self.cancelled.clone()),
                );
            }
        }
        Ok(Effect::None)
    }

    fn refresh(&self) {
        if let (Some(panel), Some(session)) = (&self.panel, &self.session) {
            let mut state = session.snapshot();
            if let Some(draft) = &self.draft {
                state["draft"] = serde_json::json!({
                    "revision": self.revision,
                    "summary": draft.items.iter().map(Prepared::summary).collect::<Vec<_>>(),
                    "active": draft.active.as_ref().map(|(id, _)| id),
                    "error": draft.error,
                });
            }
            panel.update(&state);
        }
    }

    fn ready(&self, revision: u64) -> bool {
        self.revision == revision
            && self
                .draft
                .as_ref()
                .is_some_and(|d| !d.items.is_empty() && d.active.is_none())
    }

    fn prepare(&mut self, input: Input, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if self.adding || self.draft.is_some() {
            return Err("请先处理上一批待发送内容".into());
        }
        let session = self.session.clone().ok_or("会话已关闭")?;
        self.adding = true;
        self.draft = Some(Draft::default());
        self.refresh();
        let generation = self.generation;
        let proxy = proxy.clone();
        tokio::task::spawn_blocking(move || {
            let result = input.prepare(&session);
            let _ = proxy.send_event(AppEvent::Share(Action::Prepared(generation, result)));
        });
        Ok(())
    }

    fn failed(&mut self, reason: &str) {
        self.draining = false;
        self.revision += 1;
        if let Some(draft) = &mut self.draft {
            draft.active = None;
            draft.error = reason.into();
        }
        self.refresh();
    }

    fn advance(&mut self, destination: Destination) -> Result<Effect, String> {
        let session = self.session.as_ref().ok_or("会话已关闭")?;
        let draft = self.draft.as_mut().ok_or("没有待发送内容")?;
        match draft.send(session, destination) {
            Ok(()) if draft.items.is_empty() => {
                self.draft = None;
                if self.draining {
                    session.drain();
                }
                self.refresh();
                Ok(Effect::Feedback("发送完成"))
            }
            Ok(()) => {
                self.revision += 1;
                self.refresh();
                Ok(Effect::None)
            }
            Err(message) => {
                self.failed(&message);
                Err(message)
            }
        }
    }

    fn add(&mut self, input: Input, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if matches!(&input, Input::Files(paths) if paths.is_empty()) {
            return Ok(());
        }
        if self.target_unavailable {
            return Err("请重新选择发送目标".into());
        }
        if self.adding {
            return Err("正在添加上一批内容，请稍后再试".into());
        }
        let Some(session) = self.session.clone() else {
            return Ok(());
        };
        let cancelled = self.cancelled.clone();
        self.adding = true;
        let proxy = proxy.clone();
        let generation = self.generation;
        tokio::task::spawn_blocking(move || {
            let quick = session.target().is_empty() && matches!(input, Input::QuickPaste { .. });
            let result = input.publish(&session, &cancelled);
            let _ = proxy.send_event(AppEvent::Share(Action::Added(generation, result, quick)));
        });
        Ok(())
    }

    fn select_peer(&mut self, id: String) -> Result<(), String> {
        let session = self.session.as_mut().ok_or("会话已关闭")?;
        // A failed selection leaves the old Session target intact. Block queued
        // sends until the user explicitly chooses a valid destination.
        self.target_unavailable = true;
        session.select_peer(id)?;
        self.target_unavailable = false;
        Ok(())
    }
}

fn save_qr(folder: &Path, svg: &str) -> Result<PathBuf, String> {
    let mut file = tempfile::Builder::new()
        .prefix("Inkcap-QR-")
        .suffix(".svg")
        .tempfile_in(folder)
        .map_err(|e| e.to_string())?;
    file.write_all(svg.as_bytes()).map_err(|e| e.to_string())?;
    file.into_temp_path().keep().map_err(|e| e.to_string())
}

fn convert_received_image(
    session: &Session,
    id: &str,
    cancelled: &CancellationToken,
) -> Result<(), String> {
    if !session.snapshot()["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["id"] == id && item["direction"] == "inbound" && item["kind"] == "image"
        })
    }) {
        return Err("请选择收到的图片".into());
    }
    convert_png(
        &item_path(session, id)?,
        &session.save_directory(),
        cancelled,
    )
}

fn convert_png(path: &Path, dir: &Path, cancelled: &CancellationToken) -> Result<(), String> {
    let image = load_image(path, cancelled).ok_or("图片过大、格式不支持或文件已移动")?;
    if cancelled.is_cancelled() {
        return Err("转换已取消".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建接收目录：{e}"))?;
    let mut temp = Input::Pixels(image).save(dir)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Inkcap");
    for index in 0..1000 {
        if cancelled.is_cancelled() {
            return Err("转换已取消".into());
        }
        let name = if index == 0 {
            format!("{stem}.png")
        } else {
            format!("{stem} ({index}).png")
        };
        match temp.persist_noclobber(dir.join(name)) {
            Ok(()) => return Ok(()),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => temp = err.path,
            Err(err) => return Err(format!("保存 PNG 失败：{}", err.error)),
        }
    }
    Err("接收目录中同名文件过多".into())
}

fn item_path(session: &Session, id: &str) -> Result<PathBuf, String> {
    session.path(id).ok_or_else(|| "文件已不可用".into())
}

fn copy_text(text: &str) -> Result<(), String> {
    DefaultPlatform::default()
        .write_text(text)
        .map_err(|err| err.to_string())
}

fn copy_item_text(text: &str, private: bool) -> Result<Option<i64>, String> {
    copy_text(text)?;
    Ok(private.then(inkcap_platform::pasteboard_change_count))
}

#[derive(Default)]
struct Draft {
    items: VecDeque<Prepared>,
    active: Option<(String, Destination)>,
    error: String,
}

fn matches_target(destination: &Destination, target: &str) -> bool {
    match destination {
        Destination::Peer { id, .. } => !id.is_empty() && id == target,
        Destination::Session { .. } => target.is_empty(),
    }
}

impl Draft {
    fn owns(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|(task, _)| task == id)
    }

    fn send(&mut self, session: &Session, destination: Destination) -> Result<(), String> {
        self.error.clear();
        while let Some(item) = self.items.front() {
            match &destination {
                Destination::Peer { id, name, addr } => {
                    let task = session.confirm_direct(item, id, name, addr)?;
                    self.active = Some((task, destination));
                    break;
                }
                Destination::Session { pin, url } => {
                    session.confirm_public(item, pin, url)?;
                    self.items.pop_front();
                }
            }
        }
        Ok(())
    }
}

enum Input {
    File(PathBuf),
    Text(String),
    Paste,
    QuickPaste {
        change: i64,
        private_image: bool,
    },
    Files(Vec<PathBuf>),
    #[cfg(feature = "clipboard")]
    Stored(inkcap_clipboard::ClipboardImageLoader),
    Encoded(crate::product::Encoded),
    Pixels(Screenshot),
    Png(Vec<u8>),
}

impl Input {
    fn prepare(self, session: &Session) -> Result<VecDeque<Prepared>, String> {
        let item = match self {
            Self::Text(value) => Prepared::text(value)?,
            Self::File(path) => session.prepare_file(path)?,
            Self::Files(paths) => {
                if paths.is_empty() {
                    return Err("文件列表为空".into());
                }
                return paths
                    .into_iter()
                    .map(|path| {
                        if path.is_dir() {
                            session.prepare_folder(path)
                        } else {
                            session.prepare_file(path)
                        }
                    })
                    .collect();
            }
            image => session.prepare_temp(image.save(&session.temp_dir())?)?,
        };
        Ok(VecDeque::from([item]))
    }

    fn publish(self, session: &Session, cancelled: &CancellationToken) -> Result<(), String> {
        if cancelled.is_cancelled() {
            return Ok(());
        }
        match self {
            Self::Paste | Self::QuickPaste { .. } => {
                let clipboard = inkcap_platform::share::paste();
                if let Self::QuickPaste {
                    change,
                    private_image,
                } = self
                {
                    if change != inkcap_platform::pasteboard_change_count() {
                        return Err("剪贴板内容已更改，请重试".into());
                    }
                    if private_image
                        && session.target().is_empty()
                        && matches!(clipboard, PasteboardSnapshot::ImagePng(_))
                    {
                        return Err("请先选择设备，或选择「会话共享」后手动粘贴图片".into());
                    }
                }
                match clipboard {
                    PasteboardSnapshot::Files(paths) => {
                        Self::Files(paths.into_iter().map(PathBuf::from).collect())
                            .publish(session, cancelled)
                    }
                    PasteboardSnapshot::ImagePng(bytes) => {
                        Self::Png(bytes).publish(session, cancelled)
                    }
                    PasteboardSnapshot::Text(text) => session.add_text(text),
                    _ => Err("剪贴板中没有可发送的内容".into()),
                }
            }
            Self::Files(paths) => {
                let mut result = Ok(());
                for path in paths {
                    if cancelled.is_cancelled() {
                        break;
                    }
                    let added = if path.is_dir() {
                        session.add_folder(path)
                    } else {
                        session.add_file(path)
                    };
                    if let Err(error) = added {
                        result = Err(error);
                    }
                }
                result
            }
            image => {
                let file = image.save(&session.temp_dir())?;
                if !cancelled.is_cancelled() {
                    session.add_file(file.to_path_buf())?;
                    // The session owns the directory after successful publication.
                    file.keep().map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }
    }

    fn save(self, dir: &Path) -> Result<tempfile::TempPath, String> {
        let prefix = match &self {
            Self::Pixels(image) => format!("Inkcap-{}x{}-", image.width, image.height),
            _ => "Inkcap-".to_owned(),
        };
        let suffix = match &self {
            Self::Encoded(file) if file.ext == "jpg" => ".jpg",
            _ => ".png",
        };
        let file = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(suffix)
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        let (mut output, path) = file.into_parts();
        match self {
            #[cfg(feature = "clipboard")]
            Self::Stored(loader) => {
                drop(output);
                loader.copy_image_png_to(&path).map_err(|e| e.to_string())?;
            }
            Self::Encoded(file) => {
                output.write_all(&file.bytes).and_then(|_| output.sync_all()).map_err(|e| e.to_string())?;
            }
            Self::Png(bytes) => output.write_all(&bytes).map_err(|e| e.to_string())?,
            Self::Pixels(image) => {
                let mut writer = BufWriter::new(output);
                image::codecs::png::PngEncoder::new(&mut writer)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| e.to_string())?;
                writer.flush().map_err(|e| e.to_string())?;
            }
            _ => return Err("无效图片".into()),
        }
        Ok(path)
    }
}

const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

fn image_fits(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.len() <= MAX_IMAGE_BYTES)
}

pub fn load_image(path: &Path, cancelled: &CancellationToken) -> Option<Screenshot> {
    if cancelled.is_cancelled() {
        return None;
    }
    let (pixels, width, height) = inkcap_platform::share::decode_photo(path)?;
    Some(Screenshot::new(pixels, width, height, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_rejects_stale_clicks_and_unrelated_completions() {
        let peer = Destination::Peer {
            id: "pc".into(),
            name: "电脑".into(),
            addr: "127.0.0.1:80".into(),
        };
        assert!(matches_target(&peer, "pc"));
        assert!(!matches_target(&peer, ""));
        assert!(!matches_target(&peer, "other"));
        let mut controller = ShareController {
            revision: 3,
            draft: Some(Draft {
                items: VecDeque::from([Prepared::text("当前内容".into()).unwrap()]),
                active: Some(("job".into(), peer)),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!controller.ready(3));
        assert!(!controller.draft.as_ref().unwrap().owns("older"));
        controller.hide();
        controller.failed("已拒收");
        assert!(!controller.ready(3));
        assert!(controller.ready(4));
        assert!(controller.draft.as_ref().unwrap().items[0]
            .summary()
            .contains("当前内容"));
        controller.stop();
        assert!(!controller.ready(4));
    }

    #[test]
    fn hiding_drops_panel_work_but_allows_folder_transfers_to_finish() {
        let mut controller = ShareController::default();
        let panel = controller.panel_generation;
        let session = controller.cancelled.clone();
        controller.hide();
        assert_ne!(panel, controller.panel_generation);
        assert!(!session.is_cancelled());
        controller.stop();
        assert!(session.is_cancelled());
    }

    #[test]
    fn restarting_clears_hidden_session_send_guards() {
        let mut controller = ShareController {
            target_unavailable: true,
            private_image_copy: true,
            private_text_change: Some(7),
            ..Default::default()
        };
        controller.hide();
        assert!(controller.target_unavailable);
        assert!(controller.private_image_copy);
        assert_eq!(controller.private_text_change, Some(7));
        controller.stop();
        assert!(!controller.target_unavailable);
        assert!(!controller.private_image_copy);
        assert_eq!(controller.private_text_change, None);
    }

    #[test]
    fn converts_photo_to_session_directory_without_overwriting() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("照片.jpg");
        let dir = root.path().join("接收");
        image::RgbImage::new(17, 9).save(&source).unwrap();
        let original = std::fs::read(&source).unwrap();
        let token = CancellationToken::new();
        convert_png(&source, &dir, &token).unwrap();
        let first = dir.join("照片.png");
        let png = std::fs::read(&first).unwrap();
        assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
        assert_eq!(image::image_dimensions(&first).unwrap(), (17, 9));
        std::fs::write(&first, b"previous").unwrap();
        convert_png(&source, &dir, &token).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"previous");
        assert_eq!(std::fs::read(dir.join("照片 (1).png")).unwrap(), png);
        assert_eq!(std::fs::read(&source).unwrap(), original);
        token.cancel();
        assert!(convert_png(&source, &dir, &token).is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2);
    }

    #[test]
    fn saved_qr_preserves_svg_and_previous_exports() {
        let root = tempfile::tempdir().unwrap();
        let first = save_qr(root.path(), "<svg/>").unwrap();
        let second = save_qr(root.path(), "<svg></svg>").unwrap();
        assert_ne!(first, second);
        assert_eq!(first.extension().unwrap(), "svg");
        assert_eq!(std::fs::read_to_string(first).unwrap(), "<svg/>");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "<svg></svg>");
    }

    #[test]
    fn editor_files_use_the_saved_bytes_in_the_session_directory() {
        use crate::product::{prepare, Crop, Format, Settings};
        let root = tempfile::tempdir().unwrap();
        let mut config = AppConfig::default();
        config.general.save_dir = root.path().to_string_lossy().into_owned();
        config.general.downscale_retina_1x = true;
        for format in [Format::Png, Format::Jpeg(500_000)] {
            let settings = Settings {
                crop: Crop { x: 2, y: 5, w: 40, h: 20 },
                size: (32, 16),
                format,
            };
            let source = Screenshot::new([50, 90, 180, 255].repeat(80 * 40), 80, 40, 2.);
            let product = prepare(source, Default::default(), Some(settings), &config, &CancellationToken::new()).unwrap();
            let saved = product.save(&config, 1).unwrap();
            let session = Input::Encoded(product.file.clone()).save(root.path()).unwrap();
            assert_eq!(session.extension(), saved.extension());
            assert_eq!(std::fs::read(&session).unwrap(), std::fs::read(&saved).unwrap());
            assert_eq!(std::fs::read(&saved).unwrap(), *product.file.bytes);
            let loaded = load_image(&session, &CancellationToken::new()).unwrap();
            assert_eq!((loaded.width, loaded.height), (32, 16));
            assert_eq!(loaded.rgba, product.image.rgba);
        }
    }

    #[test]
    fn original_image_load_is_cancellable() {
        let root = tempfile::tempdir().unwrap();
        let pixels = [30, 70, 120, 255].repeat(480 * 240);
        let source = Screenshot::new(pixels.clone(), 480, 240, 1.0);
        let path = Input::Pixels(source).save(root.path()).unwrap();
        let token = CancellationToken::new();
        let original = load_image(&path, &token).unwrap();
        assert_eq!((original.width, original.height), (480, 240));
        assert_eq!(&*original.rgba, &pixels);
        token.cancel();
        assert!(load_image(&path, &token).is_none());
        drop(path);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn local_png_never_replaces_an_inbound_image() {
        let root = tempfile::tempdir().unwrap();
        let inbound = root.path().join("Inkcap-1.png");
        std::fs::write(&inbound, b"original").unwrap();
        let first = Input::Png(vec![1]).save(root.path()).unwrap();
        let second = Input::Png(vec![2]).save(root.path()).unwrap();
        assert_ne!(first.as_os_str(), second.as_os_str());
        assert_eq!(std::fs::read(&inbound).unwrap(), b"original");
    }
}
