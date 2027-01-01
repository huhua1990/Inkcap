use inkcap_core::{
    AiPreset, CaptureMode, CaptureStateMachine, ColorCopyFormat, DisplayFrame, Point, Rect,
    ResizeHandle, ToolKind,
};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Stroke, Transform};

use crate::canvas::{ellipse_path, rasterize_scene_rgba, rounded_rect_path};
use crate::font::TextRenderer;
use crate::icons::{draw_icon, IconKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordOverlayOptions {
    pub sys_audio: bool,
    pub mic: bool,
    pub format_gif: bool,
    pub retina_2x: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayPurpose {
    Screenshot,
    Record(RecordOverlayOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HudHitTarget {
    Solid,
    Step,
    StepDelta(i32),
    StepColor,
    StepSize,
    Undo,
    Redo,
    CopyDone,
    EnterEditor,
    Pin,
    Ocr,
    AiToggle,
    Save,
    RecordStart,
    RecordFullscreen,
    RecordToggleSysAudio,
    RecordToggleMic,
    RecordToggleFormat,
    RecordToggleRetina,
}

#[derive(Debug, Clone)]
pub struct HudItem {
    pub rect: Rect,
    pub target: HudHitTarget,
}

#[derive(Debug, Clone, Default)]
pub struct HudLayout {
    pub capsule_rect: Option<Rect>,
    pub divider_x: Option<f64>,
    pub items: Vec<HudItem>,
}

impl HudLayout {
    pub fn hit_test(&self, p: Point) -> Option<HudHitTarget> {
        for item in self.items.iter().rev() {
            if item.rect.contains(p) {
                return Some(item.target.clone());
            }
        }
        None
    }

    pub fn contains_hud(&self, p: Point) -> bool {
        self.capsule_rect.is_some_and(|r| r.contains(p))
    }

    /// Compute the refined Shottr Stage ① quick-action capsule:
    /// `[Pin] [OCR] [Save] | [复制] [编辑]` — every button has a crisp vector icon and exact measured width.
    pub fn compute(sm: &CaptureStateMachine, text: &TextRenderer) -> Self {
        Self::compute_for(sm, OverlayPurpose::Screenshot, text)
    }

    /// Compute the action capsule for either Screenshot or Recording selection mode.
    pub fn compute_for(sm: &CaptureStateMachine, purpose: OverlayPurpose, text: &TextRenderer) -> Self {
        let mut layout = Self::default();
        let fs = 11.5f32;
        let icon_w = 13.0f64;
        let icon_gap = 5.0f64;
        let btn_pad = 9.0f64;

        if let OverlayPurpose::Record(opts) = purpose {
            if sm.mode == CaptureMode::Selecting {
                let fs_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("全屏录制", fs) as f64;
                let hint_w = text.measure_width("拖拽框选区域或单击窗口 · Esc 取消", 11.0) as f64;
                let cap_h = 38.0;
                let pad_x = 8.0;
                let gap = 10.0;
                let cap_w = pad_x * 2.0 + fs_w + gap + hint_w + 4.0;
                let cx = ((sm.bounds.w - cap_w) * 0.5).max(10.0);
                let cy = 22.0;
                layout.capsule_rect = Some(Rect::new(cx, cy, cap_w, cap_h));
                layout.items.push(HudItem {
                    rect: Rect::new(cx + pad_x, cy + 5.0, fs_w, cap_h - 10.0),
                    target: HudHitTarget::RecordFullscreen,
                });
                return layout;
            }

            let Some(sel) = sm.selection else {
                return layout;
            };
            let res_label = if opts.retina_2x { "2×" } else { "1×" };
            let fmt_label = if opts.format_gif { "GIF" } else { "MP4" };

            let res_w = btn_pad * 2.0 + text.measure_width(res_label, fs) as f64;
            let sys_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("系统音", fs) as f64;
            let mic_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("麦克风", fs) as f64;
            let fmt_w = btn_pad * 2.0 + text.measure_width(fmt_label, fs) as f64;
            let fs_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("全屏", fs) as f64;
            let start_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("开始录制", fs) as f64;

            let cap_h = 38.0;
            let pad_x = 6.0;
            let gap = 4.0;
            let div_gap = 11.0;
            let cap_w = pad_x * 2.0
                + res_w
                + gap
                + sys_w
                + gap
                + mic_w
                + gap
                + fmt_w
                + div_gap
                + fs_w
                + gap
                + start_w;

            let cx = (sel.right() - cap_w).clamp(10.0, (sm.bounds.w - cap_w - 10.0).max(10.0));
            let below_y = sel.bottom() + 10.0;
            let cy = if below_y + cap_h + 10.0 <= sm.bounds.h {
                below_y
            } else if sel.y - cap_h - 10.0 >= 10.0 {
                sel.y - cap_h - 10.0
            } else {
                (sel.bottom() - cap_h - 10.0).max(10.0)
            };

            layout.capsule_rect = Some(Rect::new(cx, cy, cap_w, cap_h));
            let by = cy + 5.0;
            let bh = cap_h - 10.0;
            let mut x = cx + pad_x;

            layout.items.push(HudItem { rect: Rect::new(x, by, res_w, bh), target: HudHitTarget::RecordToggleRetina });
            x += res_w + gap;
            layout.items.push(HudItem { rect: Rect::new(x, by, sys_w, bh), target: HudHitTarget::RecordToggleSysAudio });
            x += sys_w + gap;
            layout.items.push(HudItem { rect: Rect::new(x, by, mic_w, bh), target: HudHitTarget::RecordToggleMic });
            x += mic_w + gap;
            layout.items.push(HudItem { rect: Rect::new(x, by, fmt_w, bh), target: HudHitTarget::RecordToggleFormat });
            x += fmt_w;

            layout.divider_x = Some(x + div_gap * 0.5);
            x += div_gap;

            layout.items.push(HudItem { rect: Rect::new(x, by, fs_w, bh), target: HudHitTarget::RecordFullscreen });
            x += fs_w + gap;
            layout.items.push(HudItem { rect: Rect::new(x, by, start_w, bh), target: HudHitTarget::RecordStart });
            return layout;
        }

        if sm.mode != CaptureMode::Editing {
            return layout;
        }
        let Some(sel) = sm.selection else {
            return layout;
        };

        let pin_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("贴图", fs) as f64;
        let ocr_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("OCR", fs) as f64;
        let save_w = 32.0;
        let copy_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("复制", fs) as f64;
        let edit_w = btn_pad * 2.0 + icon_w + icon_gap + text.measure_width("编辑", fs) as f64;

        let cap_h = 38.0;
        let pad_x = 6.0;
        let gap = 4.0;
        let div_gap = 11.0;
        let step_active = sm.active_tool == Some(ToolKind::Step);
        let mut tools = vec![(HudHitTarget::Solid, 44.0), (HudHitTarget::Step, 44.0)];
        if step_active {
            tools.extend([
                (HudHitTarget::StepDelta(-1), 26.0),
                (HudHitTarget::StepDelta(1), 26.0),
                (HudHitTarget::StepColor, 28.0),
                (HudHitTarget::StepSize, 28.0),
            ]);
        }
        tools.extend([(HudHitTarget::Undo, 26.0), (HudHitTarget::Redo, 26.0)]);
        let tools_w: f64 = tools.iter().map(|(_, width)| width + gap).sum();
        let cap_w = tools_w + pad_x * 2.0 + pin_w + gap + ocr_w + gap + save_w + div_gap + copy_w + gap + edit_w;

        let cx = (sel.right() - cap_w).clamp(10.0, (sm.bounds.w - cap_w - 10.0).max(10.0));
        let below_y = sel.bottom() + 10.0;
        let cy = if below_y + cap_h + 10.0 <= sm.bounds.h {
            below_y
        } else if sel.y - cap_h - 10.0 >= 10.0 {
            sel.y - cap_h - 10.0
        } else {
            (sel.bottom() - cap_h - 10.0).max(10.0)
        };

        layout.capsule_rect = Some(Rect::new(cx, cy, cap_w, cap_h));
        let by = cy + 5.0;
        let bh = cap_h - 10.0;
        let mut x = cx + pad_x;

        for (target, width) in tools {
            layout.items.push(HudItem { rect: Rect::new(x, by, width, bh), target });
            x += width + gap;
        }
        layout.items.push(HudItem { rect: Rect::new(x, by, pin_w, bh), target: HudHitTarget::Pin });
        x += pin_w + gap;

        layout.items.push(HudItem { rect: Rect::new(x, by, ocr_w, bh), target: HudHitTarget::Ocr });
        x += ocr_w + gap;

        layout.items.push(HudItem { rect: Rect::new(x, by, save_w, bh), target: HudHitTarget::Save });
        x += save_w;

        layout.divider_x = Some(x + div_gap * 0.5);
        x += div_gap;

        layout.items.push(HudItem { rect: Rect::new(x, by, copy_w, bh), target: HudHitTarget::CopyDone });
        x += copy_w + gap;

        layout.items.push(HudItem { rect: Rect::new(x, by, edit_w, bh), target: HudHitTarget::EnterEditor });

        layout
    }
}

/// Render Shottr-style Stage ① full-screen 1px crosshair selection overlay.
pub fn render_overlay_frame(
    display: &DisplayFrame,
    sm: &CaptureStateMachine,
    presets: &[AiPreset],
    color_fmt: ColorCopyFormat,
    show_magnifier: bool,
    text_renderer: &TextRenderer,
) -> (Vec<u8>, HudLayout) {
    render_overlay_frame_for(
        display,
        sm,
        OverlayPurpose::Screenshot,
        presets,
        color_fmt,
        show_magnifier,
        text_renderer,
    )
}

/// Render full-screen selection overlay for either Screenshot or Recording mode.
pub fn render_overlay_frame_for(
    display: &DisplayFrame,
    sm: &CaptureStateMachine,
    purpose: OverlayPurpose,
    _presets: &[AiPreset],
    color_fmt: ColorCopyFormat,
    show_magnifier: bool,
    text_renderer: &TextRenderer,
) -> (Vec<u8>, HudLayout) {
    let mut buf = Vec::new();
    let layout = render_overlay_into(
        &mut buf, display, sm, purpose, color_fmt, show_magnifier, text_renderer,
    );
    (buf, layout)
}

pub fn render_overlay_into(
    buf: &mut Vec<u8>,
    display: &DisplayFrame,
    sm: &CaptureStateMachine,
    purpose: OverlayPurpose,
    color_fmt: ColorCopyFormat,
    show_magnifier: bool,
    text_renderer: &TextRenderer,
) -> HudLayout {
    let pw = display.physical_width;
    let ph = display.physical_height;
    let scale = display.scale_factor;
    let s = scale as f32;
    let active_rect = sm.selection.or(sm.hover_window);
    let has_annotations = !sm.scene.is_empty() || sm.draft.is_some();
    let dim_on_copy = active_rect.is_none() && !has_annotations;
    if dim_on_copy {
        copy_dimmed(buf, display.buffer.as_slice());
    } else {
        buf.clear();
        buf.extend_from_slice(display.buffer.as_slice());
    }
    let is_record = matches!(purpose, OverlayPurpose::Record(_));
    let accent = if is_record {
        Color::from_rgba8(255, 59, 48, 255)
    } else {
        Color::from_rgba8(0, 122, 255, 255)
    };
    let accent_rgb = if is_record { [255u8, 59, 48] } else { [0u8, 122, 255] };

    // 1. Optional live annotations if any exist in scene.
    if has_annotations {
        rasterize_scene_rgba(
            buf,
            pw,
            ph,
            0.0,
            0.0,
            scale,
            &sm.scene,
            sm.draft.as_ref(),
            text_renderer,
        );
    }

    // 2. Soft Shottr 28% dim outside the active selection or hovered window.
    let layout = HudLayout::compute_for(sm, purpose, text_renderer);
    let mut size_badge = None;
    if let Some(sel) = active_rect {
        let (sx, sy, sw, sh) = sel.to_physical(scale);
        let x1 = (sx + sw).min(pw);
        let y1 = (sy + sh).min(ph);
        dim_outside_soft(buf, pw, ph, sx, sy, x1, y1);
    } else if !dim_on_copy {
        dim(buf);
    }

    // 3. Signature full-screen 1px hairline crosshair in Selecting mode.
    if sm.mode == CaptureMode::Selecting {
        draw_crosshair_lines(buf, pw, ph, sm.cursor, scale, accent_rgb);
    }

    // 4. Selection border + precision 8 handles + compact centered dimension pill.
    if let Some(sel) = active_rect {
        let x = (sel.x * scale) as f32;
        let y = (sel.y * scale) as f32;
        let w = (sel.w * scale) as f32;
        let h = (sel.h * scale) as f32;

        if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
            if let Some(path) = rounded_rect_path(x, y, w, h, 1.5) {
                let mut paint = Paint::default();
                paint.set_color(accent);
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: if sm.selection.is_some() { 1.6 * s } else { 2.0 * s },
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }

            if sm.selection.is_some() {
                for handle in ResizeHandle::ALL {
                    let hp = sel.handle_position(handle);
                    let hovered = hp.distance_to(sm.cursor) <= 9.0;
                    let radius = if hovered { 5.5 } else { 4.0 };
                    let hx = (hp.x * scale) as f32;
                    let hy = (hp.y * scale) as f32;
                    if let Some(circle) = ellipse_path(hx, hy, radius * s, radius * s) {
                        let mut fill = Paint::default();
                        fill.set_color(Color::WHITE);
                        fill.anti_alias = true;
                        pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);

                        let mut ring = Paint::default();
                        ring.set_color(accent);
                        ring.anti_alias = true;
                        pixmap.stroke_path(
                            &circle,
                            &ring,
                            &Stroke { width: 1.5 * s, ..Stroke::default() },
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }

        // Physical resolution pill (or even-aligned encoded output size for Recording)
        let label = match purpose {
            OverlayPurpose::Screenshot => {
                let (x, y, phys_w, phys_h) = sel.to_physical(scale);
                if sm.selection.is_some() && sm.mode == CaptureMode::Selecting {
                    let key = if cfg!(target_os = "macos") { "Option" } else { "Alt" };
                    format!("{phys_w} × {phys_h} px  ·  X {x}  Y {y}  ·  按住 {key} 松开鼠标标注")
                } else {
                    format!("{phys_w} × {phys_h} px")
                }
            }
            OverlayPurpose::Record(opts) => {
                let out_scale = if opts.retina_2x { scale } else { 1.0 };
                let out_w = ((sel.w * out_scale).round() as i32).max(16) & !1;
                let out_h = ((sel.h * out_scale).round() as i32).max(16) & !1;
                let tag = if opts.retina_2x { "2×" } else { "1×" };
                if sm.selected_window_id.is_some() && sm.selection.is_some() {
                    format!("{out_w} × {out_h} ({tag}) · 窗口")
                } else {
                    format!("{out_w} × {out_h} ({tag})")
                }
            }
        };
        let pill_h = 24.0;
        let pill_w = text_renderer.measure_width(&label, 11.0) as f64 + 18.0;
        let badge = badge_position(sel, pill_w, pill_h, sm.bounds, layout.capsule_rect);
        size_badge = Some(badge);
        draw_hud_card(buf, pw, ph, scale, badge, 7.0);
        text_renderer.draw_text_centered_rgba(
            buf,
            pw,
            ph,
            ((badge.x + pill_w * 0.5) * scale) as f32,
            ((badge.y + pill_h * 0.5) * scale) as f32,
            &label,
            11.0 * s,
            [245, 245, 247, 255],
        );
    }

    // 5. Minimalist frosted quick-action capsule with crisp vector icons on every button.
    if let Some(cap) = layout.capsule_rect {
        // Subtle floating drop shadow under capsule
        fill_rounded(
            buf,
            pw,
            ph,
            (cap.x * scale) as f32,
            (cap.y * scale) as f32 + 4.0 * s,
            (cap.w * scale) as f32,
            (cap.h * scale) as f32,
            10.0 * s,
            [0, 0, 0, 72],
        );
        draw_hud_card(buf, pw, ph, scale, cap, 10.0);

        if let Some(dx) = layout.divider_x {
            let x = (dx * scale) as f32;
            let y0 = ((cap.y + 9.0) * scale) as f32;
            let h = ((cap.h - 18.0) * scale) as f32;
            fill_rounded(buf, pw, ph, x, y0, s.max(1.0), h, 0.0, [255, 255, 255, 38]);
        }

        if is_record && sm.mode == CaptureMode::Selecting {
            if let Some(first) = layout.items.first() {
                let hx = ((first.rect.right() + 10.0) * scale) as f32;
                let hy = ((cap.y + cap.h * 0.5) * scale) as f32;
                text_renderer.draw_text_vcentered_rgba(
                    buf,
                    pw,
                    ph,
                    hx,
                    hy,
                    "拖拽框选区域或单击窗口 · Esc 取消",
                    11.0 * s,
                    [180, 184, 194, 255],
                );
            }
        }
    }

    let fs = 11.5 * s;
    let icon_sz = 13.0 * s;
    for item in &layout.items {
        let r = item.rect;
        let rx = (r.x * scale) as f32;
        let ry = (r.y * scale) as f32;
        let rw = (r.w * scale) as f32;
        let rh = (r.h * scale) as f32;
        let cy = ry + rh * 0.5;
        let hovered = r.contains(sm.cursor);

        let cx = rx + rw * 0.5;
        let active = matches!(
            (&item.target, sm.active_tool),
            (HudHitTarget::Solid, Some(ToolKind::Privacy))
                | (HudHitTarget::Step, Some(ToolKind::Step))
        );
        if active || (hovered && matches!(item.target,
            HudHitTarget::Solid | HudHitTarget::Step | HudHitTarget::StepDelta(_)
                | HudHitTarget::StepColor | HudHitTarget::StepSize | HudHitTarget::Undo | HudHitTarget::Redo
        )) {
            let bg = if active { [0, 122, 255, 255] } else { [255, 255, 255, 26] };
            fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
        }

        match item.target {
            HudHitTarget::Solid => {
                text_renderer.draw_text_centered_rgba(buf, pw, ph, cx, cy, "遮挡", fs, [255; 4]);
            }
            HudHitTarget::Step => {
                let number;
                let label = if active {
                    number = format!("#{}", sm.scene.next_step_number());
                    &number
                } else {
                    "编号"
                };
                text_renderer.draw_text_centered_rgba(buf, pw, ph, cx, cy, label, fs, [255; 4]);
            }
            HudHitTarget::StepDelta(delta) => {
                let sign = if delta < 0 { "−" } else { "+" };
                text_renderer.draw_text_centered_rgba(buf, pw, ph, cx, cy, sign, 15.0 * s, [255; 4]);
            }
            HudHitTarget::StepColor => {
                fill_rounded(buf, pw, ph, cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s, 7.0 * s, sm.styles.step.color);
            }
            HudHitTarget::StepSize => {
                let label = match sm.styles.step.size {
                    inkcap_core::StrokeSize::Small => "小",
                    inkcap_core::StrokeSize::Medium => "中",
                    inkcap_core::StrokeSize::Large => "大",
                };
                text_renderer.draw_text_centered_rgba(buf, pw, ph, cx, cy, label, fs, [255; 4]);
            }
            HudHitTarget::Undo | HudHitTarget::Redo => {
                let (icon, enabled) = if item.target == HudHitTarget::Undo {
                    (IconKind::Undo, sm.scene.can_undo())
                } else {
                    (IconKind::Redo, sm.scene.can_redo())
                };
                let fg = if enabled { [255; 4] } else { [140, 140, 145, 255] };
                draw_icon(buf, pw, ph, cx, cy, icon_sz, icon, fg);
            }
            HudHitTarget::Pin => {
                if hovered {
                    fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, [255, 255, 255, 26]);
                }
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::Pin, "贴图", fs, [242, 242, 247, 255], text_renderer);
            }
            HudHitTarget::Ocr => {
                if hovered {
                    fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, [255, 255, 255, 26]);
                }
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::Ocr, "OCR", fs, [242, 242, 247, 255], text_renderer);
            }
            HudHitTarget::Save => {
                if hovered {
                    fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, [255, 255, 255, 26]);
                }
                draw_icon(buf, pw, ph, rx + rw * 0.5, cy, icon_sz + s, IconKind::Save, [242, 242, 247, 255]);
            }
            HudHitTarget::CopyDone => {
                let bg = if hovered { [255, 255, 255, 48] } else { [255, 255, 255, 26] };
                fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::Copy, "复制", fs, [255, 255, 255, 255], text_renderer);
            }
            HudHitTarget::EnterEditor => {
                let bg = if hovered { [18, 138, 255, 255] } else { [0, 122, 255, 255] };
                fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::Edit, "编辑", fs, [255, 255, 255, 255], text_renderer);
            }
            HudHitTarget::RecordToggleRetina => {
                if let OverlayPurpose::Record(opts) = purpose {
                    let bg = if opts.retina_2x {
                        [0, 122, 255, 190]
                    } else if hovered {
                        [255, 255, 255, 36]
                    } else {
                        [255, 255, 255, 18]
                    };
                    fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                    let lbl = if opts.retina_2x { "2×" } else { "1×" };
                    text_renderer.draw_text_centered_rgba(buf, pw, ph, rx + rw * 0.5, cy, lbl, fs, [245, 245, 247, 255]);
                }
            }
            HudHitTarget::RecordToggleSysAudio => {
                if let OverlayPurpose::Record(opts) = purpose {
                    let bg = if opts.sys_audio {
                        [52, 199, 89, 175]
                    } else if hovered {
                        [255, 255, 255, 26]
                    } else {
                        [0, 0, 0, 0]
                    };
                    if bg[3] > 0 {
                        fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                    }
                    let fg = if opts.sys_audio { [255, 255, 255, 255] } else { [200, 204, 212, 255] };
                    let ic = if opts.sys_audio { IconKind::Speaker } else { IconKind::SpeakerOff };
                    draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, ic, "系统音", fs, fg, text_renderer);
                }
            }
            HudHitTarget::RecordToggleMic => {
                if let OverlayPurpose::Record(opts) = purpose {
                    let bg = if opts.mic {
                        [52, 199, 89, 175]
                    } else if hovered {
                        [255, 255, 255, 26]
                    } else {
                        [0, 0, 0, 0]
                    };
                    if bg[3] > 0 {
                        fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                    }
                    let fg = if opts.mic { [255, 255, 255, 255] } else { [200, 204, 212, 255] };
                    let ic = if opts.mic { IconKind::Mic } else { IconKind::MicOff };
                    draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, ic, "麦克风", fs, fg, text_renderer);
                }
            }
            HudHitTarget::RecordToggleFormat => {
                if let OverlayPurpose::Record(opts) = purpose {
                    let bg = if hovered { [255, 255, 255, 36] } else { [255, 255, 255, 18] };
                    fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                    let lbl = if opts.format_gif { "GIF" } else { "MP4" };
                    text_renderer.draw_text_centered_rgba(buf, pw, ph, rx + rw * 0.5, cy, lbl, fs, [245, 245, 247, 255]);
                }
            }
            HudHitTarget::RecordFullscreen => {
                let is_top = sm.mode == CaptureMode::Selecting;
                let bg = if is_top {
                    if hovered { [255, 82, 72, 255] } else { [255, 59, 48, 255] }
                } else if hovered {
                    [255, 255, 255, 42]
                } else {
                    [255, 255, 255, 22]
                };
                fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                let lbl = if is_top { "全屏录制" } else { "全屏" };
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::FullscreenFrame, lbl, fs, [255, 255, 255, 255], text_renderer);
            }
            HudHitTarget::RecordStart => {
                let bg = if hovered { [255, 82, 72, 255] } else { [255, 59, 48, 255] };
                fill_rounded(buf, pw, ph, rx, ry, rw, rh, 7.0 * s, bg);
                draw_icon_and_label(buf, pw, ph, rx, cy, 9.0 * s, icon_sz, 5.0 * s, IconKind::RecordDot, "开始录制", fs, [255, 255, 255, 255], text_renderer);
            }
            _ => {}
        }
    }

    if let Some(cap) = layout.capsule_rect {
        let hint = match layout.hit_test(sm.cursor) {
            Some(HudHitTarget::Solid) => "拖动绘制实心遮挡",
            Some(HudHitTarget::Step) => "步骤编号",
            Some(HudHitTarget::StepDelta(_)) => "调整下一个编号",
            Some(HudHitTarget::StepColor) => "切换编号颜色",
            Some(HudHitTarget::StepSize) => "切换编号大小",
            Some(HudHitTarget::Undo) => "撤销",
            Some(HudHitTarget::Redo) => "重做",
            Some(HudHitTarget::Save) if cfg!(target_os = "macos") => "保存  ⌘S",
            Some(HudHitTarget::Save) => "保存  Ctrl+S",
            Some(HudHitTarget::CopyDone) => "复制  Enter",
            Some(HudHitTarget::EnterEditor) => "编辑  E",
            Some(HudHitTarget::RecordStart) => "开始录制  Enter",
            _ => "",
        };
        if !hint.is_empty() {
            let width = text_renderer.measure_width(hint, 11.0) as f64 + 18.0;
            let anchor = Rect::new(sm.cursor.x - width * 0.5, cap.y, width, cap.h);
            let tip = badge_position(anchor, width, 24.0, sm.bounds, size_badge);
            draw_hud_card(buf, pw, ph, scale, tip, 7.0);
            text_renderer.draw_text_centered_rgba(
                buf, pw, ph, ((tip.x + width * 0.5) * scale) as f32,
                ((tip.y + 12.0) * scale) as f32, hint, 11.0 * s, [245, 245, 247, 255],
            );
        }
    }

    // 6. Real-time 11x11 pixel loupe while selecting or when cursor is off capsule.
    if show_magnifier && !is_record && sm.active_tool.is_none() && (sm.mode == CaptureMode::Selecting || !layout.contains_hud(sm.cursor)) {
        draw_pixel_loupe(buf, display, sm, color_fmt, text_renderer, [size_badge, layout.capsule_rect]);
    }

    layout
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_and_label(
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
    let icon_cx = rx + pad_l + icon_sz * 0.5;
    draw_icon(buf, pw, ph, icon_cx, cy, icon_sz, icon, col);
    text.draw_text_vcentered_rgba(buf, pw, ph, rx + pad_l + icon_sz + gap, cy, label, font_px, col);
}

