use super::{EditorAction, ShottrEditorSession};
use inkcap_core::{
    Annotation, PenSubTool, PrivacySubTool, Rect, SceneGraph, ShapeSubTool, StrokeSize, ToolKind,
    ToolStyle, ToolStyleMemory, PRESET_COLORS,
};
use inkcap_render::EditorHitTarget as Hit;
use tao::keyboard::Key;

const ZOOMS: [u8; 4] = [15, 20, 30, 40];

impl ShottrEditorSession {
    pub(super) fn select_style(&mut self, index: usize) {
        if let Some(object) = self.scene.items().get(index) {
            self.hex_input = None;
            self.active_tool = Some(read_style(object, &mut self.styles));
            self.scene.selected_index = Some(index);
        }
    }

    pub(super) fn apply_property(&mut self, target: Hit) -> EditorAction {
        let Some(tool) = self.active_tool else {
            return EditorAction::None;
        };
        self.hex_input = None;
        if matches!(target, Hit::CustomColor | Hit::FillColor) {
            let fill = target == Hit::FillColor;
            let [r, g, b, _] = if fill { self.styles.fill } else { self.styles.style_for(tool).color };
            self.hex_input = Some((fill, format!("{r:02X}{g:02X}{b:02X}")));
        } else {
            change_property(&mut self.scene, &mut self.styles, tool, target, None);
        }
        EditorAction::Redraw
    }

    pub(super) fn hex_key(&mut self, key: &Key) -> EditorAction {
        let Some((fill, input)) = self.hex_input.as_mut() else {
            return EditorAction::None;
        };
        match key {
            Key::Escape => self.hex_input = None,
            Key::Backspace => {
                input.pop();
            }
            Key::Delete => input.clear(),
            Key::Character(chars) => type_hex(input, chars),
            Key::Enter => {
                if let (Some(tool), Some(rgb)) = (self.active_tool, parse_hex(input)) {
                    let target = if *fill { Hit::FillColor } else { Hit::CustomColor };
                    change_property(&mut self.scene, &mut self.styles, tool, target, Some(rgb));
                    self.hex_input = None;
                }
            }
            _ => {}
        }
        EditorAction::Redraw
    }
}

fn type_hex(input: &mut String, chars: &str) {
    let digits = chars.strip_prefix('#').unwrap_or(chars);
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    // A complete value acts as a selection, including the initial swatch.
    if input.len() == 6 || digits.len() == 6 {
        input.clear();
    }
    if input.len() + digits.len() <= 6 {
        input.push_str(&digits.to_ascii_uppercase());
    }
}

fn parse_hex(input: &str) -> Option<[u8; 3]> {
    if !input.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match input.len() {
        6 => {
            let [_, r, g, b] = u32::from_str_radix(input, 16).ok()?.to_be_bytes();
            Some([r, g, b])
        }
        3 => {
            let n = u16::from_str_radix(input, 16).ok()?;
            Some([8, 4, 0].map(|shift| ((n >> shift) & 15) as u8 * 17))
        }
        _ => None,
    }
}

