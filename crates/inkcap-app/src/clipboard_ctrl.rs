use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use inkcap_clipboard::{
    expand_snippet_content, render_quicklink, ClipboardEntryView, ClipboardKind, ClipboardLimits,
    ClipboardStore, KeywordMatcher, PreparedClipboardImage, Snippet,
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

pub struct ClipboardController {
    generation: Arc<AtomicI64>,
    store: Option<ClipboardStore>,
    panel: Option<ClipboardPanelHandle>,
    panel_hidden_at: Option<Instant>,
    paused: Arc<AtomicBool>,
    watcher_stop: Option<Arc<AtomicBool>>,
    watcher_thread: Option<JoinHandle<()>>,
    ignore_change_count: Arc<AtomicI64>,
    max_image_bytes: Arc<AtomicI64>,
    key_monitor_active: bool,
    matcher_state: Arc<Mutex<(KeywordMatcher, Vec<Snippet>)>>,
    previous_app_pid: Option<i32>,
    last_flush: Instant,
    dirty_since: Option<Instant>,
}

impl Default for ClipboardController {
    fn default() -> Self {
        Self {
            generation: Arc::new(AtomicI64::new(0)),
            store: None,
            panel: None,
            panel_hidden_at: None,
            paused: Arc::new(AtomicBool::new(false)),
            watcher_stop: None,
            watcher_thread: None,
            ignore_change_count: Arc::new(AtomicI64::new(-1)),
            max_image_bytes: Arc::new(AtomicI64::new((10 * 1024 * 1024) as i64)),
            key_monitor_active: false,
            matcher_state: Arc::new(Mutex::new((KeywordMatcher::new(64), Vec::new()))),
            previous_app_pid: None,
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
        self.generation.fetch_add(1, Ordering::Relaxed);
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
        self.panel = None;
        self.panel_hidden_at = None;
        self.previous_app_pid = None;
        if let Some(mut store) = self.store.take() {
            let _ = store.flush();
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
                if !stop_clone.load(Ordering::Relaxed) {
                    let _ = proxy.send_event(AppEvent::ClipboardCaptured { snapshot, app, generation });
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
            let flush_at = dirty_at + Duration::from_millis(400);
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
                self.flush_now();
            }
        }
        if let Some(hidden_at) = self.panel_hidden_at {
            let ttl = Duration::from_secs(cfg.panel_idle_ttl_secs);
            if now >= hidden_at + ttl {
                self.panel = None;
                self.panel_hidden_at = None;
            }
        }
    }

    pub fn flush_now(&mut self) {
        if let Some(store) = self.store.as_mut() {
            if let Err(e) = store.flush() {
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
        if let Some(panel) = self.panel.as_mut() {
            if panel.is_visible() {
                self.hide_panel(cfg);
                return;
            }
            if let Some(app) = frontmost_app() {
                if app.pid != std::process::id() as i32 {
                    self.previous_app_pid = Some(app.pid);
                }
            }
            ensure_edit_menu(true);
            panel.show_and_focus();
            self.panel_hidden_at = None;
            self.push_panel_state();
            return;
        }

        if let Some(app) = frontmost_app() {
            if app.pid != std::process::id() as i32 {
                self.previous_app_pid = Some(app.pid);
            }
        }
        ensure_edit_menu(true);
        let state = self.build_panel_state();
        let p = proxy.clone();
        match ClipboardPanelHandle::open(elwt, &state, move |ipc| {
            let _ = p.send_event(AppEvent::ClipboardIpc(ipc));
        }) {
            Ok(panel) => {
                inkcap_platform::configure_clipboard_panel_window(panel.native_window_ptr());
                self.panel = Some(panel);
                self.panel_hidden_at = None;
            }
            Err(e) => error!("Failed to open clipboard panel: {e}"),
        }
    }

    pub fn hide_panel(&mut self, cfg: &ClipboardConfig) {
        if cfg.panel_idle_ttl_secs == 0 {
            self.panel = None;
            self.panel_hidden_at = None;
            return;
        }
        if let Some(panel) = self.panel.as_mut() {
            if panel.is_visible() {
                panel.hide();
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

    pub fn settings_meta(&self) -> ClipboardSettingsMeta {
        let (disk_bytes, history_count) = match &self.store {
            Some(s) => (s.disk_usage_bytes(), s.history().len()),
            None => (0, 0),
        };
        ClipboardSettingsMeta {
            accessibility_trusted: is_accessibility_trusted(false),
            disk_bytes,
            history_count,
        }
    }

    pub fn clear_history(&mut self, keep_pinned: bool) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        if let Some(store) = self.store.as_mut() {
            store.clear_history(keep_pinned);
            self.dirty_since = Some(Instant::now());
            self.flush_now();
        }
        self.push_history_change(None);
    }

    pub fn read_image_rgba(&self, id: &str) -> Option<(Vec<u8>, u32, u32)> {
        self.store.as_ref()?.read_image_rgba(id).ok()
    }

    pub fn read_entry_text(&self, id: &str) -> Option<String> {
        self.store.as_ref()?.get_entry(id)?.text.clone()
    }

    pub fn entry_kind_is_image(&self, id: &str) -> bool {
        self.store
            .as_ref()
            .and_then(|s| s.get_entry(id))
            .map_or(false, |e| e.kind == ClipboardKind::Image)
    }

    pub fn write_entry_to_clipboard(&self, id: &str, edited_text: Option<&str>) -> bool {
        let Some(store) = self.store.as_ref() else {
            return false;
        };
        let Some(entry) = store.get_entry(id) else {
            return false;
        };
        let new_cc = if let Some(txt) = edited_text {
            write_pasteboard_text(txt)
        } else {
            match entry.kind {
                ClipboardKind::Image => match store.read_image_png(&entry.id) {
                    Ok(png) => write_pasteboard_png(&png),
                    Err(e) => {
                        warn!("read image blob failed: {e}");
                        return false;
                    }
                },
                ClipboardKind::Files => {
                    let paths = entry.files.clone().unwrap_or_default();
                    write_pasteboard_files(&paths)
                }
                _ => write_pasteboard_text(entry.text.as_deref().unwrap_or("")),
            }
        };
        self.ignore_change_count.store(new_cc, Ordering::Relaxed);
        true
    }

    pub fn hide_and_paste_back(&mut self, cfg: &ClipboardConfig) {
        let target_pid = self.previous_app_pid;
        self.hide_panel(cfg);
        if let Some(pid) = target_pid {
            let trusted = is_accessibility_trusted(false);
            thread::spawn(move || {
                activate_app_by_pid(pid);
                if trusted {
                    thread::sleep(Duration::from_millis(65));
                    send_paste_cmd_v();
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
        let prev_text = read_pasteboard_text_only();
        let expanded = expand_snippet_content(
            &snippet.content,
            prev_text.as_deref().unwrap_or(""),
            Local::now(),
        );
        let ignore_cc = self.ignore_change_count.clone();
        let trusted = is_accessibility_trusted(false);
        let target_pid = if from_panel { self.previous_app_pid } else { None };

        thread::spawn(move || {
            if let Some(pid) = target_pid {
                activate_app_by_pid(pid);
                thread::sleep(Duration::from_millis(65));
            }
            if !trusted {
                let cc = write_pasteboard_text(&expanded.text);
                ignore_cc.store(cc, Ordering::Relaxed);
                return;
            }
            if keyword_char_len > 0 {
                send_backspaces(keyword_char_len);
                thread::sleep(Duration::from_millis(20));
            }
            let cc = write_pasteboard_text(&expanded.text);
            ignore_cc.store(cc, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(15));
            send_paste_cmd_v();
            if expanded.cursor_back_steps > 0 {
                thread::sleep(Duration::from_millis(25));
                send_left_arrows(expanded.cursor_back_steps);
            }
            if let Some(restore) = prev_text {
                thread::sleep(Duration::from_millis(150));
                let cc2 = write_pasteboard_text(&restore);
                ignore_cc.store(cc2, Ordering::Relaxed);
            }
        });
    }

    pub fn handle_ipc(
        &mut self,
        ipc: ClipboardPanelIpc,
        cfg: &ClipboardConfig,
    ) -> ClipboardIpcFollowup {
        match ipc {
            ClipboardPanelIpc::Hide => {
                self.hide_panel(cfg);
            }
            ClipboardPanelIpc::PasteEntry { id, edited_text } => {
                if let Some(txt) = edited_text.as_ref() {
                    if let Some(store) = self.store.as_mut() {
                        let _ = store.update_text_entry(&id, txt.clone());
                        self.dirty_since = Some(Instant::now());
                    }
                }
                if self.write_entry_to_clipboard(&id, edited_text.as_deref()) {
                    self.hide_and_paste_back(cfg);
                }
            }
            ClipboardPanelIpc::CopyEntry { id, edited_text } => {
                if let Some(txt) = edited_text.as_ref() {
                    if let Some(store) = self.store.as_mut() {
                        let _ = store.update_text_entry(&id, txt.clone());
                        self.dirty_since = Some(Instant::now());
                    }
                }
                let _ = self.write_entry_to_clipboard(&id, edited_text.as_deref());
                self.hide_panel(cfg);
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
            ClipboardPanelIpc::ClearHistory { keep_pinned } => {
                self.clear_history(keep_pinned);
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
            ClipboardPanelIpc::SendToAi { id } => {
                self.hide_panel(cfg);
                return ClipboardIpcFollowup::SendToAi(id);
            }
            ClipboardPanelIpc::RunOcr { id } => {
                return ClipboardIpcFollowup::RunOcr(id);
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
                if let (Some(store), Some(panel)) = (&self.store, &self.panel) {
                    if self.entry_kind_is_image(&id) {
                        panel.push_thumbnail(&id, store.read_thumb_data_url(&id).as_deref());
                    }
                }
            }
            ClipboardPanelIpc::RequestImagePreview { id } => {
                if let (Some(store), Some(panel)) = (&self.store, &self.panel) {
                    if self.entry_kind_is_image(&id) {
                        panel.push_image_preview(&id, &store.read_image_data_url(&id).unwrap_or_default());
                    }
                }
            }
        }
        ClipboardIpcFollowup::None
    }

    fn push_history_change(&self, id: Option<&str>) {
        let (Some(store), Some(panel)) = (&self.store, &self.panel) else { return };
        if !panel.is_visible() {
            return;
        }
        // Send the new order (including evictions) and only the changed payload.
        let ids: Vec<_> = store.history().iter().map(|entry| &entry.id).collect();
        let entry = id.and_then(|id| store.get_entry(id)).map(ClipboardEntryView::from);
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
            let views: Vec<ClipboardEntryView> = store
                .history()
                .iter()
                .map(ClipboardEntryView::from)
                .collect();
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
        controller.clear_history(false);
        controller.on_captured(pending, 0, None, &cfg);
        assert!(controller.store.as_ref().unwrap().history().is_empty());
        for folder in ["blobs", "thumbs"] {
            assert_eq!(std::fs::read_dir(root.join(folder)).unwrap().count(), 0);
        }

        controller.on_captured(prepare(), 1, None, &cfg);
        controller.on_captured(prepare(), 1, None, &cfg);
        controller.on_captured(CapturedContent::Text("new".into()), 1, None, &cfg);
        let store = controller.store.as_ref().unwrap();
        assert_eq!(store.history().len(), 2);
        assert_eq!(store.history()[0].text.as_deref(), Some("new"));
        assert_eq!(store.read_image_png(&store.history()[1].id).unwrap(), png);
        for folder in ["blobs", "thumbs"] {
            assert_eq!(std::fs::read_dir(root.join(folder)).unwrap().count(), 1);
        }
        controller.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }
}
