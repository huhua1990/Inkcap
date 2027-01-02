use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use inkcap_ai::{prepare_vision_image, PreparedImage};
use inkcap_core::{AppConfig, SceneGraph};
use inkcap_platform::{pasteboard_change_count, DefaultPlatform, NativeOcr};
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopProxy};
use tao::window::WindowId;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::{save_rgba_file, write_unique_file, AppEvent, TextPinIpc};
use base64::Engine;

pub use inkcap_core::history::Screenshot;

#[derive(Clone, Copy)]
pub enum SaveTarget {
    Automatic,
    Copy,
    Thumbnail(WindowId),
    Editor(WindowId, &'static str),
    Overlay(WindowId),
    Pin,
}

pub struct Save {
    pub image: Screenshot,
    pub target: SaveTarget,
    product: Option<crate::product::Product>,
    config: Arc<AppConfig>,
    pub keep_history: bool,
    pub editable: Option<(Screenshot, SceneGraph)>,
}

impl Save {
    fn forget_history(&mut self) {
        self.keep_history = false;
        self.editable = None;
    }
}

fn save_text_pin(dir: PathBuf, action: TextPinIpc) -> Result<PathBuf, String> {
    let (bytes, ext) = match action {
        TextPinIpc::SaveText { text } => (text.into_bytes(), "txt"),
        TextPinIpc::SaveImage { png } => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(png)
                .map_err(|_| "图片数据无效")?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("图片格式无效".into());
            }
            (bytes, "png")
        }
        _ => return Err("不支持的保存操作".into()),
    };
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    write_unique_file(dir.join(format!("Inkcap-Text-{timestamp}.{ext}")), &bytes, ext)
}

pub struct Saves {
    queue: VecDeque<Save>,
    keep_product_history: bool,
    text_exports: usize,
    seq: u32,
    runtime: Handle,
    proxy: EventLoopProxy<AppEvent>,
}

impl Saves {
    pub fn new(runtime: Handle, proxy: EventLoopProxy<AppEvent>) -> Self {
        Self {
            queue: VecDeque::new(),
            keep_product_history: true,
            text_exports: 0,
            seq: 1,
            runtime,
            proxy,
        }
    }

    pub fn shutdown(&mut self, event: Event<'_, AppEvent>) -> ControlFlow {
        match event {
            Event::UserEvent(AppEvent::Saved(result)) => { self.complete(result); }
            Event::UserEvent(AppEvent::TextSaved(result)) => { self.finish_text_export(result); }
            _ => {}
        }
        if self.queue.is_empty() && self.text_exports == 0 {
            ControlFlow::Exit
        } else {
            ControlFlow::Wait
        }
    }

    pub fn export_text_pin(&mut self, dir: PathBuf, action: TextPinIpc) {
        if self.text_exports >= 3 {
            inkcap_platform::show_error("保存队列已满，请稍后重试。");
            return;
        }
        self.text_exports += 1;
        let proxy = self.proxy.clone();
        self.runtime.spawn_blocking(move || {
            let result = save_text_pin(dir, action);
            let _ = proxy.send_event(AppEvent::TextSaved(result));
        });
    }

    pub fn finish_text_export(&mut self, result: Result<PathBuf, String>) -> bool {
        self.text_exports -= 1;
        if let Err(err) = result {
            inkcap_platform::show_error(&format!("文字贴图保存失败：{err}"));
            return false;
        }
        true
    }

    // Only the active editor can deliver a product. Its cancelled requests
    // are rejected by the window and cancellation checks in ProductReady.
    pub fn begin_product(&mut self) {
        self.keep_product_history = true;
    }

    pub fn forget_history(&mut self) {
        self.keep_product_history = false;
        for save in &mut self.queue {
            save.forget_history();
        }
    }

    pub fn saving_window(&self, window: WindowId) -> bool {
        self.queue.iter().any(|s| match s.target {
            SaveTarget::Editor(id, _) | SaveTarget::Thumbnail(id) | SaveTarget::Overlay(id) => {
                id == window
            }
            _ => false,
        })
    }

    pub fn saving_overlay(&self) -> bool {
        self.queue
            .iter()
            .any(|s| matches!(s.target, SaveTarget::Overlay(_)))
    }

    pub fn enqueue(&mut self, config: &AppConfig, image: Screenshot, target: SaveTarget) -> bool {
        self.queue_save(config, image, target, None, None)
    }

    pub fn enqueue_overlay(
        &mut self,
        config: &AppConfig,
        image: Screenshot,
        id: WindowId,
        editable: Option<(Screenshot, SceneGraph)>,
    ) -> bool {
        self.queue_save(config, image, SaveTarget::Overlay(id), None, editable)
    }

