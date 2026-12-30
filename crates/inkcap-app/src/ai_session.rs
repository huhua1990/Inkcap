use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use inkcap_ai::{build_provider, AiRequest, AiStreamEvent, PreparedImage};
use inkcap_core::AppConfig;
use inkcap_platform::{
    configure_standard_dark_titlebar, ensure_edit_menu, DefaultPlatform, SecretStore,
};
use inkcap_ui_web::{AiPopoverHandle, AiPopoverInit, AiPresetLite};
use tao::event_loop::EventLoopProxy;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use tracing::error;

use crate::AppEvent;

pub(super) struct AiContextState {
    session: CancellationToken,
    image_bytes: Arc<Vec<u8>>,
    mime_type: &'static str,
    cancel: Option<CancellationToken>,
    #[cfg(any(feature = "clipboard", feature = "lan-share"))]
    pub(super) text_context: Option<String>,
}

impl AiContextState {
    fn start_request(&mut self) -> CancellationToken {
        let request = CancellationToken::new();
        if let Some(previous) = self.cancel.replace(request.clone()) {
            previous.cancel();
        }
        request
    }
}

impl Drop for AiContextState {
    fn drop(&mut self) {
        self.session.cancel();
        if let Some(request) = self.cancel.take() {
            request.cancel();
        }
    }
}

pub(super) fn cancel_ai(ai_state: &mut Option<AiContextState>) {
    if let Some(st) = ai_state {
        if let Some(tok) = st.cancel.take() {
            tok.cancel();
        }
    }
}

pub(super) enum AiInput {
    Image(PreparedImage),
    #[cfg(any(feature = "clipboard", feature = "lan-share"))]
    Text(String),
}

pub(super) fn open_ai<T: 'static>(
    config: &AppConfig,
    proxy: &EventLoopProxy<AppEvent>,
    elwt: &tao::event_loop::EventLoopWindowTarget<T>,
    ai_popover: &mut Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    input: AiInput,
    preset_id: String,
) {
    let Some(provider) = config.active_provider() else {
        return;
    };
    let session = CancellationToken::new();
    let mut state = AiContextState {
        session: session.clone(),
        image_bytes: Arc::default(),
        mime_type: "text/plain",
        cancel: None,
        #[cfg(any(feature = "clipboard", feature = "lan-share"))]
        text_context: None,
    };
    let presets = match input {
        AiInput::Image(image) => {
            state.image_bytes = Arc::new(image.bytes);
            state.mime_type = image.mime_type;
            config
                .ai
                .presets
                .iter()
                .map(|preset| AiPresetLite {
                    id: preset.id.clone(),
                    title: preset.title.clone(),
                })
                .collect()
        }
        #[cfg(any(feature = "clipboard", feature = "lan-share"))]
        AiInput::Text(text) => {
            state.text_context = Some(text);
            vec![
                AiPresetLite {
                    id: "polish".into(),
                    title: "润色精简".into(),
                },
                AiPresetLite {
                    id: "translate".into(),
                    title: "中英互译".into(),
                },
                AiPresetLite {
                    id: "summarize".into(),
                    title: "总结要点".into(),
                },
                AiPresetLite {
                    id: "structure".into(),
                    title: "结构化整理".into(),
                },
                AiPresetLite {
                    id: "explain".into(),
                    title: "解释代码/报错".into(),
                },
            ]
        }
    };
    let init = AiPopoverInit {
        is_local: provider.is_local,
        provider_label: provider.label.clone(),
        model: provider.model.clone(),
        active_preset: preset_id,
        is_text: state.mime_type == "text/plain",
        presets,
    };
    ensure_edit_menu(true);
    let proxy = proxy.clone();
    match AiPopoverHandle::open(elwt, &init, move |ipc| {
        let _ = proxy.send_event(AppEvent::AiIpc(session.clone(), ipc));
    }) {
        Ok(handle) => {
            configure_standard_dark_titlebar(handle.native_window_ptr());
            *ai_popover = Some(handle);
            *ai_state = Some(state);
        }
        Err(e) => error!("AI popover failed: {e}"),
    }
}

#[cfg(any(feature = "clipboard", feature = "lan-share"))]
pub(super) fn clipboard_text_preset_prompt(preset_id: &str, text: &str) -> (String, String) {
    let (sys, instruction) = match preset_id {
        "translate" => (
            "你是一个准确克制的翻译助手。保留技术术语和原有排版。",
            "请将以下文本翻译成自然流畅的中文；若已是中文则翻译成简洁地道的英文：",
        ),
        "summarize" => (
            "你是精炼的信息总结助手，使用简洁的项目符号输出核心要点。",
            "请总结以下内容的核心要点：",
        ),
        "structure" => (
            "你是结构化整理助手，仅输出清晰的 Markdown 列表、表格或代码块。",
            "请把以下内容整理为结构化 Markdown：",
        ),
        "explain" => (
            "你是资深研发工程师，先指出核心逻辑或根因，再给出简洁建议。",
            "请解释以下代码、命令或报错信息：",
        ),
        _ => (
            "你是克制高效的文字润色助手，直接输出润色后的结果。",
            "请润色以下文本，使其更清晰自然、无冗余：",
        ),
    };
    (
        sys.to_string(),
        format!("{instruction}\n\n```\n{text}\n```"),
    )
}