fn draw_crosshair_lines(buf: &mut [u8], pw: u32, ph: u32, cursor: Point, scale: f64, col: [u8; 3]) {
    let cx = (cursor.x * scale).round() as i32;
    let cy = (cursor.y * scale).round() as i32;
    let thickness = (scale.round() as i32).max(1);
    let alpha = 0.72f32;
    let inv = 1.0 - alpha;

    for dy in 0..thickness {
        let y = cy + dy;
        if y < 0 || y >= ph as i32 {
            continue;
        }
        let row = (y as u32) * pw;
        for x in 0..pw {
            let idx = (row + x) as usize * 4;
            buf[idx] = (col[0] as f32 * alpha + buf[idx] as f32 * inv) as u8;
            buf[idx + 1] = (col[1] as f32 * alpha + buf[idx + 1] as f32 * inv) as u8;
            buf[idx + 2] = (col[2] as f32 * alpha + buf[idx + 2] as f32 * inv) as u8;
        }
    }

    for dx in 0..thickness {
        let x = cx + dx;
        if x < 0 || x >= pw as i32 {
            continue;
        }
        for y in 0..ph {
            let idx = (y * pw + x as u32) as usize * 4;
            buf[idx] = (col[0] as f32 * alpha + buf[idx] as f32 * inv) as u8;
            buf[idx + 1] = (col[1] as f32 * alpha + buf[idx + 1] as f32 * inv) as u8;
            buf[idx + 2] = (col[2] as f32 * alpha + buf[idx + 2] as f32 * inv) as u8;
        }
    }
}

