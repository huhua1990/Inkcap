use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use reqwest::Client;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::provider::{AiError, AiEventStream, AiProvider, AiRequest, AiStreamEvent};

/// OpenAI-compatible vision streaming adapter (OpenAI, DeepSeek, Qwen-VL, Ollama, LM Studio).
pub struct OpenAiCompatProvider {
    client: Client,
    base_url: String,
    model: String,
    api_key: Option<String>,
}

impl OpenAiCompatProvider {
    pub fn new(base_url: String, model: String, api_key: Option<String>) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            model,
            api_key,
        }
    }
}

pub fn parse_openai_sse_data(data: &str) -> Option<AiStreamEvent> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "[DONE]" {
        return Some(AiStreamEvent::Done { usage: None });
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    if let Some(err_msg) = val.pointer("/error/message").and_then(|v| v.as_str()) {
        return Some(AiStreamEvent::Error {
            message: err_msg.to_string(),
        });
    }
    let delta = val
        .pointer("/choices/0/delta/content")
        .and_then(|v| v.as_str())?;
    if delta.is_empty() {
        return None;
    }
    Some(AiStreamEvent::DeltaText {
        text: delta.to_string(),
    })
}

pub fn build_openai_payload(model: &str, req: &AiRequest) -> Value {
    let mut messages = Vec::new();
    if !req.system_prompt.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": req.system_prompt }));
    }
    if req.image_bytes.is_empty() {
        messages.push(json!({
            "role": "user",
            "content": req.user_prompt,
        }));
    } else {
        let b64 = STANDARD.encode(req.image_bytes.as_slice());
        let data_url = format!("data:{};base64,{b64}", req.mime_type);
        messages.push(json!({
            "role": "user",
            "content": [
                { "type": "text", "text": req.user_prompt },
                { "type": "image_url", "image_url": { "url": data_url } }
            ]
        }));
    }
    json!({
        "model": model,
        "stream": true,
        "messages": messages,
    })
}

impl AiProvider for OpenAiCompatProvider {
    fn stream_vision<'a>(
        &'a self,
        req: AiRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AiEventStream, AiError>> + Send + 'a>> {
        Box::pin(async move {
            let endpoint = format!("{}/chat/completions", self.base_url);
            let payload = build_openai_payload(&self.model, &req);

            let mut builder = self.client.post(&endpoint).json(&payload);
            if let Some(key) = &self.api_key {
                if !key.trim().is_empty() {
                    builder = builder.bearer_auth(key.trim());
                }
            }

            let resp = builder
                .send()
                .await
                .map_err(|e| AiError::Network(e.to_string()))?;
            let status = resp.status();
            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                return Err(AiError::Http {
                    status: status.as_u16(),
                    body,
                });
            }

            Ok(crate::sse::stream(resp, cancel, parse_openai_sse_data))
        })
    }
}
