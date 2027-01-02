use super::*;
use crate::product::{Crop, Editable, Format, Product, Settings};
use crate::{AppEvent, Screenshot};
use inkcap_core::AppConfig;
use inkcap_render::editor::EditorTheme;
use tao::event_loop::EventLoopProxy;
use tokio_util::sync::CancellationToken;

pub(super) const HEIGHT: f64 = 80.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Reset,
    Width,
    Height,
    Png,
    Jpeg,
    Limit,
    Preview,
    Apply,
    Save,
    Cancel,
    Reduce,
}

use Control::*;

#[derive(Default)]
pub(super) struct Processing {
    pub panel: Option<Panel>,
    output: Output,
    history: History,
}

#[derive(Default)]
struct Output {
    format: Option<Format>,
    applied: Option<Product>,
    cached: Option<(u64, Product)>,
}

impl Processing {
    fn current(&self, scene: &SceneGraph) -> Option<&Product> {
        // Selection changes and undo can return to the exact applied pixels.
        if let Some(product) = &self.output.applied {
            if product
                .editable
                .as_ref()
                .is_some_and(|e| e.scene.items() == scene.items())
            {
                return Some(product);
            }
        }
        self.output
            .cached
            .as_ref()
            .filter(|(revision, _)| *revision == scene.revision())
            .map(|(_, p)| p)
    }

    fn for_delivery(&self, scene: &SceneGraph, config: &AppConfig) -> Option<&Product> {
        self.current(scene).filter(|product| {
            product.defaults.is_none()
                || product.defaults
                    == Some((
                        config.general.save_format,
                        config.general.downscale_retina_1x,
                    ))
        })
    }

    pub(super) fn applied_pixels(&self, scene: &SceneGraph) -> Option<&Screenshot> {
        self.current(scene)
            .filter(|p| p.format.is_some())
            .map(|p| &p.image)
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }
}

struct Snapshot {
    source: Screenshot,
    scene: SceneGraph,
    output: Output,
    zoom: f64,
    pan: Point,
    annotations_to_redo: usize,
}

impl Snapshot {
    fn retained_bytes(&self) -> usize {
        let mut bytes = self.source.rgba.capacity() + self.scene.retained_bytes();
        for product in self
            .output
            .applied
            .iter()
            .chain(self.output.cached.iter().map(|(_, p)| p))
        {
            bytes += product.file.bytes.capacity();
            if !Arc::ptr_eq(&self.source.rgba, &product.image.rgba) {
                bytes += product.image.rgba.capacity();
            }
            if let Some(editable) = &product.editable {
                bytes += editable.scene.retained_bytes();
                if !Arc::ptr_eq(&self.source.rgba, &editable.source.rgba) {
                    bytes += editable.source.rgba.capacity();
                }
            }
        }
        bytes
    }
}

// A processing step separates two independent annotation histories. Only
// replay annotation edits undone since crossing that step, never an older fork.
#[derive(Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    boundary: Option<SceneGraph>,
    forked: std::cell::Cell<bool>,
    annotations_to_redo: usize,
}

impl History {
    const MAX_SNAPSHOTS: usize = 4;
    const BUDGET: usize = 128 * 1024 * 1024;

    fn branched(&self, scene: &SceneGraph) -> bool {
        if self.forked.get() {
            return true;
        }
        if self.annotations_to_redo > 0 {
            return !scene.can_redo();
        }
        self.boundary
            .as_ref()
            .is_some_and(|b| b.items() != scene.items())
    }

    fn clear_redo(&mut self) {
        self.forked.set(false);
        self.boundary = None;
        self.annotations_to_redo = 0;
        self.redo.clear();
    }

    fn can_redo(&self, scene: &SceneGraph) -> bool {
        // A subsequent edit can recreate the same objects. Once the editor
        // observes a committed fork, equality must never revive the old branch.
        if self.branched(scene) {
            self.forked.set(true);
            return false;
        }
        self.annotations_to_redo > 0 || !self.redo.is_empty()
    }

    fn record(&mut self, snapshot: Snapshot) {
        self.clear_redo();
        self.undo.push(snapshot);
        self.trim(true);
    }

    fn trim(&mut self, forward: bool) {
        // Both directions share one budget. Keep the nearest inverse even
        // when a single large document exceeds the byte limit.
        let mut count = self.undo.len() + self.redo.len();
        let mut bytes = self
            .undo
            .iter()
            .chain(&self.redo)
            .map(Snapshot::retained_bytes)
            .sum::<usize>()
            + self.boundary.as_ref().map_or(0, SceneGraph::retained_bytes);
        while count > 1 && (count > Self::MAX_SNAPSHOTS || bytes > Self::BUDGET) {
            let removed = if !self.undo.is_empty() && (!forward || self.redo.is_empty()) {
                self.undo.remove(0)
            } else {
                let snapshot = self.redo.remove(0);
                if self.redo.is_empty() {
                    bytes -= self
                        .boundary
                        .take()
                        .map_or(0, |scene| scene.retained_bytes());
                }
                snapshot
            };
            bytes -= removed.retained_bytes();
            count -= 1;
        }
    }

