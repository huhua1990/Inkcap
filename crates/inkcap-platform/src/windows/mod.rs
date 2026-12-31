//! Windows native platform backend (V1.3).
//!
//! Pure `windows-rs` bindings:
//! - Screen capture: DXGI Desktop Duplication with automatic GDI `BitBlt` fallback
//! - Window enumeration: Win32 `EnumWindows` + `DwmGetWindowAttribute`
//! - OCR: `Windows.Media.Ocr`
//! - Secrets: Windows Credential Manager (`CredReadW` / `CredWriteW` / `CredDeleteW`)
//! - Memory backing: `VirtualAlloc` / `VirtualFree` (in `inkcap-core`)

pub mod capture;
#[cfg(feature = "clipboard")]
pub mod clipboard_ext;
pub mod ocr;
pub mod secrets;
pub mod window_ext;

use std::borrow::Cow;

use arboard::{Clipboard, ImageData};
use inkcap_core::{DisplayFrame, WindowRect};

use crate::{
    ClipboardContent, ClipboardService, NativeOcr, PlatformError, ScreenCapturer, SecretStore,
    WindowEnumerator,
};

pub use window_ext::{
    acquire_single_instance, configure_editor_window, configure_feedback_window,
    configure_overlay_window, configure_pin_window, configure_standard_dark_titlebar,
    configure_thumbnail_window, is_system_dark_mode, open_keyboard_shortcuts_settings,
    pick_folder_dialog, set_editor_text_handler, set_window_alpha, set_window_topmost,
    signal_recorder_stop, sync_launch_at_login,
};

#[cfg(feature = "clipboard")]
pub use window_ext::configure_clipboard_panel_window;

#[derive(Default, Clone, Copy)]
pub struct WindowsPlatform;

impl ScreenCapturer for WindowsPlatform {
    fn capture_all_displays(&self) -> Result<Vec<DisplayFrame>, PlatformError> {
        capture::capture_all_displays()
    }

    fn capture_display_under_cursor(&self) -> Result<DisplayFrame, PlatformError> {
        capture::capture_display_under_cursor()
    }

    fn capture_display_by_id(&self, display_id: u32) -> Result<DisplayFrame, PlatformError> {
        capture::capture_display_by_id(display_id)
    }

    fn capture_active_window(&self) -> Result<(Vec<u8>, u32, u32, f64), PlatformError> {
        capture::capture_active_window()
    }
}

impl WindowEnumerator for WindowsPlatform {
    fn list_visible_windows(&self) -> Result<Vec<WindowRect>, PlatformError> {
        capture::list_visible_windows()
    }

    fn snap_windows(&self) -> Result<Vec<WindowRect>, PlatformError> {
        capture::snap_windows()
    }
}

impl NativeOcr for WindowsPlatform {
    fn recognize_text(&self, rgba: &[u8], width: u32, height: u32) -> Result<String, PlatformError> {
        self.recognize_text_with_options(rgba, width, height, "zh-Hans", false)
    }

    fn recognize_text_with_options(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        primary_lang: &str,
        remove_line_breaks: bool,
    ) -> Result<String, PlatformError> {
        ocr::recognize_text(rgba, width, height, primary_lang, remove_line_breaks)
    }
}

impl ClipboardService for WindowsPlatform {
    fn write_image(&self, rgba: &[u8], width: u32, height: u32) -> Result<(), PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        clipboard
            .set_image(ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Borrowed(rgba),
            })
            .map_err(|e| PlatformError::Clipboard(e.to_string()))
    }

    fn write_text(&self, text: &str) -> Result<(), PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| PlatformError::Clipboard(e.to_string()))
    }

    fn read_content(&self) -> Result<ClipboardContent, PlatformError> {
        let mut clipboard =
            Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
        if let Ok(img) = clipboard.get_image() {
            return Ok(ClipboardContent::Image {
                width: img.width as u32,
                height: img.height as u32,
                rgba: img.bytes.into_owned(),
            });
        }
        if let Ok(text) = clipboard.get_text() {
            if !text.trim().is_empty() {
                return Ok(ClipboardContent::Text(text));
            }
        }
        Ok(ClipboardContent::Empty)
    }
}

impl SecretStore for WindowsPlatform {
    fn get_api_key(&self, provider_id: &str) -> Result<Option<String>, PlatformError> {
        secrets::get_api_key(provider_id)
    }

    fn set_api_key(&self, provider_id: &str, key: &str) -> Result<(), PlatformError> {
        secrets::set_api_key(provider_id, key)
    }

    fn delete_api_key(&self, provider_id: &str) -> Result<(), PlatformError> {
        secrets::delete_api_key(provider_id)
    }
}
