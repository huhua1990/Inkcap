pub mod annotation;
pub mod config;
pub mod geometry;
pub mod history;
pub mod mmap_buf;
pub mod state;

pub use annotation::{
    Annotation, PenSubTool, PrivacySubTool, SceneGraph, ShapeSubTool, StrokeSize, ToolKind,
    ToolStyle, ToolStyleMemory, PRESET_COLORS,
};
pub use config::{
    format_hotkey_display, AfterCropMode, AiConfig, AiPreset, AiProviderConfig, AppConfig,
    ColorCopyFormat, GeneralConfig, HotkeyConfig, ProviderKind, RecordingCodec, RecordingConfig,
    RecordingQuality, SaveFormat,
};
#[cfg(feature = "clipboard")]
pub use config::ClipboardConfig;
#[cfg(feature = "lan-share")]
pub use config::LanShareConfig;
pub use geometry::{find_window_snap, find_window_snap_rect, Point, Rect, ResizeHandle, WindowRect};
pub use history::{HistoryEntry, MemoryHistory};
pub use mmap_buf::{DisplayFrame, MmapFrameBuffer};
pub use state::{CaptureAction, CaptureMode, CaptureStateMachine};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmap_buffer_alloc_and_pixel_read() {
        let mut rgba = vec![0u8; 4 * 2 * 4];
        rgba[0..4].copy_from_slice(&[12, 34, 56, 255]);
        let buf = MmapFrameBuffer::from_rgba(4, 2, 2.0, &rgba).expect("mmap alloc");
        assert!(buf.is_mmap_backed() || cfg!(all(not(unix), not(windows))));
        assert_eq!(buf.pixel_at(0, 0), Some([12, 34, 56, 255]));
        assert_eq!(buf.pixel_at(4, 0), None);
    }

    #[test]
    fn spanning_window_snaps_in_each_monitors_own_coordinates() {
        let windows = [WindowRect {
            id: 7,
            title: String::new(),
            app_name: String::new(),
            rect: Rect::new(-300.0, 150.0, 450.0, 300.0),
        }];
        let left = geometry::find_window_snap_scaled(
            &windows,
            Point::new(-100.0, 150.0),
            Rect::new(-1280.0, 0.0, 1280.0, 720.0),
            1.5,
        );
        assert_eq!(left, Some((7, Rect::new(1080.0, 100.0, 200.0, 200.0))));
        let right = find_window_snap(
            &windows,
            Point::new(120.0, 200.0),
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
        );
        assert_eq!(right, Some((7, Rect::new(0.0, 150.0, 150.0, 300.0))));
    }

    #[test]
    fn selection_resize_and_window_snap() {
        let bounds = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let windows = vec![
            WindowRect {
                id: 1,
                title: "Top".into(),
                app_name: "IDE".into(),
                rect: Rect::new(200.0, 100.0, 400.0, 300.0),
            },
            WindowRect {
                id: 2,
                title: "Back".into(),
                app_name: "Browser".into(),
                rect: Rect::new(100.0, 50.0, 900.0, 600.0),
            },
        ];
        let snap = find_window_snap_rect(&windows, Point::new(250.0, 150.0), bounds).unwrap();
        assert_eq!(snap, Rect::new(200.0, 100.0, 400.0, 300.0));

        let resized = snap.resize_with_handle(ResizeHandle::SE, Point::new(700.0, 500.0), 20.0);
        assert_eq!(resized, Rect::new(200.0, 100.0, 500.0, 400.0));
    }

    #[test]
    fn scene_graph_undo_redo_and_step_counter() {
        let mut scene = SceneGraph::new();
        assert_eq!(scene.next_step_number(), 1);
        scene.push(Annotation::Step {
            center: Point::new(10.0, 10.0),
            number: scene.next_step_number(),
            color: PRESET_COLORS[0],
            size: StrokeSize::Medium,
        });
        assert_eq!(scene.next_step_number(), 2);
        assert!(scene.undo());
        assert_eq!(scene.next_step_number(), 1);
        assert!(scene.redo());
        assert_eq!(scene.len_for_test(), 1);
    }

    #[test]
    fn state_machine_progressive_right_click_unwind() {
        let bounds = Rect::new(0.0, 0.0, 1000.0, 700.0);
        let mut sm = CaptureStateMachine::new(bounds, None);
        assert_eq!(sm.mode, CaptureMode::Selecting);

        sm.on_pointer_down(Point::new(100.0, 100.0));
        sm.on_pointer_move(Point::new(400.0, 300.0));
        sm.on_pointer_up();
        assert_eq!(sm.mode, CaptureMode::Editing);
        assert!(sm.selection.is_some());

        sm.select_tool(ToolKind::Arrow);
        assert_eq!(sm.active_tool, Some(ToolKind::Arrow));

        // 1st right click exits drawing tool
        assert_eq!(sm.on_right_click(), CaptureAction::Redraw);
        assert_eq!(sm.active_tool, None);
        assert!(sm.selection.is_some());

        // 2nd right click clears selection back to Selecting
        assert_eq!(sm.on_right_click(), CaptureAction::Redraw);
        assert!(sm.selection.is_none());
        assert_eq!(sm.mode, CaptureMode::Selecting);

        // 3rd right click cancels and exits
        assert_eq!(sm.on_right_click(), CaptureAction::Cancel);
    }

    #[test]
    fn config_filename_template() {
        let mut cfg = AppConfig::default();
        let name = cfg.render_filename_with_timestamp("2026-12-28", "18-57-33", 1920, 1080, "png", 3);
        assert_eq!(name, "SCR-20261228-185733.png");
        cfg.general.filename_template = "Inkcap_{date}_{time}_{w}x{h}".to_string();
        assert_eq!(
            cfg.render_filename_with_timestamp("2026-12-28", "18-57-33", 1920, 1080, "png", 3),
            "Inkcap_2026-12-28_18-57-33_1920x1080.png"
        );
        let disp = format_hotkey_display("Alt+Super+A");
        if cfg!(target_os = "macos") {
            assert_eq!(disp, "⌥⌘A");
        }
        assert_eq!(format_hotkey_display(""), "未绑定");
    }

    #[test]
    fn memory_history_bounds_and_clear() {
        let mut hist = MemoryHistory::new(10);
        for i in 0..15 {
            hist.push(format!("shot-{i}"), 100, 100, vec![0; 16]);
        }
        assert_eq!(hist.len(), 10);
        assert_eq!(hist.iter().next().unwrap().title, "shot-14");
        hist.clear();
        assert!(hist.is_empty());
    }

    #[test]
    fn recording_config_defaults_and_legacy_toml_compat() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.recording.default_format, "mp4");
        assert_eq!(cfg.recording.codec, RecordingCodec::Hevc);
        assert_eq!(cfg.recording.quality, RecordingQuality::Balanced);
        assert!(!cfg.recording.capture_system_audio);
        assert!(!cfg.recording.capture_microphone);
        assert!(!cfg.recording.retina_2x);
        assert!(cfg.recording.countdown);
        assert!(cfg.recording.copy_after_save);
        assert!(cfg.recording.show_cursor);

        let legacy = r#"
