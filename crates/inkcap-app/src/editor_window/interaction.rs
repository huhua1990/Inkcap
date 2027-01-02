use super::*;
use inkcap_render::editor::handles;

#[derive(Clone, Copy, Debug)]
pub(super) enum Grip {
    Handle(usize),
    Mask,
    Mirror,
    Source,
    Label,
}

pub(super) struct Adjustment {
    index: usize,
    origin: Point,
    original: Annotation,
    grip: Grip,
}

impl Adjustment {
    pub(super) fn begin(index: usize, origin: Point, original: &Annotation, grip: Grip) -> Self {
        Self {
            index,
            origin,
            original: original.clone(),
            grip,
        }
    }

    pub(super) fn preview(&self, scene: &mut SceneGraph, at: Point) {
        let mut object = self.original.clone();
        let (dx, dy) = (at.x - self.origin.x, at.y - self.origin.y);
        match self.grip {
            Grip::Handle(n) => {
                let p = handles(&object)[n];
                adjust(&mut object, n, Point::new(p.x + dx, p.y + dy));
            }
            Grip::Mask => object.translate(dx, dy),
            Grip::Mirror => {
                if let Annotation::Lens { mirror, .. } = &mut object {
                    *mirror = mirror.translate(dx, dy);
                }
            }
            Grip::Source => {
                if let Annotation::Lens { source, .. } = &mut object {
                    *source = source.translate(dx, dy);
                }
            }
            Grip::Label => {
                if let Annotation::Bubble { pos, .. } = &mut object {
                    pos.x += dx;
                    pos.y += dy;
                }
            }
        }
        scene.preview_replace(self.index, object);
    }

    pub(super) fn changed_mask<'a>(
        &self,
        scene: &'a SceneGraph,
    ) -> Option<(usize, &'a Annotation)> {
        let item = scene.items().get(self.index)?;
        (item.is_privacy() && item != &self.original).then_some((self.index, item))
    }

    pub(super) fn finish(self, scene: &mut SceneGraph, cancel: bool, scale: f64) {
        let Some(current) = scene.items().get(self.index).cloned() else {
            return;
        };
        scene.preview_replace(self.index, self.original);
        if cancel || scene.items()[self.index] == current {
            return;
        }
        if current.is_privacy() {
            scene.replace_group(self.index, masks(scene, &current, scale));
        } else {
            scene.replace(self.index, current);
        }
    }
}

fn adjust(object: &mut Annotation, n: usize, p: Point) {
    use Annotation::*;
    match object {
        Arrow { start, end, .. } | Curve { start, end, .. } if n != 1 => {
            if n == 0 {
                *start = p;
            } else {
                *end = p;
            }
        }
        Arrow {
            start,
            end,
            color,
            size,
        }
        | Curve {
            start,
            end,
            color,
            size,
            ..
        } => {
            let (start, end, color, size) = (*start, *end, *color, *size);
            // The grip lies on the path at t=1/2, not at the Bézier control point.
            let control = Point::new(
                2. * p.x - (start.x + end.x) / 2.,
                2. * p.y - (start.y + end.y) / 2.,
            );
            *object = Curve {
                start,
                end,
                color,
                size,
                double: matches!(object, Curve { double: true, .. }),
                control: Some(control),
            };
        }
        Bubble { tip, .. } => *tip = p,
        Lens { source, .. } if n == 0 => {
            source.x = p.x - source.w / 2.;
            source.y = p.y - source.h / 2.;
        }
        Lens { mirror, source, .. } => {
            let ratio = (p.x - mirror.x).max(4.) / mirror.w;
            let center = Point::new(source.x + source.w / 2., source.y + source.h / 2.);
            mirror.w *= ratio;
            mirror.h *= ratio;
            source.w *= ratio;
            source.h *= ratio;
            source.x = center.x - source.w / 2.;
            source.y = center.y - source.h / 2.;
        }
        Rect { rect, .. }
        | Ellipse { rect, .. }
        | Filled { rect, .. }
        | Spotlight { rect, .. }
        | Solid { rect }
        | Blur { rect, .. }
        | Mosaic { rect, .. } => {
            let opposite = if n == 0 {
                Point::new(rect.right(), rect.bottom())
            } else {
                Point::new(rect.x, rect.y)
            };
            let next = inkcap_core::Rect::from_points(opposite, p);
            if next.w >= 1. && next.h >= 1. {
                *rect = next;
            }
        }
        _ => {}
    }
}

