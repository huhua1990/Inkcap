use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use image::ImageEncoder;
use inkcap_core::{AppConfig, LanShareConfig};
use inkcap_platform::{ClipboardService, DefaultPlatform, PasteboardSnapshot};
use inkcap_share::{Event, Session};
use inkcap_ui_web::share::{ShareIpc, SharePanelHandle};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::WindowId;
use tokio_util::sync::CancellationToken;

use crate::{AppEvent, ImageAction, ImageJobs, ImageSource, Screenshot};

#[derive(Debug)]
pub enum Action {
    Open,
    File(PathBuf),
    #[cfg(feature = "clipboard")]
    Files(Vec<PathBuf>),
    Image(Screenshot),
    #[cfg(feature = "clipboard")]
    ClipboardImage(inkcap_clipboard::ClipboardImageLoader),
    #[cfg(feature = "clipboard")]
    Text(String),
    Ipc(u64, ShareIpc),
    Server(u64, Event),
    Thumbnail(u64, String, Option<String>),
    Added(u64, Result<(), String>),
}

pub enum Effect {
    None,
    Ask(String),
    Received,
}

#[derive(Default)]
pub struct ShareController {
    generation: u64,
    panel: Option<SharePanelHandle>,
    session: Option<Session>,
    cancelled: CancellationToken,
    refresh_pending: Arc<AtomicBool>,
    adding: bool,
}

impl ShareController {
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