fn badge_position(sel: Rect, w: f64, h: f64, bounds: Rect, avoid: Option<Rect>) -> Rect {
    let x = sel.x.clamp(4.0, (bounds.w - w - 4.0).max(4.0));
    let above = avoid.map_or(sel.y, |r| r.y.min(sel.y));
    let below = avoid.map_or(sel.bottom(), |r| r.bottom().max(sel.bottom()));
    for y in [sel.y - h - 7.0, sel.bottom() + 7.0, above - h - 7.0, below + 7.0, sel.y + 8.0] {
        let rect = Rect::new(x, y, w, h);
        if y >= 4.0 && rect.bottom() <= bounds.h - 4.0
            && avoid.and_then(|other| rect.intersect(other)).is_none()
        {
            return rect;
        }
    }
    Rect::new(x, sel.bottom() - h - 8.0, w, h).clamp_within(bounds)
}

fn draw_pixel_loupe(
    buf: &mut [u8],
    display: &DisplayFrame,
    sm: &CaptureStateMachine,
    color_fmt: ColorCopyFormat,
    text: &TextRenderer,
    avoid: [Option<Rect>; 2],
) {
    let (pw, ph) = (display.physical_width, display.physical_height);
    let scale = display.scale_factor;
    let s = scale as f32;
    let loupe_w = 132.0;
    let loupe_h = 128.0;
    let right = sm.cursor.x + 22.0;
    let left = sm.cursor.x - loupe_w - 22.0;
    let below = sm.cursor.y + 22.0;
    let above = sm.cursor.y - loupe_h - 22.0;
    let candidates = [(right, below), (left, below), (right, above), (left, above)];
    let fits = |&(x, y): &(f64, f64)| {
        x >= 0.0 && y >= 0.0 && x + loupe_w <= sm.bounds.w && y + loupe_h <= sm.bounds.h
    };
    let (lx, ly) = candidates.into_iter().filter(fits).find(|&(x, y)| {
        let rect = Rect::new(x, y, loupe_w, loupe_h);
        avoid.iter().flatten().all(|r| rect.intersect(*r).is_none())
    }).or_else(|| candidates.into_iter().find(fits)).unwrap_or((0.0, 0.0));

    fill_rounded(
        buf,
        pw,
        ph,
        (lx * scale) as f32,
        (ly * scale) as f32 + 4.0 * s,
        (loupe_w * scale) as f32,
        (loupe_h * scale) as f32,
        10.0 * s,
        [0, 0, 0, 72],
    );
    draw_hud_card(buf, pw, ph, scale, Rect::new(lx, ly, loupe_w, loupe_h), 10.0);

    let cpx = (sm.cursor.x * scale).round() as i32;
    let cpy = (sm.cursor.y * scale).round() as i32;
    let cell_w = (12.0 * s).max(1.0);
    let cell_h = (11.6 * s).max(1.0);
    let grid_ox = (lx * scale) as i32;
    let grid_oy = (ly * scale) as i32;

    for gy in 0..7i32 {
        for gx in 0..11i32 {
            let sx = cpx + (gx - 5);
            let sy = cpy + (gy - 3);
            let col = if sx >= 0 && sy >= 0 {
                display.buffer.pixel_at(sx as u32, sy as u32).unwrap_or([28, 29, 33, 255])
            } else {
                [28, 29, 33, 255]
            };
            let px0 = (grid_ox + (gx as f32 * cell_w) as i32).max(0) as u32;
            let py0 = (grid_oy + (gy as f32 * cell_h) as i32).max(0) as u32;
            let px1 = (px0 + cell_w as u32).min(pw);
            let py1 = (py0 + cell_h as u32).min(ph);
            for yy in py0..py1 {
                for xx in px0..px1 {
                    let idx = (yy * pw + xx) as usize * 4;
                    buf[idx] = col[0];
                    buf[idx + 1] = col[1];
                    buf[idx + 2] = col[2];
                    buf[idx + 3] = 255;
                }
            }
        }
    }

    if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
        let cx = grid_ox as f32 + 5.0 * cell_w;
        let cy = grid_oy as f32 + 3.0 * cell_h;
        if let Some(path) = rounded_rect_path(cx, cy, cell_w, cell_h, 0.0) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(10, 132, 255, 255));
            pixmap.stroke_path(
                &path,
                &paint,
                &Stroke { width: 1.8 * s, ..Stroke::default() },
                Transform::identity(),
                None,
            );
        }
    }

    let center_rgb = display.pixel_at_logical(sm.cursor.x, sm.cursor.y).unwrap_or([0, 122, 255, 255]);
    let color_str = color_fmt.format_compact([center_rgb[0], center_rgb[1], center_rgb[2]]);
    let coord_str = format!("X:{}  Y:{}", cpx.max(0), cpy.max(0));
    let meta_x = (lx * scale) as f32 + 8.0 * s;
    text.draw_text_vcentered_rgba(buf, pw, ph, meta_x, ((ly + 93.0) * scale) as f32, &coord_str, 10.2 * s, [229, 231, 235, 255]);

    // Tiny color swatch square next to HEX/RGB value
    let sw_y = ((ly + 109.5) * scale) as f32 - 4.5 * s;
    fill_rounded(buf, pw, ph, meta_x, sw_y, 9.0 * s, 9.0 * s, 2.0 * s, [center_rgb[0], center_rgb[1], center_rgb[2], 255]);
    text.draw_text_vcentered_rgba(buf, pw, ph, meta_x + 13.0 * s, ((ly + 109.5) * scale) as f32, &color_str, 10.2 * s, [142, 197, 255, 255]);
    text.draw_text_vcentered_rgba(buf, pw, ph, ((lx + loupe_w - 28.0) * scale) as f32, ((ly + 109.5) * scale) as f32, "按 C", 9.5 * s, [156, 163, 175, 255]);
}

