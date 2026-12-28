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

/// Anthropic Messages API streaming adapter.
pub struct AnthropicProvider {
    client: Client,
    base_url: String,
    model: String,
    api_key: String,
}

impl AnthropicProvider {
    pub fn new(base_url: String, model: String, api_key: String) -> Self {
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

pub fn parse_anthropic_sse_data(data: &str) -> Option<AiStreamEvent> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let evt_type = val.get("type").and_then(|v| v.as_str())?;
    match evt_type {
        "content_block_delta" => {
            let text = val.pointer("/delta/text").and_then(|v| v.as_str())?;
            if text.is_empty() {
                None
            } else {
                Some(AiStreamEvent::DeltaText {
                    text: text.to_string(),
                })
            }
        }
        "message_stop" => Some(AiStreamEvent::Done { usage: None }),
        "error" => Some(AiStreamEvent::Error {
            message: val
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("Anthropic stream error")
                .to_string(),
        }),
        _ => None,
    }
}

pub fn build_anthropic_payload(model: &str, req: &AiRequest) -> Value {
    let content = if req.image_bytes.is_empty() {
        json!([
            { "type": "text", "text": req.user_prompt }
        ])
    } else {
        let b64 = STANDARD.encode(&req.image_bytes);
        json!([
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": req.mime_type,
                    "data": b64,
                }
            },
            { "type": "text", "text": req.user_prompt }
        ])
    };
    let mut body = json!({
        "model": model,
        "max_tokens": 2048,
        "stream": true,
        "messages": [{
            "role": "user",
            "content": content
        }]
    });
    if !req.system_prompt.trim().is_empty() {
        body["system"] = json!(req.system_prompt);
    }
    body
}

impl AiProvider for AnthropicProvider {
    fn stream_vision<'a>(
        &'a self,
        req: AiRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AiEventStream, AiError>> + Send + 'a>> {
        Box::pin(async move {
            let endpoint = format!("{}/v1/messages", self.base_url);
            let body = build_anthropic_payload(&self.model, &req);

            let resp = self
                .client
                .post(&endpoint)
                .header("x-api-key", self.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .map_err(|e| AiError::Network(e.to_string()))?;

            let status = resp.status();
            if !status.is_success() {
                let err_body = resp.text().await.unwrap_or_default();
                return Err(AiError::Http {
                    status: status.as_u16(),
                    body: err_body,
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
                                    if let Some(evt) = parse_anthropic_sse_data(data) {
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
