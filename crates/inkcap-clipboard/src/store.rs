use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD;
use base64::write::EncoderStringWriter;
use chrono::Local;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader};
use thiserror::Error;
use tracing::warn;

use crate::classify::{classify_text, hash_bytes, make_preview};
use crate::index_writer::{write_atomic, IndexWriter, Snapshot};
use crate::model::{ClipboardEntry, ClipboardEntryView, ClipboardKind, ClipboardLimits, Quicklink, Snippet};

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_FALLBACK_IMAGE_EDGE: u32 = 1920;
const THUMB_MAX_EDGE: u32 = 240;

#[derive(Debug, Error)]
pub enum ClipboardStoreError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("image error: {0}")]
    Image(String),
    #[error("entry not found: {0}")]
    NotFound(String),
}

/// Files produced by the watcher belong to it until the UI accepts the entry.
/// Dropped events and duplicates must not leave unreferenced images on disk.
#[derive(Debug)]
pub struct PreparedClipboardImage {
    root: PathBuf,
    entry: ClipboardEntry,
    committed: bool,
}

impl Drop for PreparedClipboardImage {
    fn drop(&mut self) {
        if !self.committed {
            let id = &self.entry.id;
            let _ = fs::remove_file(self.root.join("blobs").join(format!("{id}.png")));
            let _ = fs::remove_file(self.root.join("thumbs").join(format!("{id}.jpg")));
        }
    }
}

impl PreparedClipboardImage {
    pub fn prepare(
        root: &Path,
        mut png_bytes: Vec<u8>,
        max_bytes: usize,
    ) -> Result<Option<Self>, ClipboardStoreError> {
        if png_bytes.is_empty() {
            return Ok(None);
        }
        let img = ImageReader::new(Cursor::new(&png_bytes))
            .with_guessed_format()
            .map_err(|e| ClipboardStoreError::Image(e.to_string()))?
            .decode()
            .map_err(|e| ClipboardStoreError::Image(e.to_string()))?;

        let (mut width, mut height) = (img.width(), img.height());
        let mut decoded_for_thumb = img;

        if png_bytes.len() > max_bytes {
            let max_edge = width.max(height);
            if max_edge > MAX_FALLBACK_IMAGE_EDGE {
                decoded_for_thumb = decoded_for_thumb.resize(
                    MAX_FALLBACK_IMAGE_EDGE,
                    MAX_FALLBACK_IMAGE_EDGE,
                    FilterType::Triangle,
                );
                width = decoded_for_thumb.width();
                height = decoded_for_thumb.height();
            }
            let mut reencoded = Vec::new();
            decoded_for_thumb
                .write_to(&mut Cursor::new(&mut reencoded), ImageFormat::Png)
                .map_err(|e| ClipboardStoreError::Image(e.to_string()))?;
            if reencoded.len() > max_bytes {
                warn!(
                    "Skipping clipboard image ({} bytes > limit {} bytes)",
                    reencoded.len(),
                    max_bytes
                );
                return Ok(None);
            }
            png_bytes = reencoded;
        }

        let content_hash = hash_bytes(&png_bytes);
        let id = next_id("img");
        let blob_path = root.join("blobs").join(format!("{id}.png"));
        let thumb_path = root.join("thumbs").join(format!("{id}.jpg"));
        if let Err(e) = fs::write(&blob_path, &png_bytes) {
            let _ = fs::remove_file(&blob_path);
            return Err(e.into());
        }

        // Write compact JPEG thumbnail (<= 240px) for lazy loading in panel.
        let thumb = decoded_for_thumb
            .resize(THUMB_MAX_EDGE, THUMB_MAX_EDGE, FilterType::Triangle)
            .to_rgb8();
        let mut thumb_bytes = Vec::new();
        if let Err(e) = thumb.write_to(&mut Cursor::new(&mut thumb_bytes), ImageFormat::Jpeg) {
            warn!("failed to encode thumbnail for {id}: {e}");
        } else {
            let _ = fs::write(&thumb_path, &thumb_bytes);
        }

        let entry = ClipboardEntry {
            id,
            kind: ClipboardKind::Image,
            content_hash,
            preview: format!("图片 {width}×{height}"),
            text: None,
            ocr_text: None,
            files: None,
            color_hex: None,
            image_width: Some(width),
            image_height: Some(height),
            byte_size: png_bytes.len() as u64,
            source_app: None,
            source_bundle_id: None,
            pinned: false,
            created_at: Local::now().timestamp_millis(),
        };
        Ok(Some(Self { root: root.to_owned(), entry, committed: false }))
    }
}