/// Render a clean Shottr-style plain-text clipboard pin card (F3) into an RGBA image.
pub fn render_pin_text_card(text: &str, max_width: u32, text_renderer: &TextRenderer) -> (Vec<u8>, u32, u32) {
    let lines: Vec<&str> = text.lines().take(24).collect();
    let pad = 18u32;
    let font_px = 13.5f32;
    let line_h = 21.0f32;
    let content_w = lines
        .iter()
        .map(|l| text_renderer.measure_width(l, font_px).ceil() as u32)
        .max()
        .unwrap_or(200)
        .clamp(220, max_width.max(240));
    let w = (content_w + pad * 2).min(max_width.max(260));
    let h = (pad * 2 + 22 + (lines.len().max(1) as u32) * line_h as u32).clamp(108, 640);

    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[255, 253, 244, 255]);
    }
    text_renderer.draw_text_rgba(&mut buf, w, h, pad as f32, 12.0, "F3 剪贴板文本", 10.5, [178, 80, 0, 255]);
    for (i, line) in lines.iter().enumerate() {
        let y = (pad + 17) as f32 + i as f32 * line_h;
        text_renderer.draw_text_rgba(&mut buf, w, h, pad as f32, y, line, font_px, [29, 29, 31, 255]);
    }
    (buf, w, h)
}

