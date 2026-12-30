pub mod anthropic;
pub mod gemini;
pub mod openai_compat;
pub mod preprocess;
pub mod provider;
mod sse;

pub use preprocess::{prepare_vision_image, PreparedImage};
pub use provider::{build_provider, AiError, AiEventStream, AiProvider, AiRequest, AiStreamEvent, TokenUsage};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_downscales_large_images() {
        let rgba = vec![120u8; (3000 * 1500 * 4) as usize];
        let out = prepare_vision_image(&rgba, 3000, 1500, 1568, 85, false).expect("preprocess");
        assert_eq!(out.width, 1568);
        assert_eq!(out.height, 784);
        assert_eq!(out.mime_type, "image/jpeg");
        assert!(!out.bytes.is_empty());
    }

    #[test]
    fn parse_openai_sse_chunks() {
        let d = openai_compat::parse_openai_sse_data(r#"{"choices":[{"delta":{"content":"hello"}}]}"#);
        assert!(matches!(d, Some(AiStreamEvent::DeltaText { text }) if text == "hello"));
        let done = openai_compat::parse_openai_sse_data("[DONE]");
        assert!(matches!(done, Some(AiStreamEvent::Done { .. })));
    }

    #[test]
    fn parse_gemini_sse_chunks() {
        let d = gemini::parse_gemini_sse_data(
            r#"{"candidates":[{"content":{"parts":[{"text":"世界"}]}}]}"#,
        );
        assert!(matches!(d, Some(AiStreamEvent::DeltaText { text }) if text == "世界"));
    }

    #[test]
    fn parse_anthropic_sse_chunks() {
        let d = anthropic::parse_anthropic_sse_data(
            r#"{"type":"content_block_delta","delta":{"text":"ok"}}"#,
        );
        assert!(matches!(d, Some(AiStreamEvent::DeltaText { text }) if text == "ok"));
        let done = anthropic::parse_anthropic_sse_data(r#"{"type":"message_stop"}"#);
        assert!(matches!(done, Some(AiStreamEvent::Done { .. })));
    }

    #[test]
    fn text_only_payloads_omit_image_blocks() {
        let req = AiRequest {
            image_bytes: Default::default(),
            mime_type: "text/plain",
            system_prompt: "sys".into(),
            user_prompt: "hello".into(),
        };
        let oa = openai_compat::build_openai_payload("gpt-4o-mini", &req);
        assert_eq!(oa["messages"][1]["content"], "hello");

        let ant = anthropic::build_anthropic_payload("claude-3-7-sonnet-latest", &req);
        assert_eq!(ant["messages"][0]["content"].as_array().unwrap().len(), 1);
        assert_eq!(ant["messages"][0]["content"][0]["text"], "hello");

        let gem = gemini::build_gemini_payload(&req);
        assert_eq!(gem["contents"][0]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(gem["contents"][0]["parts"][0]["text"], "hello");
    }
}