fn read_style(object: &Annotation, styles: &mut ToolStyleMemory) -> ToolKind {
    use Annotation::*;
    match *object {
        Rect { color, size, .. } | Ellipse { color, size, .. } | Filled { color, size, .. } => {
            styles.shape = ToolStyle { color, size };
            let ellipse = matches!(object, Ellipse { .. } | Filled { ellipse: true, .. });
            styles.shape_sub = if ellipse { ShapeSubTool::Ellipse } else { ShapeSubTool::Rect };
            if let Filled { fill, .. } = *object {
                styles.fill = fill;
            } else {
                styles.fill[3] = 0;
            }
            ToolKind::Shape
        }
        Arrow { color, size, .. } | Curve { color, size, .. } => {
            styles.arrow = ToolStyle { color, size };
            styles.curved = matches!(object, Curve { control: Some(_), .. });
            styles.double = matches!(object, Curve { double: true, .. });
            ToolKind::Arrow
        }
        Text { color, size, .. } | Bubble { color, size, .. } => {
            styles.text = ToolStyle { color, size };
            styles.bubble = matches!(object, Bubble { .. });
            ToolKind::Text
        }
        Step { color, size, .. } => {
            styles.step = ToolStyle { color, size };
            ToolKind::Step
        }
        Freehand { color, size, highlighter, .. } => {
            styles.pen_sub = if highlighter { PenSubTool::Highlighter } else { PenSubTool::FreePen };
            *styles.style_mut_for(ToolKind::Pen) = ToolStyle { color, size };
            ToolKind::Pen
        }
        Solid { .. } => {
            styles.privacy_sub = PrivacySubTool::Solid;
            ToolKind::Privacy
        }
        Mosaic { block, .. } | Blur { radius: block, .. } => {
            styles.privacy_sub =
                if matches!(object, Mosaic { .. }) { PrivacySubTool::Mosaic } else { PrivacySubTool::Blur };
            styles.privacy.size =
                StrokeSize::ALL.into_iter().min_by_key(|size| size.mosaic_block().abs_diff(block)).unwrap();
            ToolKind::Privacy
        }
        Lens { source, mirror, round } => {
            styles.lens_round = round;
            if source.w > 0. && source.h > 0. {
                // A crop can clip one axis of the source without resizing the mirror.
                let ratio = (mirror.w / source.w).min(mirror.h / source.h);
                let distance = |z: &u8| (ratio * 10. - f64::from(*z)).abs();
                styles.lens_zoom =
                    ZOOMS.into_iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap();
            }
            ToolKind::Lens
        }
        Spotlight { ellipse, opacity, .. } => {
            styles.spot_ellipse = ellipse;
            styles.spot_opacity = opacity;
            ToolKind::Spotlight
        }
    }
}

fn change_property(
    scene: &mut SceneGraph,
    styles: &mut ToolStyleMemory,
    tool: ToolKind,
    target: Hit,
    rgb: Option<[u8; 3]>,
) {
    let selected = scene.selected_index.and_then(|i| scene.items().get(i).map(|item| (i, item)));
    // Derive toggles from the selected object, even after an undo or a tool switch.
    let mut current = *styles;
    let selected = selected.filter(|(_, item)| read_style(item, &mut current) == tool);
    if selected.is_some() {
        *styles = current;
    }
    match target {
        Hit::Color(index) => {
            let Some(&color) = PRESET_COLORS.get(index) else { return };
            styles.style_mut_for(tool).color = color;
        }
        Hit::CustomColor => {
            let Some(rgb) = rgb else { return };
            styles.style_mut_for(tool).color[..3].copy_from_slice(&rgb);
        }
        Hit::Size(size) => styles.style_mut_for(tool).size = size,
        Hit::SubShape(shape) => styles.shape_sub = shape,
        Hit::SubPrivacy(privacy) => styles.privacy_sub = privacy,
        Hit::SubPen(pen) => styles.pen_sub = pen,
        Hit::Curve => styles.curved = !styles.curved,
        Hit::DoubleArrow => styles.double = !styles.double,
        Hit::Bubble => styles.bubble = !styles.bubble,
        Hit::FillColor => {
            let Some(rgb) = rgb else { return };
            styles.fill[..3].copy_from_slice(&rgb);
            if styles.fill[3] == 0 {
                styles.fill[3] = 255;
            }
        }
        Hit::FillDelta(delta) => styles.fill[3] = styles.fill[3].saturating_add_signed(delta),
        Hit::SpotDelta(delta) => styles.spot_opacity = styles.spot_opacity.saturating_add_signed(delta),
        Hit::SpotEllipse => styles.spot_ellipse = !styles.spot_ellipse,
        Hit::LensRound => styles.lens_round = !styles.lens_round,
        Hit::LensZoom(z) if ZOOMS.contains(&z) => styles.lens_zoom = z,
        Hit::StepDelta(delta) if selected.is_none() => {
            scene.adjust_step_start(delta);
            return;
        }
        Hit::StepDelta(_) | Hit::LensReset => {}
        _ => return,
    }
    if let Some((index, item)) = selected {
        let updated = update_object(scene, item.clone(), styles, tool, target);
        scene.replace(index, updated);
    }
}

