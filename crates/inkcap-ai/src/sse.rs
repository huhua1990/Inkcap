use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{AiEventStream, AiStreamEvent};

type Parser = fn(&str) -> Option<AiStreamEvent>;

pub(crate) fn stream(
    response: reqwest::Response,
    cancel: CancellationToken,
    parse: Parser,
) -> AiEventStream {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let mut chunks = response.bytes_stream();
        let mut pending = Vec::new();
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = tx.closed() => return,
                chunk = chunks.next() => chunk,
            };
            match chunk {
                Some(Ok(bytes)) => {
                    if !consume_lines(&bytes, &mut pending, parse, &tx).await {
                        return;
                    }
                }
                Some(Err(e)) => {
                    let _ = tx.send(AiStreamEvent::Error { message: e.to_string() }).await;
                    return;
                }
                None => {
                    if !pending.is_empty() && !consume_lines(b"\n", &mut pending, parse, &tx).await {
                        return;
                    }
                    break;
                }
            }
        }
        let _ = tx.send(AiStreamEvent::Done { usage: None }).await;
    });
    Box::pin(futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    }))
}

// Network chunks may split a UTF-8 code point. Decode only complete lines.
async fn consume_lines(
    bytes: &[u8],
    pending: &mut Vec<u8>,
    parse: Parser,
    tx: &mpsc::Sender<AiStreamEvent>,
) -> bool {
    for part in bytes.split_inclusive(|&b| b == b'\n') {
        pending.extend_from_slice(part);
        if !part.ends_with(b"\n") {
            continue;
        }
        let event = String::from_utf8_lossy(pending)
            .trim()
            .strip_prefix("data:")
            .and_then(parse);
        pending.clear();
        if let Some(event) = event {
            let terminal = matches!(event, AiStreamEvent::Done { .. } | AiStreamEvent::Error { .. });
            if tx.send(event).await.is_err() || terminal {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preserves_multibyte_text_at_every_chunk_boundary() {
        let body = "event: message\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"中文🍄\"}}]}\r\n\ndata: [DONE]\n";
        let parse = crate::openai_compat::parse_openai_sse_data;
        for split in 0..body.len() {
            let (tx, mut rx) = mpsc::channel(4);
            let mut pending = Vec::new();
            let (first, second) = body.as_bytes().split_at(split);
            assert!(consume_lines(first, &mut pending, parse, &tx).await);
            assert!(!consume_lines(second, &mut pending, parse, &tx).await);
            assert!(matches!(rx.try_recv(), Ok(AiStreamEvent::DeltaText { text }) if text == "中文🍄"));
            assert!(matches!(rx.try_recv(), Ok(AiStreamEvent::Done { .. })));
        }
    }
}
