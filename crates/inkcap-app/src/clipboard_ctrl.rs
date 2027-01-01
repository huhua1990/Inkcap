use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use inkcap_clipboard::{
    expand_snippet_content, render_quicklink, ClipboardKind, ClipboardLimits,
    ClipboardImageLoader, ClipboardStore, KeywordMatcher, PreparedClipboardImage, Snippet,
};
use inkcap_core::ClipboardConfig;
use inkcap_platform::{
    activate_app_by_pid, ensure_edit_menu, frontmost_app, is_accessibility_trusted,
    open_url_or_path, pasteboard_change_count, read_pasteboard_snapshot,
    read_pasteboard_text_only, send_backspaces, send_left_arrows, send_paste_cmd_v,
    start_global_key_monitor, stop_global_key_monitor, write_pasteboard_files,
    write_pasteboard_png, write_pasteboard_text, FrontmostApp, KeyMonitorEvent, PasteboardSnapshot,
};
use inkcap_ui_web::{
    ClipboardPanelHandle, ClipboardPanelIpc, ClipboardPanelState, ClipboardSettingsMeta,
};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::WindowId;
use tracing::{error, info, warn};

use crate::AppEvent;

#[derive(Debug)]
pub enum CapturedContent {
    Text(String),
    Files(Vec<String>),
    Image(Box<PreparedClipboardImage>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviewKind {
    Thumbnail,
    Full,
}

#[derive(Debug)]
struct PreviewJob {
    loader: ClipboardImageLoader,
    kind: PreviewKind,
}

#[derive(Debug)]
pub struct ClipboardPreview {
    job: Arc<PreviewJob>,
    url: Option<String>,
}

// Keep only IDs in the backlog. Dispatch the next read after the previous
// event is consumed, so large data URLs cannot accumulate in Tao's queue.
struct PanelPreviews {
    worker: mpsc::SyncSender<Arc<PreviewJob>>,
    pending: VecDeque<(String, PreviewKind)>,
    active: Option<Arc<PreviewJob>>,
    interrupted: bool,
}

impl PanelPreviews {
    fn start(deliver: impl Fn(ClipboardPreview) + Send + 'static) -> std::io::Result<Self> {
        let (worker, requests) = mpsc::sync_channel::<Arc<PreviewJob>>(1);
        thread::Builder::new()
            .name("clipboard-previews".into())
            .spawn(move || {
                for job in requests {
                    let url = match job.kind {
                        PreviewKind::Thumbnail => job.loader.read_thumb_data_url(),
                        PreviewKind::Full => job.loader.read_image_data_url(),
                    };
                    deliver(ClipboardPreview { job, url });
                }
            })?;
        Ok(Self {
            worker,
            pending: VecDeque::new(),
            active: None,
            interrupted: false,
        })
    }

    fn enqueue(&mut self, id: String, kind: PreviewKind) {
        if self
            .active
            .as_ref()
            .is_some_and(|job| job.loader.id() == id && job.kind == kind)
        {
            return;
        }
        let request = (id, kind);
        if self.pending.contains(&request) {
            return;
        }
        match kind {
            PreviewKind::Thumbnail => self.pending.push_back(request),
            PreviewKind::Full => {
                let pos = self
                    .pending
                    .partition_point(|(_, k)| *k == PreviewKind::Full);
                self.pending.insert(pos, request);
            }
        }
    }

    fn dispatch(&mut self, store: &ClipboardStore) {
        if self.active.is_some() {
            return;
        }
        while let Some((id, kind)) = self.pending.pop_front() {
            let Some(loader) = store.image_loader(&id) else {
                continue;
            };
            let job = Arc::new(PreviewJob { loader, kind });
            if self.worker.try_send(job.clone()).is_ok() {
                self.active = Some(job);
            }
            break;
        }
    }

    fn complete(&mut self, job: &Arc<PreviewJob>, store: &ClipboardStore) -> bool {
        // An event from a destroyed panel must not release the current job.
        if !self
            .active
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            return false;
        }
        self.active = None;
        let interrupted = std::mem::take(&mut self.interrupted);
        if interrupted || !store.is_current_image(&job.loader) {
            // A retained WebView still has the ID marked pending. Reissue
            // after show or a keep-pinned clear if that image still exists.
            if store
                .get_entry(job.loader.id())
                .is_some_and(|e| e.kind == ClipboardKind::Image)
            {
                self.enqueue(job.loader.id().to_owned(), job.kind);
            }
            return false;
        }
        true
    }
}

pub struct ClipboardController {
    generation: Arc<AtomicI64>,
    store: Option<ClipboardStore>,
    ocr_search_enabled: bool,
    ocr_search_prompted: bool,
    panel: Option<ClipboardPanelHandle>,
    previews: Option<PanelPreviews>,
    panel_hidden_at: Option<Instant>,
    paused: Arc<AtomicBool>,
    watcher_stop: Option<Arc<AtomicBool>>,
    watcher_thread: Option<JoinHandle<()>>,
    ignore_change_count: Arc<AtomicI64>,
    max_image_bytes: Arc<AtomicI64>,
    key_monitor_active: bool,
    matcher_state: Arc<Mutex<(KeywordMatcher, Vec<Snippet>)>>,
    previous_app_pid: Option<i32>,
    disk_usage: Option<u64>,
    disk_request: u64,
    last_flush: Instant,
    dirty_since: Option<Instant>,
}

impl Default for ClipboardController {
    fn default() -> Self {
        Self {
            generation: Arc::new(AtomicI64::new(0)),
            store: None,
            ocr_search_enabled: false,
            ocr_search_prompted: false,
            panel: None,
            previews: None,
            panel_hidden_at: None,
            paused: Arc::new(AtomicBool::new(false)),
            watcher_stop: None,
            watcher_thread: None,
            ignore_change_count: Arc::new(AtomicI64::new(-1)),
            max_image_bytes: Arc::new(AtomicI64::new((10 * 1024 * 1024) as i64)),
            key_monitor_active: false,
            matcher_state: Arc::new(Mutex::new((KeywordMatcher::new(64), Vec::new()))),
            previous_app_pid: None,
            disk_usage: None,
            disk_request: 0,
            last_flush: Instant::now(),
            dirty_since: None,
        }
    }
}

impl ClipboardController {
    pub fn apply_config(&mut self, cfg: &ClipboardConfig, proxy: &EventLoopProxy<AppEvent>) {
        if !cfg.enabled {
            self.shutdown();
            return;
        }

        let limits = limits_from_cfg(cfg);
        self.max_image_bytes
            .store(limits.max_image_bytes() as i64, Ordering::Relaxed);

        if self.store.is_none() {
            match ClipboardStore::open_default() {
                Ok(store) => {
                    self.store = Some(store);
                    self.sync_snippets_to_matcher();
                }
                Err(e) => {
                    error!("Failed to open ClipboardStore: {e}");
                    inkcap_platform::show_error(&format!(
                        "无法加载剪贴板历史，已暂停记录。请检查以下目录中的索引和备份。\n{}\n{e}",
                        ClipboardStore::default_root().display()
                    ));
                    return;
                }
            }
        }

        self.ocr_search_enabled = cfg.ocr_search_enabled;
        self.ocr_search_prompted = cfg.ocr_search_prompted;
        if let Some(store) = &mut self.store {
            store.set_ocr_search_enabled(cfg.ocr_search_enabled);
        }
        self.refresh_ocr_views();
        if self.watcher_thread.is_none() {
            self.start_watcher(proxy.clone());
        }

        let should_monitor = cfg.snippet_auto_expand && is_accessibility_trusted(false);
        if should_monitor && !self.key_monitor_active {
            let shared = self.matcher_state.clone();
            let paused = self.paused.clone();
            let p = proxy.clone();
            let ok = start_global_key_monitor(move |evt| {
                if paused.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(mut guard) = shared.lock() else {
                    return;
                };
                let (matcher, snippets) = &mut *guard;
                match evt {
                    KeyMonitorEvent::Reset => matcher.clear(),
                    KeyMonitorEvent::Backspace => matcher.backspace(),
                    KeyMonitorEvent::Chars(s) => {
                        matcher.push_str(&s);
                        if let Some(matched) = matcher.find_match(snippets) {
                            let snippet_id = matched.id.clone();
                            let kw_len = matched.keyword.trim().chars().count();
                            matcher.clear();
                            let _ = p.send_event(AppEvent::ExpandSnippet {
                                snippet_id,
                                keyword_char_len: kw_len,
                            });
                        }
                    }
                }
            });
            self.key_monitor_active = ok;
            if ok {
                info!("Global snippet key monitor started");
            }
        } else if !should_monitor && self.key_monitor_active {
            stop_global_key_monitor();
            self.key_monitor_active = false;
            info!("Global snippet key monitor stopped");
        }
    }

