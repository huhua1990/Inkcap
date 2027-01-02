pub mod canvas;
pub mod editor;
pub mod exporter;
pub mod font;
pub mod icons;
pub mod overlay;
pub mod thumbnail;

pub use canvas::rgba_to_softbuffer_u32;
pub use editor::{
    export_editor_rgba, render_editor_window, EditorHitTarget, EditorLayout, EditorRenderState,
    EditorTheme,
};
pub use exporter::{encode_image_with_options, encode_png, export_selection_rgba, ExportError};
pub use font::TextRenderer;
pub use icons::{draw_icon, IconKind};
pub use overlay::{
    render_overlay_frame, render_overlay_frame_for, render_overlay_into, render_pin_text_card, HudHitTarget, HudLayout,
    OverlayPurpose, RecordOverlayOptions,
};
pub use thumbnail::{render_thumbnail_card, ThumbnailHit, ThumbnailLayout, THUMB_H, THUMB_W};

#[cfg(test)]
mod tests {
    use super::*;
    use inkcap_core::{
        Annotation, DisplayFrame, MmapFrameBuffer, Point, Rect, SaveFormat, SceneGraph,
        StrokeSize, ToolKind, ToolStyleMemory, PRESET_COLORS,
    };

    #[test]
    fn export_applies_physical_scale_and_annotations() {
        let pw = 200u32;
        let ph = 120u32;
        let raw = vec![30u8; (pw * ph * 4) as usize];
        let buffer = MmapFrameBuffer::from_rgba(pw, ph, 2.0, &raw).unwrap();
        let display = DisplayFrame {
            id: 1,
            name: "Retina".into(),
            logical_rect: Rect::new(0.0, 0.0, 100.0, 60.0),
            physical_width: pw,
            physical_height: ph,
            scale_factor: 2.0,
            buffer,
        };
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Rect {
            rect: Rect::new(20.0, 15.0, 40.0, 25.0),
            color: PRESET_COLORS[0],
            size: StrokeSize::Medium,
            radius: 2.0,
        });
        let text = TextRenderer::load_system();
        let (rgba, w, h) = export_selection_rgba(&display, Rect::new(10.0, 10.0, 60.0, 40.0), &scene, &text);
        assert_eq!((w, h), (120, 80));
        let changed = rgba.chunks_exact(4).any(|px| px[0] > 180 && px[1] < 100);
        assert!(changed);
        let (png, ext, ow, oh) = encode_image_with_options(&rgba, w, h, 2.0, SaveFormat::Png, true).unwrap();
        assert_eq!((ext, ow, oh), ("png", 60, 40));
        assert!(png.starts_with(&[137, 80, 78, 71]));
    }

    #[test]
    fn editor_layout_hit_test_and_light_dark_render() {
        let base = vec![240u8; (320 * 200 * 4) as usize];
        let scene = SceneGraph::new();
        let styles = ToolStyleMemory::default();
        let text = TextRenderer::load_system();

        for dark in [false, true] {
            let state = EditorRenderState {
                win_w: 840.0,
                win_h: 520.0,
                scale_factor: 1.0,
                base_rgba: &base,
                img_w: 320,
                img_h: 200,
                img_logical_w: 320.0,
                img_logical_h: 200.0,
                zoom: 1.0,
                hovered_color: Some([248, 249, 250, 255]),
                color_copy_format: inkcap_core::ColorCopyFormat::Hex,
                scene: &scene,
                image_undo: false,
                image_redo: false,
                draft: None,
                active_tool: Some(ToolKind::Shape),
                styles: &styles,
                ai_menu_open: false,
                presets: &[],
                text_input: None,
                cursor: Point::new(400.0, 200.0),
                dark_mode: dark,
            };
            let (rgba, layout) = render_editor_window(&state, &text);
            assert_eq!(rgba.len(), 840 * 520 * 4);
            assert_eq!(layout.subbar_height, EditorLayout::SUBBAR_H);
            let copy_rect = layout
                .items
                .iter()
                .find(|i| i.target == EditorHitTarget::CopyDone)
                .unwrap()
                .rect;
            assert_eq!(
                layout.hit_test(Point::new(copy_rect.x + 5.0, copy_rect.y + 5.0)),
                Some(EditorHitTarget::CopyDone)
            );
            // Ensure no two top-toolbar items (including Redo and ColorReadout) overlap
            let tb_items: Vec<_> = layout
                .items
                .iter()
                .filter(|i| i.rect.y < EditorLayout::TOOLBAR_H)
                .collect();
            for i in 0..tb_items.len() {
                for j in (i + 1)..tb_items.len() {
                    assert!(
                        tb_items[i].rect.intersect(tb_items[j].rect).is_none(),
                        "toolbar items {:?} and {:?} overlap",
                        tb_items[i].target,
                        tb_items[j].target
                    );
                }
            }
        }
    }

    #[test]
    fn thumbnail_card_render_and_hit_test() {
        let raw = vec![200u8; (160 * 100 * 4) as usize];
        let (buf, layout) = render_thumbnail_card(&raw, 160, 100, 1.0, Point::new(0.0, 0.0), false);
        assert_eq!(buf.len(), (THUMB_W * THUMB_H * 4.0) as usize);
        let edit_r = layout.items.iter().find(|i| i.hit == ThumbnailHit::Edit).unwrap().rect;
        assert_eq!(
            layout.hit_test(Point::new(edit_r.x + 10.0, edit_r.y + 10.0)),
            Some(ThumbnailHit::Edit)
        );
    }

    #[test]
    fn record_overlay_hud_layout_non_overlapping() {
        let mut sm = inkcap_core::CaptureStateMachine::new(
            Rect::new(0.0, 0.0, 1440.0, 900.0),
            Some(Rect::new(200.0, 150.0, 800.0, 500.0)),
        );
        let text = TextRenderer::load_system();
        let purpose = OverlayPurpose::Record(RecordOverlayOptions {
            sys_audio: false,
            mic: false,
            format_gif: false,
            retina_2x: false,
        });
        let layout = HudLayout::compute_for(&sm, purpose, &text);
        assert!(layout.items.iter().any(|i| i.target == HudHitTarget::RecordStart));
        assert!(layout.items.iter().any(|i| i.target == HudHitTarget::RecordFullscreen));
        for i in 0..layout.items.len() {
            for j in (i + 1)..layout.items.len() {
                assert!(
                    layout.items[i].rect.intersect(layout.items[j].rect).is_none(),
                    "record hud items {i} and {j} overlap"
                );
            }
        }

        // Selecting mode exposes top fullscreen button
        sm.mode = inkcap_core::CaptureMode::Selecting;
        sm.selection = None;
        let sel_layout = HudLayout::compute_for(&sm, purpose, &text);
        assert_eq!(sel_layout.items.len(), 1);
        assert_eq!(sel_layout.items[0].target, HudHitTarget::RecordFullscreen);
    }
}