    pub fn enqueue_product(
        &mut self,
        config: &AppConfig,
        mut product: crate::product::Product,
        target: SaveTarget,
        editor: &crate::ShottrEditorSession,
    ) -> bool {
        // Only encoded bytes and the finished image are needed for disk I/O.
        product.editable = None;
        let editable = if self.keep_product_history {
            crate::capture_history::editor_base(editor, &product.image)
        } else {
            None
        };
        self.queue_save(config, product.image.clone(), target, Some(product), editable)
    }

    fn queue_save(
        &mut self,
        config: &AppConfig,
        image: Screenshot,
        target: SaveTarget,
        product: Option<crate::product::Product>,
        editable: Option<(Screenshot, SceneGraph)>,
    ) -> bool {
        // Includes the active encoder. Keep back-to-back 4K captures bounded.
        if self.queue.len() >= 3 {
            inkcap_platform::show_error("保存队列已满，请稍后重试。");
            return false;
        }
        self.queue.push_back(Save {
            image,
            target,
            keep_history: product.is_none() || self.keep_product_history,
            product,
            editable,
            config: Arc::new(config.clone()),
        });
        if self.queue.len() == 1 {
            self.start_next();
        }
        true
    }

    fn start_next(&self) {
        let Some(save) = self.queue.front() else {
            return;
        };
        let image = save.image.clone();
        let product = save.product.clone();
        let overlay = matches!(save.target, SaveTarget::Overlay(_));
        let config = save.config.clone();
        let seq = self.seq;
        let proxy = self.proxy.clone();
        self.runtime.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                if let Some(product) = product {
                    return product.save(&config, seq).map(|path| (path, None));
                }
                if overlay {
                    let prepared = crate::product::prepare(
                        image, SceneGraph::new(), None, &config, &CancellationToken::new(),
                    )?;
                    let path = prepared.save(&config, seq)?;
                    return Ok((path, Some(prepared.image)));
                }
                save_rgba_file(
                    &config,
                    &image.rgba,
                    image.width,
                    image.height,
                    image.scale,
                    seq,
                ).map(|path| (path, None))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = proxy.send_event(AppEvent::Saved(result));
        });
    }

    pub fn complete(&mut self, result: Result<(PathBuf, Option<Screenshot>), String>) -> (Save, bool) {
        let mut save = self
            .queue
            .pop_front()
            .expect("save completion without queued image");
        let success = result.is_ok();
        match result {
            Ok((path, finished)) => {
                if let Some(image) = finished {
                    if save.keep_history && save.editable.is_none() && !Arc::ptr_eq(&save.image.rgba, &image.rgba) {
                        save.editable = Some((save.image.clone(), SceneGraph::new()));
                    }
                    save.image = image;
                }
                self.seq = self.seq.wrapping_add(1);
                tracing::info!("Saved screenshot to {}", path.display());
            }
            Err(reason) => {
                tracing::error!("Screenshot save failed: {reason}");
                inkcap_platform::show_error(&format!(
                    "截图保存失败，请检查保存目录后重试。\n{}\n{reason}",
                    save.config.expanded_save_dir().display()
                ));
            }
        }
        self.start_next();
        (save, success)
    }
}

#[derive(Debug)]
pub struct OcrResult {
    pub original: String,
    pub codes: Vec<String>,
    joined: Option<String>,
}

impl OcrResult {
    fn new(original: String, join_lines: bool) -> Self {
        // Keep the V1.8 clipboard and search representation separate from the preview.
        let joined = join_lines.then(|| {
            original
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        });
        Self { original, joined, codes: Vec::new() }
    }

    pub fn quick_text(&self) -> &str {
        self.joined.as_deref().unwrap_or(&self.original)
    }

    pub fn into_quick_text(self) -> String {
        self.joined.unwrap_or(self.original)
    }
}

#[test]
fn ocr_quick_copy_keeps_original_for_preview() {
    let raw = "  中文\r\n\r\n    ID 0004  ";
    for (join, expected) in [(false, raw), (true, "中文 ID 0004")] {
        let result = OcrResult::new(raw.into(), join);
        assert_eq!(result.quick_text(), expected);
        assert_eq!(result.original, raw);
        assert_eq!(result.into_quick_text(), expected);
    }
}

#[derive(Debug)]
pub enum ImageResult {
    Edit(Screenshot, Option<Box<SceneGraph>>),
    Ocr(OcrResult),
    Copy(Screenshot),
    Pin(Screenshot),
    Vision(PreparedImage, String),
}