    fn step(&mut self, scene: &mut SceneGraph, forward: bool) -> Option<Snapshot> {
        if self.branched(scene) {
            self.clear_redo();
        }
        if forward {
            if self.annotations_to_redo > 0 {
                if scene.redo() {
                    self.annotations_to_redo -= 1;
                    if self.annotations_to_redo == 0 && !self.redo.is_empty() {
                        self.boundary = Some(scene.snapshot());
                        self.trim(true);
                    }
                }
                return None;
            }
            self.redo.pop()
        } else if scene.undo() {
            self.boundary = None;
            self.annotations_to_redo += 1;
            None
        } else {
            self.undo.pop()
        }
    }

    fn crossed(&mut self, previous: Snapshot, restored: &Snapshot, forward: bool) {
        if forward {
            self.undo.push(previous);
            self.annotations_to_redo = restored.annotations_to_redo;
        } else {
            self.annotations_to_redo = 0;
            self.redo.push(previous);
        }
        self.boundary = (!self.redo.is_empty() && self.annotations_to_redo == 0)
            .then(|| restored.scene.snapshot());
        self.trim(forward);
    }
}

pub(super) struct Panel {
    crop: Crop,
    size: (u32, u32),
    jpeg: bool,
    kb: u32,
    focus: Option<Control>,
    input: String,
    pub(super) start: Option<(u32, u32)>,
    pub preview: Option<Product>,
    pending: Option<(CancellationToken, u64)>,
    delivery: Option<EditorAction>,
    error: String,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.invalidate();
    }
}

fn full(w: u32, h: u32) -> Crop {
    Crop { x: 0, y: 0, w, h }
}

fn proportional(crop: Crop, field: Control, value: u32) -> (u32, u32) {
    let ratio = crop.w as f64 / crop.h as f64;
    if field == Width {
        (value, (value as f64 / ratio).round().max(1.0) as u32)
    } else {
        ((value as f64 * ratio).round().max(1.0) as u32, value)
    }
}

fn pixel(layout: &EditorLayout, pt: Point, scale: f64, w: u32, h: u32) -> (u32, u32) {
    let p = layout.window_to_image(pt);
    (
        (p.x * scale).round().clamp(0., w as f64) as u32,
        (p.y * scale).round().clamp(0., h as f64) as u32,
    )
}

impl Panel {
    fn new(w: u32, h: u32, format: Option<Format>) -> Self {
        let limit = match format {
            Some(Format::Jpeg(bytes)) => Some((bytes / 1000) as u32),
            _ => None,
        };
        Self {
            crop: full(w, h),
            size: (w, h),
            jpeg: limit.is_some(),
            kb: limit.unwrap_or(500),
            focus: None,
            input: String::new(),
            start: None,
            preview: None,
            pending: None,
            delivery: None,
            error: String::new(),
        }
    }

    fn invalidate(&mut self) {
        if let Some((request, _)) = self.pending.take() {
            request.cancel();
        }
        self.preview = None;
        self.delivery = None;
        self.error.clear();
    }

    fn complete_request(&mut self, scene: &SceneGraph) -> Option<u64> {
        let (token, revision) = self.pending.take()?;
        if token.is_cancelled() || revision != scene.revision() {
            self.invalidate();
            return None;
        }
        Some(revision)
    }

    fn settings(&self) -> Settings {
        Settings {
            crop: self.crop,
            size: self.size,
            format: if self.jpeg {
                Format::Jpeg(self.kb as usize * 1000)
            } else {
                Format::Png
            },
        }
    }

    fn select(&mut self, end: (u32, u32)) {
        let Some((x, y)) = self.start else { return };
        let (w, h) = (x.abs_diff(end.0), y.abs_diff(end.1));
        if w > 0 && h > 0 {
            self.invalidate();
            self.crop = Crop {
                x: x.min(end.0),
                y: y.min(end.1),
                w,
                h,
            };
            self.size = (w, h);
        }
    }

    pub(super) fn visible(&self) -> bool {
        self.delivery.is_none() || self.pending.is_none()
    }

    fn ready(&self) -> bool {
        self.preview.as_ref().is_some_and(Product::fits)
    }

    fn suggested(&self) -> Option<(u32, u32)> {
        let product = self.preview.as_ref()?;
        if product.fits() || self.size == (1, 1) {
            return None;
        }
        let factor = (self.kb as f64 * 1000.0 / product.file.bytes.len() as f64).sqrt() * 0.92;
        let (field, edge) = if self.crop.w >= self.crop.h {
            (Width, self.size.0)
        } else {
            (Height, self.size.1)
        };
        Some(proportional(
            self.crop,
            field,
            (edge as f64 * factor).floor().max(1.) as u32,
        ))
    }