    pub fn shutdown(&mut self) {
        if self.key_monitor_active {
            stop_global_key_monitor();
            self.key_monitor_active = false;
        }
        if let Some(stop) = self.watcher_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(th) = self.watcher_thread.take() {
            th.thread().unpark();
            let _ = th.join();
        }
        // The old watcher can no longer tag a capture with the next session's generation.
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.panel = None;
        self.previews = None;
        self.panel_hidden_at = None;
        self.disk_usage = None;
        self.disk_request += 1;
        self.previous_app_pid = None;
        if let Some(mut store) = self.store.take() {
            if let Err(e) = store.flush() {
                error!("ClipboardStore shutdown flush failed: {e}");
            }
        }
        if let Ok(mut guard) = self.matcher_state.lock() {
            guard.0.clear();
            guard.1.clear();
            guard.1.shrink_to_fit();
        }
        self.dirty_since = None;
    }

    fn start_watcher(&mut self, proxy: EventLoopProxy<AppEvent>) {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();
        let paused = self.paused.clone();
        let ignore_cc = self.ignore_change_count.clone();
        let max_img_bytes = self.max_image_bytes.clone();
        let current_generation = self.generation.clone();
        let Some(root) = self.store.as_ref().map(|s| s.root().to_owned()) else { return };

        let th = thread::spawn(move || {
            let mut last_cc = pasteboard_change_count();
            let interval = Duration::from_millis(350);
            let mut last_poll = Instant::now();
            while !stop_clone.load(Ordering::Relaxed) {
                thread::park_timeout(interval.saturating_sub(last_poll.elapsed()));
                last_poll = Instant::now();
                if stop_clone.load(Ordering::Relaxed) {
                    break;
                }
                let generation = current_generation.load(Ordering::Relaxed);
                let cc = pasteboard_change_count();
                if cc == last_cc {
                    continue;
                }
                last_cc = cc;

                if paused.load(Ordering::Relaxed) {
                    continue;
                }
                let ignored = ignore_cc.load(Ordering::Relaxed);
                if ignored == cc {
                    continue;
                }

                let app = frontmost_app();
                let max_bytes = max_img_bytes.load(Ordering::Relaxed).max(1024) as usize;
                // One producer keeps images and subsequent text in capture order.
                let snapshot = match read_pasteboard_snapshot(max_bytes) {
                    PasteboardSnapshot::Text(text) => CapturedContent::Text(text),
                    PasteboardSnapshot::Files(paths) => CapturedContent::Files(paths),
                    PasteboardSnapshot::ImagePng(png) => {
                        match PreparedClipboardImage::prepare(&root, png, max_bytes) {
                            Ok(Some(image)) => CapturedContent::Image(Box::new(image)),
                            Ok(None) => continue,
                            Err(e) => {
                                warn!("Failed to prepare clipboard image: {e}");
                                continue;
                            }
                        }
                    }
                    PasteboardSnapshot::Empty | PasteboardSnapshot::Concealed => continue,
                };
                if !stop_clone.load(Ordering::Relaxed)
                    && (!matches!(&snapshot, CapturedContent::Text(_)) || cc == pasteboard_change_count())
                {
                    let _ = proxy.send_event(AppEvent::ClipboardCaptured { snapshot, app, generation, cc });
                }
            }
        });

        self.watcher_stop = Some(stop);
        self.watcher_thread = Some(th);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn toggle_paused(&mut self) -> bool {
        let next = !self.paused.load(Ordering::Relaxed);
        self.paused.store(next, Ordering::Relaxed);
        if next {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        self.push_panel_state();
        next
    }

    pub fn panel_window_id(&self) -> Option<WindowId> {
        self.panel.as_ref().map(|p| p.window_id())
    }

    pub fn next_wake_deadline(&self, cfg: &ClipboardConfig) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        if let Some(dirty_at) = self.dirty_since {
            let flush_at = (dirty_at + Duration::from_millis(400))
                .min(self.last_flush + Duration::from_secs(2));
            next = Some(next.map_or(flush_at, |n| n.min(flush_at)));
        }
        if let Some(hidden_at) = self.panel_hidden_at {
            let ttl_at = hidden_at + Duration::from_secs(cfg.panel_idle_ttl_secs);
            next = Some(next.map_or(ttl_at, |n| n.min(ttl_at)));
        }
        next
    }

    pub fn tick_housekeeping(&mut self, cfg: &ClipboardConfig) {
        let now = Instant::now();
        if let Some(dirty_at) = self.dirty_since {
            if now.duration_since(dirty_at) >= Duration::from_millis(350)
                || now.duration_since(self.last_flush) >= Duration::from_secs(2)
            {
                self.flush_indexes();
            }
        }
        if let Some(hidden_at) = self.panel_hidden_at {
            let ttl = Duration::from_secs(cfg.panel_idle_ttl_secs);
            if now >= hidden_at + ttl {
                self.panel = None;
                self.previews = None;
                self.panel_hidden_at = None;
            }
        }
    }

    fn flush_indexes(&mut self) {
        self.disk_usage = None;
        if let Some(store) = self.store.as_mut() {
            if let Err(e) = store.flush_async() {
                warn!("ClipboardStore flush failed: {e}");
                self.last_flush = Instant::now();
                self.dirty_since = Some(self.last_flush);
                return;
            }
        }
        self.last_flush = Instant::now();
        self.dirty_since = None;
    }

    pub fn toggle_panel(
        &mut self,
        elwt: &EventLoopWindowTarget<AppEvent>,
        proxy: &EventLoopProxy<AppEvent>,
        cfg: &ClipboardConfig,
    ) {
        if !cfg.enabled {
            return;
        }
        if self.store.is_none() {
            self.apply_config(cfg, proxy);
            if self.store.is_none() {
                return;
            }
        }
        if self.panel.as_ref().is_some_and(|panel| panel.is_visible()) {
            self.hide_panel(cfg);
            return;
        }
        // A failed lookup must not reuse a target from the previous session.
        self.previous_app_pid = frontmost_app()
            .map(|app| app.pid)
            .filter(|pid| *pid > 0 && *pid != std::process::id() as i32);
        if let Some(panel) = self.panel.as_mut() {
            ensure_edit_menu(true);
            panel.show_and_focus();
            self.panel_hidden_at = None;
            self.push_panel_state();
            self.dispatch_preview();
            return;
        }

        ensure_edit_menu(true);
        let state = self.build_panel_state();
        let p = proxy.clone();
        match ClipboardPanelHandle::open(elwt, &state, move |ipc| {
            let _ = p.send_event(AppEvent::ClipboardIpc(ipc));
        }) {
            Ok(mut panel) => {
                // SAFETY: The window is owned by this UI thread and remains live for the call.
                unsafe { inkcap_platform::configure_clipboard_panel_window(panel.native_window_ptr()) };
                if !panel.is_visible() {
                    panel.show_and_focus();
                }
                self.panel = Some(panel);
                let proxy = proxy.clone();
                self.previews = PanelPreviews::start(move |preview| {
                    let _ = proxy.send_event(AppEvent::ClipboardPreviewReady(preview));
                })
                .map_err(|e| error!("Failed to start clipboard preview worker: {e}"))
                .ok();
                self.panel_hidden_at = None;
            }
            Err(e) => error!("Failed to open clipboard panel: {e}"),
        }
    }

    pub fn hide_panel(&mut self, cfg: &ClipboardConfig) {
        if cfg.panel_idle_ttl_secs == 0 {
            self.panel = None;
            self.previews = None;
            self.panel_hidden_at = None;
            return;
        }
        if let Some(panel) = self.panel.as_mut() {
            if panel.is_visible() {
                panel.hide();
                if let Some(previews) = &mut self.previews {
                    previews.interrupted = previews.active.is_some();
                }
                self.panel_hidden_at = Some(Instant::now());
            }
        }
    }

    pub fn on_captured(
        &mut self,
        snapshot: CapturedContent,
        generation: i64,
        app: Option<FrontmostApp>,
        cfg: &ClipboardConfig,
    ) {
        if !cfg.enabled || self.is_paused() || generation != self.generation.load(Ordering::Relaxed) {
            return;
        }
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let limits = limits_from_cfg(cfg);
        let (src_name, src_bundle) = match app {
            Some(a) => (Some(a.name), if a.bundle_id.is_empty() { None } else { Some(a.bundle_id) }),
            None => (None, None),
        };
        let res = match snapshot {
            CapturedContent::Text(text) => store.record_text(text, src_name, src_bundle, limits),
            CapturedContent::Files(paths) => store.record_files(paths, src_name, src_bundle, limits),
            CapturedContent::Image(image) => store.commit_image(*image, src_name, src_bundle, limits).map(Some),
        };
        match res {
            Ok(Some(entry)) => {
                self.dirty_since = Some(Instant::now());
                self.push_history_change(Some(&entry.id));
            }
            Ok(None) => {}
            Err(e) => warn!("Failed to record clipboard entry: {e}"),
        }
    }

    pub fn request_disk_usage(&mut self, proxy: &EventLoopProxy<AppEvent>) {
        if self.disk_usage.is_some() && self.dirty_since.is_none() {
            return;
        }
        let Some(store) = self.store.as_mut() else { return };
        self.disk_request += 1;
        let request = self.disk_request;
        let proxy = proxy.clone();
        let started = Instant::now();
        if let Err(e) = store.measure_disk_usage(move |bytes| {
            let _ = proxy.send_event(AppEvent::ClipboardUsage(request, started, bytes));
        }) {
            warn!("Clipboard disk usage unavailable: {e}");
        } else {
            self.dirty_since = None;
            self.last_flush = started;
        }
    }

    pub fn accept_disk_usage(
        &mut self,
        request: u64,
        started: Instant,
        bytes: u64,
        proxy: &EventLoopProxy<AppEvent>,
    ) -> bool {
        if request != self.disk_request {
            return false;
        }
        if self.last_flush > started {
            self.request_disk_usage(proxy);
            return false;
        }
        self.disk_usage = Some(bytes);
        true
    }

    pub fn settings_meta(&self) -> ClipboardSettingsMeta {
        let (disk_bytes, history_count) = match &self.store {
            Some(s) => (self.disk_usage, s.history().len()),
            None => (Some(0), 0),
        };
        ClipboardSettingsMeta {
            accessibility_trusted: is_accessibility_trusted(false),
            disk_bytes,
            history_count,
        }
    }

    pub fn history_ids(&self, keep_pinned: bool) -> impl Iterator<Item = &str> {
        self.store.iter().flat_map(ClipboardStore::history)
            .filter(move |entry| !keep_pinned || !entry.pinned)
            .map(|entry| entry.id.as_str())
    }

    pub fn clear_history(
        &mut self,
        keep_pinned: bool,
        ids: &[String],
        done: impl FnOnce(bool) + Send + 'static,
    ) -> Result<(), &'static str> {
        // A new entry can evict an old one while the confirmation is open.
        if !self.history_ids(keep_pinned).eq(ids.iter().map(String::as_str)) {
            return Err("剪贴板记录已变化，请重新确认");
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
        let Some(store) = self.store.as_mut() else { return Err("剪贴板历史未启用") };
        store.clear_history(keep_pinned);
        self.disk_usage = None;
        self.disk_request += 1;
        let result = store.flush_then(done);
        self.last_flush = Instant::now();
        self.dirty_since = result.is_err().then_some(self.last_flush);
        self.push_history_change(None);
        result.map_err(|_| "历史已移除，写入磁盘失败，将自动重试")
    }

    fn refresh_ocr_views(&mut self) {
        if self.panel_hidden_at.take().is_some() {
            self.panel = None;
            self.previews = None;
        } else {
            self.push_panel_state();
        }
    }

    pub fn ignored_change(&self, cc: i64) -> bool {
        self.ignore_change_count.load(Ordering::Relaxed) == cc
    }

    pub fn associate_ocr(&mut self, id: &str, text: &str, copy: bool) -> bool {
        if self.ocr_search_enabled && self.store.as_mut()
            .is_some_and(|store| store.set_ocr_text(id, text.to_owned()))
        {
            self.dirty_since = Some(Instant::now());
            self.push_history_change(Some(id));
        }
        // Even one-time recognition must not create a text history entry.
        if !copy {
            return false;
        }
        self.copy_ocr(text)
    }

    pub fn copy_ocr(&self, text: &str) -> bool {
        let cc = write_pasteboard_text(text);
        if cc < 0 {
            inkcap_platform::show_error("识别文字复制失败");
            return false;
        }
        self.ignore_change_count.store(cc, Ordering::Relaxed);
        true
    }

    pub fn clear_ocr_text(&mut self) -> Result<(), &'static str> {
        let mut offline;
        let store = match &mut self.store {
            Some(store) => store,
            None => {
                offline = ClipboardStore::open_default().map_err(|_| "无法打开剪贴板历史")?;
                &mut offline
            }
        };
        store.clear_ocr_text();
        let result = store.flush().map_err(|_| "识别文字清理写入失败，请重试");
        self.disk_usage = None;
        self.disk_request += 1;
        self.refresh_ocr_views();
        result
    }