pub enum ImageSource {
    SystemClipboard,
    #[cfg(feature = "lan-share")]
    Shared(PathBuf, CancellationToken),
    Ready(Screenshot),
    History(inkcap_core::HistoryEntry),
    #[cfg(feature = "clipboard")]
    Clipboard(inkcap_clipboard::ClipboardImageLoader),
}

impl ImageSource {
    fn read(self) -> Option<Screenshot> {
        match self {
            #[cfg(feature = "lan-share")]
            Self::Shared(path, session) => crate::share_ctrl::load_image(&path, &session),
            Self::SystemClipboard => {
                use inkcap_platform::{ClipboardContent, ClipboardService};
                match DefaultPlatform::default().read_content().ok()? {
                    ClipboardContent::Image { rgba, width, height } => Some(Screenshot::new(rgba, width, height, 1.0)),
                    _ => None,
                }
            }
            Self::Ready(image) => Some(image),
            Self::History(entry) => Some(Screenshot::new(
                entry.rgba()?,
                entry.width,
                entry.height,
                entry.scale_factor,
            )),
            #[cfg(feature = "clipboard")]
            Self::Clipboard(loader) => {
                let (rgba, w, h) = loader.read_image_rgba().ok()?;
                Some(Screenshot::new(rgba, w, h, 1.0))
            }
        }
    }
}

pub enum ImageAction {
    Edit,
    Ocr,
    Scan,
    Copy,
    Pin,
    Vision(String),
}

pub struct ImageJobs {
    pub saves: Saves,
    runtime: Handle,
    proxy: EventLoopProxy<AppEvent>,
    clipboard: CancellationToken,
    #[cfg(feature = "clipboard")]
    history_ocr: bool,
    vision: CancellationToken,
    edit: CancellationToken,
    editing_history: bool,
    slots: Arc<Semaphore>,
}

impl ImageJobs {
    pub fn new(runtime: Handle, proxy: EventLoopProxy<AppEvent>) -> Self {
        Self {
            saves: Saves::new(runtime.clone(), proxy.clone()),
            runtime,
            proxy,
            clipboard: CancellationToken::new(),
            #[cfg(feature = "clipboard")]
            history_ocr: false,
            vision: CancellationToken::new(),
            edit: CancellationToken::new(),
            editing_history: false,
            slots: Arc::new(Semaphore::new(2)),
        }
    }

    #[cfg(feature = "clipboard")]
    pub fn cancel_clipboard_write(&self) {
        if self.history_ocr {
            self.clipboard.cancel();
        }
    }

    pub fn cancel_history_edit(&self) {
        if self.editing_history {
            self.edit.cancel();
        }
    }

    pub fn cancel_vision(&self) {
        self.vision.cancel();
    }

    pub fn scan(&mut self, config: &AppConfig, image: Screenshot) -> CancellationToken {
        self.process(config, ImageAction::Scan, image);
        self.clipboard.clone()
    }

    pub fn process(&mut self, config: &AppConfig, action: ImageAction, image: Screenshot) {
        self.load(config, action, ImageSource::Ready(image));
    }