fn centered(center: Rect, w: f64, h: f64) -> Rect {
    Rect::new(center.x + (center.w - w) * 0.5, center.y + (center.h - h) * 0.5, w, h)
}

fn update_object(
    scene: &SceneGraph,
    mut item: Annotation,
    styles: &ToolStyleMemory,
    tool: ToolKind,
    target: Hit,
) -> Annotation {
    use Annotation::*;
    let style = styles.style_for(tool);
    match (&mut item, target) {
        (Step { number, .. }, Hit::StepDelta(delta)) => {
            *number = number.saturating_add_signed(delta).max(1);
        }
        (Lens { round, .. }, Hit::LensRound) => *round = styles.lens_round,
        (Lens { source, mirror, .. }, Hit::LensZoom(z)) => {
            let ratio = 10. / f64::from(z);
            *source = centered(*source, mirror.w * ratio, mirror.h * ratio);
        }
        (Lens { source, mirror, .. }, Hit::LensReset) => {
            *mirror = centered(*source, mirror.w, mirror.h);
        }
        (Spotlight { ellipse, opacity, .. }, Hit::SpotEllipse | Hit::SpotDelta(_)) => {
            *ellipse = styles.spot_ellipse;
            *opacity = styles.spot_opacity;
        }
        (Curve { double, control: Some(_), .. }, Hit::DoubleArrow) => {
            *double = styles.double;
        }
        (Arrow { start, end, .. } | Curve { start, end, .. }, Hit::Curve | Hit::DoubleArrow) => {
            return styles.draft(scene, tool, *start, *end);
        }
        (Text { pos, text, .. } | Bubble { pos, text, .. }, Hit::Bubble) => {
            let mut label = styles.draft(scene, tool, *pos, *pos);
            if let Text { text: value, .. } | Bubble { text: value, .. } = &mut label {
                *value = std::mem::take(text);
            }
            return label;
        }
        // Preserve scaled corner radii and privacy strengths on redundant clicks.
        (Rect { .. }, Hit::SubShape(ShapeSubTool::Rect)) | (Rect { .. }, Hit::FillDelta(_))
            if styles.fill[3] == 0 => {}
        (Mosaic { .. }, Hit::SubPrivacy(PrivacySubTool::Mosaic))
        | (Blur { .. }, Hit::SubPrivacy(PrivacySubTool::Blur)) => {}
        (
            Rect { rect, .. } | Ellipse { rect, .. } | Filled { rect, .. },
            Hit::FillDelta(_) | Hit::FillColor | Hit::SubShape(_),
        ) => {
            let rect = *rect;
            let ToolStyle { color, size } = style;
            let ellipse = styles.shape_sub == ShapeSubTool::Ellipse;
            return if styles.fill[3] > 0 {
                Filled { rect, color, size, ellipse, fill: styles.fill }
            } else if ellipse {
                Ellipse { rect, color, size }
            } else {
                Rect { rect, color, size, radius: 4. }
            };
        }
        (Solid { rect } | Mosaic { rect, .. } | Blur { rect, .. }, Hit::SubPrivacy(_) | Hit::Size(_)) => {
            let rect = *rect;
            let amount = style.size.mosaic_block();
            return match styles.privacy_sub {
                PrivacySubTool::Solid => Solid { rect },
                PrivacySubTool::Mosaic => Mosaic { rect, block: amount },
                PrivacySubTool::Blur => Blur { rect, radius: amount },
            };
        }
        (Freehand { highlighter, color, size, .. }, Hit::SubPen(sub)) => {
            *highlighter = sub == PenSubTool::Highlighter;
            *color = style.color;
            *size = style.size;
        }
        (
            Rect { color, size, .. }
            | Ellipse { color, size, .. }
            | Filled { color, size, .. }
            | Arrow { color, size, .. }
            | Curve { color, size, .. }
            | Text { color, size, .. }
            | Bubble { color, size, .. }
            | Step { color, size, .. }
            | Freehand { color, size, .. },
            Hit::Color(_) | Hit::CustomColor | Hit::Size(_),
        ) => {
            *color = style.color;
            *size = style.size;
        }
        _ => {}
    }
    item
}

