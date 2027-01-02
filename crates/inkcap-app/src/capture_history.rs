use inkcap_core::{MemoryHistory, Point, Rect, SceneGraph};
use inkcap_render::exporter::flatten_privacy;
use tao::window::WindowId;

use crate::{OverlaySession, Screenshot, ShottrEditorSession};

pub type Layers = (Screenshot, SceneGraph);

pub fn editor_base(editor: &ShottrEditorSession, product: &Screenshot) -> Option<Layers> {
    // A 1x or JPEG export may differ from the source even with no objects.
    if editor.scene.is_empty() && std::sync::Arc::ptr_eq(&editor.base_rgba, &product.rgba) {
        return None;
    }
    let base = Screenshot::new(
        editor.base_rgba.clone(),
        editor.img_w,
        editor.img_h,
        editor.image_scale,
    );
    Some(flatten_privacy(&base, &editor.scene))
}

pub fn record_editor(history: &mut MemoryHistory, editor: &ShottrEditorSession, image: Screenshot) {
    let editable = editor_base(editor, &image);
    history.push_capture("编辑截图", image, editable);
}

#[derive(Default)]
pub struct Selection {
    pub force_editor: bool,
    pub original: Option<Screenshot>,
    pub scene: SceneGraph,
}

impl Selection {
    // Called after the overlay has committed its text and exported the product.
    // A live editor inherits undo, but a pending save leaves the overlay intact.
    pub fn take(overlay: &mut OverlaySession, rect: Rect, force_editor: bool) -> Self {
        let display = &mut overlay.displays[overlay.active_display];
        let scene = std::mem::take(&mut display.state.scene);
        Self::from_frame(&display.frame, rect, scene, force_editor)
    }

    fn from_frame(
        frame: &inkcap_core::DisplayFrame,
        rect: Rect,
        mut scene: SceneGraph,
        force_editor: bool,
    ) -> Self {
        let scale = frame.scale_factor;
        let (x, y, _, _) = rect.to_physical(scale);
        scene.rebase(Point::new(x as f64 / scale, y as f64 / scale));
        let original = (!scene.is_empty()).then(|| {
            let (rgba, w, h) = frame.crop_logical_rgba(rect);
            Screenshot::new(rgba, w, h, scale)
        });
        Self {
            force_editor,
            original,
            scene,
        }
    }

    pub fn editable(&self) -> Option<Layers> {
        let base = self.original.as_ref()?;
        let bounds = Rect::new(
            0.,
            0.,
            base.width as f64 / base.scale,
            base.height as f64 / base.scale,
        );
        let visible = self.scene.transformed(bounds, 1., 0);
        Some(flatten_privacy(base, &visible))
    }
}

pub fn selection(overlay: &OverlaySession, rect: Rect) -> Option<Layers> {
    let display = &overlay.displays[overlay.active_display];
    Selection::from_frame(&display.frame, rect, display.state.scene.snapshot(), false).editable()
}

#[derive(Default)]
pub struct Navigation {
    // A history window can be replaced only until the first editing input.
    current: Option<(WindowId, u64)>,
}

impl Navigation {
    pub fn opened(&mut self, window: WindowId, id: Option<u64>) {
        self.current = id.map(|id| (window, id));
    }

    pub fn reset(&mut self) {
        self.current = None;
    }

    pub fn browsing(&self, window: WindowId) -> bool {
        self.current.is_some_and(|(id, _)| id == window)
    }

    pub fn target(
        &self,
        history: &MemoryHistory,
        window: Option<WindowId>,
        previous: bool,
    ) -> Result<inkcap_core::HistoryEntry, &'static str> {
        let current = match window {
            Some(window) => {
                let (_, id) = self
                    .current
                    .filter(|(id, _)| *id == window)
                    .ok_or("请先完成当前图片的编辑")?;
                if history.get(id).is_none() {
                    return Err("当前截图已移出历史");
                }
                Some(id)
            }
            None => None,
        };
        history
            .adjacent(current, previous)
            .cloned()
            .ok_or(if previous {
                "已是最早一张"
            } else {
                "已是最新一张"
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkcap_core::{Annotation, DisplayFrame, MmapFrameBuffer, StrokeSize};

    #[test]
    fn fractional_selection_bakes_masks_and_rebases_editable_objects() {
        let pixels = [7, 13, 42, 255].repeat(32 * 32);
        let frame = DisplayFrame {
            id: 1,
            name: "test".into(),
            logical_rect: Rect::new(0., 0., 16., 16.),
            physical_width: 32,
            physical_height: 32,
            scale_factor: 2.,
            buffer: MmapFrameBuffer::from_rgba(32, 32, 2., &pixels).unwrap(),
        };
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Solid {
            rect: Rect::new(1.5, 2., 1., 1.),
        });
        scene.push(Annotation::Text {
            pos: Point::new(5., 5.),
            text: "editable".into(),
            color: [255; 4],
            size: StrokeSize::Medium,
        });
        scene.push(Annotation::Text {
            pos: Point::new(15., 15.),
            text: "outside".into(),
            color: [255; 4],
            size: StrokeSize::Medium,
        });
        let selection = Selection::from_frame(&frame, Rect::new(1.3, 2.1, 8., 8.), scene, true);
        assert!(selection.scene.can_undo());
        let mut history = MemoryHistory::new(1);
        let product = Screenshot::new(vec![17; 16 * 16 * 4], 16, 16, 2.);
        let id = history.push_capture("test", product.clone(), selection.editable());
        let entry = history.get(id).unwrap();
        let (base, restored) = entry.edit().unwrap();
        assert_eq!(&base.rgba[..4], &[0, 0, 0, 255]);
        assert_eq!(&base.rgba[8..12], &[7, 13, 42, 255]);
        assert_eq!(entry.rgba().unwrap(), product.rgba);
        assert!(!restored.can_undo());
        assert!(
            matches!(restored.items(), [Annotation::Text { pos, .. }] if *pos == Point::new(3.5, 3.))
        );
    }
}