    pub fn load(&mut self, config: &AppConfig, action: ImageAction, source: ImageSource) {
        let request = match &source {
            #[cfg(feature = "lan-share")]
            ImageSource::Shared(_, session) => session.child_token(),
            _ => CancellationToken::new(),
        };
        let mut change_count = None;
        let mut pin_permit = None;
        match &action {
            ImageAction::Edit => {
                if matches!(source, ImageSource::SystemClipboard) {
                    change_count = Some(pasteboard_change_count());
                }
                self.edit.cancel();
                self.edit = request.clone();
                self.editing_history = matches!(source, ImageSource::History(_));
            }
            ImageAction::Ocr | ImageAction::Scan | ImageAction::Copy => {
                self.clipboard.cancel();
                self.clipboard = request.clone();
                #[cfg(feature = "clipboard")]
                {
                    self.history_ocr = matches!(source, ImageSource::Clipboard(_))
                        && matches!(action, ImageAction::Ocr);
                }
                change_count = Some(pasteboard_change_count());
            }
            ImageAction::Vision(_) => {
                self.vision.cancel();
                self.vision = request.clone();
            }
            ImageAction::Pin => {
                let Ok(permit) = self.slots.clone().try_acquire_owned() else {
                    inkcap_platform::show_error("正在处理其他图片，请稍后再试。");
                    return;
                };
                pin_permit = Some(permit);
            }
        }
        #[cfg(feature = "clipboard")]
        let loader = match &source {
            ImageSource::Clipboard(loader) => Some(loader.clone()),
            _ => None,
        };
        let history_id = match &source {
            ImageSource::History(entry) => Some(entry.id),
            _ => None,
        };
        let language = config.general.ocr_language.clone();
        let join_lines = config.general.ocr_remove_line_breaks;
        let max_edge = config.ai.max_image_edge;
        let quality = config.ai.image_quality;
        let png = config.ai.image_format == "png";
        let proxy = self.proxy.clone();
        let slots = self.slots.clone();
        self.runtime.spawn(async move {
            let permit = match pin_permit {
                Some(p) => p,
                None => tokio::select! {
                    biased;
                    _ = request.cancelled() => return,
                    permit = slots.acquire_owned() => permit.unwrap(),
                },
            };
            let token = request.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                if token.is_cancelled() {
                    return Err("已取消".to_string());
                }
                let unavailable = match &source {
                    #[cfg(feature = "lan-share")]
                    ImageSource::Shared(..) => "图片过大、格式不支持或文件已移动，请直接查看原文件",
                    ImageSource::SystemClipboard => "剪贴板中没有可编辑的图片",
                    _ => "图片已不可用",
                };
                if matches!(action, ImageAction::Edit) {
                    if let ImageSource::History(entry) = &source {
                        let (image, scene) = entry.edit().ok_or(unavailable)?;
                        return Ok(ImageResult::Edit(image, Some(Box::new(scene))));
                    }
                }
                let image = source.read().ok_or(unavailable)?;
                if token.is_cancelled() {
                    return Err("已取消".to_string());
                }
                let Screenshot {
                    ref rgba,
                    width,
                    height,
                    ..
                } = image;
                match action {
                    ImageAction::Edit => Ok(ImageResult::Edit(image, None)),
                    ImageAction::Ocr | ImageAction::Scan => {
                        let codes = if matches!(action, ImageAction::Scan) {
                            crate::qr::decode(rgba, width, height)
                        } else {
                            Vec::new()
                        };
                        if token.is_cancelled() {
                            return Err("已取消".into());
                        }
                        let raw = DefaultPlatform::default()
                            .recognize_text_with_options(rgba, width, height, &language, false);
                        let mut result = OcrResult::new(match raw {
                            Ok(text) => text,
                            Err(_) if !codes.is_empty() => String::new(),
                            Err(err) => return Err(err.to_string()),
                        }, join_lines);
                        result.codes = codes;
                        Ok(ImageResult::Ocr(result))
                    }
                    ImageAction::Vision(preset) => {
                        prepare_vision_image(rgba, width, height, max_edge, quality, png)
                            .map(|prepared| ImageResult::Vision(prepared, preset))
                            .map_err(|e| e.to_string())
                    }
                    ImageAction::Copy => Ok(ImageResult::Copy(image)),
                    ImageAction::Pin => Ok(ImageResult::Pin(image)),
                }
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            if !request.is_cancelled() {
                let _ = proxy.send_event(AppEvent::ImageReady {
                    request,
                    change_count,
                    result,
                    history_id,
                    #[cfg(feature = "clipboard")]
                    loader,
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_history_releases_pending_base_and_keeps_file_pixels() {
        let base = Screenshot::new(vec![11; 4], 1, 1, 1.);
        let image = Screenshot::new(vec![13; 4], 1, 1, 1.);
        let mut save = Save {
            image: image.clone(),
            target: SaveTarget::Copy,
            product: None,
            config: Arc::new(AppConfig::default()),
            keep_history: true,
            editable: Some((base.clone(), SceneGraph::new())),
        };
        save.forget_history();
        assert!(!save.keep_history);
        assert_eq!(Arc::strong_count(&base.rgba), 1);
        assert!(Arc::ptr_eq(&image.rgba, &save.image.rgba));
    }

    #[test]
    fn text_pin_exports_preserve_bytes_and_reject_invalid_image() {
        let dir = std::env::temp_dir().join(format!("inkcap-text-{}", std::process::id()));
        let text = "\t一行\r\n    第二行\n".repeat(10_000);
        let file = save_text_pin(dir.clone(), TextPinIpc::SaveText { text: text.clone() }).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), text.as_bytes());
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=";
        let image = save_text_pin(dir.clone(), TextPinIpc::SaveImage { png: png.into() }).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&image).unwrap()), png);
        assert!(save_text_pin(dir.clone(), TextPinIpc::SaveImage { png: "YWJj".into() }).is_err());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(image).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