// Dim each block while it is still in cache on the initial full-screen frame.
fn copy_dimmed(buf: &mut Vec<u8>, source: &[u8]) {
    buf.clear();
    buf.reserve(source.len());
    for block in source.chunks(64 * 1024) {
        let start = buf.len();
        buf.extend_from_slice(block);
        dim(&mut buf[start..]);
    }
}

fn dim(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        px[0] = ((px[0] as u16 * 72) / 100) as u8;
        px[1] = ((px[1] as u16 * 72) / 100) as u8;
        px[2] = ((px[2] as u16 * 74) / 100) as u8;
    }
}

fn dim_outside_soft(buf: &mut [u8], pw: u32, ph: u32, sx0: u32, sy0: u32, sx1: u32, sy1: u32) {
    if sx0 >= sx1 || sy0 >= sy1 {
        dim(buf);
        return;
    }
    let stride = pw as usize * 4;
    dim(&mut buf[..sy0 as usize * stride]);
    for y in sy0..sy1 {
        let row = &mut buf[y as usize * stride..(y as usize + 1) * stride];
        dim(&mut row[..sx0 as usize * 4]);
        dim(&mut row[sx1 as usize * 4..]);
    }
    dim(&mut buf[sy1 as usize * stride..ph as usize * stride]);
}

