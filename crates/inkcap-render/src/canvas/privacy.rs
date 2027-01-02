use super::{apply_box_blur, mosaic_blocks, Annotation, View};

pub(crate) fn apply_privacy<'a>(
    buf: &mut [u8],
    view: View,
    items: impl Iterator<Item = &'a Annotation> + Clone,
) {
    // Remove secrets before any filter reads its halo, then restore opaque edges.
    let solids = items
        .clone()
        .filter(|ann| matches!(ann, Annotation::Solid { .. }));
    let filters =
        items.filter(|ann| matches!(ann, Annotation::Mosaic { .. } | Annotation::Blur { .. }));
    for ann in solids.clone() {
        mask(buf, view, ann);
    }
    let mut filtered = false;
    for ann in filters {
        mask(buf, view, ann);
        filtered = true;
    }
    if filtered {
        for ann in solids {
            mask(buf, view, ann);
        }
    }
}

fn mask(buf: &mut [u8], view: View, ann: &Annotation) {
    let View {
        width: buf_w,
        height: buf_h,
        origin_x,
        origin_y,
        scale,
    } = view;
    let s = scale as f32;
    let map_x = |lx: f64| ((lx - origin_x) * scale) as f32;
    let map_y = |ly: f64| ((ly - origin_y) * scale) as f32;
    match ann {
        Annotation::Solid { rect } => {
            // Cover every touched pixel, including fractional edges, with opaque black.
            let r = rect.normalized();
            if r.w <= 0.0 || r.h <= 0.0 {
                return;
            }
            let left = map_x(r.x).floor() as u32;
            let top = map_y(r.y).floor() as u32;
            let right = (map_x(r.right()).ceil() as u32).min(buf_w);
            let bottom = (map_y(r.bottom()).ceil() as u32).min(buf_h);
            if left >= right {
                return;
            }
            for row in top..bottom {
                let start = (row as usize * buf_w as usize + left as usize) * 4;
                let end = start + (right - left) as usize * 4;
                for pixel in buf[start..end].chunks_exact_mut(4) {
                    pixel.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        Annotation::Mosaic { rect, .. } | Annotation::Blur { rect, .. } => {
            let r = rect.normalized();
            // Intersect both ends before converting to unsigned coordinates. Moving a
            // mask across the left or top edge must not extend its opposite edge.
            let left = map_x(r.x).round() as i64;
            let top = map_y(r.y).round() as i64;
            let x = left.clamp(0, buf_w as i64) as u32;
            let y = top.clamp(0, buf_h as i64) as u32;
            let right = (map_x(r.right()).round() as u32).min(buf_w);
            let bottom = (map_y(r.bottom()).round() as u32).min(buf_h);
            let w = right.saturating_sub(x);
            let h = bottom.saturating_sub(y);
            if w == 0 || h == 0 {
                return;
            }
            if let Annotation::Mosaic { block, .. } = ann {
                let block = (*block as f32 * s).round().max(2.0) as u32;
                mosaic_blocks(buf, buf_w, left, top, right, bottom, block);
            } else if let Annotation::Blur { radius, .. } = ann {
                let radius = (*radius as f32 * s * 0.6).round().max(1.0) as u32;
                apply_box_blur(buf, buf_w, buf_h, x, y, w, h, radius);
            }
        }
        _ => {}
    }
}