    fn controls(&self) -> Vec<(Control, Rect, String)> {
        let mut items = Vec::new();
        let mut add = |id, x, w, label| {
            items.push((
                id,
                Rect::new(x, EditorLayout::TOOLBAR_H + 7., w, 30.),
                label,
            ))
        };
        let field = |id, label: &str, value: u32| {
            if self.focus == Some(id) {
                format!("{label} {}▏", self.input)
            } else {
                format!("{label} {value}")
            }
        };
        add(Reset, 12., 68., "全图".into());
        add(Width, 86., 90., field(Width, "宽", self.size.0));
        add(Height, 182., 90., field(Height, "高", self.size.1));
        add(Png, 282., 52., "PNG".into());
        add(Jpeg, 338., 56., "JPEG".into());
        if self.jpeg {
            add(Limit, 400., 124., field(Limit, "KB", self.kb));
        }
        add(
            Preview,
            534.,
            64.,
            if self.preview.is_some() {
                "返回裁剪"
            } else {
                "预览"
            }
            .into(),
        );
        add(Apply, 604., 88., "应用并编辑".into());
        add(Save, 698., 74., "另存副本".into());
        add(Cancel, 778., 64., "取消".into());
        if let Some((w, h)) = self.suggested() {
            items.push((
                Reduce,
                Rect::new(610., EditorLayout::TOOLBAR_H + 43., 232., 29.),
                format!("确认缩小至 {w}×{h} 并重试"),
            ));
        }
        items
    }

    fn status(&self) -> String {
        if !self.error.is_empty() {
            return self.error.chars().take(52).collect();
        }
        if self.pending.is_some() {
            return "正在处理图片…   Esc 取消".into();
        }
        let format = if self.jpeg {
            format!("JPEG 白底 · 上限 {} 字节", self.kb as usize * 1000)
        } else {
            "PNG 无损".into()
        };
        if let Some(p) = &self.preview {
            let state = if p.fits() {
                "预览"
            } else {
                "超限，请调大目标或缩小"
            };
            format!(
                "{state}   {}×{} px   {format}   实际 {} 字节",
                p.image.width,
                p.image.height,
                p.file.bytes.len()
            )
        } else {
            format!(
                "拖动框选裁剪区域   {}×{} px   ·   等比缩放   ·   {format}",
                self.crop.w, self.crop.h
            )
        }
    }

    pub(super) fn draw(
        &self,
        buf: &mut [u8],
        state: &EditorRenderState<'_>,
        layout: &EditorLayout,
        text: &TextRenderer,
        scale: f64,
    ) {
        let sf = state.scale_factor;
        let px = |v: f64| (v * sf).round() as usize;
        let (w, h) = (px(state.win_w), px(state.win_h));
        let theme = EditorTheme::for_dark_mode(state.dark_mode);
        let top = EditorLayout::TOOLBAR_H;
        let fill = |buf: &mut [u8], rect: Rect, color: [u8; 4]| {
            for y in px(rect.y)..px(rect.y + rect.h).min(h) {
                let left = px(rect.x).min(w);
                let right = px(rect.x + rect.w).min(w);
                for p in buf[(y * w + left) * 4..(y * w + right) * 4].chunks_exact_mut(4) {
                    p.copy_from_slice(&color);
                }
            }
        };
        if self.preview.is_none() {
            let ratio = layout.display_scale / scale;
            let x = layout.image_rect.x + self.crop.x as f64 * ratio;
            let y = layout.image_rect.y + self.crop.y as f64 * ratio;
            let cw = self.crop.w as f64 * ratio;
            let ch = self.crop.h as f64 * ratio;
            for edge in [
                Rect::new(x, y, cw, 2.),
                Rect::new(x, y + ch - 2., cw, 2.),
                Rect::new(x, y, 2., ch),
                Rect::new(x + cw - 2., y, 2., ch),
            ] {
                fill(buf, edge, theme.accent);
            }
        }
        fill(
            buf,
            Rect::new(0., top, state.win_w, HEIGHT),
            theme.subbar_bg,
        );
        for (id, rect, label) in self.controls() {
            let active = self.focus == Some(id)
                || matches!((id, self.jpeg), (Png, false) | (Jpeg, true))
                || id == Reduce;
            let disabled = matches!(id, Save | Apply) && !self.ready();
            let bg = if active {
                theme.accent
            } else if rect.contains(state.cursor) && !disabled {
                theme.hover_bg
            } else {
                theme.card_bg
            };
            let fg = if disabled {
                theme.muted
            } else if active {
                [255; 4]
            } else {
                theme.text
            };
            fill(buf, rect, bg);
            let font = 12. * sf as f32;
            let x = ((rect.x + rect.w / 2.) * sf) as f32 - text.measure_width(&label, font) / 2.;
            text.draw_text_vcentered_rgba(
                buf,
                w as u32,
                h as u32,
                x,
                ((rect.y + rect.h / 2.) * sf) as f32,
                &label,
                font,
                fg,
            );
        }
        text.draw_text_vcentered_rgba(
            buf,
            w as u32,
            h as u32,
            (16. * sf) as f32,
            ((top + 58.) * sf) as f32,
            &self.status(),
            (12. * sf) as f32,
            theme.text,
        );
    }
}