fn draw_hud_card(buf: &mut [u8], pw: u32, ph: u32, scale: f64, rect: Rect, radius: f32) {
    let s = scale as f32;
    let x = (rect.x * scale) as f32;
    let y = (rect.y * scale) as f32;
    let w = (rect.w * scale) as f32;
    let h = (rect.h * scale) as f32;
    fill_rounded(buf, pw, ph, x, y, w, h, radius * s, [26, 27, 32, 232]);
    if let Some(mut pixmap) = PixmapMut::from_bytes(buf, pw, ph) {
        if let Some(path) = rounded_rect_path(x, y, w, h, radius * s) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, 44));
            paint.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &paint,
                &Stroke { width: s, ..Stroke::default() },
                Transform::identity(),
                None,
            );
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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_hud_targets_fit_and_respond_at_the_screen_edge() {
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut sm = CaptureStateMachine::new(bounds, Some(bounds));
        sm.select_tool(ToolKind::Step);
        let layout = HudLayout::compute(&sm, &TextRenderer::load_system());
        for target in [
            HudHitTarget::Solid, HudHitTarget::Step, HudHitTarget::StepDelta(-1),
            HudHitTarget::StepDelta(1), HudHitTarget::StepSize, HudHitTarget::StepColor,
            HudHitTarget::Undo, HudHitTarget::Redo, HudHitTarget::CopyDone, HudHitTarget::EnterEditor,
        ] {
            let rect = layout.items.iter().find(|i| i.target == target).unwrap().rect;
            assert!(rect.x >= 0.0 && rect.right() <= bounds.right());
            assert_eq!(layout.hit_test(Point::new(rect.x + 2.0, rect.y + 2.0)), Some(target));
        }
    }

    #[test]
    fn size_badge_avoids_toolbar_at_bottom_right() {
        let bounds = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let selection = Rect::new(1180.0, 765.0, 20.0, 35.0);
        let toolbar = Rect::new(890.0, 717.0, 300.0, 38.0);
        let badge = badge_position(selection, 156.0, 24.0, bounds, Some(toolbar));
        assert!(badge.right() <= bounds.right() && badge.bottom() <= bounds.bottom());
        assert!(badge.intersect(toolbar).is_none());
        assert!(badge.intersect(selection).is_none());
    }

    #[test]
    fn first_frame_matches_full_dimming_across_block_boundaries() {
        let mut buf = vec![255; 1024];
        for width in [16385, 16384, 17] {
            let mut expected: Vec<u8> = (0..width * 4).map(|i| i as u8).collect();
            copy_dimmed(&mut buf, &expected);
            dim_outside_soft(&mut expected, width, 1, 0, 0, 0, 0);
            assert_eq!(buf, expected);
        }
    }

    #[test]
    fn dimming_preserves_selection_and_alpha() {
        for (x0, y0, x1, y1) in [(0, 0, 0, 0), (1, 2, 4, 3), (0, 0, 5, 4), (6, 2, 5, 4)] {
            let mut frame = [100, 150, 200, 222].repeat(20);
            dim_outside_soft(&mut frame, 5, 4, x0, y0, x1, y1);
            let mut output = [0; 20];
            crate::rgba_to_softbuffer_u32(&frame, &mut output);
            for (i, px) in frame.chunks_exact(4).enumerate() {
                let x = i as u32 % 5;
                let y = i as u32 / 5;
                let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
                let expected = if inside { [100, 150, 200, 222] } else { [72, 108, 148, 222] };
                assert_eq!(px, expected);
                assert_eq!(output[i], if inside { 0x6496c8 } else { 0x486c94 });
            }
        }
    }
}
