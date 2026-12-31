use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use inkcap_ai::{build_provider, AiRequest, AiStreamEvent, PreparedImage};
use inkcap_core::{AiProviderConfig, AppConfig};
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
    text_provider: Option<AiProviderConfig>,
    confirmed_text: Option<String>,
}

impl AiContextState {
    pub(super) fn is_text(&self) -> bool {
        self.text_provider.is_some()
    }

    pub(super) fn run_text(&mut self, preset_id: &str, text: String) -> Option<(String, String)> {
        if !self.is_text() || text.trim().is_empty() {
            return None;
        }
        let prompts = text_preset_prompt(preset_id, &text)?;
        self.confirmed_text = Some(text);
        Some(prompts)
    }

    pub(super) fn followup_prompt(&self, prompt: String) -> Option<String> {
        if prompt.trim().is_empty() {
            return None;
        }
        if !self.is_text() {
            return Some(prompt);
        }
        let text = self.confirmed_text.as_deref()?;
        Some(format!(
            "以下是已确认的文字：\n```\n{text}\n```\n\n用户要求：{prompt}"
        ))
    }

    fn prepare_request(
        &self,
        config: &AppConfig,
        system_prompt: String,
        user_prompt: String,
    ) -> Option<(AiProviderConfig, AiRequest)> {
        // Bind text to the destination shown when the panel opened.
        let provider = if let Some(provider) = &self.text_provider {
            self.confirmed_text.as_ref()?;
            provider
        } else {
            config.active_provider()?
        };
        let request = AiRequest {
            image_bytes: self.image_bytes.clone(),
            mime_type: self.mime_type,
            system_prompt,
            user_prompt,
        };
        Some((provider.clone(), request))
    }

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
    let (state, init) = prepare_session(config, provider, input, preset_id);
    let session = state.session.clone();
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

fn prepare_session(
    config: &AppConfig,
    provider: &AiProviderConfig,
    input: AiInput,
    preset_id: String,
) -> (AiContextState, AiPopoverInit) {
    let mut state = AiContextState {
        session: CancellationToken::new(),
        image_bytes: Arc::default(),
        mime_type: "text/plain",
        cancel: None,
        text_provider: None,
        confirmed_text: None,
    };
    let mut initial_text = None;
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
        AiInput::Text(text) => {
            initial_text = Some(text);
            state.text_provider = Some(provider.clone());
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
        active_preset: if state.is_text() {
            String::new()
        } else {
            preset_id
        },
        is_text: state.is_text(),
        initial_text,
        presets,
    };
    (state, init)
}

fn text_preset_prompt(preset_id: &str, text: &str) -> Option<(String, String)> {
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
        "polish" => (
            "你是克制高效的文字润色助手，直接输出润色后的结果。",
            "请润色以下文本，使其更清晰自然、无冗余：",
        ),
        _ => return None,
    };
    Some((
        sys.to_string(),
        format!("{instruction}\n\n```\n{text}\n```"),
    ))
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
    let Some(state) = ai_state.as_mut() else {
        return;
    };
    let Some((provider_cfg, req)) = state.prepare_request(config, system_prompt, user_prompt)
    else {
        return;
    };
    let request = state.start_request();
    if let Some(pop) = ai_popover {
        pop.start_prompt(&req.user_prompt);
    }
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

    fn text_session(text: &str) -> (AiContextState, AiPopoverInit) {
        let config = AppConfig::default();
        prepare_session(
            &config,
            config.active_provider().unwrap(),
            AiInput::Text(text.into()),
            "polish".into(),
        )
    }

    #[test]
    fn text_requires_confirmation_and_replaces_context() {
        for draft in ["", "删除我"] {
            let (mut state, init) = text_session(draft);
            assert!(init.is_text && init.active_preset.is_empty());
            assert_eq!(init.initial_text.as_deref(), Some(draft));
            assert_eq!(init.presets.len(), 5);
            assert!(state.cancel.is_none());
            assert!(state.run_text("unknown", "删除我".into()).is_none());
            assert!(state.run_text("polish", "  \n".into()).is_none());
            assert!(state.followup_prompt("追问".into()).is_none());
            let edited = "  </script>\n中文 👋 ``` ";
            for preset in init.presets {
                let (_, prompt) = state.run_text(&preset.id, edited.into()).unwrap();
                assert!(prompt.contains(edited) && !prompt.contains("删除我"));
            }
            state.run_text("translate", "仅保留".into()).unwrap();
            let prompt = state.followup_prompt("追问".into()).unwrap();
            assert!(prompt.contains("仅保留") && prompt.ends_with("追问"));
            assert!(!prompt.contains(edited) && !prompt.contains("删除我"));
        }
    }

    #[test]
    fn simulated_requests_use_displayed_provider_and_only_confirmed_text() {
        let (mut state, init) = text_session("已删除");
        let mut config = AppConfig::default();
        config.ai.providers.clear();
        assert!(state
            .prepare_request(&config, String::new(), "提前发送".into())
            .is_none());
        let first = state.run_text("polish", "第一次".into()).unwrap();
        let second = state.run_text("translate", "第二次".into()).unwrap();
        let retry = state.run_text("polish", "第二次".into()).unwrap();
        let followup = (String::new(), state.followup_prompt("再问".into()).unwrap());
        for (index, (sys, user)) in [first, second, retry, followup].into_iter().enumerate() {
            let (provider, req) = state.prepare_request(&config, sys, user).unwrap();
            assert_eq!(provider.label, init.provider_label);
            assert_eq!(provider.is_local, init.is_local);
            assert!(req.image_bytes.is_empty());
            let payload = inkcap_ai::openai_compat::build_openai_payload(&provider.model, &req);
            assert_eq!(payload["model"], init.model);
            let body = payload.to_string();
            assert!(!body.contains("已删除"));
            assert_eq!(body.contains("第一次"), index == 0);
            assert_eq!(body.contains("第二次"), index > 0);
        }
    }

    #[test]
    fn image_presets_and_followups_keep_the_image() {
        let config = AppConfig::default();
        let image = PreparedImage {
            bytes: vec![1, 2],
            width: 1,
            height: 1,
            mime_type: "image/png",
        };
        let (mut state, init) = prepare_session(
            &config,
            config.active_provider().unwrap(),
            AiInput::Image(image),
            "ocr".into(),
        );
        assert!(!init.is_text && init.initial_text.is_none());
        assert_eq!(init.active_preset, "ocr");
        assert!(state.run_text("polish", "文字".into()).is_none());
        assert_eq!(state.followup_prompt("问".into()).as_deref(), Some("问"));
        assert_eq!(&*state.image_bytes, &[1, 2]);
    }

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
        let (mut state, _) = text_session("");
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