impl ShottrEditorSession {
    fn source(&self) -> Screenshot {
        Screenshot::new(
            self.base_rgba.clone(),
            self.img_w,
            self.img_h,
            self.image_scale,
        )
    }

    pub(super) fn open_panel(&mut self) {
        let format = self.processing.output.format;
        self.processing.panel = Some(Panel::new(self.img_w, self.img_h, format));
        self.window.request_redraw();
    }

    fn replace_source(&mut self, image: Screenshot) {
        self.base_rgba = image.rgba;
        self.img_w = image.width;
        self.img_h = image.height;
        self.image_scale = image.scale;
        self.img_logical_w = self.img_w as f64 / self.image_scale;
        self.img_logical_h = self.img_h as f64 / self.image_scale;
        self.cache = EditorRenderCache::default();
        self.last_label_click = None;
        self.hovered_color = None;
        self.pan = Point::new(0., 0.);
        self.zoom = self.fit_zoom();
        self.update_image_rect(self.viewport());
    }

    fn take_snapshot(&mut self) -> Snapshot {
        let mut snapshot = Snapshot {
            source: self.source(),
            scene: std::mem::take(&mut self.scene),
            output: std::mem::take(&mut self.processing.output),
            zoom: self.zoom,
            pan: self.pan,
            annotations_to_redo: self.processing.history.annotations_to_redo,
        };
        // Keep the exact applied bytes for undo. A superseded delivery
        // cache can never match again because scene revisions only advance.
        if let Some((revision, _)) = &snapshot.output.cached {
            if *revision != snapshot.scene.revision() || snapshot.retained_bytes() > History::BUDGET
            {
                snapshot.output.cached = None;
            }
        }
        snapshot
    }

    fn apply_edit(&mut self, edit: Editable, product: Option<Product>) {
        let format = product
            .as_ref()
            .and_then(|p| p.format)
            .or(self.processing.output.format);
        let previous = self.take_snapshot();
        self.processing.history.record(previous);
        self.processing.panel = None;
        self.processing.output.format = format;
        self.processing.output.applied = product;
        self.scene = edit.scene;
        self.replace_source(edit.source);
        self.window.request_redraw();
    }

    pub(super) fn rotate_image(&mut self, clockwise: bool) {
        if self.processing.panel.is_some() || self.drag.is_some() {
            return;
        }
        self.commit_text_input();
        match crate::product::rotate(&self.source(), &self.scene, clockwise) {
            Ok(edit) => self.apply_edit(edit, None),
            Err(error) => inkcap_platform::show_error(&error),
        }
    }

    pub(super) fn can_redo_processing(&self) -> bool {
        self.drag.is_none() && self.processing.history.can_redo(&self.scene)
    }

    pub(super) fn undo_processing(&mut self) {
        self.history_step(false);
    }

    pub(super) fn redo_processing(&mut self) {
        self.history_step(true);
    }

    fn history_step(&mut self, forward: bool) {
        if self.processing.panel.is_some() || self.drag.is_some() {
            return;
        }
        self.commit_text_input();
        if let Some(snapshot) = self.processing.history.step(&mut self.scene, forward) {
            let previous = self.take_snapshot();
            self.processing
                .history
                .crossed(previous, &snapshot, forward);
            self.scene = snapshot.scene;
            self.processing.output = snapshot.output;
            self.replace_source(snapshot.source);
            self.zoom = snapshot.zoom;
            self.pan = snapshot.pan;
            self.update_image_rect(self.viewport());
        }
        self.window.request_redraw();
    }

    pub(super) fn panel_move(&mut self, pt: Point) -> EditorAction {
        let end = pixel(&self.layout, pt, self.image_scale, self.img_w, self.img_h);
        let panel = self.processing.panel.as_mut().unwrap();
        if panel.start.is_some() {
            panel.select(end);
            return EditorAction::Redraw;
        }
        if pt.y <= EditorLayout::TOOLBAR_H + HEIGHT
            || self.cursor.y <= EditorLayout::TOOLBAR_H + HEIGHT
        {
            EditorAction::Redraw
        } else {
            EditorAction::None
        }
    }