pub(super) fn spawn_ai_request(
    config: &AppConfig,
    rt: &Runtime,
    proxy: &EventLoopProxy<AppEvent>,
    ai_popover: &Option<AiPopoverHandle>,
    ai_state: &mut Option<AiContextState>,
    system_prompt: String,
    user_prompt: String,
) {
    let Some(provider_cfg) = config.active_provider().cloned() else {
        return;
    };
    let Some(state) = ai_state.as_mut() else {
        return;
    };
    let request = state.start_request();
    if let Some(pop) = ai_popover {
        pop.start_prompt(&user_prompt);
    }
    let image = state.image_bytes.clone();
    let mime_type = state.mime_type;
    let p = proxy.clone();
    rt.spawn(async move {
        if request.is_cancelled() {
            return;
        }
        let provider = tokio::task::spawn_blocking(move || {
            let key = if provider_cfg.is_local {
                None
            } else {
                DefaultPlatform::default()
                    .get_api_key(&provider_cfg.id)
                    .map_err(|_| "读取 API Key 失败，请检查系统凭据权限".to_owned())?
            };
            build_provider(&provider_cfg, key).map_err(|e| e.to_string())
        })
        .await;
        let provider = match provider.unwrap_or_else(|_| Err("AI 服务初始化失败".into())) {
            Ok(provider) => provider,
            Err(message) => {
                let _ = p.send_event(AppEvent::AiStream {
                    request,
                    event: AiStreamEvent::Error { message },
                });
                return;
            }
        };
        let req = AiRequest {
            image_bytes: image,
            mime_type,
            system_prompt,
            user_prompt,
        };
        let response = tokio::select! {
            biased;
            _ = request.cancelled() => return,
            response = provider.stream_vision(req, request.clone()) => response,
        };
        match response {
            Ok(stream) => {
                forward_ai_stream(stream, &request, |event| {
                    let _ = p.send_event(AppEvent::AiStream {
                        request: request.clone(),
                        event,
                    });
                })
                .await;
            }
            Err(e) => {
                let _ = p.send_event(AppEvent::AiStream {
                    request,
                    event: AiStreamEvent::Error {
                        message: e.to_string(),
                    },
                });
            }
        }
    });
}

async fn forward_ai_stream(
    mut stream: inkcap_ai::AiEventStream,
    request: &CancellationToken,
    mut emit: impl FnMut(AiStreamEvent),
) {
    let mut pending = String::new();
    let mut deadline = tokio::time::Instant::now();
    loop {
        let event = tokio::select! {
            biased;
            _ = request.cancelled() => return,
            _ = tokio::time::sleep_until(deadline), if !pending.is_empty() => {
                emit(AiStreamEvent::DeltaText { text: std::mem::take(&mut pending) });
                continue;
            }
            event = stream.next() => event,
        };
        match event {
            Some(AiStreamEvent::DeltaText { text }) => {
                if pending.is_empty() {
                    deadline = tokio::time::Instant::now() + Duration::from_millis(20);
                }
                pending.push_str(&text);
            }
            terminal => {
                if !pending.is_empty() {
                    emit(AiStreamEvent::DeltaText { text: pending });
                }
                emit(terminal.unwrap_or(AiStreamEvent::Done { usage: None }));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ai_stream_flushes_before_terminal_events_and_drops_cancelled_output() {
        for terminal in [
            AiStreamEvent::Done { usage: None },
            AiStreamEvent::Error {
                message: "failed".into(),
            },
        ] {
            let deltas = ["片", "段"].map(|text| AiStreamEvent::DeltaText { text: text.into() });
            let stream = futures_util::stream::iter(deltas.into_iter().chain([terminal.clone()]));
            let mut output = Vec::new();
            forward_ai_stream(Box::pin(stream), &CancellationToken::new(), |e| {
                output.push(e)
            })
            .await;
            assert!(
                matches!(&output[..], [AiStreamEvent::DeltaText { text }, end]
                if text == "片段" && std::mem::discriminant(end) == std::mem::discriminant(&terminal))
            );
        }
        let token = CancellationToken::new();
        token.cancel();
        let stream = futures_util::stream::iter([AiStreamEvent::Done { usage: None }]);
        forward_ai_stream(Box::pin(stream), &token, |_| {
            panic!("cancelled event delivered")
        })
        .await;
    }

    #[test]
    fn switching_and_closing_invalidates_queued_ai_events() {
        let mut state = AiContextState {
            session: CancellationToken::new(),
            image_bytes: Arc::default(),
            mime_type: "text/plain",
            cancel: None,
            #[cfg(any(feature = "clipboard", feature = "lan-share"))]
            text_context: None,
        };
        let queued = state.start_request().clone();
        let current = state.start_request();
        assert!(queued.is_cancelled());
        assert!(!current.is_cancelled());
        let popup = state.session.clone();
        drop(state);
        assert!(current.is_cancelled());
        assert!(popup.is_cancelled());
    }
}
