/// RFC 3986 percent-encoding for URL query/path components.
pub fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

/// Render a Quicklink template replacing `{clipboard}` (URL-encoded) and `{raw}`.
pub fn render_quicklink(template: &str, clipboard_text: &str) -> String {
    let trimmed = clipboard_text.trim();
    let encoded = percent_encode_component(trimmed);
    template
        .replace("{clipboard}", &encoded)
        .replace("{raw}", trimmed)
}
