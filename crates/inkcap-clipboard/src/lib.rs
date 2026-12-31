pub mod classify;
mod index_writer;
pub mod model;
pub mod quicklink;
pub mod snippet;
pub mod store;

pub use classify::{classify_text, hash_bytes, make_preview, parse_color_to_hex};
pub use model::{
    ClipboardEntry, ClipboardEntryView, ClipboardKind, ClipboardLimits, Quicklink, Snippet,
};
pub use quicklink::{percent_encode_component, render_quicklink};
pub use snippet::{expand_snippet_content, ExpandedSnippet, KeywordMatcher};
pub use store::{
    ClipboardImageLoader, ClipboardStore, ClipboardStoreError, PreparedClipboardImage,
};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use image::{ImageFormat, RgbaImage};
    use std::io::Cursor;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "inkcap_clipboard_test_{}_{}_{}",
            tag,
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn classifies_color_link_email_and_text() {
        assert_eq!(
            classify_text("#0af"),
            (ClipboardKind::Color, Some("#00AAFF".to_string()))
        );
        assert_eq!(
            classify_text("#1a2b3c"),
            (ClipboardKind::Color, Some("#1A2B3C".to_string()))
        );
        assert_eq!(
            classify_text("rgb(255, 128, 0)"),
            (ClipboardKind::Color, Some("#FF8000".to_string()))
        );
        assert_eq!(
            classify_text("rgba(10, 20, 30, 0.5)"),
            (ClipboardKind::Color, Some("#0A141E".to_string()))
        );
        assert_eq!(
            classify_text("hsl(0, 100%, 50%)"),
            (ClipboardKind::Color, Some("#FF0000".to_string()))
        );
        assert_eq!(
            classify_text("https://github.com/huhua1990/Inkcap"),
            (ClipboardKind::Link, None)
        );
        assert_eq!(
            classify_text("hello@inkcap.dev"),
            (ClipboardKind::Email, None)
        );
        assert_eq!(classify_text("plain text note"), (ClipboardKind::Text, None));
        assert_eq!(classify_text("rgb(999, 0, 0)"), (ClipboardKind::Text, None));
    }

    #[test]
    fn snippet_placeholder_expansion_and_cursor_offset() {
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 29, 9, 5, 3)
            .unwrap();
        let res = expand_snippet_content(
            "Date={date} Time={time} Val=\"{cursor}{clipboard}\"",
            "abc",
            now,
        );
        assert_eq!(res.text, "Date=2026-12-29 Time=09:05:03 Val=\"abc\"");
        // Right of {cursor}: `abc"` -> 4 chars
        assert_eq!(res.cursor_back_steps, 4);
    }

    #[test]
    fn keyword_matcher_longest_suffix_and_clear() {
        let snippets = vec![
            Snippet {
                id: "1".into(),
                name: "Short".into(),
                keyword: ";e".into(),
                content: "short".into(),
                updated_at: 0,
            },
            Snippet {
                id: "2".into(),
                name: "Email".into(),
                keyword: ";email".into(),
                content: "a@b.com".into(),
                updated_at: 0,
            },
        ];
        let mut m = KeywordMatcher::new(64);
        m.push_str("hello ;email");
        assert_eq!(m.find_match(&snippets).unwrap().id, "2");
        m.backspace();
        assert!(m.find_match(&snippets).is_none());
        m.clear();
        assert!(m.find_match(&snippets).is_none());
    }

    #[test]
    fn quicklink_percent_encoding() {
        assert_eq!(
            render_quicklink(
                "https://jira.local/search?q={clipboard}",
                "BUG 123/中文",
            ),
            "https://jira.local/search?q=BUG%20123%2F%E4%B8%AD%E6%96%87"
        );
        assert_eq!(
            render_quicklink("https://example.com/{raw}", "foo/bar"),
            "https://example.com/foo/bar"
        );
    }

    #[test]
    fn store_dedup_keeps_pin_and_evicts_unpinned_fifo() {
        let dir = temp_dir("dedup_evict");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).expect("open store");
        let limits = ClipboardLimits {
            max_history: 20,
            max_images: 5,
            max_image_mb: 10,
        };

        let first = store
            .record_text("pinned-item".into(), Some("Notes".into()), None, limits)
            .unwrap()
            .unwrap();
        assert_eq!(store.toggle_pin(&first.id), Some(true));

        for i in 0..25 {
            store
                .record_text(format!("item-{i}"), Some("Term".into()), None, limits)
                .unwrap();
        }
        // Re-copying pinned item should deduplicate and retain pinned = true
        let dedup = store
            .record_text("pinned-item".into(), Some("Safari".into()), None, limits)
            .unwrap()
            .unwrap();
        assert_eq!(dedup.id, first.id);
        assert!(dedup.pinned);
        assert_eq!(dedup.source_app.as_deref(), Some("Safari"));

        let unpinned = store.history().iter().filter(|e| !e.pinned).count();
        assert_eq!(unpinned, 20);
        assert!(store.get_entry(&first.id).is_some());

        store.flush().expect("flush");
        let reloaded = ClipboardStore::open_in_dir(dir.clone()).expect("reopen");
        assert_eq!(reloaded.history().len(), store.history().len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unavailable_history_must_preserve_images() {
        let dir = temp_dir("unavailable_history");
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        let image = dir.join("blobs/unique.png");
        std::fs::write(&image, b"original").unwrap();
        let index = dir.join("history.json");
        assert!(ClipboardStore::open_in_dir(dir.clone()).is_err());
        std::fs::write(&index, b"[").unwrap();
        assert!(ClipboardStore::open_in_dir(dir.clone()).is_err());
        assert_eq!(std::fs::read(index).unwrap(), b"[");
        assert_eq!(std::fs::read(image).unwrap(), b"original");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_recovers_last_flush_including_clear() {
        let dir = temp_dir("recover_history");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        store.record_text("test".into(), None, None, ClipboardLimits::default()).unwrap();
        store.flush().unwrap();
        let index = dir.join("history.json");
        std::fs::write(&index, b"[").unwrap();
        let mut restored = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        assert_eq!(restored.history()[0].text.as_deref(), Some("test"));
        restored.clear_history(false);
        restored.flush().unwrap();
        std::fs::remove_file(index).unwrap();
        assert!(ClipboardStore::open_in_dir(dir.clone()).unwrap().history().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn queued_indexes_coalesce_independently_and_flush_in_order() {
        let dir = temp_dir("queued_indexes");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let limits = ClipboardLimits::default();
        let pinned = store
            .record_text("keep".into(), None, None, limits)
            .unwrap()
            .unwrap();
        store.toggle_pin(&pinned.id);
        store.upsert_snippet(None, "name".into(), ";a".into(), "content".into());
        store.flush_async().unwrap();
        for i in 0..50 {
            store
                .record_text(format!("item-{i}"), None, None, limits)
                .unwrap();
            store.flush_async().unwrap();
        }
        store.upsert_quicklink(None, "link".into(), "template".into());
        store.flush_async().unwrap();
        store.clear_history(true);
        store.flush().unwrap();
        let index = std::fs::read(dir.join("history.json")).unwrap();
        assert_eq!(index, std::fs::read(dir.join("history.json.bak")).unwrap());
        let restored = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        assert_eq!(restored.history().len(), 1);
        assert_eq!(restored.history()[0].id, pinned.id);
        assert_eq!(restored.snippets()[0].keyword, ";a");
        assert_eq!(restored.quicklinks()[0].template, "template");
        store.clear_history(false);
        store.flush_async().unwrap();
        drop(store);
        assert_eq!(std::fs::read(dir.join("history.json.bak")).unwrap(), b"[]");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_backup_retries_with_latest_history() {
        let dir = temp_dir("retry_backup");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        store
            .record_text("old".into(), None, None, ClipboardLimits::default())
            .unwrap();
        store.flush().unwrap();
        let blocked = dir.join("history.json.bak.tmp");
        std::fs::create_dir(&blocked).unwrap();
        store.clear_history(false);
        assert!(store.flush().is_err());
        assert!(!dir.join("history.json.bak").exists());
        std::fs::remove_dir(blocked).unwrap();
        store.flush().unwrap();
        assert_eq!(std::fs::read(dir.join("history.json.bak")).unwrap(), b"[]");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clear_supersedes_failed_history_but_preserves_other_retries() {
        let dir = temp_dir("retry_clear");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let history_tmp = dir.join("history.json.tmp");
        let snippets_tmp = dir.join("snippets.json.tmp");
        std::fs::create_dir(&history_tmp).unwrap();
        std::fs::create_dir(&snippets_tmp).unwrap();
        store
            .record_text("discard".into(), None, None, ClipboardLimits::default())
            .unwrap();
        store.upsert_snippet(None, "name".into(), ";a".into(), "keep".into());
        assert!(store.flush().is_err());
        store.clear_history(false);
        std::fs::remove_dir(history_tmp).unwrap();
        std::fs::remove_dir(snippets_tmp).unwrap();
        store.flush().unwrap();
        drop(store);
        assert_eq!(std::fs::read(dir.join("history.json")).unwrap(), b"[]");
        assert_eq!(std::fs::read(dir.join("history.json.bak")).unwrap(), b"[]");
        let restored = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        assert_eq!(restored.snippets()[0].content, "keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_async_write_retries_without_another_edit() {
        use std::time::{Duration, Instant};

        let dir = temp_dir("retry_async");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let blocked = dir.join("history.json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        store
            .record_text("retry".into(), None, None, ClipboardLimits::default())
            .unwrap();
        store.upsert_quicklink(None, "name".into(), "template".into());
        store.flush_async().unwrap();
        // Quicklinks are written after history, even on a failed attempt.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.join("quicklinks.json").exists() {
            assert!(
                Instant::now() < deadline,
                "independent index was not written"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_dir(blocked).unwrap();
        while !dir.join("history.json.bak").exists() {
            assert!(Instant::now() < deadline, "writer did not retry");
            std::thread::sleep(Duration::from_millis(10));
        }
        let restored = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        assert_eq!(restored.history()[0].text.as_deref(), Some("retry"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn record_test_image(store: &mut ClipboardStore) -> String {
        let mut png = Vec::new();
        RgbaImage::new(8, 8)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        store
            .record_image_png(png, Some("Preview".into()), None, ClipboardLimits::default())
            .unwrap()
            .unwrap()
            .id
    }

    #[test]
    fn ocr_search_and_both_panel_views_require_opt_in_after_restart() {
        let dir = temp_dir("ocr_views");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let id = record_test_image(&mut store);
        store.flush().unwrap();
        drop(store);
        let legacy = std::fs::read_to_string(dir.join("history.json")).unwrap();
        assert!(!legacy.contains("ocr_text"));
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let note = store
            .record_text("note".into(), None, None, ClipboardLimits::default())
            .unwrap()
            .unwrap();
        assert!(!store.set_ocr_text(&note.id, "ignored".into()));
        assert!(!store.set_ocr_text(&id, "  ".into()));
        store.set_ocr_search_enabled(true);
        let text = "发票\nInvoice ABC";
        assert!(store.set_ocr_text(&id, text.into()));
        assert!(!store.set_ocr_text(&id, text.into()));
        assert_eq!(record_test_image(&mut store), id);
        store.toggle_pin(&id);
        store.set_ocr_search_enabled(false);
        store.flush().unwrap();
        drop(store);

        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let assert_hidden = |store: &ClipboardStore| {
            assert!(store.search_history("invoice", "all").is_empty());
            assert_eq!(store.search_history("preview", "image").len(), 1);
            let raw = store.get_entry(&id).unwrap();
            assert_eq!(raw.ocr_text.as_deref(), Some(text));
            for view in [
                ClipboardEntryView::from(raw),
                store.history_views().remove(0),
                store.get_entry_view(&id).unwrap(),
            ] {
                assert!(serde_json::to_value(view).unwrap().get("ocr_text").is_none());
            }
        };
        assert_hidden(&store);
        store.set_ocr_search_enabled(true);
        assert_eq!(store.get_entry_view(&id).unwrap().ocr_text.as_deref(), Some(text));
        assert_eq!(store.history_views()[0].ocr_text.as_deref(), Some(text));
        for filter in ["all", "image", "pinned"] {
            let hits = store.search_history("  abc 发票  PREVIEW\tinvoice ", filter);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, id);
            assert_eq!(hits[0].kind, ClipboardKind::Image);
            assert!(hits[0].text.is_none());
        }
        assert!(store.search_history("发票", "text").is_empty());
        assert!(store.search_history("发票 missing", "all").is_empty());
        store.set_ocr_search_enabled(false);
        assert_hidden(&store);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ocr_clear_supersedes_failed_write_and_survives_backup_recovery() {
        let dir = temp_dir("ocr_retry");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let id = record_test_image(&mut store);
        let loader = store.image_loader(&id).unwrap();
        store.toggle_pin(&id);
        store.set_ocr_search_enabled(true);
        assert!(store.set_ocr_text(&id, "original".into()));
        store.flush().unwrap();
        let blocked = dir.join("history.json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        assert!(store.set_ocr_text(&id, "replacement".into()));
        assert!(store.flush().is_err());
        store.set_ocr_search_enabled(false);
        store.clear_ocr_text();
        assert!(!store.is_current_image(&loader));
        assert!(store.flush().is_err());
        std::fs::remove_dir(blocked).unwrap();
        store.flush().unwrap();
        drop(store);
        for name in ["history.json", "history.json.bak"] {
            assert!(!std::fs::read_to_string(dir.join(name)).unwrap().contains("ocr_text"));
        }
        std::fs::write(dir.join("history.json"), b"broken").unwrap();
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        store.set_ocr_search_enabled(true);
        assert!(store.get_entry(&id).unwrap().pinned);
        assert!(store.get_entry(&id).unwrap().ocr_text.is_none());
        assert!(store.read_image_png(&id).is_ok());
        assert!(store.set_ocr_text(&id, "again".into()));
        store.clear_history(true);
        assert_eq!(store.search_history("again", "pinned").len(), 1);
        assert!(store.delete_entry(&id));
        assert!(!store.set_ocr_text(&id, "late".into()));
        store.flush().unwrap();
        drop(store);
        std::fs::write(dir.join("history.json"), b"broken").unwrap();
        assert!(ClipboardStore::open_in_dir(dir.clone()).unwrap().history().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn image_cleanup_waits_for_both_indexes() {
        let dir = temp_dir("deferred_cleanup");
        let mut store = ClipboardStore::open_in_dir(dir.clone()).unwrap();
        let mut png = Vec::new();
        RgbaImage::new(8, 8).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
        store.record_image_png(png, None, None, ClipboardLimits::default()).unwrap();
        store.flush().unwrap();
        let id = store.history()[0].id.clone();
        let backup_tmp = dir.join("history.json.bak.tmp");
        std::fs::create_dir(&backup_tmp).unwrap();
        store.clear_history(false);
        let (tx, rx) = std::sync::mpsc::channel();
        store.flush_then(move |ok| tx.send(ok).unwrap()).unwrap();
        assert!(!rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
        assert!(store.read_image_png(&id).is_ok());
        assert!(store.read_thumb_data_url(&id).is_some());
        std::fs::remove_dir(backup_tmp).unwrap();
        store.flush().unwrap();
        assert!(store.read_image_png(&id).is_err());
        assert!(store.read_thumb_data_url(&id).is_none());
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn store_image_eviction_and_orphan_cleanup() {
        let dir = temp_dir("image_orphan");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("history.json"), b"[]").unwrap();
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        std::fs::create_dir_all(dir.join("thumbs")).unwrap();
        std::fs::write(dir.join("blobs/orphan.png"), b"stale").unwrap();
        std::fs::write(dir.join("thumbs/orphan.jpg"), b"stale").unwrap();

        let mut store = ClipboardStore::open_in_dir(dir.clone()).expect("open");
        assert!(!dir.join("blobs/orphan.png").exists());
        assert!(!dir.join("thumbs/orphan.jpg").exists());

        let limits = ClipboardLimits {
            max_history: 20,
            max_images: 5,
            max_image_mb: 10,
        };
        let mut first_loader = None;
        store.set_ocr_search_enabled(true);
        for i in 0..7u8 {
            let mut img = RgbaImage::new(16, 16);
            for p in img.pixels_mut() {
                *p = image::Rgba([i * 30, 100, 200, 255]);
            }
            let mut png = Vec::new();
            img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                .unwrap();
            store
                .record_image_png(png, Some("Preview".into()), None, limits)
                .unwrap();
            if i == 0 {
                first_loader = store.image_loader(&store.history()[0].id);
                assert!(store.set_ocr_text(first_loader.as_ref().unwrap().id(), "evicted".into()));
            }
        }
        assert!(store.search_history("evicted", "all").is_empty());
        assert!(!store.is_current_image(&first_loader.unwrap()));
        let img_count = store
            .history()
            .iter()
            .filter(|e| e.kind == ClipboardKind::Image)
            .count();
        assert_eq!(img_count, 5);
        let first_id = store.history()[0].id.clone();
        let loader = store.image_loader(&first_id).unwrap();
        let png = store.read_image_png(&first_id).unwrap();
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        assert_eq!(
            loader.read_image_data_url().unwrap(),
            format!("data:image/png;base64,{encoded}")
        );
        assert!(store.read_thumb_data_url(&first_id).is_some());
        assert!(store.read_image_rgba(&first_id).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
