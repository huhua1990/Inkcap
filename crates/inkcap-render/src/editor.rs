use inkcap_core::{
    AiPreset, Annotation, PenSubTool, Point, PrivacySubTool, Rect, SceneGraph, ShapeSubTool,
    StrokeSize, ToolKind, ToolStyleMemory, PRESET_COLORS,
};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Stroke, Transform};

use crate::canvas::{ellipse_path, rasterize_scene_rgba, rounded_rect_path};
use crate::font::TextRenderer;
use crate::icons::{draw_icon, IconKind};

/// 1:1 Shottr unified top-toolbar theme tokens (light & dark).
#[derive(Debug, Clone, Copy)]
pub struct EditorTheme {
    pub toolbar_bg: [u8; 4],
    pub subbar_bg: [u8; 4],
    pub checker_a: [u8; 4],
    pub checker_b: [u8; 4],
    pub active_pill: [u8; 4],
    pub hover_bg: [u8; 4],
    pub card_bg: [u8; 4],
    pub hairline: [u8; 4],
    pub text: [u8; 4],
    pub icon_fg: [u8; 4],
    pub muted: [u8; 4],
    pub accent: [u8; 4],
    pub ai_fg: [u8; 4],
    pub menu_bg: [u8; 4],
    pub shadow_alpha: u8,
}

impl EditorTheme {
    pub const fn light() -> Self {
        Self {
            toolbar_bg: [255, 255, 255, 255],
            subbar_bg: [248, 248, 250, 255],
            checker_a: [250, 250, 251, 255],
            checker_b: [240, 240, 242, 255],
            active_pill: [230, 230, 235, 255],
            hover_bg: [242, 242, 246, 255],
            card_bg: [255, 255, 255, 255],
            hairline: [0, 0, 0, 26],
            text: [29, 29, 31, 255],
            icon_fg: [58, 58, 64, 255],
            muted: [118, 118, 124, 255],
            accent: [0, 122, 255, 255],
            ai_fg: [124, 58, 237, 255],
            menu_bg: [252, 252, 253, 252],
            shadow_alpha: 24,
        }
    }

    pub const fn dark() -> Self {
        Self {
            toolbar_bg: [36, 37, 41, 255],
            subbar_bg: [30, 31, 35, 255],
            checker_a: [26, 27, 31, 255],
            checker_b: [34, 35, 40, 255],
            active_pill: [62, 64, 72, 255],
            hover_bg: [48, 50, 56, 255],
            card_bg: [46, 47, 54, 255],
            hairline: [255, 255, 255, 28],
            text: [245, 245, 247, 255],
            icon_fg: [232, 234, 240, 255],
            muted: [152, 152, 157, 255],
            accent: [10, 132, 255, 255],
            ai_fg: [196, 181, 253, 255],
            menu_bg: [38, 39, 44, 252],
            shadow_alpha: 86,
        }
    }

