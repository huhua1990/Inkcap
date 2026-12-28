use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::sync::mpsc;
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
        let b64 = STANDARD.encode(&req.image_bytes);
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

            let (tx, rx) = mpsc::channel::<AiStreamEvent>(64);
            let mut byte_stream = resp.bytes_stream();

            tokio::spawn(async move {
                let mut line_buf = String::new();
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            let _ = tx.send(AiStreamEvent::Done { usage: None }).await;
                            break;
                        }
                        chunk = byte_stream.next() => {
                            let Some(chunk) = chunk else {
                                let _ = tx.send(AiStreamEvent::Done { usage: None }).await;
                                break;
                            };
                            let bytes = match chunk {
                                Ok(b) => b,
                                Err(e) => {
                                    let _ = tx.send(AiStreamEvent::Error { message: e.to_string() }).await;
                                    break;
                                }
                            };
                            line_buf.push_str(&String::from_utf8_lossy(&bytes));
                            while let Some(pos) = line_buf.find('\n') {
                                let line = line_buf[..pos].trim().to_string();
                                line_buf.drain(..=pos);
                                if let Some(data) = line.strip_prefix("data:") {
                                    if let Some(evt) = parse_openai_sse_data(data) {
                                        let done = matches!(evt, AiStreamEvent::Done { .. } | AiStreamEvent::Error { .. });
                                        if tx.send(evt).await.is_err() || done {
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });

            Ok(Box::pin(futures_util::stream::unfold(rx, |mut rx| async {
                rx.recv().await.map(|item| (item, rx))
            })) as AiEventStream)
        })
    }
}