    pub(super) fn panel_down(&mut self, pt: Point) -> EditorAction {
        let panel = self.processing.panel.as_mut().unwrap();
        if !panel.visible() {
            return EditorAction::None;
        }
        if pt.y < EditorLayout::TOOLBAR_H {
            return match self.layout.hit_test(pt) {
                Some(EditorHitTarget::Process) => self.control(Cancel),
                Some(EditorHitTarget::WindowMinimize) => EditorAction::Minimize,
                Some(EditorHitTarget::WindowMaximize) => EditorAction::ToggleMaximize,
                Some(EditorHitTarget::WindowClose) => self.control(Cancel),
                Some(target)
                    if panel.ready()
                        && matches!(
                            target,
                            EditorHitTarget::CopyDone
                                | EditorHitTarget::Ocr
                                | EditorHitTarget::AiToggle
                                | EditorHitTarget::Save
                                | EditorHitTarget::Pin
                        ) =>
                {
                    self.control(Apply);
                    self.handle_target(target)
                }
                #[cfg(feature = "lan-share")]
                Some(EditorHitTarget::Share) if panel.ready() => {
                    self.control(Apply);
                    EditorAction::Share
                }
                _ => EditorAction::None,
            };
        }
        if let Some((id, _, _)) = panel
            .controls()
            .into_iter()
            .find(|(_, r, _)| r.contains(pt))
        {
            return self.control(id);
        }
        panel.focus = None;
        if pt.y > EditorLayout::TOOLBAR_H + HEIGHT
            && panel.preview.is_none()
            && self.layout.image_rect.contains(pt)
        {
            panel.start = Some(pixel(
                &self.layout,
                pt,
                self.image_scale,
                self.img_w,
                self.img_h,
            ));
        }
        EditorAction::Redraw
    }

    pub(super) fn panel_key(&mut self, key: &Key, mods: ModifiersState) -> EditorAction {
        let panel = self.processing.panel.as_mut().unwrap();
        if !panel.visible() && !matches!(key, Key::Escape) {
            return EditorAction::None;
        }
        if mods.control_key() || mods.super_key() {
            if let Key::Character(ch) = key {
                match ch.to_ascii_lowercase().as_str() {
                    "s" => return self.control(Save),
                    "z" => return self.control(Cancel),
                    "c" if panel.ready() => {
                        self.control(Apply);
                        return EditorAction::CopyAndClose;
                    }
                    #[cfg(feature = "lan-share")]
                    "l" if panel.ready() => {
                        self.control(Apply);
                        return EditorAction::Share;
                    }
                    _ => {}
                }
            }
            return EditorAction::None;
        }
        match key {
            Key::Escape => return self.control(Cancel),
            Key::Enter => {
                let id = if panel.ready() { Apply } else { Preview };
                return self.control(id);
            }
            Key::Tab => {
                let id = match panel.focus {
                    Some(Width) => Height,
                    Some(Height) if panel.jpeg => Limit,
                    _ => Width,
                };
                return self.control(id);
            }
            _ => {}
        }
        let Some(field) = panel.focus else {
            return EditorAction::None;
        };
        match key {
            Key::Backspace => {
                panel.input.pop();
            }
            Key::Character(s) if s.chars().all(|c| c.is_ascii_digit()) && panel.input.len() < 6 => {
                panel.input.push_str(s)
            }
            _ => return EditorAction::None,
        }
        panel.invalidate();
        let value = panel.input.parse::<u32>().unwrap_or(0);
        if field == Limit {
            panel.kb = value;
        } else {
            panel.size = proportional(panel.crop, field, value);
        }
        EditorAction::Redraw
    }

    fn control(&mut self, id: Control) -> EditorAction {
        let panel = self.processing.panel.as_mut().unwrap();
        panel.focus = None;
        match id {
            Cancel => {
                self.window.set_cursor_icon(CursorIcon::Default);
                self.processing.panel = None;
                self.cache = EditorRenderCache::default();
            }
            Apply | Save if panel.ready() => {
                let product = panel.preview.take().unwrap();
                let Some(edit) = product.editable.as_deref() else {
                    panel.error = "预览已失效，请重新预览".into();
                    return EditorAction::Redraw;
                };
                self.apply_edit(edit.clone(), Some(product));
                if id == Save {
                    return EditorAction::SaveCopy;
                }
            }
            Apply | Save => panel.error = "请先预览并确认成品符合目标大小".into(),
            Preview if panel.preview.is_some() => panel.invalidate(),
            Preview | Reduce => {
                let suggested = panel.suggested();
                panel.invalidate();
                if id == Reduce {
                    if let Some(size) = suggested {
                        panel.size = size;
                    }
                }
                if panel.size.0 == 0 || panel.size.1 == 0 || (panel.jpeg && panel.kb == 0) {
                    panel.error = "请输入大于零的尺寸和目标大小".into();
                } else {
                    return EditorAction::Preview;
                }
            }
            Width | Height | Limit => {
                panel.focus = Some(id);
                panel.input.clear();
            }
            Reset => {
                panel.invalidate();
                panel.crop = full(self.img_w, self.img_h);
                panel.size = (self.img_w, self.img_h);
            }
            Png | Jpeg => {
                panel.invalidate();
                panel.jpeg = id == Jpeg;
            }
        }
        EditorAction::Redraw
    }

