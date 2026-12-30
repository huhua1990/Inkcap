use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use futures_util::Stream;
use inkcap_core::{AiProviderConfig, ProviderKind};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::anthropic::AnthropicProvider;
use crate::gemini::GeminiProvider;
use crate::openai_compat::OpenAiCompatProvider;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("network error: {0}")]
    Network(String),
    #[error("provider returned HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("missing API key for cloud provider '{0}'")]
    MissingApiKey(String),
    #[error("invalid response: {0}")]
    Parse(String),
    #[error("image preprocessing error: {0}")]
    Image(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AiStreamEvent {
    DeltaText { text: String },
    Done { usage: Option<TokenUsage> },
    Error { message: String },
}

#[derive(Debug, Clone)]
pub struct AiRequest {
    pub image_bytes: Arc<Vec<u8>>,
    pub mime_type: &'static str,
    pub system_prompt: String,
    pub user_prompt: String,
}

pub type AiEventStream = Pin<Box<dyn Stream<Item = AiStreamEvent> + Send>>;

pub trait AiProvider: Send + Sync {
    fn stream_vision<'a>(
        &'a self,
        req: AiRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AiEventStream, AiError>> + Send + 'a>>;
}

pub fn build_provider(
    cfg: &AiProviderConfig,
    api_key: Option<String>,
) -> Result<Box<dyn AiProvider>, AiError> {
    if !cfg.is_local && api_key.as_deref().unwrap_or_default().trim().is_empty() {
        return Err(AiError::MissingApiKey(cfg.label.clone()));
    }

    match cfg.kind {
        ProviderKind::OpenaiCompat => Ok(Box::new(OpenAiCompatProvider::new(
            cfg.base_url.clone(),
            cfg.model.clone(),
            api_key,
        ))),
        ProviderKind::Gemini => Ok(Box::new(GeminiProvider::new(
            cfg.base_url.clone(),
            cfg.model.clone(),
            api_key.unwrap_or_default(),
        ))),
        ProviderKind::Anthropic => Ok(Box::new(AnthropicProvider::new(
            cfg.base_url.clone(),
            cfg.model.clone(),
            api_key.unwrap_or_default(),
        ))),
    }
}