    pub const fn for_dark_mode(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorHitTarget {
    SelectMode,
    Tool(ToolKind),
    Undo,
    Redo,
    Pin,
    Ocr,
    AiToggle,
    Save,
    CopyDone,
    ColorReadout,
    SubShape(ShapeSubTool),
    SubPen(PenSubTool),
    SubPrivacy(PrivacySubTool),
    Color(usize),
    Size(StrokeSize),
    ClearAnnotations,
    AiPreset(String),
    WindowMinimize,
    WindowMaximize,
    WindowClose,
}

#[derive(Debug, Clone)]
pub struct EditorItem {
    pub rect: Rect,
    pub target: EditorHitTarget,
}

#[derive(Debug, Clone)]
pub struct EditorRenderState<'a> {
    pub win_w: f64,
    pub win_h: f64,
    pub scale_factor: f64,
    pub base_rgba: &'a [u8],
    pub img_w: u32,
    pub img_h: u32,
    pub img_logical_w: f64,
    pub img_logical_h: f64,
    pub zoom: f64,
    pub hovered_color: Option<[u8; 4]>,
    pub scene: &'a SceneGraph,
    pub draft: Option<&'a Annotation>,
    pub active_tool: Option<ToolKind>,
    pub styles: &'a ToolStyleMemory,
    pub ai_menu_open: bool,
    pub presets: &'a [AiPreset],
    pub text_input: Option<(Point, &'a str)>,
    pub cursor: Point,
    pub dark_mode: bool,
}

#[derive(Debug, Clone)]
pub struct EditorLayout {
    pub toolbar_height: f64,
    pub subbar_height: f64,
    pub export_dividers: Vec<f64>,
    pub tools_dividers: Vec<f64>,
    pub subbar_dividers: Vec<f64>,
    pub image_rect: Rect,
    pub display_scale: f64,
    pub ai_menu_rect: Option<Rect>,
    pub show_color_readout: bool,
    pub color_ring_pos: Point,
    pub size_readout_x: f64,
    pub zoom_readout_x: f64,
    pub items: Vec<EditorItem>,
}

impl Default for EditorLayout {
    fn default() -> Self {
        Self {
            toolbar_height: Self::TOOLBAR_H,
            subbar_height: 0.0,
            export_dividers: Vec::new(),
            tools_dividers: Vec::new(),
            subbar_dividers: Vec::new(),
            image_rect: Rect::new(0.0, 0.0, 1.0, 1.0),
            display_scale: 1.0,
            ai_menu_rect: None,
            show_color_readout: true,
            color_ring_pos: Point::new(0.0, 0.0),
            size_readout_x: 0.0,
            zoom_readout_x: 0.0,
            items: Vec::new(),
        }
    }
}

impl EditorLayout {
    pub const TOOLBAR_H: f64 = 50.0;
    pub const SUBBAR_H: f64 = 36.0;

    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        win_w: f64,
        win_h: f64,
        img_logical_w: f64,
        img_logical_h: f64,
        zoom: f64,
        active_tool: Option<ToolKind>,
        ai_menu_open: bool,
        presets: &[AiPreset],
    ) -> Self {
        let mut layout = Self {
            toolbar_height: Self::TOOLBAR_H,
            subbar_height: if active_tool.is_some() { Self::SUBBAR_H } else { 0.0 },
            ..Self::default()
        };

        let btn = 28.0;
        let by = (Self::TOOLBAR_H - btn) * 0.5;
        let mut x = if cfg!(target_os = "macos") { 80.0 } else { 14.0 }; // right of macOS native traffic lights on macOS

        // Left Shottr export cluster: Copy | Save | Pin | OCR | AI
        let exports = [
            EditorHitTarget::CopyDone,
            EditorHitTarget::Save,
            EditorHitTarget::Pin,
            EditorHitTarget::Ocr,
            EditorHitTarget::AiToggle,
        ];
        let mut ai_btn_x = x;
        for (i, tgt) in exports.into_iter().enumerate() {
            if tgt == EditorHitTarget::AiToggle {
                ai_btn_x = x;
            }
            layout.items.push(EditorItem {
                rect: Rect::new(x, by, btn, btn),
                target: tgt,
            });
            x += btn;
            if i < 4 {
                layout.export_dividers.push(x + 3.5);
                x += 7.0;
            }
        }

        // Major divider before tool icons
        layout.tools_dividers.push(x + 8.0);
        x += 16.0;

        // Center Shottr monochrome drawing tools (Select, Arrow, Text, Step, Shape, Privacy, Pen | Undo, Redo)
        let tool_gap = 2.0;
        layout.items.push(EditorItem {
            rect: Rect::new(x, by, btn, btn),
            target: EditorHitTarget::SelectMode,
        });
        x += btn + tool_gap;

        let ordered_tools = [
            ToolKind::Arrow,
            ToolKind::Text,
            ToolKind::Step,
            ToolKind::Shape,
            ToolKind::Privacy,
            ToolKind::Pen,
        ];
        for tool in ordered_tools {
            layout.items.push(EditorItem {
                rect: Rect::new(x, by, btn, btn),
                target: EditorHitTarget::Tool(tool),
            });
            x += btn + tool_gap;
        }
        layout.tools_dividers.push(x + 4.0);
        x += 8.0;
        layout.items.push(EditorItem {
            rect: Rect::new(x, by, btn, btn),
            target: EditorHitTarget::Undo,
        });
        x += btn + tool_gap;
        layout.items.push(EditorItem {
            rect: Rect::new(x, by, btn, btn),
            target: EditorHitTarget::Redo,
        });
        let tools_end_x = x + btn;

        // Right 3-column Shottr readout cluster: [Color ring + #HEX / Tab to copy]  [W×Hpt / Image size]  [100% / Zoom]
        let zoom_w = 46.0;
        let size_w = 86.0;
        let color_w = 104.0;
        let right_inset = if cfg!(target_os = "macos") { 14.0 } else { 126.0 };
        layout.zoom_readout_x = win_w - right_inset - zoom_w;
        layout.size_readout_x = layout.zoom_readout_x - 14.0 - size_w;
        let color_x = layout.size_readout_x - 14.0 - color_w;
        layout.show_color_readout = color_x >= tools_end_x + 16.0;
        layout.color_ring_pos = Point::new(color_x + 11.0, Self::TOOLBAR_H * 0.5);
        if layout.show_color_readout {
            layout.items.push(EditorItem {
                rect: Rect::new(color_x, 8.0, color_w, Self::TOOLBAR_H - 16.0),
                target: EditorHitTarget::ColorReadout,
            });
        }

        // Borderless Windows caption controls (Minimize / Maximize / Close) flush at top-right
        if !cfg!(target_os = "macos") {
            let cap_w = 38.0;
            let cap_h = Self::TOOLBAR_H;
            let start_x = win_w - cap_w * 3.0;
            layout.items.push(EditorItem {
                rect: Rect::new(start_x, 0.0, cap_w, cap_h),
                target: EditorHitTarget::WindowMinimize,
            });
            layout.items.push(EditorItem {
                rect: Rect::new(start_x + cap_w, 0.0, cap_w, cap_h),
                target: EditorHitTarget::WindowMaximize,
            });
            layout.items.push(EditorItem {
                rect: Rect::new(start_x + cap_w * 2.0, 0.0, cap_w, cap_h),
                target: EditorHitTarget::WindowClose,
            });
        }

        // Optional 36px contextual parameter strip (sub-tools | 6 swatches | 3 sizes | clear)
        if let Some(tool) = active_tool {
            let has_sub = matches!(tool, ToolKind::Shape | ToolKind::Pen | ToolKind::Privacy);
            let sub_btn_w = 60.0;
            let sub_w = if has_sub { sub_btn_w * 2.0 + 4.0 } else { 0.0 };
            let colors_w = 6.0 * 21.0 + 3.0;
            let sizes_w = 3.0 * 24.0;
            let clear_w = 54.0;
            let div_sp = 20.0;
            let total_w = sub_w + (if has_sub { div_sp } else { 0.0 }) + colors_w + div_sp + sizes_w + div_sp + clear_w;
            let mut sx = ((win_w - total_w) * 0.5).max(12.0);
            let sy = Self::TOOLBAR_H + (Self::SUBBAR_H - 24.0) * 0.5;

            if has_sub {
                match tool {
                    ToolKind::Shape => {
                        layout.items.push(EditorItem { rect: Rect::new(sx, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubShape(ShapeSubTool::Rect) });
                        layout.items.push(EditorItem { rect: Rect::new(sx + sub_btn_w + 4.0, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubShape(ShapeSubTool::Ellipse) });
                    }
                    ToolKind::Pen => {
                        layout.items.push(EditorItem { rect: Rect::new(sx, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubPen(PenSubTool::FreePen) });
                        layout.items.push(EditorItem { rect: Rect::new(sx + sub_btn_w + 4.0, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubPen(PenSubTool::Highlighter) });
                    }
                    ToolKind::Privacy => {
                        layout.items.push(EditorItem { rect: Rect::new(sx, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubPrivacy(PrivacySubTool::Mosaic) });
                        layout.items.push(EditorItem { rect: Rect::new(sx + sub_btn_w + 4.0, sy, sub_btn_w, 24.0), target: EditorHitTarget::SubPrivacy(PrivacySubTool::Blur) });
                    }
                    _ => {}
                }
                layout.subbar_dividers.push(sx + sub_w + div_sp * 0.5);
                sx += sub_w + div_sp;
            }
            for i in 0..PRESET_COLORS.len() {
                layout.items.push(EditorItem {
                    rect: Rect::new(sx + (i as f64) * 21.0, sy + 2.0, 18.0, 20.0),
                    target: EditorHitTarget::Color(i),
                });
            }
            layout.subbar_dividers.push(sx + colors_w + div_sp * 0.5);
            sx += colors_w + div_sp;
            for (i, sz) in StrokeSize::ALL.iter().enumerate() {
                layout.items.push(EditorItem {
                    rect: Rect::new(sx + (i as f64) * 24.0, sy, 22.0, 24.0),
                    target: EditorHitTarget::Size(*sz),
                });
            }
            layout.subbar_dividers.push(sx + sizes_w + div_sp * 0.5);
            sx += sizes_w + div_sp;
            layout.items.push(EditorItem {
                rect: Rect::new(sx, sy, clear_w, 24.0),
                target: EditorHitTarget::ClearAnnotations,
            });
        }

        // AI preset dropdown directly beneath the AI icon
        if ai_menu_open && !presets.is_empty() {
            let mw = 196.0;
            let row_h = 30.0;
            let mh = presets.len() as f64 * row_h + 10.0;
            let mx = ai_btn_x.clamp(12.0, (win_w - mw - 12.0).max(12.0));
            let my = Self::TOOLBAR_H + 5.0;
            layout.ai_menu_rect = Some(Rect::new(mx, my, mw, mh));
            for (i, preset) in presets.iter().enumerate() {
                layout.items.push(EditorItem {
                    rect: Rect::new(mx + 5.0, my + 5.0 + i as f64 * row_h, mw - 10.0, row_h - 2.0),
                    target: EditorHitTarget::AiPreset(preset.id.clone()),
                });
            }
        }

        // Centered checkerboard viewport with configurable zoom (0.25..=4.0)
        let top = layout.toolbar_height + layout.subbar_height;
        let display_scale = zoom.clamp(0.25, 4.0);
        let draw_w = img_logical_w * display_scale;
        let draw_h = img_logical_h * display_scale;
        let draw_x = (win_w - draw_w) * 0.5;
        let draw_y = top + (win_h - top - draw_h) * 0.5;
        layout.display_scale = display_scale;
        layout.image_rect = Rect::new(draw_x, draw_y, draw_w, draw_h);
        layout
    }

    pub fn hit_test(&self, p: Point) -> Option<EditorHitTarget> {
        if self.ai_menu_rect.map_or(false, |r| r.contains(p)) {
            for item in self.items.iter().rev() {
                if matches!(item.target, EditorHitTarget::AiPreset(_)) && item.rect.contains(p) {
                    return Some(item.target.clone());
                }
            }
            return None;
        }
        for item in self.items.iter().rev() {
            if item.rect.contains(p) {
                return Some(item.target.clone());
            }
        }
        None
    }

    pub fn is_toolbar_area(&self, p: Point) -> bool {
        p.y <= self.toolbar_height + self.subbar_height
    }

    pub fn window_to_image(&self, p: Point) -> Point {
        Point::new(
            (p.x - self.image_rect.x) / self.display_scale.max(0.001),
            (p.y - self.image_rect.y) / self.display_scale.max(0.001),
        )
    }
}

pub fn export_editor_rgba(
    base_rgba: &[u8],
    img_w: u32,
    img_h: u32,
    scale_factor: f64,
    scene: &SceneGraph,
    text_renderer: &TextRenderer,
) -> Vec<u8> {
    let mut out = base_rgba.to_vec();
    rasterize_scene_rgba(&mut out, img_w, img_h, 0.0, 0.0, scale_factor, scene, None, text_renderer);
    out
}

pub fn render_editor_window(
    state: &EditorRenderState<'_>,
    text: &TextRenderer,
) -> (Vec<u8>, EditorLayout) {
    let theme = EditorTheme::for_dark_mode(state.dark_mode);
    let s = state.scale_factor as f32;
    let pw = (state.win_w * state.scale_factor).round().max(1.0) as u32;
    let ph = (state.win_h * state.scale_factor).round().max(1.0) as u32;

    let layout = EditorLayout::compute(
        state.win_w,
        state.win_h,
        state.img_logical_w,
        state.img_logical_h,
        state.zoom,
        state.active_tool,
        state.ai_menu_open,
        state.presets,
    );

    let mut buf = vec![0u8; (pw as usize) * (ph as usize) * 4];

    // 1. Classic Shottr 8×8pt transparency checkerboard canvas.
    let tile = (8.0 * state.scale_factor).round().max(4.0) as u32;
    let top_px = ((layout.toolbar_height + layout.subbar_height) * state.scale_factor).round() as u32;
    for y in top_px..ph {
        let ty = (y - top_px) / tile;
        let row_off = (y * pw) as usize * 4;
        for x in 0..pw {
            let tx = x / tile;
            let col = if (tx + ty) % 2 == 0 {
                theme.checker_a
            } else {
                theme.checker_b
            };
            let idx = row_off + (x as usize) * 4;
            buf[idx..idx + 4].copy_from_slice(&col);
        }
    }

    // 2. Soft shadow + cropped screenshot + live vector annotations.
    let ix = (layout.image_rect.x * state.scale_factor).round() as i32;
    let iy = (layout.image_rect.y * state.scale_factor).round() as i32;
    let iw = (layout.image_rect.w * state.scale_factor).round().max(1.0) as u32;
    let ih = (layout.image_rect.h * state.scale_factor).round().max(1.0) as u32;

    fill_rounded(&mut buf, pw, ph, ix as f32 - 3.0 * s, iy as f32 + 8.0 * s, iw as f32 + 6.0 * s, ih as f32 + 2.0 * s, 4.0 * s, [0, 0, 0, theme.shadow_alpha / 2]);
    fill_rounded(&mut buf, pw, ph, ix as f32, iy as f32 + 2.0 * s, iw as f32, ih as f32, 2.0 * s, [0, 0, 0, theme.shadow_alpha]);

    let mut annotated = state.base_rgba.to_vec();
    rasterize_scene_rgba(
        &mut annotated,
        state.img_w,
        state.img_h,
        0.0,
        0.0,
        state.scale_factor,
        state.scene,
        state.draft,
        text,
    );
    blit_scaled_rgba(&mut buf, pw, ph, &annotated, state.img_w, state.img_h, ix, iy, iw, ih);

    // Inline text preview while typing
    if let Some((pos, t)) = state.text_input {
        let tx = ix as f32 + (pos.x * layout.display_scale * state.scale_factor) as f32;
        let ty = iy as f32 + (pos.y * layout.display_scale * state.scale_factor) as f32;
        let shown = if t.is_empty() { "输入文字…" } else { t };
        let w = (text.measure_width(shown, 15.0 * s) + 16.0 * s).max(86.0 * s);
        fill_rounded(&mut buf, pw, ph, tx - 4.0 * s, ty - 2.0 * s, w, 26.0 * s, 5.0 * s, theme.card_bg);
        stroke_rounded(&mut buf, pw, ph, tx - 4.0 * s, ty - 2.0 * s, w, 26.0 * s, 5.0 * s, s, theme.accent);
        text.draw_text_vcentered_rgba(&mut buf, pw, ph, tx + 4.0 * s, ty + 11.0 * s, shown, 15.0 * s, state.styles.text.color);
    }

    stroke_rounded(&mut buf, pw, ph, ix as f32, iy as f32, iw as f32, ih as f32, 0.0, 1.0, theme.hairline);

    // 3. Shottr 50px Pure White / Dark Unified Top Toolbar
    let tb_px_h = (layout.toolbar_height * state.scale_factor).round() as u32;
    fill_rect_rgba(&mut buf, pw, ph, 0, 0, pw, tb_px_h, theme.toolbar_bg);
    fill_rect_rgba(&mut buf, pw, ph, 0, tb_px_h.saturating_sub(1), pw, 1, theme.hairline);

    // Vertical hairline dividers inside toolbar
    for dx in &layout.export_dividers {
        fill_rounded(&mut buf, pw, ph, (*dx * state.scale_factor) as f32, 16.0 * s, s.max(1.0), 18.0 * s, 0.0, theme.hairline);
    }
    for dx in &layout.tools_dividers {
        fill_rounded(&mut buf, pw, ph, (*dx * state.scale_factor) as f32, 15.0 * s, s.max(1.0), 20.0 * s, 0.0, theme.hairline);
    }

    // 4. Right-aligned 3-column Shottr status readouts (Color ring / Image size / Zoom)
    if layout.show_color_readout {
        let col = state.hovered_color.unwrap_or([248, 249, 250, 255]);
        let ring_cx = (layout.color_ring_pos.x * state.scale_factor) as f32;
        let ring_cy = (layout.color_ring_pos.y * state.scale_factor) as f32;
        if let Some(mut pixmap) = PixmapMut::from_bytes(&mut buf, pw, ph) {
            if let Some(c) = ellipse_path(ring_cx, ring_cy, 10.0 * s, 10.0 * s) {
                let mut fill = Paint::default();
                fill.set_color(Color::from_rgba8(col[0], col[1], col[2], 255));
                fill.anti_alias = true;
                pixmap.fill_path(&c, &fill, FillRule::Winding, Transform::identity(), None);
                let mut stroke = Paint::default();
                stroke.set_color(Color::from_rgba8(theme.hairline[0], theme.hairline[1], theme.hairline[2], 80));
                stroke.anti_alias = true;
                pixmap.stroke_path(&c, &stroke, &Stroke { width: s, ..Stroke::default() }, Transform::identity(), None);
            }
        }
        let hex_str = format!("#{:02X}{:02X}{:02X}", col[0], col[1], col[2]);
        let color_tx = ((layout.color_ring_pos.x + 15.0) * state.scale_factor) as f32;
        text.draw_text_vcentered_rgba(&mut buf, pw, ph, color_tx, 18.0 * s, &hex_str, 11.0 * s, theme.text);
        text.draw_text_vcentered_rgba(&mut buf, pw, ph, color_tx, 32.5 * s, "Tab to copy", 9.6 * s, theme.muted);
    }

    let pt_w = state.img_logical_w.round() as u32;
    let pt_h = state.img_logical_h.round() as u32;
    let size_str = format!("{pt_w}×{pt_h}pt");
    let sx = (layout.size_readout_x * state.scale_factor) as f32;
    text.draw_text_vcentered_rgba(&mut buf, pw, ph, sx, 18.0 * s, &size_str, 11.2 * s, theme.text);
    text.draw_text_vcentered_rgba(&mut buf, pw, ph, sx, 32.5 * s, "Image size", 9.8 * s, theme.muted);

    let zoom_str = format!("{}%", (layout.display_scale * 100.0).round() as u32);
    let zx = (layout.zoom_readout_x * state.scale_factor) as f32;
    text.draw_text_vcentered_rgba(&mut buf, pw, ph, zx, 18.0 * s, &zoom_str, 11.2 * s, theme.text);
    text.draw_text_vcentered_rgba(&mut buf, pw, ph, zx, 32.5 * s, "Zoom", 9.8 * s, theme.muted);

    // 5. Optional 36px contextual parameter strip
    if layout.subbar_height > 0.0 {
        let sb_y = tb_px_h;
        let sb_h = (layout.subbar_height * state.scale_factor).round() as u32;
        fill_rect_rgba(&mut buf, pw, ph, 0, sb_y, pw, sb_h, theme.subbar_bg);
        fill_rect_rgba(&mut buf, pw, ph, 0, (sb_y + sb_h).saturating_sub(1), pw, 1, theme.hairline);
        for dx in &layout.subbar_dividers {
            fill_rounded(&mut buf, pw, ph, (*dx * state.scale_factor) as f32, ((layout.toolbar_height + 10.0) * state.scale_factor) as f32, s.max(1.0), 16.0 * s, 0.0, theme.hairline);
        }
    }

    // 6. AI preset dropdown background
    if let Some(am) = layout.ai_menu_rect {
        fill_rounded(&mut buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32 + 5.0 * s, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, [0, 0, 0, theme.shadow_alpha]);
        fill_rounded(&mut buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, theme.menu_bg);
        stroke_rounded(&mut buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, s, theme.hairline);
    }

    // 7. Draw all crisp Shottr monochrome icons
    let icon_sz = 15.5 * s;
    for item in &layout.items {
        let r = item.rect;
        let ix = (r.x * state.scale_factor) as f32;
        let iy = (r.y * state.scale_factor) as f32;
        let iw = (r.w * state.scale_factor) as f32;
        let ih = (r.h * state.scale_factor) as f32;
        let cx = ix + iw * 0.5;
        let cy = iy + ih * 0.5;
        let hovered = r.contains(state.cursor);

        match &item.target {
            EditorHitTarget::SelectMode => {
                let active = state.active_tool.is_none();
                if active {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.active_pill);
                } else if hovered {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, IconKind::SelectPointer, theme.icon_fg);
            }
            EditorHitTarget::Tool(tool) => {
                let active = state.active_tool == Some(*tool);
                if active {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.active_pill);
                } else if hovered {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let icon = match tool {
                    ToolKind::Pen => IconKind::PencilEdit,
                    other => IconKind::from(*other),
                };
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, icon, theme.icon_fg);
            }
            EditorHitTarget::Undo => {
                if hovered && state.scene.can_undo() {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let col = if state.scene.can_undo() { theme.icon_fg } else { [theme.muted[0], theme.muted[1], theme.muted[2], 100] };
                draw_icon(&mut buf, pw, ph, cx, cy, 14.5 * s, IconKind::Undo, col);
            }
            EditorHitTarget::Redo => {
                if hovered && state.scene.can_redo() {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let col = if state.scene.can_redo() { theme.icon_fg } else { [theme.muted[0], theme.muted[1], theme.muted[2], 100] };
                draw_icon(&mut buf, pw, ph, cx, cy, 14.5 * s, IconKind::Redo, col);
            }
            EditorHitTarget::CopyDone => {
                if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, IconKind::Copy, theme.icon_fg);
            }
            EditorHitTarget::Save => {
                if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, IconKind::FloppySave, theme.icon_fg);
            }
            EditorHitTarget::Pin => {
                if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, IconKind::Pin, theme.icon_fg);
            }
            EditorHitTarget::Ocr => {
                if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(&mut buf, pw, ph, cx, cy, icon_sz, IconKind::OcrAFrame, theme.icon_fg);
            }
            EditorHitTarget::AiToggle => {
                if hovered || state.ai_menu_open {
                    fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                draw_icon(&mut buf, pw, ph, cx, cy, 17.0 * s, IconKind::SparkleAi, theme.ai_fg);
            }
            EditorHitTarget::ColorReadout => {}
            EditorHitTarget::SubShape(sub) => {
                let active = state.styles.shape_sub == *sub;
                if active { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.card_bg); }
                let (icon, lbl) = if *sub == ShapeSubTool::Rect { (IconKind::Rect, "矩形") } else { (IconKind::Ellipse, "椭圆") };
                draw_icon_text(&mut buf, pw, ph, ix, cy, 8.0 * s, 12.0 * s, 4.5 * s, icon, lbl, 11.0 * s, if active { theme.text } else { theme.muted }, text);
            }
            EditorHitTarget::SubPen(sub) => {
                let active = state.styles.pen_sub == *sub;
                if active { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.card_bg); }
                let (icon, lbl) = if *sub == PenSubTool::FreePen { (IconKind::PencilEdit, "画笔") } else { (IconKind::Highlighter, "荧光") };
                draw_icon_text(&mut buf, pw, ph, ix, cy, 8.0 * s, 12.0 * s, 4.5 * s, icon, lbl, 11.0 * s, if active { theme.text } else { theme.muted }, text);
            }
            EditorHitTarget::SubPrivacy(sub) => {
                let active = state.styles.privacy_sub == *sub;
                if active { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.card_bg); }
                let (icon, lbl) = if *sub == PrivacySubTool::Mosaic { (IconKind::Mosaic, "马赛克") } else { (IconKind::Blur, "模糊") };
                draw_icon_text(&mut buf, pw, ph, ix, cy, 6.0 * s, 11.5 * s, 3.5 * s, icon, lbl, 10.5 * s, if active { theme.text } else { theme.muted }, text);
            }
            EditorHitTarget::Color(idx) => {
                let color = PRESET_COLORS[*idx];
                let selected = state.active_tool.map_or(false, |t| state.styles.style_for(t).color == color);
                if let Some(mut pixmap) = PixmapMut::from_bytes(&mut buf, pw, ph) {
                    if let Some(c) = ellipse_path(cx, cy, 6.2 * s, 6.2 * s) {
                        let mut paint = Paint::default();
                        paint.set_color(Color::from_rgba8(color[0], color[1], color[2], 255));
                        paint.anti_alias = true;
                        pixmap.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
                        let mut border = Paint::default();
                        border.set_color(Color::from_rgba8(theme.hairline[0], theme.hairline[1], theme.hairline[2], 95));
                        border.anti_alias = true;
                        pixmap.stroke_path(&c, &border, &Stroke { width: 0.9 * s, ..Stroke::default() }, Transform::identity(), None);
                        if selected {
                            if let Some(ring_path) = ellipse_path(cx, cy, 8.0 * s, 8.0 * s) {
                                let mut ring = Paint::default();
                                ring.set_color(Color::from_rgba8(theme.accent[0], theme.accent[1], theme.accent[2], 255));
                                ring.anti_alias = true;
                                pixmap.stroke_path(&ring_path, &ring, &Stroke { width: 1.6 * s, ..Stroke::default() }, Transform::identity(), None);
                            }
                        }
                    }
                }
            }
            EditorHitTarget::Size(sz) => {
                let selected = state.active_tool.map_or(false, |t| state.styles.style_for(t).size == *sz);
                if selected { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.active_pill); }
                let rad = match sz {
                    StrokeSize::Small => 2.3 * s,
                    StrokeSize::Medium => 3.8 * s,
                    StrokeSize::Large => 5.4 * s,
                };
                if let Some(mut pixmap) = PixmapMut::from_bytes(&mut buf, pw, ph) {
                    if let Some(c) = ellipse_path(cx, cy, rad, rad) {
                        let mut paint = Paint::default();
                        paint.set_color(Color::from_rgba8(theme.text[0], theme.text[1], theme.text[2], 255));
                        paint.anti_alias = true;
                        pixmap.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            EditorHitTarget::ClearAnnotations => {
                if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.hover_bg); }
                let col = if hovered { [255, 59, 48, 255] } else { theme.muted };
                draw_icon_text(&mut buf, pw, ph, ix, cy, 7.0 * s, 11.5 * s, 4.0 * s, IconKind::Trash, "清空", 11.0 * s, col, text);
            }
            EditorHitTarget::AiPreset(id) => {
                if let Some(preset) = state.presets.iter().find(|p| &p.id == id) {
                    if hovered { fill_rounded(&mut buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.accent); }
                    let fg = if hovered { [255, 255, 255, 255] } else { theme.text };
                    draw_icon_text(&mut buf, pw, ph, ix, cy, 9.0 * s, 11.0 * s, 7.0 * s, IconKind::SparkleAi, &preset.title, 11.5 * s, fg, text);
                }
            }
            EditorHitTarget::WindowMinimize => {
                if hovered {
                    fill_rect_rgba(&mut buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, theme.hover_bg);
                }
                let line_w = 10.0 * s;
                let line_h = (1.25 * s).max(1.0);
                fill_rounded(&mut buf, pw, ph, cx - line_w * 0.5, cy - line_h * 0.5, line_w, line_h, 0.5 * s, theme.icon_fg);
            }
            EditorHitTarget::WindowMaximize => {
                if hovered {
                    fill_rect_rgba(&mut buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, theme.hover_bg);
                }
                let box_sz = 9.5 * s;
                stroke_rounded(&mut buf, pw, ph, cx - box_sz * 0.5, cy - box_sz * 0.5, box_sz, box_sz, 1.0 * s, (1.2 * s).max(1.0), theme.icon_fg);
            }
            EditorHitTarget::WindowClose => {
                let fg = if hovered {
                    fill_rect_rgba(&mut buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, [232, 17, 35, 255]);
                    [255, 255, 255, 255]
                } else {
                    theme.icon_fg
                };
                if let Some(mut pixmap) = PixmapMut::from_bytes(&mut buf, pw, ph) {
                    let mut pb = tiny_skia::PathBuilder::new();
                    let d = 4.6 * s;
                    pb.move_to(cx - d, cy - d);
                    pb.line_to(cx + d, cy + d);
                    pb.move_to(cx + d, cy - d);
                    pb.line_to(cx - d, cy + d);
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(Color::from_rgba8(fg[0], fg[1], fg[2], fg[3]));
                        paint.anti_alias = true;
                        let stroke = Stroke { width: (1.25 * s).max(1.0), ..Stroke::default() };
                        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                    }
                }
            }
        }
    }