    pub fn image_loader(&self, id: &str) -> Option<ClipboardImageLoader> {
        self.store.as_ref()?.image_loader(id)
    }

    pub fn is_current_image(&self, loader: &ClipboardImageLoader) -> bool {
        self.store
            .as_ref()
            .is_some_and(|store| store.is_current_image(loader))
    }

    pub fn read_entry_text(&self, id: &str) -> Option<String> {
        self.store.as_ref()?.get_entry(id)?.text.clone()
    }

    pub fn entry_kind_is_image(&self, id: &str) -> bool {
        self.store
            .as_ref()
            .and_then(|s| s.get_entry(id))
            .is_some_and(|e| e.kind == ClipboardKind::Image)
    }

    #[cfg(feature = "lan-share")]
    fn share_action(&self, id: &str) -> Result<crate::share_ctrl::Action, &'static str> {
        use crate::share_ctrl::Action;

        let entry = self.store.as_ref().and_then(|store| store.get_entry(id))
            .ok_or("剪贴板记录已不可用")?;
        match entry.kind {
            ClipboardKind::Image => self.image_loader(id)
                .map(Action::ClipboardImage)
                .ok_or("图片已不可用"),
            ClipboardKind::Files => {
                let paths = entry.files.as_ref().filter(|paths| !paths.is_empty())
                    .ok_or("文件列表为空")?;
                Ok(Action::Files(paths.iter().map(std::path::PathBuf::from).collect()))
            }
            _ => entry.text.clone().map(Action::Text).ok_or("文本已不可用"),
        }
    }

