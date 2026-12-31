use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardKind {
    Text,
    Link,
    Email,
    Color,
    Image,
    Files,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,
    pub kind: ClipboardKind,
    pub content_hash: String,
    pub preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_height: Option<u32>,
    pub byte_size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_bundle_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntryView {
    pub id: String,
    pub kind: ClipboardKind,
    pub preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_height: Option<u32>,
    pub byte_size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    pub pinned: bool,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_data_url: Option<String>,
}

impl From<&ClipboardEntry> for ClipboardEntryView {
    fn from(e: &ClipboardEntry) -> Self {
        Self {
            id: e.id.clone(),
            kind: e.kind,
            preview: e.preview.clone(),
            text: e.text.clone(),
            // Only the store knows whether OCR may be sent to the panel.
            ocr_text: None,
            files: e.files.clone(),
            color_hex: e.color_hex.clone(),
            image_width: e.image_width,
            image_height: e.image_height,
            byte_size: e.byte_size,
            source_app: e.source_app.clone(),
            pinned: e.pinned,
            created_at: e.created_at,
            thumb_data_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quicklink {
    pub id: String,
    pub name: String,
    pub template: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct ClipboardLimits {
    pub max_history: usize,
    pub max_images: usize,
    pub max_image_mb: usize,
}

impl Default for ClipboardLimits {
    fn default() -> Self {
        Self {
            max_history: 200,
            max_images: 30,
            max_image_mb: 10,
        }
    }
}

impl ClipboardLimits {
    pub fn clamped(self) -> Self {
        Self {
            max_history: self.max_history.clamp(20, 2000),
            max_images: self.max_images.clamp(5, 200),
            max_image_mb: self.max_image_mb.clamp(1, 50),
        }
    }

    pub fn max_image_bytes(self) -> usize {
        self.clamped().max_image_mb * 1024 * 1024
    }
}