    (buf, layout)
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_text(
    buf: &mut [u8],
    pw: u32,
    ph: u32,
    rx: f32,
    cy: f32,
    pad_l: f32,
    icon_sz: f32,
    gap: f32,
    icon: IconKind,
    label: &str,
    font_px: f32,
    col: [u8; 4],
    text: &TextRenderer,
) {
    draw_icon(buf, pw, ph, rx + pad_l + icon_sz * 0.5, cy, icon_sz, icon, col);
    text.draw_text_vcentered_rgba(buf, pw, ph, rx + pad_l + icon_sz + gap, cy, label, font_px, col);
}

fn blit_scaled_rgba(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dx: i32,
    dy: i32,
    dw: u32,
    dh: u32,
) {
    for row in 0..dh {
        let py = dy + row as i32;
        if py < 0 || py >= dst_h as i32 {
            continue;
        }
        let sy = ((row as u64 * src_h as u64) / dh.max(1) as u64).min(src_h.saturating_sub(1) as u64) as u32;
        for col in 0..dw {
            let px = dx + col as i32;
            if px < 0 || px >= dst_w as i32 {
                continue;
            }
            let sx = ((col as u64 * src_w as u64) / dw.max(1) as u64).min(src_w.saturating_sub(1) as u64) as u32;
            let sidx = (sy * src_w + sx) as usize * 4;
            let didx = (py as u32 * dst_w + px as u32) as usize * 4;
            dst[didx..didx + 4].copy_from_slice(&src[sidx..sidx + 4]);
        }
    }
}

fn fill_rect_rgba(buf: &mut [u8], bw: u32, bh: u32, x0: u32, y0: u32, rw: u32, rh: u32, col: [u8; 4]) {
    let x1 = (x0 + rw).min(bw);
    let y1 = (y0 + rh).min(bh);
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = (y * bw + x) as usize * 4;
            buf[idx..idx + 4].copy_from_slice(&col);
        }
    }
}

fn fill_rounded(buf: &mut [u8], pw: u32, ph: u32, x: f32, y: f32, w: f32, h: f32, r: f32, col: [u8; 4]) {
    let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) else { return; };
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(col[0], col[1], col[2], col[3]));
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke_rounded(buf: &mut [u8], pw: u32, ph: u32, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, col: [u8; 4]) {
    let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) else { return; };
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(col[0], col[1], col[2], col[3]));
        paint.anti_alias = true;
        pixmap.stroke_path(&path, &paint, &Stroke { width, ..Stroke::default() }, Transform::identity(), None);
    }
}