    fn copy_entry(&mut self, id: &str, edited_text: Option<&str>) -> Option<i64> {
        let Some(count) = self.write_entry_to_clipboard(id, edited_text) else {
            inkcap_platform::show_error("未能复制此条目，请稍后重试。");
            return None;
        };
        if let (Some(text), Some(store)) = (edited_text, self.store.as_mut()) {
            let _ = store.update_text_entry(id, text.to_owned());
            self.dirty_since = Some(Instant::now());
        }
        Some(count)
    }

    fn write_entry_to_clipboard(&self, id: &str, edited_text: Option<&str>) -> Option<i64> {
        let store = self.store.as_ref()?;
        let entry = store.get_entry(id)?;
        let new_cc = if let Some(txt) = edited_text {
            write_pasteboard_text(txt)
        } else {
            match entry.kind {
                ClipboardKind::Image => match store.read_image_png(&entry.id) {
                    Ok(png) => write_pasteboard_png(&png),
                    Err(e) => {
                        warn!("read image blob failed: {e}");
                        return None;
                    }
                },
                ClipboardKind::Files => {
                    let paths = entry.files.clone().unwrap_or_default();
                    write_pasteboard_files(&paths)
                }
                _ => write_pasteboard_text(entry.text.as_deref().unwrap_or("")),
            }
        };
        if new_cc < 0 {
            return None;
        }
        self.ignore_change_count.store(new_cc, Ordering::Relaxed);
        Some(new_cc)
    }

