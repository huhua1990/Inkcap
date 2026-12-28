//! Windows platform backend skeleton (reserved for V1.1).
//!
//! Planned native bindings:
//! - Screen capture: DXGI Desktop Duplication / Windows.Graphics.Capture
//! - Window enumeration: Win32 `EnumWindows` + `DwmGetWindowAttribute`
//! - OCR: `Windows.Media.Ocr`
//! - Secrets: Windows Credential Manager (`CredReadW` / `CredWriteW`)
//! - Memory backing: `VirtualAlloc` / `VirtualFree`

use inkcap_core::{DisplayFrame, WindowRect};

use crate::{
    ClipboardContent, ClipboardService, NativeOcr, PlatformError, ScreenCapturer, SecretStore,
    WindowEnumerator,
};

#[derive(Default, Clone, Copy)]
pub struct WindowsPlatform;

impl ScreenCapturer for WindowsPlatform {
    fn capture_all_displays(&self) -> Result<Vec<DisplayFrame>, PlatformError> {
        Err(PlatformError::Unsupported("Windows WGC/DXGI capture arrives in V1.1".into()))
    }
}

impl WindowEnumerator for WindowsPlatform {
    fn list_visible_windows(&self) -> Result<Vec<WindowRect>, PlatformError> {
        Err(PlatformError::Unsupported("Windows EnumWindows arrives in V1.1".into()))
    }
}

impl NativeOcr for WindowsPlatform {
    fn recognize_text(&self, _rgba: &[u8], _width: u32, _height: u32) -> Result<String, PlatformError> {
        Err(PlatformError::Unsupported("Windows.Media.Ocr arrives in V1.1".into()))
    }
}

impl ClipboardService for WindowsPlatform {
    fn write_image(&self, _rgba: &[u8], _width: u32, _height: u32) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("Windows clipboard arrives in V1.1".into()))
    }

    fn write_text(&self, _text: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("Windows clipboard arrives in V1.1".into()))
    }

    fn read_content(&self) -> Result<ClipboardContent, PlatformError> {
        Err(PlatformError::Unsupported("Windows clipboard arrives in V1.1".into()))
    }
}

impl SecretStore for WindowsPlatform {
    fn get_api_key(&self, _provider_id: &str) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Unsupported("Windows Credential Manager arrives in V1.1".into()))
    }

    fn set_api_key(&self, _provider_id: &str, _key: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("Windows Credential Manager arrives in V1.1".into()))
    }

    fn delete_api_key(&self, _provider_id: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("Windows Credential Manager arrives in V1.1".into()))
    }
}