    pub(crate) fn request_product(
        &mut self,
        action: EditorAction,
        config: &AppConfig,
        proxy: &EventLoopProxy<AppEvent>,
        runtime: &tokio::runtime::Runtime,
    ) -> Option<Product> {
        self.commit_text_input();
        let auto = action != EditorAction::Preview;
        if auto {
            if let Some(product) = self.processing.for_delivery(&self.scene, config) {
                return Some(product.clone());
            }
            self.open_panel();
            self.window.set_cursor_icon(CursorIcon::Wait);
        }
        let source = self.source();
        let panel = self.processing.panel.as_mut()?;
        panel.invalidate();
        let explicit = self.processing.output.format.is_some();
        let settings = (!auto || explicit).then(|| panel.settings());
        panel.delivery = auto.then_some(action);
        let token = CancellationToken::new();
        panel.pending = Some((token.clone(), self.scene.revision()));
        let scene = self.scene.snapshot();
        let config = config.clone();
        let proxy = proxy.clone();
        let id = self.window_id();
        self.window.request_redraw();
        runtime.spawn(async move {
            static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
            let permit = tokio::select! {
                biased;
                _=token.cancelled()=>return,
                permit=SLOT.acquire()=>permit.unwrap(),
            };
            let request = token.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                crate::product::prepare(source, scene, settings, &config, &request)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            if !token.is_cancelled() {
                let _ = proxy.send_event(AppEvent::ProductReady(id, token, result));
            }
        });
        None
    }