    fn hide_and_paste_back(&mut self, cfg: &ClipboardConfig, expected: i64) {
        let target_pid = self.previous_app_pid;
        self.hide_panel(cfg);
        if let Some(pid) = target_pid {
            let trusted = is_accessibility_trusted(false);
            thread::spawn(move || {
                activate_app_by_pid(pid);
                if trusted {
                    thread::sleep(Duration::from_millis(65));
                    if frontmost_app().is_some_and(|app| app.pid == pid)
                        && pasteboard_change_count() == expected
                    {
                        send_paste_cmd_v();
                    }
                }
            });
        }
    }

    pub fn expand_snippet_by_id(
        &self,
        snippet_id: &str,
        keyword_char_len: usize,
        from_panel: bool,
    ) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let Some(snippet) = store.get_snippet(snippet_id).cloned() else {
            return;
        };
        let previous_count = pasteboard_change_count();
        let prev_text = read_pasteboard_text_only();
        let expanded = expand_snippet_content(
            &snippet.content,
            prev_text.as_deref().unwrap_or(""),
            Local::now(),
        );
        let ignore_cc = self.ignore_change_count.clone();
        let trusted = is_accessibility_trusted(false);
        let target_pid = if from_panel {
            self.previous_app_pid
        } else {
            frontmost_app().map(|app| app.pid)
        };

