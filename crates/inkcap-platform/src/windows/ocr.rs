use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use crate::PlatformError;

pub fn recognize_text(
    rgba: &[u8],
    width: u32,
    height: u32,
    primary_lang: &str,
    remove_line_breaks: bool,
) -> Result<String, PlatformError> {
    let rgba = crate::ocr_input(rgba, width, height)?;
    // Borrow the worker's image directly. Only STA callers (e.g. tao) need another thread.
    let recognize = || run_winrt_ocr(rgba, width, height, primary_lang);
    let raw_text = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        Ok(()) => {
            let _apartment = WinRtApartment;
            recognize()
        }
        Err(error) if error.code() == RPC_E_CHANGED_MODE => std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                        .map_err(|e| PlatformError::Ocr(format!("RoInitialize: {e}")))?;
                    let _apartment = WinRtApartment;
                    recognize()
                })
                .join()
                .map_err(|_| PlatformError::Ocr("OCR worker thread panicked".into()))?
        }),
        Err(error) => Err(PlatformError::Ocr(format!("RoInitialize: {error}"))),
    }?;

    let text = if remove_line_breaks {
        raw_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        raw_text
    };
    Ok(text)
}

// Each successful RoInitialize, including S_FALSE, must be balanced on the same thread.
struct WinRtApartment;

impl Drop for WinRtApartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn run_winrt_ocr(
    rgba: &[u8],
    width: u32,
    height: u32,
    primary_lang: &str,
) -> Result<String, PlatformError> {
    let writer = DataWriter::new().map_err(|e| PlatformError::Ocr(format!("DataWriter: {e}")))?;
    writer
        .WriteBytes(rgba)
        .map_err(|e| PlatformError::Ocr(format!("WriteBytes: {e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| PlatformError::Ocr(format!("DetachBuffer: {e}")))?;
    drop(writer);

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Rgba8,
        width as i32,
        height as i32,
    )
    .map_err(|e| PlatformError::Ocr(format!("SoftwareBitmap: {e}")))?;
    drop(buffer);

    let engine = create_ocr_engine(primary_lang)?;
    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| PlatformError::Ocr(format!("RecognizeAsync: {e}")))?;
    let result = async_op
        .join()
        .map_err(|e| PlatformError::Ocr(format!("RecognizeAsync wait: {e}")))?;

    let lines = result
        .Lines()
        .map_err(|e| PlatformError::Ocr(format!("Lines: {e}")))?;
    let count = lines
        .Size()
        .map_err(|e| PlatformError::Ocr(format!("Lines::Size: {e}")))?;

    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(line) = lines.GetAt(i) {
            if let Ok(text) = line.Text() {
                let cleaned = clean_cjk_spaces(&text.to_string_lossy());
                if !cleaned.is_empty() {
                    out.push(cleaned);
                }
            }
        }
    }
    Ok(out.join("\n"))
}

fn create_ocr_engine(primary_lang: &str) -> Result<OcrEngine, PlatformError> {
    let normalized = match primary_lang.trim() {
        "" | "auto" => None,
        "zh-Hans" => Some("zh-Hans-CN"),
        "zh-Hant" => Some("zh-Hant-TW"),
        other => Some(other),
    };

    if let Some(tag) = normalized {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
            if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
        // Retry raw tag if different
        if tag != primary_lang {
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(primary_lang)) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
    }

    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
        PlatformError::Ocr(format!(
            "No Windows OCR language pack available ({e}). Please install Chinese/English language pack in Windows Settings."
        ))
    })
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x2E80..=0x2FFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

/// Remove spurious single spaces that WinRT `OcrLine::Text` inserts between adjacent CJK glyphs.
fn clean_cjk_spaces(s: &str) -> String {
    let chars: Vec<char> = s.trim().chars().collect();
    let mut out = String::with_capacity(s.len());
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == ' ' && i > 0 && i + 1 < chars.len() {
            if is_cjk_char(chars[i - 1]) && is_cjk_char(chars[i + 1]) {
                continue;
            }
        }
        out.push(ch);
    }
    out
}
