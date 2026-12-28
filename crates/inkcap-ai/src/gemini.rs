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

/// Gemini native `streamGenerateContent?alt=sse` adapter.
pub struct GeminiProvider {
    client: Client,
    base_url: String,
    model: String,
    api_key: String,
}

impl GeminiProvider {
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

pub fn parse_gemini_sse_data(data: &str) -> Option<AiStreamEvent> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let text = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())?;
    if text.is_empty() {
        return None;
    }
    Some(AiStreamEvent::DeltaText {
        text: text.to_string(),
    })
}

pub fn build_gemini_payload(req: &AiRequest) -> Value {
    let parts = if req.image_bytes.is_empty() {
        json!([
            { "text": req.user_prompt }
        ])
    } else {
        let b64 = STANDARD.encode(&req.image_bytes);
        json!([
            { "text": req.user_prompt },
            { "inline_data": { "mime_type": req.mime_type, "data": b64 } }
        ])
    };
    let mut body = json!({
        "contents": [{ "parts": parts }]
    });
    if !req.system_prompt.trim().is_empty() {
        body["system_instruction"] = json!({
            "parts": [{ "text": req.system_prompt }]
        });
    }
    body
}

impl AiProvider for GeminiProvider {
    fn stream_vision<'a>(
        &'a self,
        req: AiRequest,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AiEventStream, AiError>> + Send + 'a>> {
        Box::pin(async move {
            let endpoint = format!(
                "{}/models/{}:streamGenerateContent?alt=sse&key={}",
                self.base_url, self.model, self.api_key
            );
            let body = build_gemini_payload(&req);

            let resp = self
                .client
                .post(&endpoint)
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
                                    if let Some(evt) = parse_gemini_sse_data(data) {
                                        if tx.send(evt).await.is_err() {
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