        thread::spawn(move || {
            if let Some(pid) = target_pid.filter(|_| from_panel) {
                activate_app_by_pid(pid);
                thread::sleep(Duration::from_millis(65));
            }
            let focused = || target_pid.is_some_and(|pid| {
                frontmost_app().is_some_and(|app| app.pid == pid)
            });
            if pasteboard_change_count() != previous_count || (keyword_char_len > 0 && !focused()) {
                return;
            }
            let cc = write_pasteboard_text(&expanded.text);
            if cc < 0 {
                return;
            }
            ignore_cc.store(cc, Ordering::Relaxed);
            if !trusted || !focused() || pasteboard_change_count() != cc {
                return;
            }
            if keyword_char_len > 0 {
                send_backspaces(keyword_char_len);
            }
            thread::sleep(Duration::from_millis(20));
            if !focused() || pasteboard_change_count() != cc {
                return;
            }
            send_paste_cmd_v();
            if expanded.cursor_back_steps > 0 {
                thread::sleep(Duration::from_millis(25));
                if focused() {
                    send_left_arrows(expanded.cursor_back_steps);
                }
            }
            if let Some(restore) = prev_text {
                thread::sleep(Duration::from_millis(150));
                if pasteboard_change_count() == cc {
                    let restored = write_pasteboard_text(&restore);
                    ignore_cc.store(restored, Ordering::Relaxed);
                }
            }
        });
    }

    pub fn handle_ipc(
        &mut self,
        ipc: ClipboardPanelIpc,
        proxy: &EventLoopProxy<AppEvent>,
        cfg: &ClipboardConfig,
    ) -> ClipboardIpcFollowup {
        match ipc {
            ClipboardPanelIpc::Hide => {
                self.hide_panel(cfg);
            }
            ClipboardPanelIpc::PasteEntry { id, edited_text } => {
                if let Some(count) = self.copy_entry(&id, edited_text.as_deref()) {
                    self.hide_and_paste_back(cfg, count);
                }
            }
            ClipboardPanelIpc::CopyEntry { id, edited_text } => {
                if self.copy_entry(&id, edited_text.as_deref()).is_some() {
                    self.hide_panel(cfg);
                }
            }
            ClipboardPanelIpc::TogglePin { id } => {
                if let Some(store) = self.store.as_mut() {
                    store.toggle_pin(&id);
                    self.dirty_since = Some(Instant::now());
                }
                self.push_history_change(Some(&id));
            }
            ClipboardPanelIpc::UpdateEntryText { id, text } => {
                if let Some(store) = self.store.as_mut() {
                    let _ = store.update_text_entry(&id, text);
                    self.dirty_since = Some(Instant::now());
                }
                self.push_history_change(Some(&id));
            }
            ClipboardPanelIpc::DeleteEntry { id } => {
                if let Some(store) = self.store.as_mut() {
                    store.delete_entry(&id);
                    self.dirty_since = Some(Instant::now());
                }
                self.push_history_change(Some(&id));
            }
            ClipboardPanelIpc::ClearHistory { keep_pinned, ids } => {
                let proxy = proxy.clone();
                if let Err(message) = self.clear_history(keep_pinned, &ids, move |ok| {
                    let _ = proxy.send_event(AppEvent::ClipboardCleared(None, ok));
                }) {
                    inkcap_platform::show_error(message);
                }
            }
            ClipboardPanelIpc::TogglePause => {
                self.toggle_paused();
                return ClipboardIpcFollowup::RefreshTray;
            }
            ClipboardPanelIpc::SaveAsSnippet { name, keyword, content } => {
                if let Some(store) = self.store.as_mut() {
                    store.upsert_snippet(None, name, keyword, content);
                    self.dirty_since = Some(Instant::now());
                    self.sync_snippets_to_matcher();
                }
                self.push_panel_state();
            }
            ClipboardPanelIpc::UpsertSnippet { id, name, keyword, content } => {
                if let Some(store) = self.store.as_mut() {
                    store.upsert_snippet(id, name, keyword, content);
                    self.dirty_since = Some(Instant::now());
                    self.sync_snippets_to_matcher();
                }
                self.push_panel_state();
            }
            ClipboardPanelIpc::DeleteSnippet { id } => {
                if let Some(store) = self.store.as_mut() {
                    store.delete_snippet(&id);
                    self.dirty_since = Some(Instant::now());
                    self.sync_snippets_to_matcher();
                }
                self.push_panel_state();
            }
            ClipboardPanelIpc::InsertSnippet { id } => {
                self.hide_panel(cfg);
                self.expand_snippet_by_id(&id, 0, true);
            }
            ClipboardPanelIpc::UpsertQuicklink { id, name, template } => {
                if let Some(store) = self.store.as_mut() {
                    store.upsert_quicklink(id, name, template);
                    self.dirty_since = Some(Instant::now());
                }
                self.push_panel_state();
            }
            ClipboardPanelIpc::DeleteQuicklink { id } => {
                if let Some(store) = self.store.as_mut() {
                    store.delete_quicklink(&id);
                    self.dirty_since = Some(Instant::now());
                }
                self.push_panel_state();
            }
            ClipboardPanelIpc::OpenQuicklink { id } => {
                if let Some(q) = self.store.as_ref().and_then(|s| s.get_quicklink(&id)) {
                    let clip = read_pasteboard_text_only().unwrap_or_default();
                    let url = render_quicklink(&q.template, &clip);
                    if !url.trim().is_empty() {
                        open_url_or_path(&url);
                    }
                }
                self.hide_panel(cfg);
            }
            #[cfg(feature = "lan-share")]
            ClipboardPanelIpc::ShareEntry { id } => {
                match self.share_action(&id) {
                    Ok(action) => {
                        self.hide_panel(cfg);
                        let _ = proxy.send_event(AppEvent::Share(action));
                    }
                    Err(message) => inkcap_platform::show_error(message),
                }
            }
            ClipboardPanelIpc::SendToAi { id } => {
                self.hide_panel(cfg);
                return ClipboardIpcFollowup::SendToAi(id);
            }
            ClipboardPanelIpc::OcrChoice { id, enable } => {
                return ClipboardIpcFollowup::OcrChoice { id, enable };
            }
            ClipboardPanelIpc::RunOcr { id } => {
                return ClipboardIpcFollowup::RunOcr(id);
            }
            ClipboardPanelIpc::EditImage { id } => {
                self.hide_panel(cfg);
                return ClipboardIpcFollowup::EditImage(id);
            }
            ClipboardPanelIpc::PinToScreen { id } => {
                self.hide_panel(cfg);
                return ClipboardIpcFollowup::PinToScreen(id);
            }
            ClipboardPanelIpc::RevealFile { path } => {
                inkcap_platform::reveal_in_finder(&path);
            }
            ClipboardPanelIpc::OpenUrl { url } => {
                if !url.trim().is_empty() {
                    open_url_or_path(url.trim());
                }
                self.hide_panel(cfg);
            }
            ClipboardPanelIpc::OpenAccessibilitySettings => {
                inkcap_platform::open_accessibility_settings();
            }
            ClipboardPanelIpc::RequestThumbnail { id } => {
                self.request_preview(id, PreviewKind::Thumbnail);
            }
            ClipboardPanelIpc::RequestImagePreview { id } => {
                self.request_preview(id, PreviewKind::Full);
            }
        }
        ClipboardIpcFollowup::None
    }

    fn request_preview(&mut self, id: String, kind: PreviewKind) {
        if !self.entry_kind_is_image(&id) {
            return;
        }
        if let Some(previews) = &mut self.previews {
            previews.enqueue(id, kind);
            self.dispatch_preview();
        } else if let Some(panel) = self.panel.as_ref() {
            // Release the WebView's pending request if the worker failed to start.
            match kind {
                PreviewKind::Thumbnail => panel.push_thumbnail(&id, None),
                PreviewKind::Full => panel.push_image_preview(&id, ""),
            }
        }
    }

    fn dispatch_preview(&mut self) {
        if self.panel_hidden_at.is_none() {
            if let (Some(previews), Some(store)) = (&mut self.previews, &self.store) {
                previews.dispatch(store);
            }
        }
    }

    pub fn on_preview_ready(&mut self, preview: ClipboardPreview) {
        let (Some(previews), Some(store), Some(panel)) =
            (&mut self.previews, &self.store, &self.panel)
        else {
            return;
        };
        if previews.complete(&preview.job, store) && panel.is_visible() {
            let id = preview.job.loader.id();
            match preview.job.kind {
                PreviewKind::Thumbnail => panel.push_thumbnail(id, preview.url.as_deref()),
                PreviewKind::Full => {
                    panel.push_image_preview(id, preview.url.as_deref().unwrap_or_default())
                }
            }
        }
        self.dispatch_preview();
    }

    fn push_history_change(&mut self, id: Option<&str>) {
        let (Some(store), Some(panel)) = (&self.store, &self.panel) else { return };
        if let Some(previews) = &mut self.previews {
            previews.pending.retain(|(id, _)| {
                store
                    .get_entry(id)
                    .is_some_and(|entry| entry.kind == ClipboardKind::Image)
            });
        }
        if !panel.is_visible() {
            return;
        }
        // Send the new order (including evictions) and only the changed payload.
        let ids: Vec<_> = store.history().iter().map(|entry| &entry.id).collect();
        let entry = id.and_then(|id| store.get_entry_view(id));
        panel.push_history_change(&serde_json::json!({
            "ids": ids,
            "entry": entry,
            "clipboard_preview": read_pasteboard_text_only().unwrap_or_default(),
        }));
    }

    pub fn push_panel_state(&self) {
        if let Some(panel) = self.panel.as_ref() {
            if panel.is_visible() {
                let state = self.build_panel_state();
                panel.push_state(&state);
            }
        }
    }

    fn build_panel_state(&self) -> ClipboardPanelState {
        let (entries_val, snippets_val, quicklinks_val) = if let Some(store) = self.store.as_ref() {
            let views = store.history_views();
            (
                serde_json::to_value(views).unwrap_or_else(|_| serde_json::json!([])),
                serde_json::to_value(store.snippets()).unwrap_or_else(|_| serde_json::json!([])),
                serde_json::to_value(store.quicklinks()).unwrap_or_else(|_| serde_json::json!([])),
            )
        } else {
            (
                serde_json::json!([]),
                serde_json::json!([]),
                serde_json::json!([]),
            )
        };
        let clip_preview = read_pasteboard_text_only().unwrap_or_default();
        ClipboardPanelState {
            entries: entries_val,
            ocr_search_enabled: self.ocr_search_enabled,
            ocr_search_prompted: self.ocr_search_prompted,
            snippets: snippets_val,
            quicklinks: quicklinks_val,
            paused: self.paused.load(Ordering::Relaxed),
            accessibility_trusted: is_accessibility_trusted(false),
            clipboard_preview: clip_preview,
        }
    }

    fn sync_snippets_to_matcher(&self) {
        if let (Some(store), Ok(mut guard)) = (self.store.as_ref(), self.matcher_state.lock()) {
            guard.1 = store.snippets().to_vec();
        }
    }
}

