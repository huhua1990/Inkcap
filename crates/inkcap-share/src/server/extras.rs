use super::*;
use std::io::{BufWriter, Write};
use tokio::sync::mpsc;

pub(super) fn remote_page(headers: &HeaderMap) -> Reply {
    const PAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/remote.zlib"));
    let compressed = header(headers, "accept-encoding").is_some_and(|encodings| {
        encodings
            .split(',')
            .any(|coding| coding.trim().eq_ignore_ascii_case("deflate"))
    });
    let mut response = if compressed {
        let mut response = reply(Status::OK, Bytes::from_static(PAGE));
        response
            .headers_mut()
            .insert(CONTENT_ENCODING, HeaderValue::from_static("deflate"));
        response
    } else {
        let html = miniz_oxide::inflate::decompress_to_vec_zlib(PAGE)
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
        reply(Status::OK, html)
    };
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static("Accept-Encoding"));
    Ok(response)
}

impl Shared {
    // Called only on blocking workers. Never hold the session state lock during I/O.
    fn thumbnail(&self, id: &str) -> Option<Bytes> {
        let item = self
            .state
            .lock()
            .unwrap()
            .item(id)
            .filter(|item| item.kind == "image")
            .cloned()?;
        let Source::File(path, _) = &item.source else {
            return None;
        };
        archive::open_source(&item).ok()?;
        let mut cache = self.thumbnails.lock().unwrap();
        if let Some((_, jpeg)) = cache.iter().find(|(key, _)| key == id) {
            return Some(jpeg.clone());
        }
        drop(cache);
        let jpeg = Bytes::from(self.thumbnailer.get()?(path)?);
        // Keep at most 32 small compressed previews (4 MiB), never original pixels.
        if jpeg.len() <= 128 * 1024 {
            cache = self.thumbnails.lock().unwrap();
            if self.state.lock().unwrap().item(id).is_some() {
                cache.retain(|(key, _)| key != id);
                cache.push_front((id.to_owned(), jpeg.clone()));
                cache.truncate(32);
            }
        }
        Some(jpeg)
    }
}

impl Session {
    pub fn thumbnail(&self, id: &str) -> Option<Bytes> {
        self.shared().thumbnail(id)
    }

    pub fn set_thumbnailer(&self, render: fn(&Path) -> Option<Vec<u8>>) {
        let _ = self.shared().thumbnailer.set(render);
    }
}

struct ChannelWriter(mpsc::Sender<Bytes>);

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(Bytes::copy_from_slice(buf))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Connection {
    pub(super) async fn thumbnail(&self, id: &str) -> Reply {
        static RENDER: Semaphore = Semaphore::const_new(1);
        let permit = RENDER.acquire().await.map_err(|_| Status::GONE)?;
        let shared = self.shared.clone();
        let id = id.to_owned();
        let bytes = self
            .shared
            .tasks
            .spawn_blocking(move || {
                let _permit = permit;
                shared.thumbnail(&id)
            })
            .await
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
            .ok_or(Status::NOT_FOUND)?;
        let mut response = reply(Status::OK, bytes);
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
        Ok(response)
    }

    pub(super) async fn archive(self: &Arc<Self>, query: &str) -> Reply {
        let ids = query.strip_prefix("ids=").ok_or(Status::BAD_REQUEST)?;
        let ids = percent_decode_str(ids)
            .decode_utf8()
            .map_err(|_| Status::BAD_REQUEST)?;
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        {
            let state = self.shared.state.lock().unwrap();
            for id in ids.split(',') {
                if id.is_empty() || !seen.insert(id) || items.len() >= MAX_ITEMS {
                    return Err(Status::BAD_REQUEST);
                }
                let item = state
                    .item(id)
                    .filter(|item| item.kind != "text")
                    .ok_or(Status::NOT_FOUND)?;
                items.push(item.clone());
            }
        }
        let size = items.iter().map(|item| item.byte_size).sum::<u64>();
        self.begin("Inkcap.zip".into(), size, "outbound").await?;
        let (sender, receiver) = mpsc::channel(2);
        let cancel = self.generation.clone();
        // Only two chunks may queue. Dropping the body also unblocks a stalled producer.
        let writer = self.shared.tasks.spawn_blocking(move || {
            archive::write_selection(
                BufWriter::with_capacity(CHUNK, ChannelWriter(sender)),
                &items,
                &cancel,
            )
        });
        let client = self.clone();
        let chunks = stream::try_unfold((receiver, writer, size), move |(mut rx, writer, left)| {
            let client = client.clone();
            async move {
                if let Some(bytes) = rx.recv().await {
                    let done = left.min(bytes.len() as u64);
                    client.advance(done as usize);
                    return Ok(Some((Frame::data(bytes), (rx, writer, left - done))));
                }
                // Abort the HTTP body if any source changed or the ZIP could not finish.
                writer.await??;
                Ok(None)
            }
        });
        let mut response = Response::new(StreamBody::new(chunks).boxed_unsync());
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
        response.headers_mut().insert(
            CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=Inkcap.zip"),
        );
        Ok(response)
    }
}