    pub fn finish_product(
        &mut self,
        result: Result<Product, String>,
    ) -> Option<(EditorAction, Product)> {
        let panel = self.processing.panel.as_mut()?;
        self.window.set_cursor_icon(CursorIcon::Default);
        self.window.request_redraw();
        let revision = panel.complete_request(&self.scene)?;
        match result {
            Err(e) => panel.error = e,
            Ok(mut product) => {
                if let Some(action) = panel.delivery.take().filter(|_| product.fits()) {
                    self.processing.panel = None;
                    product.editable = None;
                    self.processing.output.cached = Some((revision, product.clone()));
                    return Some((action, product));
                }
                panel.preview = Some(product);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: u8, scene: SceneGraph) -> Snapshot {
        Snapshot {
            source: Screenshot::new(vec![id; 4], 1, 1, 1.),
            scene,
            output: Output::default(),
            zoom: 1.,
            pan: Point::new(0., 0.),
            annotations_to_redo: 0,
        }
    }

    fn step(history: &mut History, current: &mut Snapshot, forward: bool) -> (u8, usize) {
        if let Some(restored) = history.step(&mut current.scene, forward) {
            current.annotations_to_redo = history.annotations_to_redo;
            let previous = std::mem::replace(current, restored);
            history.crossed(previous, current, forward);
        }
        (current.source.rgba[0], current.scene.items().len())
    }

    #[test]
    fn alternating_edits_and_processing_replay_in_order_and_fork() {
        let mut history = History::default();
        let mut current = snapshot(0, SceneGraph::new());
        for id in 1..=3 {
            current.scene.push(Annotation::Solid {
                rect: Rect::new(id as f64, 0., 1., 1.),
            });
            if id < 3 {
                let next = snapshot(id, current.scene.snapshot());
                history.record(current);
                current = next;
            }
        }
        for expected in [(2, 2), (1, 2), (1, 1), (0, 1), (0, 0)] {
            assert_eq!(step(&mut history, &mut current, false), expected);
        }
        for expected in [(0, 1), (1, 1), (1, 2), (2, 2), (2, 3)] {
            assert!(history.can_redo(&current.scene));
            assert_eq!(step(&mut history, &mut current, true), expected);
        }
        assert!(!history.can_redo(&current.scene));
        step(&mut history, &mut current, false);
        step(&mut history, &mut current, false);
        current.scene.selected_index = Some(0);
        assert!(history.can_redo(&current.scene));
        current.scene.clear();
        assert!(!history.can_redo(&current.scene));
        assert_eq!(step(&mut history, &mut current, false), (1, 2));
        assert_eq!(step(&mut history, &mut current, true), (1, 0));
        assert!(!history.can_redo(&current.scene));
    }

    #[test]
    fn recreating_the_boundary_does_not_revive_discarded_processing() {
        let mut history = History::default();
        history.record(snapshot(0, SceneGraph::new()));
        let mut current = snapshot(1, SceneGraph::new());
        step(&mut history, &mut current, false);
        assert!(history.can_redo(&current.scene));
        current.scene.push(Annotation::Solid {
            rect: Rect::new(0., 0., 1., 1.),
        });
        assert!(!history.can_redo(&current.scene));
        current.scene.clear();
        assert!(!history.can_redo(&current.scene));
        assert_eq!(step(&mut history, &mut current, true), (0, 0));
    }

    #[test]
    fn applying_on_an_undone_branch_supersedes_old_redo() {
        let mut history = History::default();
        let mut current = snapshot(0, SceneGraph::new());
        current.scene.push(Annotation::Solid {
            rect: Rect::new(0., 0., 1., 1.),
        });
        step(&mut history, &mut current, false);
        history.record(current);
        current = snapshot(1, SceneGraph::new());
        assert_eq!(step(&mut history, &mut current, false), (0, 0));
        assert_eq!(step(&mut history, &mut current, true), (1, 0));
    }

    #[test]
    fn both_directions_share_four_slots_and_keep_the_nearest_oversized_snapshot() {
        let mut history = History::default();
        for id in 2..=20 {
            history.record(snapshot(id, SceneGraph::new()));
        }
        assert_eq!(history.undo.len(), 4);
        assert_eq!(history.undo[0].source.rgba[0], 17);
        let mut current = snapshot(21, SceneGraph::new());
        step(&mut history, &mut current, false);
        step(&mut history, &mut current, false);
        assert_eq!((history.undo.len(), history.redo.len()), (2, 2));
        assert_eq!(History::BUDGET, 128 * 1024 * 1024);
        // Reserve a large buffer without writing 128 MiB of test pixels.
        let mut rgba = Vec::with_capacity(History::BUDGET + 4);
        rgba.extend_from_slice(&[19; 4]);
        current.source.rgba = Arc::new(rgba);
        assert_eq!(step(&mut history, &mut current, false), (18, 0));
        assert_eq!((history.undo.len(), history.redo.len()), (0, 1));
        assert_eq!(step(&mut history, &mut current, true), (19, 0));
        history.record(current);
        assert_eq!((history.undo.len(), history.redo.len()), (1, 0));
        assert_eq!(history.undo[0].source.rgba[0], 19);
    }

    #[test]
    fn panel_renders_at_minimum_width_and_leaves_no_overlay_after_cancel() {
        let text = TextRenderer::load_system();
        let scene = SceneGraph::new();
        let styles = ToolStyleMemory::default();
        let rgba = [30, 50, 100, 255].repeat(320 * 200);
        let mut cache = EditorRenderCache::default();
        let mut panel = Panel::new(320, 200, Some(Format::Jpeg(500_000)));
        panel.start = Some((10, 12));
        panel.select((250, 175));
        for sf in [1., 1.25, 2.] {
            let state = EditorRenderState {
                win_w: 860.,
                win_h: 400.,
                scale_factor: sf,
                base_rgba: &rgba,
                img_w: 320,
                img_h: 200,
                img_logical_w: 320.,
                img_logical_h: 200.,
                zoom: 1.,
                hovered_color: None,
                color_copy_format: ColorCopyFormat::Hex,
                scene: &scene,
                image_undo: false,
                image_redo: false,
                draft: None,
                active_tool: None,
                styles: &styles,
                ai_menu_open: false,
                presets: &[],
                text_input: None,
                cursor: Point::new(0., 0.),
                dark_mode: sf == 2.,
            };
            let pan = Point::new(0., HEIGHT / 2.);
            let (original, layout) = cache.render(&state, &text, pan);
            let original = original.to_vec();
            let frame = cache.overlay_frame();
            panel.draw(frame, &state, &layout, &text, 1.);
            assert_ne!(original.as_slice(), frame);
            assert!(panel
                .controls()
                .iter()
                .all(|(_, r, _)| r.x + r.w <= state.win_w));
            let (restored, _) = cache.render(&state, &text, pan);
            assert_eq!(original, restored);
        }
    }

    #[test]
    fn crop_is_in_source_pixels_independent_of_display_scale() {
        for scale in [1., 1.25, 2.] {
            let layout = EditorLayout::compute(
                900.,
                500.,
                800. / scale,
                400. / scale,
                0.75,
                None,
                false,
                &[],
            );
            let at = |x: f64, y: f64| {
                Point::new(
                    layout.image_rect.x + x * 0.75 / scale,
                    layout.image_rect.y + y * 0.75 / scale,
                )
            };
            let mut panel = Panel::new(800, 400, None);
            panel.start = Some(pixel(&layout, at(720., 330.), scale, 800, 400));
            panel.select(pixel(&layout, at(120., 30.), scale, 800, 400));
            assert_eq!(
                panel.crop,
                Crop {
                    x: 120,
                    y: 30,
                    w: 600,
                    h: 300
                }
            );
            assert_eq!(proportional(panel.crop, Width, 120), (120, 60));
            assert_eq!(proportional(panel.crop, Height, 80), (160, 80));
        }
    }

    #[test]
    fn limit_is_decimal_and_reduction_requires_confirmation() {
        let mut panel = Panel::new(1024, 512, None);
        panel.jpeg = true;
        assert_eq!(panel.settings().format, Format::Jpeg(500_000));
        let mut product = Product {
            editable: None,
            defaults: None,
            image: Screenshot::new(vec![0; 4], 1, 1, 1.),
            file: crate::product::Encoded {
                bytes: Arc::new(vec![0; 500_000]),
                ext: "jpg",
            },
            format: Some(panel.settings().format),
        };
        assert!(product.fits());
        Arc::make_mut(&mut product.file.bytes).push(0);
        panel.preview = Some(product);
        assert!(!panel.ready());
        assert!(panel.suggested().unwrap().0 < 1024);
        assert_eq!(panel.size, (1024, 512));
        let token = CancellationToken::new();
        panel.pending = Some((token.clone(), 0));
        panel.invalidate();
        assert!(token.is_cancelled());
        assert!(panel.preview.is_none());
        let token = CancellationToken::new();
        panel.pending = Some((token.clone(), 0));
        drop(panel);
        assert!(token.is_cancelled());
    }

    #[test]
    fn a_late_result_cannot_be_cached_under_a_new_edit() {
        let mut scene = SceneGraph::new();
        let mut panel = Panel::new(20, 10, None);
        panel.delivery = Some(EditorAction::SaveCopy);
        panel.pending = Some((CancellationToken::new(), scene.revision()));
        scene.push(Annotation::Solid {
            rect: Rect::new(2., 2., 4., 4.),
        });
        assert!(panel.complete_request(&scene).is_none());
        assert!(panel.delivery.is_none());
        assert!(panel.preview.is_none());
        panel.pending = Some((CancellationToken::new(), scene.revision()));
        assert_eq!(panel.complete_request(&scene), Some(scene.revision()));
        assert!(panel.complete_request(&scene).is_none());
    }

    #[test]
    fn identical_revisions_on_distinct_images_restore_their_own_bytes() {
        let mut history = History::default();
        let mut current = snapshot(1, SceneGraph::new());
        let config = AppConfig::default();
        let token = CancellationToken::new();
        let settings = Panel::new(1, 1, None).settings();
        let encode = |state: &Snapshot| {
            crate::product::prepare(
                state.source.clone(),
                state.scene.snapshot(),
                Some(settings),
                &config,
                &token,
            )
            .unwrap()
        };
        let first = encode(&current);
        current.output.applied = Some(first.clone());
        let mut next = snapshot(2, SceneGraph::new());
        let second = encode(&next);
        assert_ne!(first.file.bytes, second.file.bytes);
        assert_eq!(current.scene.revision(), next.scene.revision());
        next.output.cached = Some((next.scene.revision(), second.clone()));
        history.record(current);
        current = next;
        for (forward, expected) in [(false, first), (true, second)] {
            step(&mut history, &mut current, forward);
            let mut processing = Processing {
                output: std::mem::take(&mut current.output),
                ..Processing::default()
            };
            let restored = processing.for_delivery(&current.scene, &config).unwrap();
            assert!(Arc::ptr_eq(&restored.file.bytes, &expected.file.bytes));
            assert_eq!(restored.image.rgba, current.source.rgba);
            current.output = std::mem::take(&mut processing.output);
        }
    }

    #[test]
    fn default_file_never_replaces_pixels_and_new_edits_invalidate_applied_bytes() {
        let mut scene = SceneGraph::new();
        let mut processing = Processing::default();
        let source = Screenshot::new(vec![255; 80 * 40 * 4], 80, 40, 2.);
        let mut config = AppConfig::default();
        config.general.downscale_retina_1x = true;
        let token = CancellationToken::new();
        let default =
            crate::product::prepare(source.clone(), scene.clone(), None, &config, &token).unwrap();
        assert_eq!(default.image.width, 40);
        processing.output.cached = Some((scene.revision(), default));
        assert!(processing.applied_pixels(&scene).is_none());
        assert!(processing.for_delivery(&scene, &config).is_some());
        config.general.downscale_retina_1x = false;
        assert!(processing.for_delivery(&scene, &config).is_none());
        scene.push(Annotation::Ellipse {
            rect: Rect::new(4., 4., 12., 8.),
            size: inkcap_core::StrokeSize::Small,
            color: [255, 0, 0, 255],
        });
        let settings = Panel::new(80, 40, Some(Format::Jpeg(500_000))).settings();
        let applied =
            crate::product::prepare(source, scene.clone(), Some(settings), &config, &token)
                .unwrap();
        let edit = applied.editable.as_ref().unwrap();
        scene = edit.scene.snapshot();
        assert_eq!(scene.items().len(), 1);
        processing.output.applied = Some(applied.clone());
        assert_eq!(processing.applied_pixels(&scene).unwrap().width, 80);
        assert!(Arc::ptr_eq(
            &processing.current(&scene).unwrap().file.bytes,
            &applied.file.bytes
        ));
        scene.push(Annotation::Rect {
            rect: Rect::new(5., 5., 35., 20.),
            color: [0, 0, 0, 255],
            size: inkcap_core::StrokeSize::Large,
            radius: 0.,
        });
        assert!(processing.current(&scene).is_none());
        let edited = crate::product::prepare(
            edit.source.clone(),
            scene.clone(),
            Some(settings),
            &config,
            &token,
        )
        .unwrap();
        assert_ne!(applied.file.bytes, edited.file.bytes);
        assert!(edited.fits());
        processing.output.cached = Some((scene.revision(), edited));
        processing.history.step(&mut scene, false);
        assert!(processing.history.can_redo(&scene));
        assert!(Arc::ptr_eq(
            &processing.current(&scene).unwrap().file.bytes,
            &applied.file.bytes
        ));
    }
}
