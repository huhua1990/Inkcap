use super::*;
use crate::CaptureStateMachine;

const FRAME: Rect = Rect::new(10.0, 20.0, 100.0, 60.0);
const COLOR: [u8; 4] = PRESET_COLORS[0];

#[test]
fn legacy_and_extended_tool_preferences_round_trip() {
    let mut styles: ToolStyleMemory = toml::from_str(
        r#"
        shape_sub = "Ellipse"
        [text]
        size = "Large"
        color = [1,2,3,4]
    "#,
    )
    .unwrap();
    assert_eq!(styles.text.size, StrokeSize::Large);
    assert_eq!(styles.fill[3], 0);
    assert_eq!(styles.lens_zoom, 20);
    assert!(!styles.curved && !styles.double && !styles.bubble);
    styles.curved = true;
    styles.double = true;
    styles.bubble = true;
    styles.fill = [22, 33, 44, 55];
    styles.lens_round = false;
    styles.lens_zoom = 30;
    styles.spot_ellipse = false;
    styles.spot_opacity = 75;
    for tool in [ToolKind::Lens, ToolKind::Spotlight] {
        styles.style_mut_for(tool).size = StrokeSize::Small;
        assert_eq!(styles.style_for(tool).size, StrokeSize::Small);
    }
    let saved = toml::to_string(&styles).unwrap();
    assert_eq!(toml::from_str::<ToolStyleMemory>(&saved).unwrap(), styles);
}

#[test]
fn drawing_uses_remembered_options_and_rejects_clicks() {
    let mut sm = CaptureStateMachine::new(FRAME, Some(FRAME));
    sm.styles.double = true;
    sm.styles.fill = COLOR;
    sm.styles.shape_sub = ShapeSubTool::Ellipse;
    for tool in [
        ToolKind::Lens,
        ToolKind::Spotlight,
        ToolKind::Shape,
        ToolKind::Arrow,
    ] {
        sm.select_tool(tool);
        sm.on_pointer_down(Point::new(80., 60.));
        sm.on_pointer_up();
        sm.on_pointer_down(Point::new(80., 60.));
        sm.on_pointer_move(Point::new(20., 30.));
        sm.on_pointer_up();
    }
    let items = sm.scene.items();
    assert_eq!(items.len(), 4);
    assert_eq!(
        items[0],
        Annotation::Lens {
            source: Rect::new(35., 37.5, 30., 15.),
            mirror: Rect::new(20., 30., 60., 30.),
            round: true
        }
    );
    assert!(matches!(
        items[1],
        Annotation::Spotlight { ellipse: true, .. }
    ));
    assert!(matches!(
        items[2],
        Annotation::Filled {
            ellipse: true,
            fill: COLOR,
            ..
        }
    ));
    for item in &items[..3] {
        assert!(item.hit_test(Point::new(50., 45.)));
        assert!(!item.hit_test(Point::new(20., 30.)));
    }
    assert!(matches!(
        items[3],
        Annotation::Curve {
            control: None,
            double: true,
            ..
        }
    ));
}

#[test]
fn curve_follows_bezier_and_preserves_outside_points() {
    let mut scene = SceneGraph::new();
    scene.push(Annotation::Curve {
        start: Point::new(0., 90.),
        end: Point::new(120., 90.),
        control: Some(Point::new(60., -10.)),
        double: true,
        color: COLOR,
        size: StrokeSize::Medium,
    });
    assert_eq!(scene.hit_test_top(Point::new(60., 40.)), Some(0));
    assert_eq!(scene.hit_test_top(Point::new(60., 90.)), None);
    let result = scene.transformed(FRAME, 1.5, 5);
    assert_eq!(
        result.items(),
        &[Annotation::Curve {
            start: Point::new(-15., -15.),
            end: Point::new(-15., 165.),
            control: Some(Point::new(135., 75.)),
            double: true,
            color: COLOR,
            size: StrokeSize::Medium.scaled(1.5)
        }]
    );
    assert!(scene
        .transformed(Rect::new(50., 0., 20., 20.), 1., 0)
        .is_empty());
    assert!(!result.can_undo());
}

#[test]
fn lens_clips_only_sampling_and_requires_both_regions() {
    let mut scene = SceneGraph::new();
    let mirror = Rect::new(80., 30., 50., 40.);
    scene.push(Annotation::Lens {
        source: Rect::new(0., 10., 30., 30.),
        mirror,
        round: true,
    });
    scene.push(Annotation::Lens {
        source: Rect::new(0., 20., 10., 10.),
        mirror,
        round: false,
    });
    scene.push(Annotation::Lens {
        source: FRAME,
        mirror: Rect::new(120., 20., 30., 30.),
        round: true,
    });
    let result = scene.transformed(FRAME, 2., -1);
    assert_eq!(
        result.items(),
        &[Annotation::Lens {
            source: Rect::new(0., 160., 40., 40.),
            mirror: Rect::new(20., -40., 80., 100.),
            round: true
        }]
    );
    scene.selected_index = Some(0);
    scene.translate_selected(4., 7.);
    assert!(
        matches!(scene.items()[0],Annotation::Lens{source,mirror:m,..} if source.x==4. && m==mirror.translate(4.,7.))
    );
}