    pub fn apply_settings(&mut self, config: &LanShareConfig) {
        if !config.enabled {
            self.stop();
        } else if let Some(panel) = &self.panel {
            panel.error("端口、存储和传输限制将在下一次会话生效");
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
        self.adding = false;
        if let Some(session) = self.session.take() {
            session.stop();
        }
        self.panel = None;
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
        if self.session.is_some() {
            return Err("正在等待后台传输完成，请稍后再试".into());
        }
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
        inkcap_platform::ensure_edit_menu(true);
        let ipc = proxy.clone();
        let panel = SharePanelHandle::open(target, move |message| {
            let _ = ipc.send_event(AppEvent::Share(Action::Ipc(generation, message)));
        })
        .map_err(|err| {
            session.stop();
            err.to_string()
        })?;
        inkcap_platform::configure_standard_dark_titlebar(panel.native_window_ptr());
        self.panel = Some(panel);
        self.session = Some(session);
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
            Action::Ipc(generation, _)
            | Action::Server(generation, _)
            | Action::Thumbnail(generation, ..)
            | Action::Added(generation, _) => {
                if self.generation != *generation || self.session.is_none() {
                    return Ok(Effect::None);
                }
            }
            _ if !settings.enabled => return Err("请先在设置中开启局域网互传".into()),
            _ => self.open(settings, target, proxy)?,
        }
        let Some(session) = &self.session else {
            return Ok(Effect::None);
        };
        match action {
            Action::Open => {}
            Action::File(path) => self.add(Input::Files(vec![path]), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::Files(paths) => self.add(Input::Files(paths), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::Text(text) => session.add_text(text)?,
            #[cfg(feature = "clipboard")]
            Action::ClipboardImage(loader) => self.add(Input::Stored(loader), proxy)?,
            Action::Image(image) => self.add(Input::Pixels(image), proxy)?,
            Action::Added(_, result) => {
                self.adding = false;
                result?;
            }
            Action::Thumbnail(_, id, url) => {
                if let Some(panel) = &self.panel {
                    panel.thumbnail(&id, url.as_deref().unwrap_or_default());
                }
            }
            Action::Server(_, Event::Stopped) => self.stop(),
            Action::Server(_, Event::Progress) => {
                if let Some(panel) = &self.panel {
                    panel.progress(&session.progress());
                }
            }
            Action::Ipc(_, ShareIpc::Ready) | Action::Server(_, Event::Changed) => {
                self.refresh_pending.store(false, Ordering::Release);
                if let Some(panel) = &self.panel {
                    panel.update(&session.snapshot());
                }
            }
            Action::Server(_, Event::Received(id)) => {
                if settings.auto_copy_received_image && session.is_image(&id) {
                    if let Some(path) = session.path(&id) {
                        if image_fits(&path) {
                            jobs.load(
                                config,
                                ImageAction::Copy,
                                ImageSource::Shared(path, self.cancelled.clone()),
                            );
                        }
                    }
                } else if session.path(&id).is_some() && !session.is_image(&id) {
                    return Ok(Effect::Received);
                } else if settings.auto_copy_received_text {
                    if let Some(text) = session.text(&id) {
                        copy_text(&text)?;
                    }
                }
            }
            Action::Ipc(_, ShareIpc::SwitchIp { value }) => {
                if let Err(message) = session.rebind(value) {
                    if let Some(panel) = &self.panel {
                        panel.update(&session.snapshot());
                    }
                    return Err(message);
                }
            }
            Action::Ipc(_, ShareIpc::Close) => self.request_close(),
            Action::Ipc(_, ShareIpc::Stop) => self.stop(),
            Action::Ipc(_, ShareIpc::Drain) => {
                session.drain();
                self.panel = None;
            }
            Action::Ipc(_, ShareIpc::Rotate) => session.rotate(),
            Action::Ipc(_, ShareIpc::CopyUrl { value }) => copy_text(&value)?,
            Action::Ipc(_, ShareIpc::ChooseFiles) => {
                self.add(Input::Files(inkcap_platform::share::pick_files()), proxy)?
            }
            Action::Ipc(_, ShareIpc::Dropped(paths)) => self.add(Input::Files(paths), proxy)?,
            Action::Ipc(_, ShareIpc::Paste) => self.add(Input::Paste, proxy)?,
            Action::Ipc(_, ShareIpc::Resend { id }) => {
                if let Some(text) = session.text(&id) {
                    session.add_text(text)?;
                } else {
                    self.add(Input::Files(vec![item_path(session, &id)?]), proxy)?;
                }
            }
            Action::Ipc(_, ShareIpc::Reveal { id }) => {
                inkcap_platform::reveal_in_finder(&item_path(session, &id)?.to_string_lossy());
            }
            Action::Ipc(_, ShareIpc::Thumbnail { id }) => {
                if let Some(path) = session.path(&id).filter(|_| session.is_image(&id)) {
                    self.thumbnail(id, path, proxy);
                } else if let Some(panel) = &self.panel {
                    panel.thumbnail(&id, "");
                }
            }
            Action::Ipc(_, message) => {
                let (id, action) = match message {
                    ShareIpc::Copy { id } => {
                        if let Some(text) = session.text(&id) {
                            copy_text(&text)?;
                            return Ok(Effect::None);
                        }
                        if !session.is_image(&id) {
                            copy_text(&item_path(session, &id)?.to_string_lossy())?;
                            return Ok(Effect::None);
                        }
                        (id, ImageAction::Copy)
                    }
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

    fn add(&mut self, input: Input, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if self.adding {
            return Err("正在添加上一批内容，请稍后再试".into());
        }
        let Some(session) = self.session.clone() else {
            return Ok(());
        };
        self.adding = true;
        let proxy = proxy.clone();
        let generation = self.generation;
        let cancelled = self.cancelled.clone();
        tokio::task::spawn_blocking(move || {
            let result = input.publish(&session, &cancelled);
            let _ = proxy.send_event(AppEvent::Share(Action::Added(generation, result)));
        });
        Ok(())
    }

    fn thumbnail(&self, id: String, path: PathBuf, proxy: &EventLoopProxy<AppEvent>) {
        let proxy = proxy.clone();
        let generation = self.generation;
        let cancelled = self.cancelled.clone();
        tokio::spawn(async move {
            let _permit = THUMBNAILS.acquire().await;
            if cancelled.is_cancelled() {
                return;
            }
            let data = tokio::task::spawn_blocking(move || thumbnail_jpeg(&path))
                .await
                .ok()
                .flatten()
                .map(|bytes| format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)));
            let _ = proxy.send_event(AppEvent::Share(Action::Thumbnail(generation, id, data)));
        });
    }
}

fn item_path(session: &Session, id: &str) -> Result<PathBuf, String> {
    session.path(id).ok_or_else(|| "文件已不可用".into())
}

fn copy_text(text: &str) -> Result<(), String> {
    DefaultPlatform::default()
        .write_text(text)
        .map_err(|err| err.to_string())
}

enum Input {
    Paste,
    Files(Vec<PathBuf>),
    #[cfg(feature = "clipboard")]
    Stored(inkcap_clipboard::ClipboardImageLoader),
    Pixels(Screenshot),
    Png(Vec<u8>),
}

impl Input {
    fn publish(self, session: &Session, cancelled: &CancellationToken) -> Result<(), String> {
        if cancelled.is_cancelled() {
            return Ok(());
        }
        match self {
            Self::Paste => match inkcap_platform::share::paste() {
                PasteboardSnapshot::Files(paths) => {
                    Self::Files(paths.into_iter().map(PathBuf::from).collect())
                        .publish(session, cancelled)
                }
                PasteboardSnapshot::ImagePng(bytes) => Self::Png(bytes).publish(session, cancelled),
                PasteboardSnapshot::Text(text) => session.add_text(text),
                _ => Err("剪贴板中没有可发送的内容".into()),
            },
            Self::Files(paths) => {
                let mut result = Ok(());
                for path in paths {
                    if cancelled.is_cancelled() {
                        break;
                    }
                    if let Err(error) = session.add_file(path) {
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
        let file = tempfile::Builder::new()
            .prefix("Inkcap-")
            .suffix(".png")
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        let (mut output, path) = file.into_parts();
        match self {
            #[cfg(feature = "clipboard")]
            Self::Stored(loader) => {
                drop(output);
                loader.copy_image_png_to(&path).map_err(|e| e.to_string())?;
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

static THUMBNAILS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static DECODE: Mutex<()> = Mutex::new(());
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

fn image_fits(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.len() <= MAX_IMAGE_BYTES)
}

pub fn load_image(path: &Path, cancelled: &CancellationToken) -> Option<Screenshot> {
    let _guard = DECODE.lock().ok()?;
    if cancelled.is_cancelled() {
        return None;
    }
    let (pixels, width, height) = inkcap_platform::share::decode_photo(path)?;
    Some(Screenshot::new(pixels, width, height, 1.0))
}

fn thumbnail_jpeg(path: &Path) -> Option<Vec<u8>> {
    let _guard = DECODE.lock().ok()?;
    if !image_fits(path) {
        return None;
    }
    inkcap_platform::share::thumbnail(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_and_thumbnail_have_separate_lifetimes() {
        let root = tempfile::tempdir().unwrap();
        let pixels = [30, 70, 120, 255].repeat(480 * 240);
        let source = Screenshot::new(pixels.clone(), 480, 240, 1.0);
        let path = Input::Pixels(source).save(root.path()).unwrap();
        let thumbnail = thumbnail_jpeg(&path).unwrap();
        let small = image::load_from_memory(&thumbnail).unwrap();
        assert_eq!((small.width(), small.height()), (240, 120));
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
