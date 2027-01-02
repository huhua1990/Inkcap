use super::*;
use crate::exporter::{export_selection_rgba, flatten_privacy};
use inkcap_core::{history::Screenshot, DisplayFrame, MmapFrameBuffer, StrokeSize};

const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn pixel(buf: &[u8], x: usize, y: usize) -> &[u8] {
    let i = (y * 160 + x) * 4;
    &buf[i..i + 4]
}

fn preview(scene: &SceneGraph, draft: Option<&Annotation>) -> Vec<u8> {
    let mut buf = WHITE.repeat(160 * 96);
    rasterize_scene_rgba(
        &mut buf,
        160,
        96,
        0.,
        0.,
        1.,
        scene,
        draft,
        &TextRenderer::load_system(),
    );
    buf
}

#[test]
fn privacy_drafts_and_history_match_both_lens_orders() {
    let text = TextRenderer::load_system();
    let source = Rect::new(10., 10., 20., 20.);
    let lens = Annotation::Lens {
        source,
        mirror: Rect::new(80., 10., 60., 60.),
        round: true,
    };
    let solid = Annotation::Solid { rect: source };
    let base = Screenshot::new(WHITE.repeat(160 * 96), 160, 96, 1.);
    for (first, last) in [(lens.clone(), solid.clone()), (solid, lens.clone())] {
        let mut scene = SceneGraph::new();
        scene.push(first);
        scene.selected_index = None;
        let draft = preview(&scene, Some(&last));
        scene.push(last);
        let mut export = base.rgba.as_ref().clone();
        rasterize_committed_rgba(&mut export, 160, 96, 0., 0., 1., &scene, &text);
        assert!(draft == export);
        assert_eq!(pixel(&export, 110, 40), BLACK);
        assert_eq!(pixel(&export, 81, 11), WHITE);
        assert_ne!(pixel(&export, 65, 30), WHITE);
        let (baked, rest) = flatten_privacy(&base, &scene);
        assert_eq!(rest.items(), std::slice::from_ref(&lens));
        assert!(!rest.can_undo() && !rest.can_redo());
        assert_eq!(pixel(&base.rgba, 20, 20), WHITE);
        assert_eq!(pixel(&baked.rgba, 20, 20), BLACK);
        let mut reopened = baked.rgba.as_ref().clone();
        rasterize_committed_rgba(&mut reopened, 160, 96, 0., 0., 1., &rest, &text);
        assert!(export == reopened);
    }
}

#[test]
fn lens_never_resamples_another_mirror() {
    let mut scene = SceneGraph::new();
    let source = Rect::new(4., 16., 20., 20.);
    let mirror = Rect::new(40., 10., 40., 40.);
    scene.push(Annotation::Solid { rect: source });
    scene.push(Annotation::Lens {
        source,
        mirror,
        round: false,
    });
    scene.push(Annotation::Lens {
        source: mirror,
        mirror: Rect::new(96., 10., 60., 60.),
        round: false,
    });
    scene.selected_index = None;
    let buf = preview(&scene, None);
    assert_eq!(pixel(&buf, 60, 30), BLACK);
    assert_eq!(pixel(&buf, 126, 40), WHITE);
}

#[test]
fn spotlight_draft_joins_existing_holes_with_one_dim_layer() {
    let mut scene = SceneGraph::new();
    scene.push(Annotation::Spotlight {
        rect: Rect::new(10., 10., 50., 40.),
        ellipse: false,
        opacity: 128,
    });
    scene.selected_index = None;
    let second = Annotation::Spotlight {
        rect: Rect::new(40., 10., 60., 40.),
        ellipse: true,
        opacity: 96,
    };
    let buf = preview(&scene, Some(&second));
    for x in [20, 50, 78] {
        assert_eq!(pixel(&buf, x, 30), WHITE);
    }
    assert_eq!(pixel(&buf, 0, 0), [127, 127, 127, 255]);
    assert_eq!(pixel(&buf, 98, 11), pixel(&buf, 0, 0));
}

#[test]
fn curve_heads_follow_endpoint_tangents_and_fill_blends() {
    let mut scene = SceneGraph::new();
    scene.push(Annotation::Curve {
        start: Point::new(10., 80.),
        end: Point::new(90., 80.),
        control: Some(Point::new(10., 10.)),
        double: true,
        color: BLACK,
        size: StrokeSize::Small,
    });
    scene.push(Annotation::Filled {
        rect: Rect::new(100., 10., 50., 30.),
        ellipse: true,
        fill: [255, 0, 0, 128],
        color: BLACK,
        size: StrokeSize::Small,
    });
    scene.push(Annotation::Bubble {
        pos: Point::new(106., 58.),
        tip: Point::new(148., 88.),
        text: "A".into(),
        color: BLACK,
        size: StrokeSize::Small,
    });
    scene.selected_index = None;
    let buf = preview(&scene, None);
    assert_eq!(pixel(&buf, 7, 70), BLACK);
    assert_eq!(pixel(&buf, 80, 75), BLACK);
    assert_eq!(pixel(&buf, 30, 45), BLACK);
    assert_eq!(pixel(&buf, 125, 25), [255, 127, 127, 255]);
    assert_eq!(pixel(&buf, 101, 11), WHITE);
    assert_eq!(pixel(&buf, 103, 64), BLACK);
    assert_ne!(pixel(&buf, 138, 81), WHITE);
}

#[test]
fn filtered_source_matches_fractional_scale_crop_and_reopened_history() {
    let scale = 1.5;
    let text = TextRenderer::load_system();
    let mut pixels = WHITE.repeat(210 * 150);
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        p[0] = (i % 210) as u8;
        p[1] = (i / 210) as u8;
        p[2] = if i % 2 == 0 { 0 } else { 255 };
    }
    let display = DisplayFrame {
        id: 1,
        name: "Test".into(),
        logical_rect: Rect::new(0., 0., 140., 100.),
        physical_width: 210,
        physical_height: 150,
        scale_factor: scale,
        buffer: MmapFrameBuffer::from_rgba(210, 150, scale, &pixels).unwrap(),
    };
    let crop = Rect::new(10., 10., 110., 80.);
    let (rgba, w, h) = display.crop_logical_rgba(crop);
    let image = Screenshot::new(rgba, w, h, scale);
    let rect = Rect::new(20., 20., 20., 20.);
    let lens = Annotation::Lens {
        source: rect,
        mirror: Rect::new(60., 20., 40., 40.),
        round: false,
    };
    for filter in [
        Annotation::Mosaic { rect, block: 6 },
        Annotation::Blur { rect, radius: 5 },
    ] {
        for layers in [[filter.clone(), lens.clone()], [lens.clone(), filter]] {
            let mut scene = SceneGraph::new();
            for layer in layers {
                scene.push(layer);
            }
            let (export, _, _) = export_selection_rgba(&display, crop, &scene, &text);
            scene.rebase(Point::new(crop.x, crop.y));
            let (base, rest) = flatten_privacy(&image, &scene);
            assert_eq!(rest.items().len(), 1);
            let mut reopened = base.rgba.as_ref().clone();
            rasterize_committed_rgba(&mut reopened, w, h, 0., 0., scale, &rest, &text);
            assert!(reopened == export);
            let src = (30 * w as usize + 30) * 4;
            let dst = (45 * w as usize + 105) * 4;
            assert_ne!(&base.rgba[src..src + 4], &image.rgba[src..src + 4]);
            assert_eq!(&export[dst..dst + 4], &base.rgba[src..src + 4]);
        }
    }
}