#[test]
fn bubble_edits_keep_tip_and_scale_the_upright_anchor() {
    let mut sm = CaptureStateMachine::new(FRAME, Some(FRAME));
    sm.styles.bubble = true;
    sm.select_tool(ToolKind::Text);
    sm.on_pointer_down(Point::new(30., 30.));
    sm.text_input.as_mut().unwrap().1 = "旧".into();
    sm.commit_text_input();
    let scene = &mut sm.scene;
    let original = scene.items()[0].clone();
    let Annotation::Bubble { tip, .. } = original else {
        panic!()
    };
    assert!(original.hit_test(tip));
    scene.update_text(0, "新".into());
    assert!(scene.undo());
    assert_eq!(scene.items(), &[original]);
    scene.update_text(0, "  ".into());
    scene.replace(0, scene.items()[0].clone());
    assert!(scene.redo());
    let result = scene.transformed(FRAME, 2., 1);
    let Annotation::Bubble {
        pos,
        tip: rotated,
        text,
        size,
        ..
    } = &result.items()[0]
    else {
        panic!()
    };
    assert_eq!(*pos, Point::new(100., 40.));
    assert_eq!(*rotated, Point::new((80. - tip.y) * 2., (tip.x - 10.) * 2.));
    assert_eq!(text, "新");
    assert_eq!(size.font_size(), 36.);
    assert_eq!(size.line_width(), 7.);
    assert_eq!(size.step_radius(), 28.);
    assert_eq!(size.scaled(0.5), StrokeSize::Medium);
}

#[test]
fn snapshots_drop_edit_payloads_selection_and_pending_moves() {
    let mut scene = SceneGraph::new();
    scene.adjust_step_start(4);
    scene.push(Annotation::Bubble {
        pos: Point::new(15., 35.),
        tip: Point::new(45., 55.),
        text: "x".repeat(4096),
        color: COLOR,
        size: StrokeSize::Medium,
    });
    scene.push(Annotation::Mosaic {
        rect: FRAME,
        block: 10,
    });
    scene.push(Annotation::Spotlight {
        rect: FRAME,
        ellipse: false,
        opacity: 128,
    });
    assert!(scene.undo());
    scene.selected_index = Some(0);
    scene.translate_selected(2., 3.);
    let snap = scene.snapshot();
    assert_eq!(snap.items(), scene.items());
    assert_eq!(snap.next_step_number(), 5);
    assert_eq!(snap.selected_index, None);
    assert!(!snap.can_undo() && !snap.can_redo());
    assert!(snap.retained_bytes() >= 4096 && snap.retained_bytes() < scene.retained_bytes());
    let privacy = snap.filtered(Annotation::is_privacy);
    assert_eq!(privacy.items(), &snap.items()[1..]);
    assert!(matches!(
        privacy.transformed(FRAME, 0.5, 2).items()[0],
        Annotation::Mosaic { block: 5, .. }
    ));
    scene.cancel_move();
    assert!(scene.redo());
}

#[test]
fn crop_checks_strokes_instead_of_only_bounding_boxes() {
    let mut scene = SceneGraph::new();
    for y in [35., -90.] {
        scene.push(Annotation::Freehand {
            points: vec![Point::new(-10., y), Point::new(130., 50.)],
            size: StrokeSize::Small,
            color: COLOR,
            highlighter: false,
        });
    }
    let result = scene.transformed(Rect::new(20., 30., 10., 10.), 1., 0);
    assert_eq!(result.items().len(), 1);
    assert!(
        matches!(&result.items()[0],Annotation::Freehand{points,..} if points==&[Point::new(-30.,5.),Point::new(110.,20.)])
    );
}

#[test]
fn rotated_labels_stay_upright_and_partial_masks_keep_their_extents() {
    let mut scene = SceneGraph::new();
    scene.push(Annotation::Text {
        pos: Point::new(30., 45.),
        text: "label".into(),
        color: COLOR,
        size: StrokeSize::Large,
    });
    let rect = Rect::new(0., 25., 30., 20.);
    scene.push(Annotation::Blur { rect, radius: 6 });
    scene.push(Annotation::Solid { rect });
    scene.push(Annotation::Spotlight {
        rect,
        ellipse: true,
        opacity: 90,
    });
    let rotated = scene.transformed(FRAME, 0.5, 1);
    assert!(
        matches!(&rotated.items()[0], Annotation::Text { pos, text, size, .. }
        if *pos == Point::new(17.5, 10.) && text == "label" && size.font_size() == 12.)
    );
    let expected = Rect::new(17.5, -5., 10., 15.);
    assert_eq!(
        rotated.filtered(Annotation::is_privacy).items(),
        &[
            Annotation::Blur {
                rect: expected,
                radius: 3
            },
            Annotation::Solid { rect: expected },
        ]
    );
    assert_eq!(
        rotated.items()[3],
        Annotation::Spotlight {
            rect: expected,
            ellipse: true,
            opacity: 90
        }
    );
}

#[test]
fn four_turns_preserve_off_canvas_text_and_lens_sampling_geometry() {
    let mut scene = SceneGraph::new();
    scene.push(Annotation::Text {
        pos: Point::new(-10., 20.),
        text: "边缘文字".into(),
        color: COLOR,
        size: StrokeSize::Medium,
    });
    scene.push(Annotation::Lens {
        source: Rect::new(-2., 10., 16., 16.),
        mirror: Rect::new(30., 20., 32., 32.),
        round: true,
    });
    let original = scene.snapshot();
    let (mut width, mut height) = (100., 70.);
    for _ in 0..4 {
        scene = scene.transformed_uncropped(Rect::new(0., 0., width, height), 1., 1);
        std::mem::swap(&mut width, &mut height);
    }
    assert_eq!(scene.items(), original.items());
}
