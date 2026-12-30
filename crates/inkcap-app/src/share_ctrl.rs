use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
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
    QuickPaste,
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
    Preview(CancellationToken, String, Option<String>),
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
    panel_cancelled: CancellationToken,
    preview: CancellationToken,
    draining: bool,
    session: Option<Session>,
    cancelled: CancellationToken,
    refresh_pending: Arc<AtomicBool>,
    adding: bool,
    converting: bool,
}

impl ShareController {
    pub fn running(&self) -> bool {
        self.session.is_some() && !self.draining
    }

    fn hide(&mut self) {
        self.panel_cancelled.cancel();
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
            session.set_thumbnailer(inkcap_platform::share::thumbnail);
            self.session = Some(session);
        }
        // A hidden panel can be recreated without invalidating server events.
        self.panel_generation += 1;
        let generation = self.panel_generation;
        self.panel_cancelled = self.cancelled.child_token();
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
            Action::Ipc(generation, _) | Action::Thumbnail(generation, ..) => {
                if self.panel_generation != *generation || self.panel.is_none() {
                    return Ok(Effect::None);
                }
            }
            Action::Preview(token, ..) if token.is_cancelled() => return Ok(Effect::None),
            Action::Preview(..) => {}
            Action::Server(generation, _)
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
        match action {
            Action::Open => {}
            Action::QuickPaste => self.add(Input::QuickPaste, proxy)?,
            Action::File(path) => self.add(Input::Files(vec![path]), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::Files(paths) => self.add(Input::Files(paths), proxy)?,
            #[cfg(feature = "clipboard")]
            Action::Text(text) => session.add_text(text)?,
            #[cfg(feature = "clipboard")]
            Action::ClipboardImage(loader) => self.add(Input::Stored(loader), proxy)?,
            Action::Image(image) => self.add(Input::Pixels(image), proxy)?,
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
            Action::Preview(_, id, data) => {
                if !session.is_image(&id) {
                    return Ok(Effect::None);
                }
                if let Some(panel) = &self.panel {
                    panel.preview(&id, data.as_deref().unwrap_or_default());
                    if data.is_none() {
                        return Err("图片过大、格式不支持或文件已移动".into());
                    }
                }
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
            Action::Ipc(_, ShareIpc::ChooseFolder) => {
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
            Action::Ipc(_, ShareIpc::Preview { id }) => {
                self.preview.cancel();
                if let Some(text) = session.text(&id) {
                    if let Some(panel) = &self.panel {
                        panel.preview(&id, &text);
                    }
                } else if session.is_image(&id) {
                    let path = item_path(session, &id)?;
                    self.preview = self.panel_cancelled.child_token();
                    self.render(id, path, true, proxy);
                } else {
                    return Err("内容无法预览".into());
                }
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
                    self.render(id, path, false, proxy);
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

    fn add(&mut self, input: Input, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if matches!(&input, Input::Files(paths) if paths.is_empty()) {
            return Ok(());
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
            let quick = matches!(input, Input::QuickPaste);
            let result = input.publish(&session, &cancelled);
            let _ = proxy.send_event(AppEvent::Share(Action::Added(generation, result, quick)));
        });
        Ok(())
    }

    fn render(&self, id: String, path: PathBuf, preview: bool, proxy: &EventLoopProxy<AppEvent>) {
        let proxy = proxy.clone();
        let generation = self.panel_generation;
        let Some(session) = self.session.clone() else {
            return;
        };
        let render_id = id.clone();
        let cancelled = if preview {
            self.preview.clone()
        } else {
            self.panel_cancelled.clone()
        };
        tokio::spawn(async move {
            let permit = tokio::select! {
                biased;
                _ = cancelled.cancelled() => return,
                permit = RENDER.acquire() => permit.unwrap(),
            };
            let token = cancelled.clone();
            let data = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                if token.is_cancelled() {
                    return None;
                }
                let bytes = if preview {
                    preview_jpeg(&path, &token)?.into()
                } else {
                    session.thumbnail(&render_id)?
                };
                let mut url = String::from("data:image/jpeg;base64,");
                STANDARD.encode_string(bytes, &mut url);
                Some(url)
            })
            .await
            .ok()
            .flatten();
            if cancelled.is_cancelled() {
                return;
            }
            let action = if preview {
                Action::Preview(cancelled, id, data)
            } else {
                Action::Thumbnail(generation, id, data)
            };
            let _ = proxy.send_event(AppEvent::Share(action));
        });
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

enum Input {
    Paste,
    QuickPaste,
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
            Self::Paste | Self::QuickPaste => match inkcap_platform::share::paste() {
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

static RENDER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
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

fn preview_jpeg(path: &Path, cancelled: &CancellationToken) -> Option<Vec<u8>> {
    let image = load_image(path, cancelled)?;
    if cancelled.is_cancelled() {
        return None;
    }
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        image.width,
        image.height,
        image.rgba.as_slice(),
    )?;
    let edge = image.width.max(image.height);
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 82);
    if edge > 1280 {
        // Area sampling only allocates the output, even for a large portrait photo.
        let scale = |size: u32| ((size * 1280 + edge / 2) / edge).max(1);
        let small = image::imageops::thumbnail(&pixels, scale(image.width), scale(image.height));
        drop(image);
        if cancelled.is_cancelled() {
            return None;
        }
        encoder.encode_image(&small).ok()?;
    } else {
        encoder.encode_image(&pixels).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_drops_panel_work_but_allows_folder_transfers_to_finish() {
        let mut controller = ShareController::default();
        let panel = controller.panel_cancelled.clone();
        let session = controller.cancelled.clone();
        controller.hide();
        assert!(panel.is_cancelled());
        assert!(!session.is_cancelled());
        controller.stop();
        assert!(session.is_cancelled());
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
    fn preview_is_bounded_and_cancellable() {
        let root = tempfile::tempdir().unwrap();
        let source = Screenshot::new(vec![255; 2560 * 80 * 4], 2560, 80, 1.0);
        let path = Input::Pixels(source).save(root.path()).unwrap();
        let token = CancellationToken::new();
        let jpeg = preview_jpeg(&path, &token).unwrap();
        let preview = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((preview.width(), preview.height()), (1280, 40));
        token.cancel();
        assert!(preview_jpeg(&path, &token).is_none());
    }

    #[test]
    fn original_and_thumbnail_have_separate_lifetimes() {
        let root = tempfile::tempdir().unwrap();
        let pixels = [30, 70, 120, 255].repeat(480 * 240);
        let source = Screenshot::new(pixels.clone(), 480, 240, 1.0);
        let path = Input::Pixels(source).save(root.path()).unwrap();
        let thumbnail = inkcap_platform::share::thumbnail(&path).unwrap();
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
