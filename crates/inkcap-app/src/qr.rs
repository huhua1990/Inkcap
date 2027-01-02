//! Local decoding for the capture and editor OCR commands.
use tao::window::WindowId;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct PendingScan {
    pending: Option<(CancellationToken, Option<WindowId>)>,
}

impl PendingScan {
    pub fn start(&mut self, request: CancellationToken, editor: Option<WindowId>) {
        self.cancel();
        self.pending = Some((request, editor));
    }

    pub fn cancel(&mut self) {
        if let Some((request, _)) = self.pending.take() {
            request.cancel();
        }
    }

    // ImageReady also carries unrelated jobs and already queued stale completions.
    pub fn finish(&mut self, request: &CancellationToken, editor: Option<WindowId>) {
        if let Some((active, owner)) = &self.pending {
            if active == request {
                if owner.is_some() && *owner != editor {
                    request.cancel();
                }
                self.pending = None;
            }
        }
    }
}

pub fn decode(rgba: &[u8], width: u32, height: u32) -> Vec<String> {
    let (w, h) = (width as usize, height as usize);
    if w.min(h) < 21 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
        return Vec::new();
    }

    // Bound the detector's extra raster for long or high-DPI screenshots.
    let step = ((w * h) as f64 / 12_000_000.0).sqrt().ceil() as usize;
    // A tight selection may omit the white margin around the finder patterns.
    let (cols, rows) = (w / step, h / step);
    if cols.min(rows) < 21 {
        return Vec::new();
    }
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(cols + 16, rows + 16, |x, y| {
        if x < 8 || y < 8 || x >= cols + 8 || y >= rows + 8 {
            return 255;
        }
        let i = ((y - 8) * w + x - 8) * step * 4;
        let gray = (77 * rgba[i] as u16 + 150 * rgba[i + 1] as u16 + 29 * rgba[i + 2] as u16) >> 8;
        // Composite transparent pixels over white.
        (255 - (255 - gray) * rgba[i + 3] as u16 / 255) as u8
    });
    let mut grids = image.detect_grids();
    grids.sort_by_key(|grid| grid.bounds.iter().map(|p| (p.y, p.x)).min());
    grids
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
        .filter(|text| !text.is_empty())
        .collect()
}

#[cfg(target_os = "macos")]
pub fn open(url: &str) -> bool {
    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(windows)]
pub fn open(url: &str) -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let wide: Vec<_> = url.encode_utf16().chain([0]).collect();
    // The terminated UTF-16 buffer lives through ShellExecuteW. No command interpreter.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn open(_: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcode::{Color, QrCode};

    #[test]
    fn late_completion_does_not_disarm_close_or_supersede_a_new_scan() {
        let mut scan = PendingScan::default();
        let first = CancellationToken::new();
        let second = CancellationToken::new();
        scan.start(first.clone(), None);
        scan.start(second.clone(), None);
        assert!(first.is_cancelled());
        scan.finish(&first, None);
        assert!(!second.is_cancelled());
        scan.cancel();
        assert!(second.is_cancelled());
    }

    #[test]
    fn closed_editor_invalidates_only_its_own_scan() {
        let mut scan = PendingScan::default();
        // Used for equality only, never passed to the window system.
        let editor = unsafe { WindowId::dummy() };
        for (owner, current, cancelled) in [
            (Some(editor), None, true),
            (Some(editor), Some(editor), false),
            (None, Some(editor), false),
        ] {
            let token = CancellationToken::new();
            scan.start(token.clone(), owner);
            scan.finish(&token, current);
            assert_eq!(token.is_cancelled(), cancelled);
        }
    }

    fn draw(pixels: &mut [u8], width: usize, left: usize, text: &str) {
        let code = QrCode::new(text).unwrap();
        for y in 0..code.width() * 5 {
            for x in 0..code.width() * 5 {
                if code[(x / 5, y / 5)] == Color::Dark {
                    let start = ((y + 25) * width + left + x) * 4;
                    pixels[start..start + 3].fill(0);
                }
            }
        }
    }

    #[test]
    fn tightly_selected_rotated_code() {
        let text = "Inkcap";
        let side = QrCode::new(text).unwrap().width() * 5;
        let mut pixels = vec![255; side * (side + 25) * 4];
        draw(&mut pixels, side, 0, text);
        let cropped = &pixels[25 * side * 4..];
        let rotated: Vec<u8> = cropped.chunks_exact(4).rev().flatten().copied().collect();
        assert_eq!(decode(&rotated, side as u32, side as u32), [text]);
    }

    #[test]
    fn multiple_codes_preserve_payloads() {
        let mut pixels = vec![255; 480 * 240 * 4];
        let link = "https://example.org/?q=1&x=2#frag";
        let text = "  中文\n0042 ";
        draw(&mut pixels, 480, 25, link);
        draw(&mut pixels, 480, 260, text);
        let codes = decode(&pixels, 480, 240);
        assert_eq!(codes.len(), 2);
        assert!(codes.iter().any(|s| s == link));
        assert!(codes.iter().any(|s| s == text));
    }

    #[test]
    fn ordinary_and_invalid_images_have_no_codes() {
        assert!(decode(&[255; 64 * 64 * 4], 64, 64).is_empty());
        assert!(decode(&[], u32::MAX, u32::MAX).is_empty());
        assert!(decode(&[], 0, 0).is_empty());
    }
}