/// Owned file references for worker threads. Return the loader with the result
/// so the receiving thread can check `ClipboardStore::is_current_image`.
#[derive(Debug, Clone)]
pub struct ClipboardImageLoader {
    id: String,
    generation: Arc<()>,
    blob: PathBuf,
    thumb: PathBuf,
}

impl ClipboardImageLoader {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Copy the stored PNG without decoding or buffering it in the UI process.
    pub fn copy_image_png_to(&self, path: &Path) -> Result<u64, ClipboardStoreError> {
        Ok(fs::copy(&self.blob, path)?)
    }

    pub fn read_image_rgba(&self) -> Result<(Vec<u8>, u32, u32), ClipboardStoreError> {
        decode_rgba(&self.blob)
    }

    pub fn read_image_data_url(&self) -> Option<String> {
        read_data_url(&self.blob, "data:image/png;base64,")
    }

    pub fn read_thumb_data_url(&self) -> Option<String> {
        read_data_url(&self.thumb, "data:image/jpeg;base64,")
    }
}

fn read_data_url(path: &Path, prefix: &str) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let bytes = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let len = base64::encoded_len(bytes, true)?;
    let mut url = String::with_capacity(prefix.len().checked_add(len)?);
    url.push_str(prefix);
    let mut encoder = EncoderStringWriter::from_consumer(url, &STANDARD);
    std::io::copy(&mut file, &mut encoder).ok()?;
    Some(encoder.into_inner())
}

fn decode_rgba(path: &Path) -> Result<(Vec<u8>, u32, u32), ClipboardStoreError> {
    let img = ImageReader::open(path)?
        .with_guessed_format()?
        .decode()
        .map_err(|e| ClipboardStoreError::Image(e.to_string()))?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Ok((img.into_raw(), w, h))
}

/// Lightweight local JSON + blob storage for clipboard history, snippets, and quicklinks.
pub struct ClipboardStore {
    root: PathBuf,
    blobs_dir: PathBuf,
    thumbs_dir: PathBuf,
    image_generation: Arc<()>,
    writer: Option<IndexWriter>,
    history: Arc<Vec<ClipboardEntry>>,
    snippets: Arc<Vec<Snippet>>,
    quicklinks: Arc<Vec<Quicklink>>,
    removed_images: Vec<String>,
    ocr_search_enabled: bool,
    dirty_history: bool,
    dirty_snippets: bool,
    dirty_quicklinks: bool,
}