#[cfg(test)]
mod tests {
    use inkcap_core::Point;
    use super::*;

    #[test]
    fn hex_replaces_previous_value_without_committing_partial_input() {
        let mut input = "112233".to_owned();
        for digit in ["a", "B", "0", "9", "c", "F"] {
            type_hex(&mut input, digit);
        }
        assert_eq!(parse_hex(&input), Some([0xab, 9, 0xcf]));
        type_hex(&mut input, "#123456");
        assert_eq!(parse_hex(&input), Some([0x12, 0x34, 0x56]));
        type_hex(&mut input, "FF");
        type_hex(&mut input, "字");
        assert_eq!(parse_hex(&input), None);
        type_hex(&mut input, "0");
        assert_eq!(parse_hex(&input), Some([255, 255, 0]));
    }

    #[test]
    fn selected_step_changes_independently_and_undo_restores_it() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        for number in [1, 9] {
            scene.push(Annotation::Step {
                number,
                center: Point::new(10., 20.),
                color: PRESET_COLORS[0],
                size: StrokeSize::Small,
            });
        }
        let original = scene.snapshot();
        scene.selected_index = Some(0);
        change_property(&mut scene, &mut styles, ToolKind::Step, Hit::StepDelta(2), None);
        assert!(matches!(scene.items()[0], Annotation::Step { number: 3, .. }));
        assert_eq!(scene.items()[1], original.items()[1]);
        assert!(scene.undo());
        assert_eq!(scene.items(), original.items());
        change_property(&mut scene, &mut styles, ToolKind::Step, Hit::StepDelta(2), None);
        assert_eq!(scene.next_step_number(), 12);
        assert!(scene.can_redo());
    }

    #[test]
    fn arrow_edits_preserve_custom_control_and_other_presets() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        let control = Point::new(43., 85.);
        let size = StrokeSize::Large.scaled(0.5);
        scene.push(Annotation::Curve {
            start: Point::new(0., 0.),
            end: Point::new(40., 40.),
            control: Some(control),
            double: false,
            color: PRESET_COLORS[2],
            size,
        });
        let original = scene.items()[0].clone();
        change_property(&mut scene, &mut styles, ToolKind::Arrow, Hit::DoubleArrow, None);
        change_property(&mut scene, &mut styles, ToolKind::Arrow, Hit::CustomColor, Some([1, 2, 3]));
        assert!(matches!(scene.items()[0], Annotation::Curve {
            double: true, control: Some(p), size: s, color: [1,2,3,255], ..
        } if p == control && s == size));
        assert_eq!(styles.text, ToolStyleMemory::default().text);
        assert!(scene.undo() && scene.undo());
        assert_eq!(scene.items()[0], original);
    }

    #[test]
    fn shape_fill_and_outline_are_independent() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        let original = Annotation::Ellipse {
            rect: Rect::new(1., 2., 30., 40.),
            color: PRESET_COLORS[3],
            size: StrokeSize::Small,
        };
        scene.push(original.clone());
        change_property(&mut scene, &mut styles, ToolKind::Shape, Hit::FillColor, Some([5, 6, 7]));
        change_property(&mut scene, &mut styles, ToolKind::Shape, Hit::FillDelta(-25), None);
        assert!(matches!(scene.items()[0], Annotation::Filled {
            ellipse: true, fill: [5,6,7,230], color, ..
        } if color == PRESET_COLORS[3]));
        assert!(scene.undo() && scene.undo());
        assert_eq!(scene.items()[0], original);
    }

    #[test]
    fn switching_pen_uses_each_subtool_preset_and_only_edits_the_selection() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        let highlighter = styles.highlighter;
        let points = vec![Point::new(0., 1.), Point::new(2., 3.)];
        scene.push(Annotation::Freehand {
            points: points.clone(),
            color: PRESET_COLORS[2],
            size: StrokeSize::Small,
            highlighter: false,
        });
        let original = scene.items()[0].clone();
        scene.push(Annotation::Freehand {
            points: points.clone(),
            color: PRESET_COLORS[4],
            size: StrokeSize::Medium,
            highlighter: false,
        });
        change_property(&mut scene, &mut styles, ToolKind::Pen, Hit::SubPen(PenSubTool::Highlighter), None);
        let pen = styles.pen;
        change_property(&mut scene, &mut styles, ToolKind::Pen, Hit::Color(1), None);
        assert_eq!(styles.pen, pen);
        assert_eq!(scene.items()[0], original);
        assert!(matches!(&scene.items()[1], Annotation::Freehand {
            highlighter: true, points: path, color, size
        } if *path == points && *color == PRESET_COLORS[1] && *size == highlighter.size));
    }

    #[test]
    fn toggling_bubble_preserves_text_and_size_changes_keep_the_tip() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        scene.push(Annotation::Text {
            pos: Point::new(10., 20.),
            text: "图注".into(),
            color: PRESET_COLORS[2],
            size: StrokeSize::Small,
        });
        change_property(&mut scene, &mut styles, ToolKind::Text, Hit::Bubble, None);
        let Annotation::Bubble { tip, .. } = scene.items()[0] else { panic!() };
        change_property(&mut scene, &mut styles, ToolKind::Text, Hit::Size(StrokeSize::Large), None);
        assert!(matches!(&scene.items()[0], Annotation::Bubble {
            tip: p, text, size: StrokeSize::Large, ..
        } if *p == tip && text == "图注"));
    }

    #[test]
    fn spotlight_opacity_saturates_and_does_not_leak_to_unselected_objects() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        scene.push(Annotation::Spotlight { rect: Rect::new(0., 0., 90., 50.), ellipse: false, opacity: 240 });
        change_property(&mut scene, &mut styles, ToolKind::Spotlight, Hit::SpotDelta(25), None);
        scene.selected_index = None;
        change_property(&mut scene, &mut styles, ToolKind::Spotlight, Hit::SpotEllipse, None);
        assert!(styles.spot_ellipse);
        assert!(matches!(scene.items()[0], Annotation::Spotlight { opacity: 255, ellipse: false, .. }));
    }

    #[test]
    fn lens_zoom_keeps_centers_and_reset_only_moves_mirror() {
        let mut scene = SceneGraph::new();
        let mut styles = ToolStyleMemory::default();
        let mirror = Rect::new(100., 120., 80., 40.);
        scene.push(Annotation::Lens { source: Rect::new(20., 30., 40., 20.), mirror, round: false });
        change_property(&mut scene, &mut styles, ToolKind::Lens, Hit::LensZoom(40), None);
        let source = Rect::new(30., 35., 20., 10.);
        assert_eq!(scene.items()[0], Annotation::Lens { source, mirror, round: false });
        change_property(&mut scene, &mut styles, ToolKind::Lens, Hit::LensReset, None);
        assert_eq!(
            scene.items()[0],
            Annotation::Lens { source, mirror: Rect::new(0., 20., 80., 40.), round: false }
        );
        assert!(scene.undo());
        assert_eq!(scene.items()[0], Annotation::Lens { source, mirror, round: false });
    }
}
