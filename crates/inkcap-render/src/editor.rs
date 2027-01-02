use inkcap_core::{
    AiPreset, Annotation, ColorCopyFormat, PenSubTool, Point, PrivacySubTool, Rect, SceneGraph,
    ShapeSubTool, StrokeSize, ToolKind, ToolStyleMemory, PRESET_COLORS,
};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Stroke, Transform};

use crate::canvas::{ellipse_path, freehand_bounds, rasterize_annotation, rasterize_scene_rgba, rounded_rect_path};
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
            active_pill: [224, 237, 255, 255],
            hover_bg: [242, 242, 246, 255],
            card_bg: [255, 255, 255, 255],
            hairline: [0, 0, 0, 26],
            text: [29, 29, 31, 255],
            icon_fg: [58, 58, 64, 255],
            muted: [96, 101, 114, 255],
            accent: [9, 101, 207, 255],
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
            active_pill: [45, 65, 91, 255],
            hover_bg: [48, 50, 56, 255],
            card_bg: [46, 47, 54, 255],
            hairline: [255, 255, 255, 28],
            text: [245, 245, 247, 255],
            icon_fg: [232, 234, 240, 255],
            muted: [175, 178, 189, 255],
            accent: [130, 188, 255, 255],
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
    Process,
    Save,
    #[cfg(feature = "lan-share")]
    Share,
    CopyDone,
    ColorReadout,
    SubShape(ShapeSubTool),
    SubPen(PenSubTool),
    SubPrivacy(PrivacySubTool),
    StepDelta(i32),
    Rotate(bool),
    CustomColor,
    FillColor,
    FillDelta(i8),
    Curve,
    DoubleArrow,
    Bubble,
    LensRound,
    LensZoom(u8),
    LensReset,
    SpotEllipse,
    SpotDelta(i8),
    Color(usize),
    Size(StrokeSize),
    ClearAnnotations,
    AiPreset(String),
    WindowMinimize,
    WindowMaximize,
    WindowClose,
}

impl EditorHitTarget {
    fn value_gap(&self) -> f64 {
        match self {
            Self::StepDelta(-1) => 86.0,
            Self::FillDelta(d) if *d < 0 => 40.0,
            Self::SpotDelta(d) if *d < 0 => 70.0,
            _ => 2.0,
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            Self::SelectMode => "选择 · Alt 拖动复制",
            Self::Tool(ToolKind::Lens) => "局部放大镜",
            Self::Tool(ToolKind::Spotlight) => "聚光灯",
            Self::Rotate(true) => "顺时针旋转 90°",
            Self::Rotate(false) => "逆时针旋转 90°",
            Self::CustomColor => "输入 HEX 色值",
            Self::FillColor => "设置填充颜色",
            Self::FillDelta(d) if *d < 0 => "降低填充不透明度",
            Self::FillDelta(_) => "提高填充不透明度",
            Self::Curve => "切换直线与曲线",
            Self::DoubleArrow => "切换单向与双向",
            Self::Bubble => "切换文字气泡",
            Self::LensRound => "切换圆形与方形",
            Self::LensZoom(_) => "设置放大倍率",
            Self::LensReset => "放大镜恢复原位",
            Self::SpotEllipse => "切换椭圆与矩形",
            Self::SpotDelta(d) if *d < 0 => "调亮周围区域",
            Self::SpotDelta(_) => "调暗周围区域",
            Self::Tool(ToolKind::Arrow) => "箭头 · Shift 正交",
            Self::Tool(ToolKind::Text) => "添加文字",
            Self::Tool(ToolKind::Step) => "步骤编号",
            Self::StepDelta(_) => "调整编号",
            Self::SubPrivacy(PrivacySubTool::Solid) => "实心遮挡",
            Self::Tool(ToolKind::Shape) => "形状 · Shift 等宽高",
            Self::Tool(ToolKind::Privacy) => "隐私打码",
            Self::Tool(ToolKind::Pen) => "画笔与荧光笔",
            Self::Undo => "撤销",
            Self::Redo => "重做",
            Self::Pin => "贴到桌面",
            Self::Ocr => "识别文字和二维码",
            Self::AiToggle => "询问 AI",
            #[cfg(feature = "lan-share")]
            Self::Share => "局域网发送",
            Self::Process => "裁剪与压缩",
            Self::Save => "保存图片",
            Self::CopyDone => "复制并关闭",
            Self::ColorReadout => "复制色值",
            Self::ClearAnnotations => "清空标注",
            Self::WindowMinimize => "最小化",
            Self::WindowMaximize => "最大化或还原",
            Self::WindowClose => "关闭",
            Self::SubPrivacy(PrivacySubTool::Mosaic) => "马赛克",
            Self::SubPrivacy(PrivacySubTool::Blur) => "模糊",
            Self::SubShape(ShapeSubTool::Rect) => "矩形",
            Self::SubShape(ShapeSubTool::Ellipse) => "椭圆",
            Self::SubPen(PenSubTool::FreePen) => "自由画笔",
            Self::SubPen(PenSubTool::Highlighter) => "荧光笔",
            Self::Color(_) => "选择颜色",
            Self::Size(_) => "设置大小或强度",
            Self::AiPreset(_) => "使用 AI 预设",
        }
    }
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
    pub color_copy_format: ColorCopyFormat,
    pub scene: &'a SceneGraph,
    pub image_undo: bool,
    pub image_redo: bool,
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

        use EditorHitTarget as Hit;
        let exports = [
            Hit::CopyDone,
            Hit::Save,
            Hit::Process,
            #[cfg(feature = "lan-share")]
            Hit::Share,
            Hit::Pin,
            Hit::Ocr,
            Hit::AiToggle,
        ];
        let tools = [
            Hit::SelectMode,
            Hit::Tool(ToolKind::Arrow),
            Hit::Tool(ToolKind::Text),
            Hit::Tool(ToolKind::Step),
            Hit::Tool(ToolKind::Shape),
            Hit::Tool(ToolKind::Privacy),
            Hit::Tool(ToolKind::Pen),
            Hit::Tool(ToolKind::Lens),
            Hit::Tool(ToolKind::Spotlight),
        ];
        let edits = [Hit::Rotate(false), Hit::Rotate(true), Hit::Undo, Hit::Redo];
        let (left, right) = if cfg!(target_os = "macos") {
            (80.0, win_w - 14.0)
        } else {
            (14.0, win_w - 126.0)
        };
        let count = (exports.len() + tools.len() + edits.len()) as f64;
        let gaps = (exports.len() - 1) as f64 * 4.0 + 20.0;
        // Reserve the dimensions, hover hint and zoom before expanding the buttons.
        let btn = ((right - left - gaps - 156.0) / count).clamp(26.0, 30.0);
        let wrap = left + count * btn + gaps > right;
        let mut x = left;
        let mut y = (Self::TOOLBAR_H - btn) * 0.5;
        let mut ai_btn_x = x;
        let mut first_end = x;
        for (group, buttons) in [exports.as_slice(), &tools, &edits].into_iter().enumerate() {
            for (index, target) in buttons.iter().enumerate() {
                let gap = match (group, index) {
                    (0, 0) => 0.0,
                    (0, _) => 4.0,
                    (_, 0) => 10.0,
                    _ => 0.0,
                };
                if wrap && ((group == 1 && index == 0) || x + gap + btn > right) {
                    x = 12.0;
                    y = layout.toolbar_height;
                    layout.toolbar_height += btn + 4.0;
                } else if gap > 0.0 {
                    if group == 0 {
                        layout.export_dividers.push(x + gap / 2.0);
                    } else if !wrap {
                        layout.tools_dividers.push(x + gap / 2.0);
                    }
                    x += gap;
                }
                if *target == Hit::AiToggle {
                    ai_btn_x = x;
                }
                layout.items.push(EditorItem {
                    rect: Rect::new(x, y, btn, btn),
                    target: target.clone(),
                });
                x += btn;
                if y < Self::TOOLBAR_H {
                    first_end = x;
                }
            }
        }