default_format = "gif"
fps = 24
capture_system_audio = true
capture_microphone = false
"#;
        let parsed: RecordingConfig = toml::from_str(legacy).expect("parse legacy recording config");
        assert_eq!(parsed.default_format, "gif");
        assert_eq!(parsed.fps, 24);
        assert!(parsed.capture_system_audio);
        assert_eq!(parsed.codec, RecordingCodec::Hevc);
        assert_eq!(parsed.quality, RecordingQuality::Balanced);
        assert!(!parsed.retina_2x);
        assert!(parsed.countdown);
        assert!(parsed.copy_after_save);
        assert!(parsed.show_cursor);
    }

    #[test]
    fn ai_providers_normalized_to_three_protocols() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.ai.providers.len(), 3);
        assert_eq!(cfg.ai.providers[0].label, "本地服务");
        assert_eq!(cfg.ai.providers[1].label, "OpenAI 兼容");
        assert_eq!(cfg.ai.providers[2].label, "Anthropic 兼容");

        cfg.ai.active_provider = "gemini_cloud".to_string();
        cfg.ai.providers = vec![
            AiProviderConfig {
                id: "ollama_local".to_string(),
                kind: ProviderKind::OpenaiCompat,
                label: "Ollama (本地)".to_string(),
                is_local: true,
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                model: "qwen2.5-vl:7b".to_string(),
            },
            AiProviderConfig {
                id: "openai_compat".to_string(),
                kind: ProviderKind::OpenaiCompat,
                label: "OpenAI 兼容".to_string(),
                is_local: false,
                base_url: "https://api.openai.com/v1".to_string(),
                model: "gpt-4o-mini".to_string(),
            },
            AiProviderConfig {
                id: "gemini_cloud".to_string(),
                kind: ProviderKind::Gemini,
                label: "Gemini 2.5 Flash".to_string(),
                is_local: false,
                base_url: "https://generativelanguage.googleapis.com/v1beta".to_string(),
                model: "gemini-2.5-flash".to_string(),
            },
            AiProviderConfig {
                id: "claude_cloud".to_string(),
                kind: ProviderKind::Anthropic,
                label: "Claude 3.7 Sonnet".to_string(),
                is_local: false,
                base_url: "https://api.anthropic.com".to_string(),
                model: "claude-3-7-sonnet-latest".to_string(),
            },
        ];
        cfg.normalize_ai_providers();
        assert_eq!(cfg.ai.providers.len(), 3);
        assert_eq!(cfg.ai.active_provider, "openai_compat");
        assert_eq!(cfg.ai.providers[0].label, "本地服务");
        assert_eq!(cfg.ai.providers[2].id, "claude_cloud");
        assert_eq!(cfg.ai.providers[2].label, "Anthropic 兼容");
    }

    #[test]
    fn clipboard_config_bidirectional_toml_compat() {
        let base_cfg = AppConfig::default();
        let mut toml_str = toml::to_string_pretty(&base_cfg).expect("serialize base");
        if !toml_str.contains("[clipboard]") {
            toml_str.push_str(
                "\n[clipboard]\nenabled = false\nhotkey = \"Alt+V\"\nmax_history = 120\nmax_images = 15\nmax_image_mb = 5\nsnippet_auto_expand = false\npanel_idle_ttl_secs = 15\n",
            );
        }
        let parsed: AppConfig = toml::from_str(&toml_str).expect("deserialize with [clipboard]");
        assert_eq!(parsed.general.save_dir, base_cfg.general.save_dir);
        #[cfg(feature = "clipboard")]
        {
            assert!(parsed.clipboard.max_history >= 20);
        }
    }

    #[cfg(feature = "clipboard")]
    #[test]
    fn clipboard_config_defaults_when_missing_in_toml() {
        let mut cfg = AppConfig::default();
        cfg.clipboard.max_history = 99;
        let mut val: toml::Value = toml::Value::try_from(&cfg).expect("to value");
        if let Some(tbl) = val.as_table_mut() {
            tbl.remove("clipboard");
        }
        let s = toml::to_string(&val).expect("serialize without clipboard");
        let parsed: AppConfig = toml::from_str(&s).expect("parse legacy config");
        assert!(parsed.clipboard.enabled);
        assert_eq!(parsed.clipboard.max_history, 200);
        assert_eq!(parsed.clipboard.max_images, 30);
        assert_eq!(parsed.clipboard.max_image_mb, 10);
        assert!(parsed.clipboard.snippet_auto_expand);
        assert_eq!(parsed.clipboard.panel_idle_ttl_secs, 20);
    }

    trait SceneLen {
        fn len_for_test(&self) -> usize;
    }
    impl SceneLen for SceneGraph {
        fn len_for_test(&self) -> usize {
            self.items().len()
        }
    }
}
