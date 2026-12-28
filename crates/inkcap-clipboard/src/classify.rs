use crate::model::ClipboardKind;

/// Lightweight 128-bit double FNV-1a hex digest (zero external crate deps).
pub fn hash_bytes(data: &[u8]) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in data {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (b.wrapping_add(0x9e)) as u64;
        h2 = h2.wrapping_mul(0x100000001b3);
    }
    format!("{h1:016x}{h2:016x}")
}

/// Produce a single-line compact preview capped at `max_chars` Unicode scalars.
pub fn make_preview(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars * 4));
    let mut prev_ws = false;
    let mut count = 0usize;
    for ch in text.trim().chars() {
        if count >= max_chars {
            out.push('…');
            break;
        }
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                count += 1;
                prev_ws = true;
            }
        } else {
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
    }
    out
}

/// Classify non-empty clipboard text into Color / Link / Email / Text.
pub fn classify_text(text: &str) -> (ClipboardKind, Option<String>) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (ClipboardKind::Text, None);
    }
    if !trimmed.contains('\n') && !trimmed.contains('\r') {
        if let Some(hex) = parse_color_to_hex(trimmed) {
            return (ClipboardKind::Color, Some(hex));
        }
        if is_http_link(trimmed) {
            return (ClipboardKind::Link, None);
        }
        if is_email(trimmed) {
            return (ClipboardKind::Email, None);
        }
    }
    (ClipboardKind::Text, None)
}

fn is_http_link(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = if let Some(r) = s.strip_prefix("https://") {
        r
    } else if let Some(r) = s.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    !host.is_empty() && !host.starts_with('.') && !host.ends_with('.') && (host.contains('.') || host == "localhost")
}

fn is_email(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = s.split('@');
    let Some(local) = parts.next() else { return false };
    let Some(domain) = parts.next() else { return false };
    if parts.next().is_some() {
        return false;
    }
    if local.is_empty() || domain.len() < 3 {
        return false;
    }
    if domain.starts_with('.') || domain.ends_with('.') || !domain.contains('.') {
        return false;
    }
    local
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | '%'))
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

pub fn parse_color_to_hex(s: &str) -> Option<String> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        return normalize_hex_digits(hex);
    }
    let lower = t.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgb_tuple(inner, false);
    }
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgb_tuple(inner, true);
    }
    if let Some(inner) = lower
        .strip_prefix("hsl(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_hsl_tuple(inner);
    }
    None
}

fn normalize_hex_digits(hex: &str) -> Option<String> {
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let mut chars = hex.chars();
            let r = chars.next()?;
            let g = chars.next()?;
            let b = chars.next()?;
            Some(format!("#{r}{r}{g}{g}{b}{b}").to_ascii_uppercase())
        }
        6 => Some(format!("#{hex}").to_ascii_uppercase()),
        8 => {
            // Normalize #RRGGBBAA -> keep uppercase #RRGGBBAA for display/css
            Some(format!("#{hex}").to_ascii_uppercase())
        }
        _ => None,
    }
}

fn parse_rgb_tuple(inner: &str, expect_alpha: bool) -> Option<String> {
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let expected = if expect_alpha { 4 } else { 3 };
    if parts.len() != expected {
        return None;
    }
    let r = parse_u8_channel(parts[0])?;
    let g = parse_u8_channel(parts[1])?;
    let b = parse_u8_channel(parts[2])?;
    if expect_alpha {
        let a: f64 = parts[3].parse().ok()?;
        if !(0.0..=1.0).contains(&a) {
            return None;
        }
    }
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

fn parse_u8_channel(tok: &str) -> Option<u8> {
    if tok.is_empty() || !tok.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let v: u16 = tok.parse().ok()?;
    if v <= 255 {
        Some(v as u8)
    } else {
        None
    }
}

fn parse_hsl_tuple(inner: &str) -> Option<String> {
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return None;
    }
    let h_str = parts[0].strip_suffix("deg").unwrap_or(parts[0]).trim();
    let h: f64 = h_str.parse().ok()?;
    let s: f64 = parts[1].strip_suffix('%')?.trim().parse().ok()?;
    let l: f64 = parts[2].strip_suffix('%')?.trim().parse().ok()?;
    if !(0.0..=360.0).contains(&h) || !(0.0..=100.0).contains(&s) || !(0.0..=100.0).contains(&l) {
        return None;
    }
    let (r, g, b) = hsl_to_rgb(h, s / 100.0, l / 100.0);
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h_prime = (h % 360.0) / 60.0;
    let x = c * (1.0 - ((h_prime % 2.0) - 1.0).abs());
    let (r1, g1, b1) = if (0.0..1.0).contains(&h_prime) {
        (c, x, 0.0)
    } else if (1.0..2.0).contains(&h_prime) {
        (x, c, 0.0)
    } else if (2.0..3.0).contains(&h_prime) {
        (0.0, c, x)
    } else if (3.0..4.0).contains(&h_prime) {
        (0.0, x, c)
    } else if (4.0..5.0).contains(&h_prime) {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    let to_u8 = |v: f64| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    (to_u8(r1), to_u8(g1), to_u8(b1))
}