        let color_w = 104.0;
        layout.zoom_readout_x = right - 44.0;
        layout.size_readout_x = right - 148.0;
        let color_x = layout.size_readout_x - 12.0 - color_w;
        layout.show_color_readout = color_x >= first_end + 8.0;
        if layout.size_readout_x < first_end + 8.0 {
            layout.size_readout_x = 0.0;
            layout.zoom_readout_x = 0.0;
            for item in &mut layout.items {
                if item.rect.y < Self::TOOLBAR_H {
                    item.rect.y = 4.0;
                }
            }
            layout.export_dividers.clear();
            layout.tools_dividers.clear();
        }
        layout.color_ring_pos = Point::new(color_x + 11.0, Self::TOOLBAR_H * 0.5);
        if layout.show_color_readout {
            layout.items.push(EditorItem {
                rect: Rect::new(color_x, 8.0, color_w, Self::TOOLBAR_H - 16.0),
                target: Hit::ColorReadout,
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

        if let Some(tool) = active_tool {
            layout.add_properties(win_w, tool);
        }

        // AI preset dropdown directly beneath the AI icon
        if ai_menu_open && !presets.is_empty() {
            let mw = 196.0;
            let row_h = 30.0;
            let mh = presets.len() as f64 * row_h + 10.0;
            let mx = ai_btn_x.clamp(12.0, (win_w - mw - 12.0).max(12.0));
            let my = layout.toolbar_height + 5.0;
            layout.ai_menu_rect = Some(Rect::new(mx, my, mw, mh));
            for (i, preset) in presets.iter().enumerate() {
                layout.items.push(EditorItem {
                    rect: Rect::new(mx + 5.0, my + 5.0 + i as f64 * row_h, mw - 10.0, row_h - 2.0),
                    target: EditorHitTarget::AiPreset(preset.id.clone()),
                });
            }
        }

        // Fit can be smaller than 25% on tall captures.
        let top = layout.toolbar_height + layout.subbar_height;
        let display_scale = zoom.clamp(0.001, 4.0);
        let draw_w = img_logical_w * display_scale;
        let draw_h = img_logical_h * display_scale;
        let draw_x = (win_w - draw_w) * 0.5;
        let draw_y = top + (win_h - top - draw_h) * 0.5;
        layout.display_scale = display_scale;
        layout.image_rect = Rect::new(draw_x, draw_y, draw_w, draw_h);
        layout
    }

    fn add_properties(&mut self, width: f64, tool: ToolKind) {
        use EditorHitTarget as Hit;
        // Keep paired steppers and their value together when wrapping.
        let start = self.items.len();
        let mut x = 0.0;
        let mut y = self.toolbar_height + 6.0;
        let mut add_group = |buttons: &[(Hit, f64)]| {
            let span: f64 = buttons.iter().map(|(target, w)| w + target.value_gap()).sum();
            if x > 0.0 && x + span + 24.0 > width {
                self.subbar_height += Self::SUBBAR_H;
                y += Self::SUBBAR_H;
                x = 0.0;
            }
            if x > 0.0 {
                self.subbar_dividers.push(x + 6.0);
                x += 14.0;
            }
            for (target, w) in buttons {
                self.items.push(EditorItem {
                    rect: Rect::new(x, y, *w, 24.0),
                    target: target.clone(),
                });
                x += w + target.value_gap();
            }
        };
        match tool {
            ToolKind::Arrow => add_group(&[(Hit::Curve, 28.), (Hit::DoubleArrow, 28.)]),
            ToolKind::Text => add_group(&[(Hit::Bubble, 28.)]),
            ToolKind::Shape => {
                add_group(&[
                    (Hit::SubShape(ShapeSubTool::Rect), 28.),
                    (Hit::SubShape(ShapeSubTool::Ellipse), 28.),
                ]);
                add_group(&[(Hit::FillColor, 50.), (Hit::FillDelta(-25), 24.), (Hit::FillDelta(25), 24.)]);
            }
            ToolKind::Pen => add_group(&[
                (Hit::SubPen(PenSubTool::FreePen), 28.),
                (Hit::SubPen(PenSubTool::Highlighter), 28.),
            ]),
            ToolKind::Step => add_group(&[(Hit::StepDelta(-1), 24.), (Hit::StepDelta(1), 24.)]),
            ToolKind::Privacy => add_group(&[
                (Hit::SubPrivacy(PrivacySubTool::Mosaic), 72.),
                (Hit::SubPrivacy(PrivacySubTool::Blur), 72.),
                (Hit::SubPrivacy(PrivacySubTool::Solid), 72.),
            ]),
            ToolKind::Lens => {
                add_group(&[(Hit::LensRound, 28.)]);
                add_group(&[15, 20, 30, 40].map(|z| (Hit::LensZoom(z), 38.)));
                add_group(&[(Hit::LensReset, 60.)]);
            }
            ToolKind::Spotlight => {
                add_group(&[(Hit::SpotEllipse, 28.)]);
                add_group(&[(Hit::SpotDelta(-25), 24.), (Hit::SpotDelta(25), 24.)]);
            }
        }
        if !matches!(tool, ToolKind::Lens | ToolKind::Spotlight) {
            if tool != ToolKind::Privacy {
                let mut colors = Vec::with_capacity(PRESET_COLORS.len() + 1);
                colors.extend((0..PRESET_COLORS.len()).map(|i| (Hit::Color(i), 20.)));
                colors.push((Hit::CustomColor, 48.));
                add_group(&colors);
            }
            let size_width = if tool == ToolKind::Privacy { 42. } else { 22. };
            add_group(&StrokeSize::ALL.map(|sz| (Hit::Size(sz), size_width)));
        }
        add_group(&[(Hit::ClearAnnotations, 28.)]);
        if self.subbar_height > Self::SUBBAR_H {
            self.subbar_dividers.clear();
        }
        let inset = if self.subbar_dividers.is_empty() { 6.0 } else { (width - x) * 0.5 };
        for item in &mut self.items[start..] {
            item.rect.x += inset;
        }
        for divider in &mut self.subbar_dividers {
            *divider += inset;
        }
    }

    pub fn hit_test(&self, p: Point) -> Option<EditorHitTarget> {
        if self.ai_menu_rect.is_some_and(|r| r.contains(p)) {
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

/// Drag targets in logical image coordinates, in the order used by the editor.
pub fn handles(item: &Annotation) -> Vec<Point> {
    let midpoint = |a: Point, b: Point| Point::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    match item {
        Annotation::Arrow { start, end, .. } | Annotation::Curve { start, end, .. } => {
            let chord = midpoint(*start, *end);
            let middle = match item {
                Annotation::Curve { control: Some(control), .. } => midpoint(chord, *control),
                _ => chord,
            };
            vec![*start, middle, *end]
        }
        Annotation::Bubble { tip, .. } => vec![*tip],
        Annotation::Lens { source, mirror, .. } => {
            let mirror = mirror.normalized();
            vec![
                Point::new(source.x + source.w * 0.5, source.y + source.h * 0.5),
                Point::new(mirror.right(), mirror.bottom()),
            ]
        }
        Annotation::Rect { rect, .. }
        | Annotation::Ellipse { rect, .. }
        | Annotation::Filled { rect, .. }
        | Annotation::Spotlight { rect, .. }
        | Annotation::Solid { rect }
        | Annotation::Blur { rect, .. }
        | Annotation::Mosaic { rect, .. } => {
            let r = rect.normalized();
            vec![Point::new(r.x, r.y), Point::new(r.right(), r.bottom())]
        }
        Annotation::Step { .. } | Annotation::Text { .. } | Annotation::Freehand { .. } => Vec::new(),
    }
}

fn draw_handles(buf: &mut [u8], work: Region, view: Viewport, points: &[Point], dpi: f32) {
    if points.is_empty() {
        return;
    }
    let Some(mut target) = PixmapMut::from_bytes(buf, work.width(), work.height()) else {
        return;
    };
    let mut fill = Paint::default();
    fill.set_color(Color::WHITE);
    let mut edge = Paint::default();
    edge.set_color_rgba8(0, 112, 230, 255);
    let stroke = Stroke { width: 1.75 * dpi, ..Stroke::default() };
    for p in points {
        let x = (p.x * view.scale - work.left as f64) as f32;
        let y = (p.y * view.scale - work.top as f64) as f32;
        if let Some(path) = ellipse_path(x, y, 4.5 * dpi, 4.5 * dpi) {
            target.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            target.stroke_path(&path, &edge, &stroke, Transform::identity(), None);
        }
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
    crate::canvas::rasterize_committed_rgba(
        &mut out,
        img_w,
        img_h,
        0.0,
        0.0,
        scale_factor,
        scene,
        text_renderer,
    );
    out
}

pub fn render_editor_window(
    state: &EditorRenderState<'_>,
    text: &TextRenderer,
) -> (Vec<u8>, EditorLayout) {
    let mut cache = EditorRenderCache::default();
    let (_, layout) = cache.render(state, text, Point::new(0.0, 0.0));
    (cache.frame, layout)
}

#[derive(Clone, Copy, PartialEq)]
struct Viewport {
    window: (u32, u32),
    toolbar: u32,
    image_x: i32,
    image_y: i32,
    image_w: u32,
    image_h: u32,
    source: (usize, u32, u32),
    scale: f64,
    dark: bool,
}

/// Integer pixel bounds in the scaled image, with exclusive right and bottom.
#[derive(Clone, Copy)]
struct Region {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Region {
    fn width(self) -> u32 {
        self.right - self.left
    }

    fn height(self) -> u32 {
        self.bottom - self.top
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let clipped = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (clipped.left < clipped.right && clipped.top < clipped.bottom).then_some(clipped)
    }

    fn expand(self, pad: u32, view: Viewport) -> Self {
        Self {
            left: self.left.saturating_sub(pad),
            top: self.top.saturating_sub(pad),
            right: self.right.saturating_add(pad).min(view.image_w),
            bottom: self.bottom.saturating_add(pad).min(view.image_h),
        }
    }

    fn draft_bounds(self, draft: &Annotation, view: Viewport) -> Option<Self> {
        let (rect, pad) = match draft {
            Annotation::Rect { rect, size, .. } | Annotation::Ellipse { rect, size, .. } => {
                (rect.normalized(), size.line_width() as f64)
            }
            Annotation::Arrow {
                start, end, size, ..
            } => (
                Rect::from_points(*start, *end),
                10.0 + size.line_width() as f64 * 2.2,
            ),
            Annotation::Solid { rect } | Annotation::Blur { rect, .. } | Annotation::Mosaic { rect, .. } => {
                (rect.normalized(), 0.0)
            }
            Annotation::Freehand {
                points,
                size,
                highlighter,
                ..
            } => {
                let width = size.line_width() * if *highlighter { 4.5 } else { 1.0 };
                (freehand_bounds(points)?, width as f64)
            }
            _ => return Some(self),
        };
        let bounds = Self {
            left: (rect.x * view.scale).floor() as u32,
            top: (rect.y * view.scale).floor() as u32,
            right: (rect.right() * view.scale).ceil() as u32,
            bottom: (rect.bottom() * view.scale).ceil() as u32,
        };
        self.intersect(bounds.expand((pad * view.scale).ceil() as u32 + 2, view))
    }

    /// Copy from the image-space source into a packed region or the window.
    fn copy(self, src: &[u8], source: Self, dst: &mut [u8], stride: u32, dx: i32, dy: i32) {
        let bytes = self.width() as usize * 4;
        let mut from = ((self.top - source.top) as usize * source.width() as usize
            + (self.left - source.left) as usize)
            * 4;
        let mut to = ((self.top as i32 + dy) as usize * stride as usize
            + (self.left as i32 + dx) as usize)
            * 4;
        for _ in self.top..self.bottom {
            dst[to..to + bytes].copy_from_slice(&src[from..from + bytes]);
            from += source.width() as usize * 4;
            to += stride as usize * 4;
        }
    }

    fn extract(self, src: &[u8], source: Self, dst: &mut Vec<u8>) {
        resize_pixels(dst, self.width() as usize * self.height() as usize * 4);
        self.copy(
            src,
            source,
            dst,
            self.width(),
            -(self.left as i32),
            -(self.top as i32),
        );
    }
}

// Release large allocations after a major size reduction. Keep spare
// capacity during small resize steps and incremental draft updates.
fn resize_pixels(buffer: &mut Vec<u8>, len: usize) {
    if buffer.capacity() >= 8 * 1024 * 1024 && len < buffer.capacity() / 4 {
        *buffer = vec![0; len];
    } else {
        buffer.resize(len, 0);
    }
}

/// One cache per immutable screenshot and scene. Reuse across redraws and
/// reset when replacing the document, since revisions are local to a scene.
#[derive(Default)]
pub struct EditorRenderCache {
    viewport: Option<Viewport>,
    revision: Option<u64>,
    selection: Option<usize>,
    points: Vec<Point>,
    scaled: Vec<u8>,
    committed: Vec<u8>,
    draft: Vec<u8>,
    frame: Vec<u8>,
    previous_draft: Option<Region>,
    had_overlay: bool,
}

impl EditorRenderCache {
    /// Transient mask projections may share a revision with a different scene.
    pub fn invalidate_scene(&mut self) {
        self.revision = None;
    }

    /// An overlay modifies the final frame only. Restore the viewport on the next render.
    pub fn overlay_frame(&mut self) -> &mut [u8] {
        self.had_overlay = true;
        &mut self.frame
    }

    /// Pan is a logical window offset from the centered position. The borrowed
    /// frame is RGBA at window pixel resolution and lasts until the next render.
    pub fn render(
        &mut self,
        state: &EditorRenderState<'_>,
        text: &TextRenderer,
        pan: Point,
    ) -> (&[u8], EditorLayout) {
        let mut layout = EditorLayout::compute(
            state.win_w,
            state.win_h,
            state.img_logical_w,
            state.img_logical_h,
            state.zoom,
            state.active_tool,
            state.ai_menu_open,
            state.presets,
        );
        if state.active_tool == Some(ToolKind::Privacy) && state.styles.privacy_sub == PrivacySubTool::Solid {
            layout.items.retain(|item| !matches!(item.target, EditorHitTarget::Size(_)));
        }
        layout.image_rect = layout.image_rect.translate(pan.x, pan.y);
        let sf = state.scale_factor;
        let px = |v: f64| (v * sf).round().max(1.0) as u32;
        let (pw, ph) = (px(state.win_w), px(state.win_h));
        let viewport = Viewport {
            window: (pw, ph),
            toolbar: px(layout.toolbar_height + layout.subbar_height).min(ph),
            image_x: (layout.image_rect.x * sf).round() as i32,
            image_y: (layout.image_rect.y * sf).round() as i32,
            image_w: px(layout.image_rect.w),
            image_h: px(layout.image_rect.h),
            source: (state.base_rgba.as_ptr() as usize, state.img_w, state.img_h),
            scale: sf * layout.display_scale,
            dark: state.dark_mode,
        };
        let revision = state.scene.revision();
        // Temporary drag scenes can have identical local revisions on successive frames.
        let selection = state.scene.selected_index;
        let points = selection
            .and_then(|index| state.scene.items().get(index))
            .map(handles)
            .unwrap_or_default();
        if self.selection != selection || self.points != points {
            self.selection = selection;
            self.points = points;
            self.revision = None;
        }
        let overlay = state.text_input.is_some() || layout.ai_menu_rect.is_some();
        let theme = EditorTheme::for_dark_mode(state.dark_mode);
        if self.viewport != Some(viewport)
            || self.revision != Some(revision)
            || overlay
            || self.had_overlay
            || state.draft.is_some()
            || self.previous_draft.is_some()
        {
            self.paint_viewport(state, text, viewport, revision, theme);
        }
        self.had_overlay = overlay;
        draw_toolbar(&mut self.frame, pw, ph, state, text, &layout, theme);
        (&self.frame, layout)
    }

    fn paint_viewport(
        &mut self,
        state: &EditorRenderState<'_>,
        text: &TextRenderer,
        view: Viewport,
        revision: u64,
        theme: EditorTheme,
    ) {
        let (pw, ph) = view.window;
        let (ix, iy) = (view.image_x, view.image_y);
        let (iw, ih) = (view.image_w, view.image_h);
        let s = state.scale_factor as f32;
        resize_pixels(&mut self.frame, pw as usize * ph as usize * 4);
        let buf = &mut self.frame;
        let image = Region {
            left: 0,
            top: 0,
            right: iw,
            bottom: ih,
        };
        let visible = Region {
            left: (-ix).max(0) as u32,
            top: (view.toolbar as i32 - iy).max(0) as u32,
            right: (pw as i32 - ix).max(0) as u32,
            bottom: (ph as i32 - iy).max(0) as u32,
        };
        let moved = self.viewport != Some(view);
        let repaint = moved || self.had_overlay;
        if repaint
            && (ix > 0
                || iy > view.toolbar as i32
                || ix + (iw as i32) < pw as i32
                || iy + (ih as i32) < ph as i32)
        {
            paint_backdrop(buf, view, s, theme);
        }
        let Some(visible) = visible.intersect(image) else {
            self.viewport = None;
            self.scaled = Vec::new();
            self.committed = Vec::new();
            self.draft = Vec::new();
            self.previous_draft = None;
            return;
        };
        // The extra pixels keep the filter kernel intact at viewport edges.
        let halo = ((StrokeSize::Large.mosaic_block() as f64 * view.scale).ceil() as u32).max(64);
        let work = visible.expand(halo, view);
        let native = (iw, ih) == (state.img_w, state.img_h);
        let composite = state.draft.filter(|item| {
            item.is_privacy() || matches!(item, Annotation::Lens { .. } | Annotation::Spotlight { .. })
        });
        let items = state.scene.items().iter().chain(composite);
        let has_lens = items.clone().any(|item| matches!(item, Annotation::Lens { .. }));
        if moved {
            self.viewport = Some(view);
            self.revision = None;
        }
        let changed = self.revision != Some(revision) || composite.is_some();
        if changed {
            if native || has_lens {
                self.scaled = Vec::new();
            } else if moved || self.scaled.is_empty() {
                scale_region(&mut self.scaled, state.base_rgba, view, work);
            }
            if has_lens {
                render_lens_viewport(&mut self.committed, state, composite, view, work, text);
            } else if state.scene.is_empty() && composite.is_none() {
                self.committed = Vec::new();
            } else {
                if native {
                    work.extract(state.base_rgba, image, &mut self.committed);
                } else {
                    self.committed.clone_from(&self.scaled);
                }
                rasterize_scene_rgba(
                    &mut self.committed,
                    work.width(),
                    work.height(),
                    work.left as f64 / view.scale,
                    work.top as f64 / view.scale,
                    view.scale,
                    state.scene,
                    composite,
                    text,
                );
            }
            draw_handles(&mut self.committed, work, view, &self.points, s);
            // A composite draft replaces the viewport until the next render or cancel.
            self.revision = composite.is_none().then_some(revision);
        }
        let (pixels, source) = if !self.committed.is_empty() {
            (self.committed.as_slice(), work)
        } else if native {
            (state.base_rgba, image)
        } else {
            (self.scaled.as_slice(), work)
        };
        // The rest of the frame, including the checkerboard, survives between
        // pointer events. Restore the old draft before painting the next one.
        let restore = if changed || repaint {
            Some(visible)
        } else {
            self.previous_draft
        };
        if let Some(region) = restore {
            region.copy(pixels, source, buf, pw, ix, iy);
        }
        self.previous_draft = None;
        if let Some(draft) = state.draft.filter(|_| composite.is_none()) {
            if let Some(dirty) = visible.draft_bounds(draft, view) {
                dirty.extract(pixels, source, &mut self.draft);
                rasterize_annotation(
                    &mut self.draft,
                    dirty.width(),
                    dirty.height(),
                    dirty.left as f64 / view.scale,
                    dirty.top as f64 / view.scale,
                    view.scale,
                    draft,
                    false,
                    text,
                );
                dirty.copy(&self.draft, dirty, buf, pw, ix, iy);
                self.previous_draft = Some(dirty);
            }
        } else {
            self.draft = Vec::new();
        }
        // Inline text preview while typing
        if let Some((pos, t)) = state.text_input {
            let shown = if t.is_empty() { "输入文字…" } else { t };
            let available = (pw as f32 - 8.0 * s).max(0.0);
            let (shown, width) = text.fitting_suffix(shown, 15.0 * s, available - 20.0 * s);
            let w = (width + 20.0 * s).max(86.0 * s).min(available);
            let tx = (ix as f32 + (pos.x * view.scale) as f32)
                .clamp(6.0 * s, (pw as f32 - w).max(6.0 * s));
            let mut ty = iy as f32 + (pos.y * view.scale) as f32;
            let top = view.toolbar as f32 + 4.0 * s;
            if let Some(Annotation::Text { size, .. }) = state.scene.selected_index
                .and_then(|index| state.scene.items().get(index))
            {
                ty += if ty >= top + 32.0 * s {
                    -32.0 * s
                } else {
                    size.font_size() * view.scale as f32 * 1.4 + 4.0 * s
                };
            }
            let ty = ty.clamp(top, (ph as f32 - 28.0 * s).max(top));
            fill_rounded(
                buf,
                pw,
                ph,
                tx - 4.0 * s,
                ty - 2.0 * s,
                w,
                26.0 * s,
                5.0 * s,
                theme.card_bg,
            );
            stroke_rounded(
                buf,
                pw,
                ph,
                tx - 4.0 * s,
                ty - 2.0 * s,
                w,
                26.0 * s,
                5.0 * s,
                s,
                theme.accent,
            );
            text.draw_text_vcentered_rgba(
                buf,
                pw,
                ph,
                tx + 4.0 * s,
                ty + 11.0 * s,
                shown,
                15.0 * s,
                if t.is_empty() { theme.muted } else { theme.text },
            );
        }
    }
}

// Keep all zoom-dependent allocations bounded by the viewport. A detached lens
// can read any part of the native screenshot, including off-screen filter halos.
fn render_lens_viewport(
    dst: &mut Vec<u8>,
    state: &EditorRenderState<'_>,
    draft: Option<&Annotation>,
    view: Viewport,
    work: Region,
    text: &TextRenderer,
) {
    use crate::canvas::{apply_privacy, draw_selection, View};

    let native = View {
        width: state.img_w,
        height: state.img_h,
        origin_x: 0.0,
        origin_y: 0.0,
        scale: state.img_w as f64 / state.img_logical_w,
    };
    let items = state.scene.items().iter().chain(draft);
    let mut source = std::borrow::Cow::Borrowed(state.base_rgba);
    if items.clone().any(Annotation::is_privacy) {
        apply_privacy(source.to_mut(), native, items.clone());
    }
    scale_region(dst, &source, view, work);
    let target = View {
        width: work.width(),
        height: work.height(),
        origin_x: work.left as f64 / view.scale,
        origin_y: work.top as f64 / view.scale,
        scale: view.scale,
    };
    target.paint_layers(dst, items, Some((&source, native)), text);
    if let Some(item) = state.scene.selected_index.and_then(|i| state.scene.items().get(i)) {
        draw_selection(dst, target.width, target.height, target.origin_x, target.origin_y,
            target.scale, item, text);
    }
}

fn paint_backdrop(buf: &mut [u8], view: Viewport, s: f32, theme: EditorTheme) {
    let (pw, ph) = view.window;
    let tile = (8.0 * s).round().max(4.0) as usize;
    let stride = pw as usize * 4;
    let start = view.toolbar as usize * stride;
    let period = tile * 2 * stride;
    for (y, row) in buf[start..]
        .chunks_exact_mut(stride)
        .take(tile * 2)
        .enumerate()
    {
        for (x, run) in row.chunks_mut(tile * 4).enumerate() {
            let color = if (x + y / tile) & 1 == 0 {
                theme.checker_a
            } else {
                theme.checker_b
            };
            for pixel in run.chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
        }
    }
    for dest in (start + period..buf.len()).step_by(period) {
        let bytes = period.min(buf.len() - dest);
        buf.copy_within(start..start + bytes, dest);
    }
    let (x, y) = (view.image_x as f32, view.image_y as f32);
    let (w, h) = (view.image_w as f32, view.image_h as f32);
    // Only the outer strips of the shadow are visible behind the image.
    let shadow = [0, 0, 0, theme.shadow_alpha / 2];
    for edge in [x - 3.0 * s, x + w] {
        fill_rounded(buf, pw, ph, edge, y + 8.0 * s, 3.0 * s, h, 1.5 * s, shadow);
    }
    fill_rounded(buf, pw, ph, x, y + h, w, 10.0 * s, 2.0 * s, shadow);
    fill_rounded(
        buf,
        pw,
        ph,
        x,
        y + h,
        w,
        2.0 * s,
        s,
        [0, 0, 0, theme.shadow_alpha],
    );
    stroke_rounded(buf, pw, ph, x, y, w, h, 0.0, 1.0, theme.hairline);
}

fn draw_toolbar(
    buf: &mut [u8],
    pw: u32,
    ph: u32,
    state: &EditorRenderState<'_>,
    text: &TextRenderer,
    layout: &EditorLayout,
    theme: EditorTheme,
) {
    let s = state.scale_factor as f32;
    // 3. Shottr 50px Pure White / Dark Unified Top Toolbar
    let tb_px_h = (layout.toolbar_height * state.scale_factor).round() as u32;
    fill_rect_rgba(buf, pw, ph, 0, 0, pw, tb_px_h, theme.toolbar_bg);
    fill_rect_rgba(buf, pw, ph, 0, tb_px_h.saturating_sub(1), pw, 1, theme.hairline);

    // Vertical hairline dividers inside toolbar
    for dx in &layout.export_dividers {
        fill_rounded(buf, pw, ph, (*dx * state.scale_factor) as f32, 16.0 * s, s.max(1.0), 18.0 * s, 0.0, theme.hairline);
    }
    for dx in &layout.tools_dividers {
        fill_rounded(buf, pw, ph, (*dx * state.scale_factor) as f32, 15.0 * s, s.max(1.0), 20.0 * s, 0.0, theme.hairline);
    }

    let hover = layout.hit_test(state.cursor);
    if hover == Some(EditorHitTarget::ColorReadout) {
        fill_rounded(buf, pw, ph, ((layout.color_ring_pos.x - 15.0) * state.scale_factor) as f32,
            7.0 * s, 104.0 * s, 36.0 * s, 6.0 * s, theme.hover_bg);
    }
    if layout.show_color_readout {
        let col = state.hovered_color.unwrap_or([248, 249, 250, 255]);
        let ring_cx = (layout.color_ring_pos.x * state.scale_factor) as f32;
        let ring_cy = (layout.color_ring_pos.y * state.scale_factor) as f32;
        if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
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
        let color_str = state.color_copy_format.format_compact([col[0], col[1], col[2]]);
        let color_tx = ((layout.color_ring_pos.x + 15.0) * state.scale_factor) as f32;
        text.draw_text_vcentered_rgba(buf, pw, ph, color_tx, 18.0 * s, &color_str, 11.0 * s, theme.text);
        text.draw_text_vcentered_rgba(buf, pw, ph, color_tx, 32.5 * s, "Tab 复制色值", 9.6 * s, theme.muted);
    }

    let size_str = format!("{}×{} px", state.img_w, state.img_h);
    let default_hint = if state.text_input.is_some() {
        "Enter 确认"
    } else if state.active_tool.is_none() && matches!(
        state.scene.selected_index.and_then(|i| state.scene.items().get(i)),
        Some(Annotation::Text { .. } | Annotation::Bubble { .. })
    ) {
        "双击改字"
    } else {
        "图片尺寸"
    };
    let hint = hover.as_ref().map_or(default_hint, EditorHitTarget::hint);
    if layout.size_readout_x > 0.0 {
        let sx = (layout.size_readout_x * state.scale_factor) as f32;
        text.draw_text_vcentered_rgba(buf, pw, ph, sx, 18.0 * s, &size_str, 11.2 * s, theme.text);
        text.draw_text_vcentered_rgba(buf, pw, ph, sx, 32.5 * s, hint, 9.8 * s, if hint == "图片尺寸" { theme.muted } else { theme.accent });

        let zoom_str = format!("{}%", (layout.display_scale * 100.0).round() as u32);
        let zx = (layout.zoom_readout_x * state.scale_factor) as f32;
        text.draw_text_vcentered_rgba(buf, pw, ph, zx, 18.0 * s, &zoom_str, 11.2 * s, theme.text);
        text.draw_text_vcentered_rgba(buf, pw, ph, zx, 32.5 * s, "缩放", 9.8 * s, theme.muted);
    } else {
        let x = if cfg!(target_os = "macos") { 80.0 } else { 14.0 };
        text.draw_text_vcentered_rgba(buf, pw, ph, x * s, 40.0 * s, hint, 10.0 * s, theme.accent);
    }

    // 5. Optional 36px contextual parameter strip
    if layout.subbar_height > 0.0 {
        let sb_y = tb_px_h;
        let sb_h = ((layout.toolbar_height + layout.subbar_height) * state.scale_factor).round() as u32 - sb_y;
        fill_rect_rgba(buf, pw, ph, 0, sb_y, pw, sb_h, theme.subbar_bg);
        fill_rect_rgba(buf, pw, ph, 0, (sb_y + sb_h).saturating_sub(1), pw, 1, theme.hairline);
        for dx in &layout.subbar_dividers {
            fill_rounded(buf, pw, ph, (*dx * state.scale_factor) as f32, ((layout.toolbar_height + 10.0) * state.scale_factor) as f32, s.max(1.0), 16.0 * s, 0.0, theme.hairline);
        }
    }

    // 7. Draw all crisp Shottr monochrome icons
    let icon_sz = 15.5 * s;
    let mut menu_drawn = false;
    for item in &layout.items {
        if !menu_drawn && matches!(item.target, EditorHitTarget::AiPreset(_)) {
            menu_drawn = true;
            if let Some(am) = layout.ai_menu_rect {
                fill_rounded(buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32 + 5.0 * s, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, [0, 0, 0, theme.shadow_alpha]);
                fill_rounded(buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, theme.menu_bg);
                stroke_rounded(buf, pw, ph, (am.x * state.scale_factor) as f32, (am.y * state.scale_factor) as f32, (am.w * state.scale_factor) as f32, (am.h * state.scale_factor) as f32, 10.0 * s, s, theme.hairline);
            }
        }
        let r = item.rect;
        let ix = (r.x * state.scale_factor) as f32;
        let iy = (r.y * state.scale_factor) as f32;
        let iw = (r.w * state.scale_factor) as f32;
        let ih = (r.h * state.scale_factor) as f32;
        let cx = ix + iw * 0.5;
        let cy = iy + ih * 0.5;
        let hovered = hover.as_ref() == Some(&item.target);
        if hovered && r.y >= layout.toolbar_height && !matches!(item.target, EditorHitTarget::AiPreset(_)) {
            fill_rounded(buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.hover_bg);
        }

        match &item.target {
            EditorHitTarget::SelectMode => {
                let active = state.active_tool.is_none();
                if active {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.active_pill);
                } else if hovered {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::SelectPointer, if active { theme.accent } else { theme.icon_fg });
            }
            EditorHitTarget::Tool(tool) => {
                let active = state.active_tool == Some(*tool);
                if active {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.active_pill);
                } else if hovered {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let icon = match tool {
                    ToolKind::Pen => IconKind::PencilEdit,
                    other => IconKind::from(*other),
                };
                draw_icon(buf, pw, ph, cx, cy, icon_sz, icon, if active { theme.accent } else { theme.icon_fg });
            }
            EditorHitTarget::Undo => {
                let can_undo = state.image_undo || state.scene.can_undo() || state.text_input.is_some_and(|(_, t)| !t.trim().is_empty());
                if hovered && can_undo {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let col = if can_undo { theme.icon_fg } else { [theme.muted[0], theme.muted[1], theme.muted[2], 100] };
                draw_icon(buf, pw, ph, cx, cy, 14.5 * s, IconKind::Undo, col);
            }
            EditorHitTarget::Redo => {
                if hovered && (state.image_redo || state.scene.can_redo()) {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                let col = if state.image_redo || state.scene.can_redo() { theme.icon_fg } else { [theme.muted[0], theme.muted[1], theme.muted[2], 100] };
                draw_icon(buf, pw, ph, cx, cy, 14.5 * s, IconKind::Redo, col);
            }
            EditorHitTarget::CopyDone => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::Copy, theme.icon_fg);
            }
            #[cfg(feature = "lan-share")]
            EditorHitTarget::Share => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::Share, theme.icon_fg);
            }
            EditorHitTarget::Process => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::Edit, theme.icon_fg);
            }
            EditorHitTarget::Save => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::FloppySave, theme.icon_fg);
            }
            EditorHitTarget::Pin => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::Pin, theme.icon_fg);
            }
            EditorHitTarget::Ocr => {
                if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg); }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::OcrAFrame, theme.icon_fg);
            }
            EditorHitTarget::AiToggle => {
                if hovered || state.ai_menu_open {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                draw_icon(buf, pw, ph, cx, cy, 17.0 * s, IconKind::SparkleAi, theme.ai_fg);
            }
            EditorHitTarget::ColorReadout => {}
            EditorHitTarget::Rotate(clockwise) => {
                if hovered {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.hover_bg);
                }
                draw_icon(buf, pw, ph, cx, cy, icon_sz, IconKind::Rotate(*clockwise), theme.icon_fg);
            }
            EditorHitTarget::CustomColor | EditorHitTarget::FillColor => {
                let fill = item.target == EditorHitTarget::FillColor;
                let (label, color) = if fill {
                    ("填充", state.styles.fill)
                } else if let Some(tool) = state.active_tool {
                    ("HEX", state.styles.style_for(tool).color)
                } else {
                    continue;
                };
                let swatch = [color[0], color[1], color[2], 255];
                let x = ix + 4.0 * s;
                fill_rounded(buf, pw, ph, x, cy - 6.0 * s, 12.0 * s, 12.0 * s, 3.0 * s, swatch);
                stroke_rounded(buf, pw, ph, x, cy - 6.0 * s, 12.0 * s, 12.0 * s, 3.0 * s, s, theme.hairline);
                text.draw_text_vcentered_rgba(buf, pw, ph, ix + 20.0 * s, cy, label, 10.5 * s, theme.text);
            }
            EditorHitTarget::LensZoom(_) | EditorHitTarget::LensReset => {
                let (label, active) = match item.target {
                    EditorHitTarget::LensZoom(z) => (format!("{}×", z as f32 / 10.), state.styles.lens_zoom == z),
                    _ => ("恢复原位".to_owned(), false),
                };
                if active {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.active_pill);
                }
                let fg = if active { theme.accent } else { theme.text };
                text.draw_text_centered_rgba(buf, pw, ph, cx, cy, &label, 11.0 * s, fg);
            }
            EditorHitTarget::StepDelta(_) | EditorHitTarget::FillDelta(_) | EditorHitTarget::SpotDelta(_) => {
                let percent = |opacity: u8| (opacity as u32 * 100 + 127) / 255;
                let (minus, label) = match item.target {
                    EditorHitTarget::StepDelta(d) => {
                        let label = match state.scene.selected_index.and_then(|i| state.scene.items().get(i)) {
                            Some(Annotation::Step { number, .. }) => format!("编号 {number}"),
                            _ => format!("下一个 {}", state.scene.next_step_number()),
                        };
                        (d < 0, label)
                    }
                    EditorHitTarget::FillDelta(d) => (d < 0, format!("{}%", percent(state.styles.fill[3]))),
                    EditorHitTarget::SpotDelta(d) => (d < 0, format!("暗度 {}%", percent(state.styles.spot_opacity))),
                    _ => unreachable!(),
                };
                let sign = if minus { "−" } else { "+" };
                text.draw_text_centered_rgba(buf, pw, ph, cx, cy, sign, 15.0 * s, theme.text);
                if minus {
                    let mid = cx + (r.w + item.target.value_gap()) as f32 * s * 0.5;
                    text.draw_text_centered_rgba(buf, pw, ph, mid, cy, &label, 11.0 * s, theme.text);
                }
            }
            EditorHitTarget::SubPrivacy(sub) => {
                let active = state.styles.privacy_sub == *sub;
                if active { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.card_bg); }
                let (icon, lbl) = match sub {
                    PrivacySubTool::Mosaic => (IconKind::Mosaic, "马赛克"),
                    PrivacySubTool::Blur => (IconKind::Blur, "模糊"),
                    PrivacySubTool::Solid => {
                        if active && layout.subbar_height == EditorLayout::SUBBAR_H {
                            text.draw_text_centered_rgba(buf, pw, ph, ix + iw + 86.0 * s, cy, "纯黑 · 完全不透明", 11.0 * s, theme.muted);
                        }
                        (IconKind::Rect, "实心遮挡")
                    }
                };
                draw_icon_text(buf, pw, ph, ix, cy, 6.0 * s, 11.5 * s, 3.5 * s, icon, lbl, 10.5 * s, if active { theme.text } else { theme.muted }, text);
            }
            EditorHitTarget::Color(idx) => {
                let color = PRESET_COLORS[*idx];
                let selected = state.active_tool.is_some_and(|t| state.styles.style_for(t).color == color);
                if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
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
                let selected = state.active_tool.is_some_and(|t| state.styles.style_for(t).size.preset() == sz.preset());
                if selected { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.active_pill); }
                if state.active_tool == Some(ToolKind::Privacy) {
                    let label = match sz.preset() {
                        StrokeSize::Small => "轻度",
                        StrokeSize::Large => "强力",
                        _ => "中度",
                    };
                    let fg = if selected { theme.accent } else { theme.text };
                    text.draw_text_centered_rgba(buf, pw, ph, cx, cy, label, 11.0 * s, fg);
                    continue;
                }
                let rad = sz.preset().line_width() * s;
                if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
                    if let Some(c) = ellipse_path(cx, cy, rad, rad) {
                        let mut paint = Paint::default();
                        paint.set_color(Color::from_rgba8(theme.text[0], theme.text[1], theme.text[2], 255));
                        paint.anti_alias = true;
                        pixmap.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            target @ (EditorHitTarget::Curve | EditorHitTarget::DoubleArrow | EditorHitTarget::Bubble
                | EditorHitTarget::SubShape(_) | EditorHitTarget::SubPen(_) | EditorHitTarget::LensRound
                | EditorHitTarget::SpotEllipse | EditorHitTarget::ClearAnnotations) => {
                use EditorHitTarget as Hit;
                let shape = |round| if round { IconKind::Ellipse } else { IconKind::Rect };
                let styles = state.styles;
                let (icon, active) = match target {
                    Hit::Curve => (IconKind::Curve, styles.curved),
                    Hit::DoubleArrow => (IconKind::DoubleArrow, styles.double),
                    Hit::Bubble => (IconKind::Bubble, styles.bubble),
                    Hit::SubShape(sub) => (shape(*sub == ShapeSubTool::Ellipse), styles.shape_sub == *sub),
                    Hit::SubPen(sub) => {
                        let icon = if *sub == PenSubTool::FreePen { IconKind::PencilEdit } else { IconKind::Highlighter };
                        (icon, styles.pen_sub == *sub)
                    }
                    Hit::LensRound => (shape(styles.lens_round), styles.lens_round),
                    Hit::SpotEllipse => (shape(styles.spot_ellipse), styles.spot_ellipse),
                    Hit::ClearAnnotations => (IconKind::Trash, false),
                    _ => unreachable!(),
                };
                let fg = if active {
                    fill_rounded(buf, pw, ph, ix, iy, iw, ih, 5.0 * s, theme.active_pill);
                    theme.accent
                } else if hovered && *target == Hit::ClearAnnotations {
                    if state.dark_mode { [255, 144, 138, 255] } else { [191, 50, 43, 255] }
                } else {
                    theme.icon_fg
                };
                draw_icon(buf, pw, ph, cx, cy, icon_sz, icon, fg);
            }
            EditorHitTarget::AiPreset(id) => {
                if let Some(preset) = state.presets.iter().find(|p| &p.id == id) {
                    if hovered { fill_rounded(buf, pw, ph, ix, iy, iw, ih, 6.0 * s, theme.accent); }
                    let fg = if hovered { theme.toolbar_bg } else { theme.text };
                    draw_icon_text(buf, pw, ph, ix, cy, 9.0 * s, 11.0 * s, 7.0 * s, IconKind::SparkleAi, &preset.title, 11.5 * s, fg, text);
                }
            }
            EditorHitTarget::WindowMinimize => {
                if hovered {
                    fill_rect_rgba(buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, theme.hover_bg);
                }
                let line_w = 10.0 * s;
                let line_h = (1.25 * s).max(1.0);
                fill_rounded(buf, pw, ph, cx - line_w * 0.5, cy - line_h * 0.5, line_w, line_h, 0.5 * s, theme.icon_fg);
            }
            EditorHitTarget::WindowMaximize => {
                if hovered {
                    fill_rect_rgba(buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, theme.hover_bg);
                }
                let box_sz = 9.5 * s;
                stroke_rounded(buf, pw, ph, cx - box_sz * 0.5, cy - box_sz * 0.5, box_sz, box_sz, 1.0 * s, (1.2 * s).max(1.0), theme.icon_fg);
            }
            EditorHitTarget::WindowClose => {
                let fg = if hovered {
                    fill_rect_rgba(buf, pw, ph, ix as u32, iy as u32, iw as u32, ih as u32, [232, 17, 35, 255]);
                    [255, 255, 255, 255]
                } else {
                    theme.icon_fg
                };
                if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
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

/// Average source footprints when shrinking and retain sharp pixel boundaries when magnifying.
fn scale_region(dst: &mut Vec<u8>, pixels: &[u8], view: Viewport, region: Region) {
    resize_pixels(dst, region.width() as usize * region.height() as usize * 4);
    let (x0, y0, width) = (region.left, region.top, region.width());
    let (_, sw, sh) = view.source;
    let (dw, dh) = (view.image_w, view.image_h);
    let stride = sw as usize * 4;
    let row_bytes = width as usize * 4;
    let span = |p: u32, src: u32, dest: u32| {
        let at = |i: u32| (i as u64 * src as u64 / dest as u64) as usize;
        let start = at(p);
        start..at(p + 1).max(start + 1)
    };
    let columns: Vec<_> = (x0..x0 + width).map(|x| span(x, sw, dw)).collect();
    for (y, row) in dst.chunks_exact_mut(row_bytes).enumerate() {
        let rows = span(y0 + y as u32, sh, dh);
        for (pixel, cols) in row.chunks_exact_mut(4).zip(&columns) {
            let count = (rows.len() * cols.len()) as u32;
            if count == 1 {
                let offset = rows.start * stride + cols.start * 4;
                pixel.copy_from_slice(&pixels[offset..offset + 4]);
                continue;
            }
            let mut sum = [count / 2; 4];
            for sy in rows.clone() {
                let start = sy * stride;
                let src = &pixels[start + cols.start * 4..start + cols.end * 4];
                for sample in src.chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += sample[c] as u32;
                    }
                }
            }
            for c in 0..4 {
                pixel[c] = (sum[c] / count) as u8;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn state<'a>(
        base: &'a [u8],
        scene: &'a SceneGraph,
        styles: &'a ToolStyleMemory,
    ) -> EditorRenderState<'a> {
        EditorRenderState {
            win_w: 860.0,
            win_h: 260.0,
            scale_factor: 1.0,
            base_rgba: base,
            img_w: 1280,
            img_h: 480,
            img_logical_w: 1280.0,
            img_logical_h: 480.0,
            zoom: 1.0,
            hovered_color: None,
            color_copy_format: ColorCopyFormat::Hex,
            scene,
            image_undo: false,
            image_redo: false,
            draft: None,
            active_tool: None,
            styles,
            ai_menu_open: false,
            presets: &[],
            text_input: None,
            cursor: Point::new(-1.0, -1.0),
            dark_mode: false,
        }
    }

    #[cfg(feature = "lan-share")]
    #[test]
    fn share_is_clickable_at_minimum_editor_width() {
        let layout = EditorLayout::compute(860.0, 400.0, 640.0, 320.0, 1.0, None, false, &[]);
        let button = layout.items.iter().find(|item| item.target == EditorHitTarget::Share).unwrap();
        let rect = button.rect;
        let center = Point::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        assert_eq!(layout.hit_test(center), Some(EditorHitTarget::Share));
        assert_eq!(layout.export_dividers.len(), 6);
        let process = layout.items.iter().find(|item| item.target == EditorHitTarget::Process).unwrap().rect;
        assert_eq!(layout.hit_test(Point::new(process.x + 14., process.y + 14.)), Some(EditorHitTarget::Process));
    }

    #[test]
    fn compact_toolbar_keeps_controls_distinct_and_clickable() {
        use EditorHitTarget as Hit;
        for width in [360., 480., 640., 800., 860., 1024., 1440.] {
            for tool in ToolKind::ALL {
                let layout = EditorLayout::compute(width, 480., 640., 320., 1., Some(tool), false, &[]);
                if width >= 860. {
                    assert_eq!(layout.toolbar_height, EditorLayout::TOOLBAR_H);
                    assert_eq!(layout.subbar_height, EditorLayout::SUBBAR_H);
                    assert!(layout.size_readout_x > 0.);
                }
                for (i, item) in layout.items.iter().enumerate() {
                    let rect = item.rect;
                    assert!(rect.x >= 0. && rect.right() <= width);
                    assert!(rect.bottom() <= layout.toolbar_height + layout.subbar_height);
                    let center = Point::new(rect.x + rect.w / 2., rect.y + rect.h / 2.);
                    assert_eq!(layout.hit_test(center).as_ref(), Some(&item.target));
                    for other in &layout.items[..i] {
                        assert!(rect.intersect(other.rect).is_none(), "{width}: {item:?} {other:?}");
                    }
                }
                let has = |target| layout.items.iter().any(|i| i.target == target);
                assert!(has(Hit::Rotate(false)) && has(Hit::Rotate(true)));
                assert!(ToolKind::ALL.into_iter().all(|t| has(Hit::Tool(t))));
                assert_eq!(has(Hit::CustomColor), !matches!(tool, ToolKind::Privacy | ToolKind::Lens | ToolKind::Spotlight));
                match tool {
                    ToolKind::Lens => {
                        assert!(has(Hit::LensRound) && has(Hit::LensReset));
                        assert!([15, 20, 30, 40].into_iter().all(|z| has(Hit::LensZoom(z))));
                    }
                    ToolKind::Spotlight => assert!(has(Hit::SpotEllipse) && has(Hit::SpotDelta(-25)) && has(Hit::SpotDelta(25))),
                    ToolKind::Shape => assert!(has(Hit::FillColor) && has(Hit::FillDelta(-25)) && has(Hit::FillDelta(25))),
                    ToolKind::Text => assert!(has(Hit::Bubble)),
                    ToolKind::Arrow => assert!(has(Hit::Curve) && has(Hit::DoubleArrow)),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn toolbar_hover_changes_the_button_and_hint_at_fractional_scale() {
        let scene = SceneGraph::new();
        let styles = ToolStyleMemory::default();
        let text = TextRenderer::load_system();
        let mut view = state(&[], &scene, &styles);
        for (tool, target) in [
            (ToolKind::Arrow, EditorHitTarget::Curve),
            (ToolKind::Text, EditorHitTarget::Bubble),
            (ToolKind::Shape, EditorHitTarget::FillColor),
            (ToolKind::Lens, EditorHitTarget::LensReset),
            (ToolKind::Spotlight, EditorHitTarget::SpotDelta(25)),
        ] {
            for (dark, scale) in [(false, 1.0), (true, 1.5)] {
                view.active_tool = Some(tool);
                view.dark_mode = dark;
                view.scale_factor = scale;
                let layout = EditorLayout::compute(view.win_w, view.win_h, 640., 320., 1., Some(tool), false, &[]);
                let button = layout.items.iter().find(|i| i.target == target).unwrap().rect;
                let pw = (view.win_w * scale) as u32;
                let ph = ((layout.toolbar_height + layout.subbar_height) * scale) as u32;
                let render = |state: &EditorRenderState<'_>| {
                    let mut pixels = vec![0; (pw * ph * 4) as usize];
                    draw_toolbar(&mut pixels, pw, ph, state, &text, &layout, EditorTheme::for_dark_mode(dark));
                    pixels
                };
                view.cursor = Point::new(-1., -1.);
                let idle = render(&view);
                view.cursor = Point::new(button.x + 5., button.y + 5.);
                let hovered = render(&view);
                let top = (pw as f64 * layout.toolbar_height * scale * 4.) as usize;
                assert!(idle[..top] != hovered[..top], "{target:?} hint");
                assert!(idle[top..] != hovered[top..], "{target:?} highlight");
            }
        }
    }

    #[test]
    fn annotation_controls_are_clickable_and_solid_has_no_strength() {
        let text = TextRenderer::load_system();
        let scene = SceneGraph::new();
        let base = vec![255; 1280 * 480 * 4];
        let styles = ToolStyleMemory {
            privacy_sub: PrivacySubTool::Solid,
            ..Default::default()
        };
        let mut view = state(&base, &scene, &styles);
        for (tool, target) in [
            (ToolKind::Step, EditorHitTarget::StepDelta(-1)),
            (ToolKind::Step, EditorHitTarget::StepDelta(1)),
            (ToolKind::Privacy, EditorHitTarget::SubPrivacy(PrivacySubTool::Solid)),
        ] {
            view.active_tool = Some(tool);
            let (_, layout) = render_editor_window(&view, &text);
            let rect = layout.items.iter().find(|i| i.target == target).unwrap().rect;
            assert_eq!(layout.hit_test(Point::new(rect.x + 5.0, rect.y + 5.0)), Some(target));
            if tool == ToolKind::Privacy {
                assert!(!layout.items.iter().any(|i| matches!(i.target, EditorHitTarget::Size(_))));
            }
        }
    }

    #[test]
    fn handles_follow_drag_order_and_quadratic_midpoint() {
        let start = Point::new(10., 20.);
        let end = Point::new(90., 60.);
        let color = PRESET_COLORS[0];
        let size = StrokeSize::Medium;
        let arrow = Annotation::Arrow { start, end, color, size };
        let curve = Annotation::Curve {
            start, end, control: Some(Point::new(70., 0.)), double: true, color, size,
        };
        assert_eq!(handles(&arrow), [start, Point::new(50., 40.), end]);
        assert_eq!(handles(&curve), [start, Point::new(60., 20.), end]);
        let rect = Rect::new(90., 60., -80., -40.);
        for item in [
            Annotation::Solid { rect },
            Annotation::Blur { rect, radius: 3 },
            Annotation::Mosaic { rect, block: 6 },
            Annotation::Spotlight { rect, ellipse: true, opacity: 100 },
            Annotation::Filled { rect, ellipse: false, color, fill: color, size },
            Annotation::Rect { rect, color, size, radius: 0. },
            Annotation::Ellipse { rect, color, size },
        ] {
            assert_eq!(handles(&item), [start, end]);
        }
        let lens = Annotation::Lens {
            source: Rect::new(40., 30., 20., 20.), mirror: rect, round: true,
        };
        assert_eq!(handles(&lens), [Point::new(50., 40.), end]);
        let bubble = Annotation::Bubble { pos: start, tip: end, color, size, text: "A".into() };
        assert_eq!(handles(&bubble), [end]);
        assert!(handles(&Annotation::Step { center: start, number: 1, color, size }).is_empty());
    }

    fn window_pixel(frame: &[u8], x: usize, y: usize) -> &[u8] {
        let offset = (y * 860 + x) * 4;
        &frame[offset..offset + 4]
    }

    #[test]
    fn offscreen_lens_uses_native_pixels_with_privacy_in_either_draft_order() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let mut base = [255; 4].repeat(1280 * 480);
        let color = [50, 90, 180, 255];
        for y in 20..60 {
            for x in 30..70 {
                let i = (y * 1280 + x) * 4;
                base[i..i + 4].copy_from_slice(&color);
            }
        }
        let source = Rect::new(30., 20., 40., 40.);
        let lens = Annotation::Lens {
            source, mirror: Rect::new(600., 200., 80., 80.), round: true,
        };
        let mask = Annotation::Solid { rect: source };
        let mut cache = EditorRenderCache::default();
        let pan = Point::new(0., 0.);
        for (first, second) in [(&lens, &mask), (&mask, &lens)] {
            let mut scene = SceneGraph::new();
            scene.push(first.clone());
            scene.selected_index = None;
            let mut view = state(&base, &scene, &styles);
            view.zoom = 4.;
            view.draft = Some(second);
            let draft = cache.render(&view, &text, pan).0;
            assert_eq!(window_pixel(draft, 430, 155), [0, 0, 0, 255]);
            assert!(cache.scaled.is_empty());
            assert!(cache.committed.len() <= (860 + 128) * (210 + 128) * 4);
            view.draft = None;
            let restored = cache.render(&view, &text, pan).0;
            let expected = if first == &lens { color } else { [255; 4] };
            assert_eq!(window_pixel(restored, 430, 155), expected);
            scene.push(second.clone());
            scene.selected_index = None;
            let mut view = state(&base, &scene, &styles);
            view.zoom = 4.;
            let frame = cache.render(&view, &text, Point::new(80., 0.)).0;
            assert_eq!(window_pixel(frame, 510, 155), [0, 0, 0, 255]);
        }
    }

    #[test]
    fn retina_lens_preserves_detail_lost_in_the_scaled_background() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base = [0, 0, 0, 255, 255, 255, 255, 255].repeat(1280 * 480 / 2);
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Lens {
            source: Rect::new(40., 100., 40., 40.),
            mirror: Rect::new(280., 80., 80., 80.),
            round: false,
        });
        scene.selected_index = None;
        let mut view = state(&base, &scene, &styles);
        view.img_logical_w = 640.;
        view.img_logical_h = 240.;
        let (frame, _) = render_editor_window(&view, &text);
        assert_eq!(window_pixel(&frame, 300, 130), [128, 128, 128, 255]);
        assert_eq!(window_pixel(&frame, 430, 155), [0, 0, 0, 255]);
        assert_eq!(window_pixel(&frame, 431, 155), [255; 4]);
    }

    #[test]
    fn spotlight_draft_restores_union_after_cancel() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base = vec![255; 1280 * 480 * 4];
        let spot = |x| Annotation::Spotlight {
            rect: Rect::new(x, 210., 60., 60.), ellipse: false, opacity: 128,
        };
        let mut scene = SceneGraph::new();
        scene.push(spot(610.));
        scene.selected_index = None;
        let mut cache = EditorRenderCache::default();
        let pan = Point::new(0., 0.);
        let mut view = state(&base, &scene, &styles);
        let initial = cache.render(&view, &text, pan).0.to_vec();
        let draft = spot(710.);
        view.draft = Some(&draft);
        let frame = cache.render(&view, &text, pan).0;
        assert_eq!(window_pixel(frame, 430, 155), [255; 4]);
        assert_eq!(window_pixel(frame, 530, 155), [255; 4]);
        assert_eq!(window_pixel(frame, 330, 155), [127, 127, 127, 255]);
        view.draft = None;
        assert!(cache.render(&view, &text, pan).0 == initial);
    }

    #[test]
    fn selection_handles_refresh_during_preview_and_stay_out_of_export() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base = vec![255; 1280 * 480 * 4];
        let mut scene = SceneGraph::new();
        let mask = |x| Annotation::Solid { rect: Rect::new(x, 240., 100., 40.) };
        scene.push(mask(640.));
        let mut cache = EditorRenderCache::default();
        let pan = Point::new(0., 0.);
        let frame = cache.render(&state(&base, &scene, &styles), &text, pan).0;
        assert_eq!(window_pixel(frame, 430, 155), [255; 4]);
        scene.preview_replace(0, mask(620.));
        let frame = cache.render(&state(&base, &scene, &styles), &text, pan).0;
        assert_eq!(window_pixel(frame, 410, 155), [255; 4]);
        assert_ne!(window_pixel(frame, 430, 155), [255; 4]);
        let export = export_editor_rgba(&base, 1280, 480, 1., &scene, &text);
        let i = (240 * 1280 + 620) * 4;
        assert_eq!(&export[i..i + 4], [0, 0, 0, 255]);
        scene.selected_index = None;
        let frame = cache.render(&state(&base, &scene, &styles), &text, pan).0;
        assert_eq!(window_pixel(frame, 410, 155), [0, 0, 0, 255]);
        assert!(export == export_editor_rgba(&base, 1280, 480, 1., &scene, &text));
    }

    #[test]
    fn large_resize_releases_cached_storage_but_small_steps_reuse_it() {
        let mut pixels = vec![255; 8 * 1024 * 1024];
        let capacity = pixels.capacity();
        resize_pixels(&mut pixels, 7 * 1024 * 1024);
        assert_eq!(pixels.capacity(), capacity);
        resize_pixels(&mut pixels, 1024 * 1024);
        assert!(pixels.capacity() < capacity / 4);
    }

    #[test]
    fn cached_draft_restores_pixels_after_move_cancel_and_undo() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base = vec![255; 1280 * 480 * 4];
        let mut scene = SceneGraph::new();
        let mut cache = EditorRenderCache::default();
        let pan = Point::new(0.0, 0.0);
        let rect = |x| Annotation::Rect {
            rect: Rect::new(x, 180.0, 60.0, 30.0),
            color: PRESET_COLORS[0],
            size: StrokeSize::Medium,
            radius: 2.0,
        };
        let mut view = state(&base, &scene, &styles);
        let before = cache.render(&view, &text, pan).0.to_vec();
        let drafts = [195.0, 500.0, 805.0].map(rect);
        for draft in &drafts {
            view.draft = Some(draft);
            let actual = cache.render(&view, &text, pan).0;
            assert!(actual != before);
            assert!(actual == render_editor_window(&view, &text).0);
            view.draft = None;
        }
        assert!(cache.draft.len() < 100 * 60 * 4);
        assert!(cache.render(&view, &text, pan).0 == before);
        assert!(cache.scaled.is_empty());
        scene.push(rect(500.0));
        let view = state(&base, &scene, &styles);
        let committed = cache.render(&view, &text, pan).0.to_vec();
        assert!(committed != before);
        assert!(!cache.committed.is_empty());
        assert!(scene.undo());
        assert!(scene.can_redo());
        let view = state(&base, &scene, &styles);
        let (restored, layout) = cache.render(&view, &text, pan);
        // Undo enables Redo, so only the canvas matches the initial frame.
        let canvas = (layout.toolbar_height * view.win_w) as usize * 4;
        assert!(restored[canvas..] == before[canvas..]);
        assert!(restored == render_editor_window(&view, &text).0);
    }

    #[test]
    fn clipped_privacy_matches_full_image_at_native_scale() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base: Vec<_> = (0..1280 * 480)
            .flat_map(|i| [i as u8, (i / 1280) as u8, 3, 255])
            .collect();
        let rect = Rect::new(11.0, 17.0, 770.0, 206.0);
        for mask in [
            Annotation::Blur { rect, radius: 16 },
            Annotation::Mosaic { rect, block: 16 },
            Annotation::Solid { rect },
        ] {
            let mut scene = SceneGraph::new();
            scene.push(mask);
            scene.selected_index = None;
            let expected = export_editor_rgba(&base, 1280, 480, 1.0, &scene, &text);
            let view = state(&base, &scene, &styles);
            let mut cache = EditorRenderCache::default();
            for dx in [-30.0, 7.0] {
                let (frame, layout) = cache.render(&view, &text, Point::new(dx, 0.0));
                for y in 50..260 {
                    let start = y * 860 * 4;
                    let source = ((y + (-layout.image_rect.y) as usize) * 1280
                        + (-layout.image_rect.x) as usize)
                        * 4;
                    assert!(frame[start..start + 860 * 4] == expected[source..source + 860 * 4]);
                }
            }
        }
    }

    #[test]
    fn retina_preview_averages_pixels_and_keeps_logical_annotation_positions() {
        let text = TextRenderer::load_system();
        let styles = ToolStyleMemory::default();
        let base = [0, 0, 0, 255, 255, 255, 255, 255].repeat(1280 * 480 / 2);
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Rect {
            rect: Rect::new(60.0, 72.0, 80.0, 50.0),
            color: PRESET_COLORS[0],
            size: StrokeSize::Medium,
            radius: 2.0,
        });
        let mut view = state(&base, &scene, &styles);
        view.img_logical_w = 640.0;
        view.img_logical_h = 240.0;
        view.active_tool = Some(ToolKind::Privacy);
        let (frame, layout) = render_editor_window(&view, &text);
        assert!(!layout
            .items
            .iter()
            .any(|i| matches!(i.target, EditorHitTarget::Color(_))));
        let pixel = |x: usize, y: usize| {
            let index =
                ((y + layout.image_rect.y as usize) * 860 + x + layout.image_rect.x as usize) * 4;
            &frame[index..index + 4]
        };
        assert_eq!(pixel(40, 90), &[128, 128, 128, 255]);
        assert_eq!(pixel(60, 90), PRESET_COLORS[0]);
    }
}