impl ClipboardStore {
    pub fn default_root() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Inkcap")
            .join("clipboard")
    }

    pub fn open_default() -> Result<Self, ClipboardStoreError> {
        Self::open_in_dir(Self::default_root())
    }

    pub fn open_in_dir(root: PathBuf) -> Result<Self, ClipboardStoreError> {
        let blobs_dir = root.join("blobs");
        let thumbs_dir = root.join("thumbs");
        fs::create_dir_all(&blobs_dir)?;
        fs::create_dir_all(&thumbs_dir)?;

        let (history, recovered) = load_history(&root, &blobs_dir, &thumbs_dir)?;
        let snippets: Vec<Snippet> = load_json_or_default(&root.join("snippets.json"));
        let quicklinks: Vec<Quicklink> = load_json_or_default(&root.join("quicklinks.json"));

        let store = Self {
            root,
            blobs_dir,
            thumbs_dir,
            image_generation: Arc::new(()),
            writer: None,
            history: Arc::new(history),
            snippets: Arc::new(snippets),
            quicklinks: Arc::new(quicklinks),
            removed_images: Vec::new(),
            ocr_search_enabled: false,
            dirty_history: recovered,
            dirty_snippets: false,
            dirty_quicklinks: false,
        };
        if !recovered {
            store.prune_orphan_files();
        }
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn history(&self) -> &[ClipboardEntry] {
        &self.history
    }

    pub fn set_ocr_search_enabled(&mut self, enabled: bool) {
        self.ocr_search_enabled = enabled;
    }

    /// Call only for an explicitly approved OCR result. Returns whether history changed.
    pub fn set_ocr_text(&mut self, id: &str, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let Some(index) = self.history.iter().position(|entry| {
            entry.id == id && entry.kind == ClipboardKind::Image
        }) else {
            return false;
        };
        if self.history[index].ocr_text.as_ref() == Some(&text) {
            return false;
        }
        Arc::make_mut(&mut self.history)[index].ocr_text = Some(text);
        self.dirty_history = true;
        true
    }

    pub fn clear_ocr_text(&mut self) {
        // Invalidate loaders even if the first recognition is still in flight.
        self.image_generation = Arc::new(());
        if self.history.iter().any(|entry| entry.ocr_text.is_some()) {
            for entry in Arc::make_mut(&mut self.history) {
                entry.ocr_text = None;
            }
        }
        // Refresh both indexes even if only a stale backup contains OCR.
        self.dirty_history = true;
    }

    fn searchable_ocr<'a>(&self, entry: &'a ClipboardEntry) -> Option<&'a str> {
        if self.ocr_search_enabled && entry.kind == ClipboardKind::Image {
            entry.ocr_text.as_deref()
        } else {
            None
        }
    }

    fn entry_view(&self, entry: &ClipboardEntry) -> ClipboardEntryView {
        let mut view = ClipboardEntryView::from(entry);
        view.ocr_text = self.searchable_ocr(entry).map(str::to_owned);
        view
    }

    pub fn history_views(&self) -> Vec<ClipboardEntryView> {
        self.history.iter().map(|entry| self.entry_view(entry)).collect()
    }

    pub fn get_entry_view(&self, id: &str) -> Option<ClipboardEntryView> {
        self.get_entry(id).map(|entry| self.entry_view(entry))
    }

    pub fn snippets(&self) -> &[Snippet] {
        &self.snippets
    }

    pub fn quicklinks(&self) -> &[Quicklink] {
        &self.quicklinks
    }

    pub fn get_entry(&self, id: &str) -> Option<&ClipboardEntry> {
        self.history.iter().find(|e| e.id == id)
    }

    pub fn get_snippet(&self, id: &str) -> Option<&Snippet> {
        self.snippets.iter().find(|s| s.id == id)
    }

    pub fn get_quicklink(&self, id: &str) -> Option<&Quicklink> {
        self.quicklinks.iter().find(|q| q.id == id)
    }

    /// Filter history entries by search query and kind filter (`all`, `pinned`, `text`, `image`, `link`, `email`, `color`, `files`).
    pub fn search_history(&self, query: &str, kind_filter: &str) -> Vec<&ClipboardEntry> {
        let query = query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let filter = kind_filter.trim().to_lowercase();
        let mut out: Vec<&ClipboardEntry> = self
            .history
            .iter()
            .filter(|e| {
                let kind_ok = match filter.as_str() {
                    "" | "all" => true,
                    "pinned" => e.pinned,
                    "text" => e.kind == ClipboardKind::Text,
                    "image" => e.kind == ClipboardKind::Image,
                    "link" => e.kind == ClipboardKind::Link,
                    "email" => e.kind == ClipboardKind::Email,
                    "color" => e.kind == ClipboardKind::Color,
                    "files" => e.kind == ClipboardKind::Files,
                    _ => true,
                };
                if !kind_ok {
                    return false;
                }
                if terms.is_empty() {
                    return true;
                }
                let fields = std::iter::once(e.preview.as_str())
                    .chain(e.source_app.as_deref())
                    .chain(e.color_hex.as_deref())
                    .chain(e.files.iter().flatten().map(String::as_str))
                    .chain(e.text.as_deref())
                    .chain(self.searchable_ocr(e));
                let mut remaining = terms.clone();
                for field in fields {
                    let folded = field.to_lowercase();
                    remaining.retain(|term| !folded.contains(*term));
                    if remaining.is_empty() {
                        return true;
                    }
                }
                false
            })
            .collect();
        // Pinned items float first, keeping recency order inside each group.
        out.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.created_at.cmp(&a.created_at)));
        out
    }

    pub fn record_text(
        &mut self,
        text: String,
        source_app: Option<String>,
        source_bundle_id: Option<String>,
        limits: ClipboardLimits,
    ) -> Result<Option<ClipboardEntry>, ClipboardStoreError> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let now = Local::now().timestamp_millis();
        let content_hash = hash_bytes(text.as_bytes());
        if let Some(pos) = self.history.iter().position(|e| {
            e.kind != ClipboardKind::Image
                && e.kind != ClipboardKind::Files
                && e.content_hash == content_hash
        }) {
            let mut existing = Arc::make_mut(&mut self.history).remove(pos);
            existing.created_at = now;
            if source_app.is_some() {
                existing.source_app = source_app;
            }
            if source_bundle_id.is_some() {
                existing.source_bundle_id = source_bundle_id;
            }
            let ret = existing.clone();
            Arc::make_mut(&mut self.history).insert(0, existing);
            self.dirty_history = true;
            return Ok(Some(ret));
        }

        let (kind, color_hex) = classify_text(&text);
        let entry = ClipboardEntry {
            id: next_id("txt"),
            kind,
            content_hash,
            preview: make_preview(&text, 160),
            byte_size: text.len() as u64,
            text: Some(text),
            ocr_text: None,
            files: None,
            color_hex,
            image_width: None,
            image_height: None,
            source_app,
            source_bundle_id,
            pinned: false,
            created_at: now,
        };
        let ret = entry.clone();
        Arc::make_mut(&mut self.history).insert(0, entry);
        self.evict_excess(limits);
        self.dirty_history = true;
        Ok(Some(ret))
    }

    pub fn record_files(
        &mut self,
        paths: Vec<String>,
        source_app: Option<String>,
        source_bundle_id: Option<String>,
        limits: ClipboardLimits,
    ) -> Result<Option<ClipboardEntry>, ClipboardStoreError> {
        let mut clean: Vec<String> = paths
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if clean.is_empty() {
            return Ok(None);
        }
        let mut sorted = clean.clone();
        sorted.sort();
        let joined = sorted.join("\n");
        let content_hash = hash_bytes(joined.as_bytes());
        let now = Local::now().timestamp_millis();

        if let Some(pos) = self
            .history
            .iter()
            .position(|e| e.kind == ClipboardKind::Files && e.content_hash == content_hash)
        {
            let mut existing = Arc::make_mut(&mut self.history).remove(pos);
            existing.created_at = now;
            if source_app.is_some() {
                existing.source_app = source_app;
            }
            if source_bundle_id.is_some() {
                existing.source_bundle_id = source_bundle_id;
            }
            let ret = existing.clone();
            Arc::make_mut(&mut self.history).insert(0, existing);
            self.dirty_history = true;
            return Ok(Some(ret));
        }

        let names: Vec<String> = clean
            .iter()
            .take(3)
            .map(|p| {
                Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(p.as_str())
                    .to_string()
            })
            .collect();
        let preview = if clean.len() == 1 {
            names[0].clone()
        } else {
            format!("{} 个文件 · {}", clean.len(), names.join(", "))
        };
        let byte_size = joined.len() as u64;
        clean.shrink_to_fit();

        let entry = ClipboardEntry {
            id: next_id("fil"),
            kind: ClipboardKind::Files,
            content_hash,
            preview,
            text: None,
            ocr_text: None,
            files: Some(clean),
            color_hex: None,
            image_width: None,
            image_height: None,
            byte_size,
            source_app,
            source_bundle_id,
            pinned: false,
            created_at: now,
        };
        let ret = entry.clone();
        Arc::make_mut(&mut self.history).insert(0, entry);
        self.evict_excess(limits);
        self.dirty_history = true;
        Ok(Some(ret))
    }

    pub fn record_image_png(
        &mut self,
        png_bytes: Vec<u8>,
        source_app: Option<String>,
        source_bundle_id: Option<String>,
        limits: ClipboardLimits,
    ) -> Result<Option<ClipboardEntry>, ClipboardStoreError> {
        let Some(image) = PreparedClipboardImage::prepare(&self.root, png_bytes, limits.max_image_bytes())? else {
            return Ok(None);
        };
        self.commit_image(image, source_app, source_bundle_id, limits).map(Some)
    }

    pub fn commit_image(
        &mut self,
        mut image: PreparedClipboardImage,
        source_app: Option<String>,
        source_bundle_id: Option<String>,
        limits: ClipboardLimits,
    ) -> Result<ClipboardEntry, ClipboardStoreError> {
        if image.root != self.root {
            return Err(ClipboardStoreError::Image("clipboard store changed".into()));
        }
        let mut entry = if let Some(pos) = self.history.iter().position(|e| {
            e.kind == ClipboardKind::Image && e.content_hash == image.entry.content_hash
        }) {
            Arc::make_mut(&mut self.history).remove(pos)
        } else {
            image.committed = true;
            image.entry.clone()
        };
        entry.created_at = image.entry.created_at;
        entry.source_app = source_app.or(entry.source_app);
        entry.source_bundle_id = source_bundle_id.or(entry.source_bundle_id);
        Arc::make_mut(&mut self.history).insert(0, entry.clone());
        self.evict_excess(limits);
        self.dirty_history = true;
        Ok(entry)
    }

    pub fn toggle_pin(&mut self, id: &str) -> Option<bool> {
        let entry = Arc::make_mut(&mut self.history)
            .iter_mut()
            .find(|e| e.id == id)?;
        entry.pinned = !entry.pinned;
        let state = entry.pinned;
        self.dirty_history = true;
        Some(state)
    }

    pub fn update_text_entry(&mut self, id: &str, new_text: String) -> Result<ClipboardEntry, ClipboardStoreError> {
        let entry = Arc::make_mut(&mut self.history)
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| ClipboardStoreError::NotFound(id.to_string()))?;
        let (kind, color_hex) = classify_text(&new_text);
        entry.kind = kind;
        entry.ocr_text = None;
        entry.color_hex = color_hex;
        entry.content_hash = hash_bytes(new_text.as_bytes());
        entry.preview = make_preview(&new_text, 160);
        entry.byte_size = new_text.len() as u64;
        entry.text = Some(new_text);
        let cloned = entry.clone();
        self.dirty_history = true;
        Ok(cloned)
    }

    pub fn delete_entry(&mut self, id: &str) -> bool {
        if let Some(pos) = self.history.iter().position(|e| e.id == id) {
            let removed = Arc::make_mut(&mut self.history).remove(pos);
            self.defer_removal(removed);
            self.dirty_history = true;
            true
        } else {
            false
        }
    }

    pub fn clear_history(&mut self, keep_pinned: bool) {
        self.image_generation = Arc::new(());
        // A pending write can share the old snapshot. Clone only kept entries
        // and image identifiers, even when history contains long text.
        let entries = std::mem::take(&mut self.history);
        let kept = Arc::make_mut(&mut self.history);
        for entry in entries.iter() {
            if keep_pinned && entry.pinned {
                kept.push(entry.clone());
            } else if entry.kind == ClipboardKind::Image {
                self.removed_images.push(entry.id.clone());
            }
        }
        self.dirty_history = true;
    }

    pub fn upsert_snippet(&mut self, id: Option<String>, name: String, keyword: String, content: String) -> Snippet {
        let now = Local::now().timestamp_millis();
        if let Some(existing_id) = id {
            if let Some(s) = Arc::make_mut(&mut self.snippets)
                .iter_mut()
                .find(|s| s.id == existing_id)
            {
                s.name = name;
                s.keyword = keyword;
                s.content = content;
                s.updated_at = now;
                self.dirty_snippets = true;
                return s.clone();
            }
        }
        let s = Snippet {
            id: next_id("snp"),
            name,
            keyword,
            content,
            updated_at: now,
        };
        Arc::make_mut(&mut self.snippets).insert(0, s.clone());
        self.dirty_snippets = true;
        s
    }

    pub fn delete_snippet(&mut self, id: &str) -> bool {
        let before = self.snippets.len();
        Arc::make_mut(&mut self.snippets).retain(|s| s.id != id);
        let changed = self.snippets.len() != before;
        if changed {
            self.dirty_snippets = true;
        }
        changed
    }

    pub fn upsert_quicklink(&mut self, id: Option<String>, name: String, template: String) -> Quicklink {
        let now = Local::now().timestamp_millis();
        if let Some(existing_id) = id {
            if let Some(q) = Arc::make_mut(&mut self.quicklinks)
                .iter_mut()
                .find(|q| q.id == existing_id)
            {
                q.name = name;
                q.template = template;
                q.updated_at = now;
                self.dirty_quicklinks = true;
                return q.clone();
            }
        }
        let q = Quicklink {
            id: next_id("ql"),
            name,
            template,
            updated_at: now,
        };
        Arc::make_mut(&mut self.quicklinks).insert(0, q.clone());
        self.dirty_quicklinks = true;
        q
    }

    pub fn delete_quicklink(&mut self, id: &str) -> bool {
        let before = self.quicklinks.len();
        Arc::make_mut(&mut self.quicklinks).retain(|q| q.id != id);
        let changed = self.quicklinks.len() != before;
        if changed {
            self.dirty_quicklinks = true;
        }
        changed
    }

    pub fn image_loader(&self, id: &str) -> Option<ClipboardImageLoader> {
        let entry = self.get_entry(id)?;
        (entry.kind == ClipboardKind::Image).then(|| ClipboardImageLoader {
            id: entry.id.clone(),
            generation: self.image_generation.clone(),
            blob: self.blob_path(id),
            thumb: self.thumb_path(id),
        })
    }

    pub fn is_current_image(&self, loader: &ClipboardImageLoader) -> bool {
        Arc::ptr_eq(&self.image_generation, &loader.generation)
            && self
                .get_entry(loader.id())
                .is_some_and(|e| e.kind == ClipboardKind::Image)
    }

    pub fn read_thumb_data_url(&self, id: &str) -> Option<String> {
        read_data_url(&self.thumb_path(id), "data:image/jpeg;base64,")
    }

    pub fn read_image_data_url(&self, id: &str) -> Option<String> {
        read_data_url(&self.blob_path(id), "data:image/png;base64,")
    }

    pub fn read_image_png(&self, id: &str) -> Result<Vec<u8>, ClipboardStoreError> {
        Ok(fs::read(self.blob_path(id))?)
    }

    pub fn read_image_rgba(&self, id: &str) -> Result<(Vec<u8>, u32, u32), ClipboardStoreError> {
        decode_rgba(&self.blob_path(id))
    }

    /// Queue dirty indexes without serializing them on the caller's thread.
    pub fn flush_async(&mut self) -> Result<(), ClipboardStoreError> {
        self.submit_indexes(false, None)
    }

    /// Wait for all earlier work and the latest dirty indexes, including the
    /// history backup. A failed index remains queued for retry.
    pub fn flush(&mut self) -> Result<(), ClipboardStoreError> {
        self.submit_indexes(true, None)
    }

    /// Report the first write attempt on the index thread. Failed snapshots
    /// remain queued for retry, but a user action gets a single acknowledgement.
    pub fn flush_then(&mut self, done: impl FnOnce(bool) + Send + 'static) -> Result<(), ClipboardStoreError> {
        self.submit_indexes(false, Some(Box::new(done)))
    }

    fn submit_indexes(
        &mut self,
        wait: bool,
        callback: Option<Box<dyn FnOnce(bool) + Send>>,
    ) -> Result<(), ClipboardStoreError> {
        let dirty = self.dirty_history || self.dirty_snippets || self.dirty_quicklinks;
        if callback.is_none() && !dirty && (!wait || self.writer.is_none()) {
            return Ok(());
        }
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => self.writer.insert(IndexWriter::start(self.root.clone())?),
        };
        // Share the existing allocations. Only a mutation that overlaps a
        // pending write needs a private copy of that index.
        let snapshot = Snapshot {
            callbacks: callback.into_iter().collect(),
            removed_images: std::mem::take(&mut self.removed_images),
            history: self.dirty_history.then(|| self.history.clone()),
            snippets: self.dirty_snippets.then(|| self.snippets.clone()),
            quicklinks: self.dirty_quicklinks.then(|| self.quicklinks.clone()),
        };
        self.dirty_history = false;
        self.dirty_snippets = false;
        self.dirty_quicklinks = false;
        writer.submit(snapshot, wait)
    }

    pub fn measure_disk_usage(&mut self, done: impl FnOnce(u64) + Send + 'static) -> Result<(), ClipboardStoreError> {
        let root = self.root.clone();
        self.flush_then(move |_| done(dir_size(&root)))
    }

    pub fn disk_usage_bytes(&self) -> u64 {
        dir_size(&self.root)
    }

    fn blob_path(&self, id: &str) -> PathBuf {
        self.blobs_dir.join(format!("{id}.png"))
    }

    fn thumb_path(&self, id: &str) -> PathBuf {
        self.thumbs_dir.join(format!("{id}.jpg"))
    }

    fn defer_removal(&mut self, entry: ClipboardEntry) {
        if entry.kind == ClipboardKind::Image {
            self.removed_images.push(entry.id);
        }
    }

    fn evict_excess(&mut self, limits: ClipboardLimits) {
        let limits = limits.clamped();
        // 1. Cap unpinned images
        let mut unpinned_images = self
            .history
            .iter()
            .filter(|e| !e.pinned && e.kind == ClipboardKind::Image)
            .count();
        if unpinned_images > limits.max_images {
            let mut idx = self.history.len();
            while idx > 0 && unpinned_images > limits.max_images {
                idx -= 1;
                if !self.history[idx].pinned && self.history[idx].kind == ClipboardKind::Image {
                    let removed = Arc::make_mut(&mut self.history).remove(idx);
                    self.defer_removal(removed);
                    unpinned_images -= 1;
                }
            }
        }
        // 2. Cap unpinned total entries
        let mut unpinned_total = self.history.iter().filter(|e| !e.pinned).count();
        if unpinned_total > limits.max_history {
            let mut idx = self.history.len();
            while idx > 0 && unpinned_total > limits.max_history {
                idx -= 1;
                if !self.history[idx].pinned {
                    let removed = Arc::make_mut(&mut self.history).remove(idx);
                    self.defer_removal(removed);
                    unpinned_total -= 1;
                }
            }
        }
    }

    fn prune_orphan_files(&self) {
        let valid_ids: HashSet<&str> = self
            .history
            .iter()
            .filter(|e| e.kind == ClipboardKind::Image)
            .map(|e| e.id.as_str())
            .collect();

        for (dir, ext) in [(&self.blobs_dir, "png"), (&self.thumbs_dir, "jpg")] {
            if let Ok(read_dir) = fs::read_dir(dir) {
                for item in read_dir.flatten() {
                    let path = item.path();
                    if path.extension().and_then(|s| s.to_str()) == Some(ext) {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            if !valid_ids.contains(stem) {
                                let _ = fs::remove_file(&path);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn next_id(prefix: &str) -> String {
    let ts = Local::now().timestamp_millis();
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{ts}_{seq}")
}

fn load_history(
    root: &Path,
    blobs: &Path,
    thumbs: &Path,
) -> Result<(Vec<ClipboardEntry>, bool), ClipboardStoreError> {
    let index = root.join("history.json");
    let primary_error = match fs::read(&index) {
        Ok(data) => match serde_json::from_slice(&data) {
            Ok(history) => return Ok((history, false)),
            Err(e) => ClipboardStoreError::Json(e),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ClipboardStoreError::Io(e),
        Err(e) => return Err(e.into()),
    };
    match fs::read(root.join("history.json.bak")) {
        Ok(data) => {
            let history = serde_json::from_slice(&data)?;
            warn!("Using clipboard history backup: {primary_error}");
            Ok((history, true))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A missing index is safe only for an empty store.
            if matches!(&primary_error, ClipboardStoreError::Io(_))
                && fs::read_dir(blobs)?.next().is_none()
                && fs::read_dir(thumbs)?.next().is_none()
            {
                write_atomic(&index, |tmp| Ok(fs::write(tmp, b"[]")?))?;
                Ok((Vec::new(), false))
            } else {
                Err(primary_error)
            }
        }
        Err(e) => Err(e.into()),
    }
}

fn load_json_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read_to_string(path) {
        Ok(body) => serde_json::from_str::<T>(&body).unwrap_or_else(|e| {
            warn!("Failed to parse {}: {e}; starting empty", path.display());
            T::default()
        }),
        Err(_) => T::default(),
    }
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                total = total.saturating_add(dir_size(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}