// Resolve the mask in source coordinates at draw time. Subsequent changes to the
// magnifier must never change which pixels were hidden.
pub(super) fn masks(scene: &SceneGraph, mask: &Annotation, scale: f64) -> Vec<Annotation> {
    let region = match mask {
        Annotation::Solid { rect }
        | Annotation::Mosaic { rect, .. }
        | Annotation::Blur { rect, .. } => *rect,
        _ => return vec![],
    };
    let mut result = Vec::new();
    let mut inside = false;
    for item in scene.items() {
        let Annotation::Lens {
            source,
            mirror,
            round,
        } = item
        else {
            continue;
        };
        let Some(hit) = region.intersect(*mirror) else {
            continue;
        };
        let u = |x: f64| (x - mirror.x) / mirror.w;
        let v = |y: f64| (y - mirror.y) / mirror.h;
        if *round {
            let dx = 0.5_f64.clamp(u(hit.x), u(hit.right())) - 0.5;
            let dy = 0.5_f64.clamp(v(hit.y), v(hit.bottom())) - 0.5;
            if dx * dx + dy * dy > 0.25 {
                continue;
            }
        }
        // A mask inside the mirror hides the sampled content only. For a
        // straddling stroke also protect the exposed pixels outside the lens.
        let far_x = (u(region.x) - 0.5)
            .abs()
            .max((u(region.right()) - 0.5).abs());
        let far_y = (v(region.y) - 0.5)
            .abs()
            .max((v(region.bottom()) - 0.5).abs());
        inside |= if *round {
            far_x * far_x + far_y * far_y <= 0.25
        } else {
            far_x.max(far_y) <= 0.5
        };
        let x = |val| (source.x + u(val) * source.w) * scale;
        let y = |val| (source.y + v(val) * source.h) * scale;
        let left = x(hit.x).floor();
        let top = y(hit.y).floor();
        let rect = Rect::new(
            left / scale,
            top / scale,
            (x(hit.right()).ceil() - left) / scale,
            (y(hit.bottom()).ceil() - top) / scale,
        );
        let projected = match mask {
            Annotation::Solid { .. } => Annotation::Solid { rect },
            Annotation::Blur { radius, .. } => Annotation::Blur {
                rect,
                radius: *radius,
            },
            Annotation::Mosaic { block, .. } => Annotation::Mosaic {
                rect,
                block: *block,
            },
            _ => unreachable!(),
        };
        if !result.contains(&projected) {
            result.push(projected);
        }
    }
    if !inside && !result.contains(mask) {
        result.push(mask.clone());
    }
    result
}

/// Match nearby handles in screen points so zoom does not change the tolerance.
pub(super) fn snap(scene: &SceneGraph, mut p: Point, zoom: f64, skip: Option<usize>) -> Point {
    let initial = p;
    let mut threshold = Point::new(4. / zoom, 4. / zoom);
    for (index, item) in scene.items().iter().enumerate() {
        if skip == Some(index) || item.is_privacy() {
            continue;
        }
        for anchor in handles(item) {
            let dx = (anchor.x - initial.x).abs();
            let dy = (anchor.y - initial.y).abs();
            if dx < threshold.x {
                threshold.x = dx;
                p.x = anchor.x;
            }
            if dy < threshold.y {
                threshold.y = dy;
                p.y = anchor.y;
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midpoint_tracks_pointer_and_preserves_arrow_heads() {
        let mut arrow = Annotation::Curve {
            start: Point::new(0., 0.),
            end: Point::new(100., 0.),
            control: None,
            double: true,
            color: [255; 4],
            size: inkcap_core::StrokeSize::Medium,
        };
        let p = Point::new(40., 22.);
        adjust(&mut arrow, 1, p);
        assert_eq!(handles(&arrow)[1], p);
        assert!(matches!(arrow, Annotation::Curve { double: true, .. }));
    }
    #[test]
    fn lens_redaction_rounds_out_and_undo_is_atomic() {
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Lens {
            source: Rect::new(0., 0., 20., 20.),
            mirror: Rect::new(50., 50., 40., 40.),
            round: true,
        });
        let mask = Annotation::Solid {
            rect: Rect::new(66.1, 66.1, 8., 8.),
        };
        let group = masks(&scene, &mask, 2.);
        assert_eq!(
            group[0],
            Annotation::Solid {
                rect: Rect::new(8., 8., 4.5, 4.5)
            }
        );
        scene.push_group(group);
        assert_eq!(scene.items().len(), 2);
        assert!(scene.undo());
        assert_eq!(scene.items().len(), 1);
        assert!(scene.redo());
        assert_eq!(scene.items().len(), 2);
    }

    #[test]
    fn moving_mask_across_mirror_edge_undoes_both_regions() {
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Lens {
            source: Rect::new(0., 0., 20., 20.),
            mirror: Rect::new(50., 50., 40., 40.),
            round: false,
        });
        let original = Annotation::Solid {
            rect: Rect::new(30., 60., 10., 10.),
        };
        scene.push(original.clone());
        let edit = Adjustment::begin(1, Point::new(30., 60.), &original, Grip::Mask);
        edit.preview(&mut scene, Point::new(46., 60.));
        edit.finish(&mut scene, false, 1.);
        assert_eq!(scene.items().len(), 3);
        assert_eq!(
            scene.items()[1],
            Annotation::Solid {
                rect: Rect::new(0., 5., 3., 5.)
            }
        );
        assert!(scene.undo());
        assert_eq!(scene.items().len(), 2);
        assert_eq!(scene.items()[1], original);
        assert!(scene.redo());
        assert_eq!(scene.items().len(), 3);
    }
}