pub enum ClipboardIpcFollowup {
    None,
    RefreshTray,
    SendToAi(String),
    RunOcr(String),
    OcrChoice { id: String, enable: bool },
    EditImage(String),
    PinToScreen(String),
}

fn limits_from_cfg(cfg: &ClipboardConfig) -> ClipboardLimits {
    ClipboardLimits {
        max_history: cfg.max_history,
        max_images: cfg.max_images,
        max_image_mb: cfg.max_image_mb,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "lan-share")]
    #[test]
    fn share_uses_full_content_and_preserves_stored_png_bytes() {
        use crate::share_ctrl::Action;
        use std::path::PathBuf;

        let root = std::env::temp_dir().join(format!("inkcap-clipboard-share-{}", std::process::id()));
        let mut store = ClipboardStore::open_in_dir(root.clone()).unwrap();
        let limits = ClipboardLimits::default();
        let text = "完整文本".repeat(100);
        let paths = vec!["/tmp/一.png".to_string(), "/tmp/two files.pdf".to_string()];
        let png = inkcap_render::encode_png(&[42; 16], 2, 2).unwrap();
        let text_id = store.record_text(text.clone(), None, None, limits).unwrap().unwrap().id;
        let files_id = store.record_files(paths.clone(), None, None, limits).unwrap().unwrap().id;
        let image_id = store.record_image_png(png.clone(), None, None, limits).unwrap().unwrap().id;
        let mut controller = ClipboardController { store: Some(store), ..Default::default() };

        assert!(matches!(controller.share_action(&text_id), Ok(Action::Text(value)) if value == text));
        let expected: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        assert!(matches!(controller.share_action(&files_id), Ok(Action::Files(files)) if files == expected));
        let Action::ClipboardImage(loader) = controller.share_action(&image_id).unwrap() else {
            panic!("expected a clipboard image loader");
        };
        let output = root.join("shared.png");
        loader.copy_image_png_to(&output).unwrap();
        assert_eq!(std::fs::read(output).unwrap(), png);
        controller.store.as_mut().unwrap().delete_entry(&image_id);
        assert!(controller.share_action(&image_id).is_err());
        controller.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ocr_association_respects_consent_and_preserves_new_clipboard_contents() {
        let root = std::env::temp_dir().join(format!("inkcap-associate-{}", std::process::id()));
        let mut store = ClipboardStore::open_in_dir(root.clone()).unwrap();
        let png = inkcap_render::encode_png(&[42; 16], 2, 2).unwrap();
        let id = store.record_image_png(png, None, None, ClipboardLimits::default())
            .unwrap().unwrap().id;
        let mut controller = ClipboardController { store: Some(store), ..Default::default() };
        let loader = controller.image_loader(&id).unwrap();
        assert!(!controller.associate_ocr(&id, "拒绝", false));
        assert!(controller.store.as_ref().unwrap().get_entry(&id).unwrap().ocr_text.is_none());
        controller.ocr_search_enabled = true;
        assert!(!controller.associate_ocr(&id, "同意", false));
        assert!(controller.ignored_change(-1));
        assert_eq!(controller.store.as_ref().unwrap().history().len(), 1);
        assert_eq!(controller.store.as_ref().unwrap().get_entry(&id).unwrap().ocr_text.as_deref(), Some("同意"));
        controller.clear_ocr_text().unwrap();
        assert!(!controller.is_current_image(&loader));
        controller.shutdown();
        let reopened = ClipboardStore::open_in_dir(root.clone()).unwrap();
        assert!(reopened.get_entry(&id).unwrap().ocr_text.is_none());
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_queue_deduplicates_and_rejects_stale_results() {
        let root = std::env::temp_dir().join(format!("inkcap-preview-{}", std::process::id()));
        let mut store = ClipboardStore::open_in_dir(root.clone()).unwrap();
        let png = inkcap_render::encode_png(&[42; 16], 2, 2).unwrap();
        let entry = store
            .record_image_png(png, None, None, ClipboardLimits::default())
            .unwrap()
            .unwrap();
        let id = entry.id;
        store.toggle_pin(&id);
        let (tx, rx) = mpsc::channel();
        let mut previews = PanelPreviews::start(move |preview| tx.send(preview).unwrap()).unwrap();
        let receive = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for _ in 0..3 {
            previews.enqueue(id.clone(), PreviewKind::Thumbnail);
            previews.enqueue(id.clone(), PreviewKind::Full);
        }
        assert_eq!(previews.pending.len(), 2);
        previews.dispatch(&store);
        previews.enqueue(id.clone(), PreviewKind::Full);
        previews.dispatch(&store);
        let old = receive();
        assert_eq!(old.job.kind, PreviewKind::Full);
        assert_eq!(old.url, store.read_image_data_url(&id));
        assert_eq!(previews.pending.len(), 1);

        store.clear_history(true);
        assert!(!previews.complete(&old.job, &store));
        previews.dispatch(&store);
        let fresh = receive();
        assert!(!previews.complete(&old.job, &store));
        assert!(previews.complete(&fresh.job, &store));
        previews.dispatch(&store);
        let hidden = receive();
        assert_eq!(hidden.job.kind, PreviewKind::Thumbnail);
        assert_eq!(hidden.url, store.read_thumb_data_url(&id));
        previews.interrupted = true;
        assert!(!previews.complete(&hidden.job, &store));
        previews.dispatch(&store);
        let removed = receive();
        store.delete_entry(&id);
        assert!(!previews.complete(&removed.job, &store));
        assert!(previews.pending.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clear_discards_in_flight_images_and_accepts_new_captures() {
        let root = std::env::temp_dir().join(format!("inkcap-pending-{}", std::process::id()));
        let cfg = ClipboardConfig::default();
        let mut controller = ClipboardController {
            store: Some(ClipboardStore::open_in_dir(root.clone()).unwrap()),
            ..Default::default()
        };
        let png = inkcap_render::encode_png(&[42; 16], 2, 2).unwrap();
        let prepare = || {
            let image = PreparedClipboardImage::prepare(&root, png.clone(), 1024).unwrap().unwrap();
            CapturedContent::Image(Box::new(image))
        };
        let pending = prepare();
        controller.clear_history(false, &[], |_| {}).unwrap();
        controller.on_captured(pending, 0, None, &cfg);
        assert!(controller.store.as_ref().unwrap().history().is_empty());
        for folder in ["blobs", "thumbs"] {
            assert_eq!(std::fs::read_dir(root.join(folder)).unwrap().count(), 0);
        }

        controller.on_captured(prepare(), 1, None, &cfg);
        controller.on_captured(prepare(), 1, None, &cfg);
        controller.on_captured(CapturedContent::Text("new".into()), 1, None, &cfg);
        let stale_ids = vec!["old".to_string(), "older".to_string()];
        assert!(controller.clear_history(false, &stale_ids, |_| {}).is_err());
        let store = controller.store.as_ref().unwrap();
        assert_eq!(store.history().len(), 2);
        assert_eq!(store.history()[0].text.as_deref(), Some("new"));
        assert_eq!(store.read_image_png(&store.history()[1].id).unwrap(), png);
        let loader = controller.image_loader(&store.history()[1].id).unwrap();
        assert!(controller.is_current_image(&loader));
        assert_eq!(loader.read_image_rgba().unwrap(), (vec![42; 16], 2, 2));
        for folder in ["blobs", "thumbs"] {
            assert_eq!(std::fs::read_dir(root.join(folder)).unwrap().count(), 1);
        }
        controller.flush_indexes();
        controller.on_captured(CapturedContent::Text("last".into()), 1, None, &cfg);
        controller.shutdown();
        assert!(!controller.is_current_image(&loader));
        controller.store = Some(ClipboardStore::open_in_dir(root.clone()).unwrap());
        assert!(!controller.is_current_image(&loader));
        assert_eq!(
            controller.store.as_ref().unwrap().history()[0]
                .text
                .as_deref(),
            Some("last")
        );
        controller.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }
}
