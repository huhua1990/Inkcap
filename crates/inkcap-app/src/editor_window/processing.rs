use super::*;
use crate::product::{Crop, Format, Product, Settings};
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
    applied: Option<Product>,
    cached: Option<(u64, Product)>,
    undo: Vec<Snapshot>,
}

impl Processing {
    fn current(&self, scene: &SceneGraph) -> Option<&Product> {
        // Undoing every annotation restores the applied file without another JPEG pass.
        if scene.is_empty() && self.applied.is_some() {
            return self.applied.as_ref();
        }
        self.cached
            .as_ref()
            .filter(|(revision, _)| *revision == scene.revision())
            .map(|(_, p)| p)
    }

    pub(super) fn applied_pixels(&self, scene: &SceneGraph) -> Option<&Screenshot> {
        self.current(scene)
            .filter(|p| p.format.is_some())
            .map(|p| &p.image)
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}

struct Snapshot {
    source: Screenshot,
    scene: SceneGraph,
    applied: Option<Product>,
    cached: Option<(u64, Product)>,
    zoom: f64,
    pan: Point,
}

impl Snapshot {
    fn retained_bytes(&self) -> usize {
        let applied = self.applied.as_ref().map_or(0, |p| p.file.bytes.len());
        let cached = self.cached.as_ref().map_or(0, |(_, p)| {
            let extra = if Arc::ptr_eq(&self.source.rgba, &p.image.rgba) {
                0
            } else {
                p.image.rgba.len()
            };
            extra + p.file.bytes.len()
        });
        self.source.rgba.len() + applied + cached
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
    pending: Option<CancellationToken>,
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
        if let Some(request) = self.pending.take() {
            request.cancel();
        }
        self.preview = None;
        self.delivery = None;
        self.error.clear();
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
        let format = self.processing.applied.as_ref().and_then(|p| p.format);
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
        self.pan = Point::new(0., 0.);
        self.zoom = self.fit_zoom();
        self.update_image_rect(self.viewport());
    }

    fn apply_product(&mut self, product: Product) {
        self.processing.panel = None;
        let snapshot = Snapshot {
            source: self.source(),
            scene: std::mem::take(&mut self.scene),
            applied: self.processing.applied.take(),
            cached: self.processing.cached.take(),
            zoom: self.zoom,
            pan: self.pan,
        };
        let undo = &mut self.processing.undo;
        undo.push(snapshot);
        while undo.len() > 1
            && (undo.len() > 4
                || undo.iter().map(Snapshot::retained_bytes).sum::<usize>() > 128 * 1024 * 1024)
        {
            undo.remove(0);
        }
        self.replace_source(product.image.clone());
        self.processing.applied = Some(product);
        self.window.request_redraw();
    }

    pub(super) fn undo_processing(&mut self) {
        if let Some(snapshot) = self.processing.undo.pop() {
            self.scene = snapshot.scene;
            self.processing.applied = snapshot.applied;
            self.processing.cached = snapshot.cached;
            self.replace_source(snapshot.source);
            self.zoom = snapshot.zoom;
            self.pan = snapshot.pan;
            self.update_image_rect(self.viewport());
        }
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
                self.apply_product(product);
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
            if let Some(product) = self.processing.current(&self.scene) {
                return Some(product.clone());
            }
            self.open_panel();
            self.window.set_cursor_icon(CursorIcon::Wait);
        }
        let source = self.source();
        let panel = self.processing.panel.as_mut()?;
        panel.invalidate();
        let explicit = self.processing.applied.is_some();
        let settings = (!auto || explicit).then(|| panel.settings());
        panel.delivery = auto.then_some(action);
        let token = CancellationToken::new();
        panel.pending = Some(token.clone());
        let scene = self.scene.clone();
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
        panel.pending = None;
        self.window.set_cursor_icon(CursorIcon::Default);
        self.window.request_redraw();
        match result {
            Err(e) => panel.error = e,
            Ok(product) => {
                if let Some(action) = panel.delivery.take().filter(|_| product.fits()) {
                    self.processing.panel = None;
                    self.processing.cached = Some((self.scene.revision(), product.clone()));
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
        panel.pending = Some(token.clone());
        panel.invalidate();
        assert!(token.is_cancelled());
        assert!(panel.preview.is_none());
        let token = CancellationToken::new();
        panel.pending = Some(token.clone());
        drop(panel);
        assert!(token.is_cancelled());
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
        processing.cached = Some((scene.revision(), default));
        assert!(processing.applied_pixels(&scene).is_none());
        let settings = Panel::new(80, 40, Some(Format::Jpeg(500_000))).settings();
        let applied =
            crate::product::prepare(source, scene.clone(), Some(settings), &config, &token)
                .unwrap();
        processing.applied = Some(applied.clone());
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
            applied.image.clone(),
            scene.clone(),
            Some(settings),
            &config,
            &token,
        )
        .unwrap();
        assert_ne!(applied.file.bytes, edited.file.bytes);
        assert!(edited.fits());
        processing.cached = Some((scene.revision(), edited));
        assert!(scene.undo());
        assert!(Arc::ptr_eq(
            &processing.current(&scene).unwrap().file.bytes,
            &applied.file.bytes
        ));
    }
}
