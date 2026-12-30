mod extras;
mod receive;
use super::*;
use auth::UploadStatus;
use futures_util::stream;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, StreamBody};
use hyper::{
    body::{Bytes, Frame, Incoming},
    header::*,
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode as Status,
};
use hyper_util::rt::TokioIo;
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
use std::{
    convert::Infallible,
    io,
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::TcpStream,
    sync::{OwnedSemaphorePermit, Semaphore},
    time,
};

type Body = UnsyncBoxBody<Bytes, io::Error>;
type Reply = Result<Response<Body>, Status>;
const CHUNK: usize = 128 * 1024;
const STALL: Duration = Duration::from_secs(30);

pub(super) async fn serve(scratch: Scratch, shared: Arc<Shared>) {
    let save = shared.save.clone();
    shared
        .tasks
        .spawn_blocking(move || fs_util::cleanup_parts(&save));
    let slots = Arc::new(Semaphore::new(48));
    let mut tick = time::interval(Duration::from_millis(200));
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let check_network = !shared.state.lock().unwrap().endpoint.ip.is_loopback();
    if check_network {
        shared
            .tasks
            .spawn(watch_network(shared.clone(), net::candidates));
    }
    let mut expired = false;
    loop {
        let (busy, idle, expiry) = {
            let state = shared.state.lock().unwrap();
            let timeout = Duration::from_secs(shared.config.idle_timeout_secs.max(1));
            (
                !state.transfers.is_empty(),
                state
                    .direct
                    .remaining()
                    .map(Duration::from_secs)
                    .unwrap_or_else(|| timeout.saturating_sub(state.active.elapsed())),
                state.direct.remaining() == Some(0),
            )
        };
        if busy && expiry && !expired {
            shared.sync_discovery();
        }
        expired = expiry;
        tokio::select! {
            biased;
            _ = shared.shutdown.cancelled() => break,
            _ = shared.rebound.notified() => continue,
            _ = shared.activity.notified() => continue,
            _ = time::sleep(idle), if !busy => {
                shared.stop_if(|s| s.transfers.is_empty() && (s.draining || shared.remaining(s) == 0));
            }
            _ = tick.tick(), if busy => {
                if !shared.state.lock().unwrap().transfers.is_empty() {
                    (shared.notify)(Event::Progress);
                }
            }
            // Capture the endpoint and generation in the same critical section as accept.
            // Replacing a listener invalidates its registered waker, so rebind also notifies us.
            accepted = std::future::poll_fn(|cx| {
                let state = shared.state.lock().unwrap();
                let Some(listener) = &state.listener else { return std::task::Poll::Pending };
                listener.poll_accept(cx).map_ok(|(socket, peer)| {
                    (socket, peer, state.endpoint.clone(), state.generation.child_token())
                })
            }) => {
                let Ok((socket, peer, endpoint, generation)) = accepted else {
                    time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let IpAddr::V4(ip) = peer.ip() else { continue };
                if !(ip.is_private() || cfg!(test) && ip.is_loopback()) {
                    continue;
                }
                let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
                let client = Arc::new(Connection {
                    shared: shared.clone(),
                    generation,
                    endpoint,
                    ip: peer.ip(),
                    transfer: OnceLock::new(),
                    direct: OnceLock::new(),
                    device: OnceLock::new(),
                    upload_id: OnceLock::new(),
                    sse: AtomicBool::new(false),
                    progress: Mutex::new(time::Instant::now()),
                });
                shared.tasks.spawn(async move {
                    let _slot = slot;
                    client.run(socket).await;
                });
            }
        }
    }
    shared.tasks.close();
    shared.tasks.wait().await;
    let _ = tokio::task::spawn_blocking(move || drop(scratch)).await;
    (shared.notify)(Event::Stopped);
}

pub(super) async fn watch_network(shared: Arc<Shared>, probe: fn() -> Result<Interfaces, String>) {
    loop {
        tokio::select! {
            _ = shared.shutdown.cancelled() => return,
            _ = time::sleep(Duration::from_secs(15)) => {}
        }
        let endpoint = shared.state.lock().unwrap().endpoint.clone();
        if let Ok(Ok(interfaces)) = tokio::task::spawn_blocking(probe).await {
            shared.refresh_ips(&endpoint, interfaces);
        }
    }
}

struct RequestDevice {
    cookie: String,
    connection_id: String,
    folders: Arc<Mutex<fs_util::Folders>>,
}

// One request per connection keeps a transfer registered through the final socket write.
struct Connection {
    shared: Arc<Shared>,
    endpoint: Arc<Endpoint>,
    generation: CancellationToken,
    ip: IpAddr,
    direct: OnceLock<direct::Offer>,
    device: OnceLock<RequestDevice>,
    upload_id: OnceLock<String>,
    transfer: OnceLock<(String, OwnedSemaphorePermit, OwnedSemaphorePermit)>,
    sse: AtomicBool,
    progress: Mutex<time::Instant>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(request) = self.device.get() {
            let mut state = self.shared.state.lock().unwrap();
            if let Some(device) = state.auth.cookies.get_mut(&request.cookie) {
                device.connections.remove(&request.connection_id);
                if let Some(id) = self.upload_id.get() {
                    if device.uploads.get(id) == Some(&UploadStatus::Pending) {
                        device.uploads.remove(id);
                    }
                }
            }
        }
        if let Some((id, _, _)) = self.transfer.get() {
            let removed = {
                let mut state = self.shared.state.lock().unwrap();
                state.direct.tasks.remove(id);
                state.transfers.remove(id)
            };
            if removed.is_some() {
                self.shared.activity.notify_one();
                self.shared
                    .stop_if(|s| s.draining && s.transfers.is_empty());
                if !self.shared.shutdown.is_cancelled() {
                    (self.shared.notify)(Event::Changed);
                }
            }
        }
    }
}

impl Connection {
    async fn run(self: Arc<Self>, socket: TcpStream) {
        let service = service_fn(|req| async {
            let mut response = self
                .route(req)
                .await
                .unwrap_or_else(|status| reply(status, ""));
            let headers = response.headers_mut();
            headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
            headers.insert(CONTENT_SECURITY_POLICY,HeaderValue::from_static(
                "default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' blob: data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
            Ok::<_, Infallible>(response)
        });
        let connection = http1::Builder::new()
            .keep_alive(false)
            .max_buf_size(CHUNK)
            .max_headers(64)
            .serve_connection(TokioIo::new(socket), service);
        tokio::pin!(connection);
        tokio::select! {
            biased;
            _ = self.generation.cancelled() => {
                if self.sse.load(Ordering::Relaxed) {
                    let _ = time::timeout(Duration::from_millis(500), connection).await;
                }
            },
            _ = self.watchdog(STALL) => {},
            _ = &mut connection => {},
        }
    }

    async fn watchdog(&self, limit: Duration) {
        loop {
            let last = *self.progress.lock().unwrap();
            time::sleep_until(last + limit).await;
            if self.progress.lock().unwrap().elapsed() >= limit {
                return;
            }
        }
    }

    async fn begin(&self, name: String, total: u64, direction: &'static str) -> Result<(), Status> {
        let lane = if direction == "inbound" {
            &self.shared.uploads
        } else {
            &self.shared.downloads
        };
        let admission = lane
            .admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::TOO_MANY_REQUESTS)?;
        let running = time::timeout(
            Duration::from_secs(25),
            lane.running.clone().acquire_owned(),
        )
        .await
        .map_err(|_| Status::TOO_MANY_REQUESTS)?
        .map_err(|_| Status::GONE)?;
        *self.progress.lock().unwrap() = time::Instant::now();
        let mut state = self.shared.state.lock().unwrap();
        if self.generation.is_cancelled() || !state.available() {
            return Err(Status::GONE);
        }
        if direction == "inbound" && !state.capacity(0) {
            return Err(Status::INSUFFICIENT_STORAGE);
        }
        let id = random_id();
        self.transfer.set((id.clone(), admission, running)).unwrap();
        if self.direct.get().is_some() {
            state
                .direct
                .tasks
                .insert(id.clone(), self.generation.clone());
        }
        state.transfers.insert(
            id,
            Transfer {
                name,
                total,
                done: 0,
                direction,
            },
        );
        state.active = Instant::now();
        drop(state);
        self.shared.activity.notify_one();
        (self.shared.notify)(Event::Changed);
        Ok(())
    }

    fn advance(&self, amount: usize) {
        let now = Instant::now();
        *self.progress.lock().unwrap() = time::Instant::from_std(now);
        let mut state = self.shared.state.lock().unwrap();
        if let Some(transfer) = state.transfers.get_mut(&self.transfer.get().unwrap().0) {
            transfer.done += amount as u64;
            state.active = now;
        }
    }

    async fn route(self: &Arc<Self>, req: Request<Incoming>) -> Reply {
        let (parts, body) = req.into_parts();
        let headers = &parts.headers;
        let host = header(headers, "host").ok_or(Status::BAD_REQUEST)?;
        if !self.endpoint.allows_host(host) || headers.get_all(HOST).iter().count() != 1 {
            return Err(Status::FORBIDDEN);
        }
        let path = parts.uri.path();
        let cookie = header(headers, "cookie").and_then(|s| {
            s.split(';')
                .find_map(|kv| kv.trim().strip_prefix("inkcap="))
        });
        let method = parts.method;
        if method == Method::GET && path == "/" {
            let mut response = extras::remote_page(headers)?;
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            return Ok(response);
        }
        if method == Method::POST && path.starts_with("/api/direct/") {
            return self.receive_direct(path, headers, body).await;
        }
        if method == Method::POST
            && matches!(path, "/api/upload/file" | "/api/upload/text")
            && headers.contains_key("x-inkcap-pin")
        {
            if headers.contains_key(ORIGIN) || headers.contains_key("sec-fetch-site") {
                return Err(Status::FORBIDDEN);
            }
            let pin = header(headers, "x-inkcap-pin").ok_or(Status::UNAUTHORIZED)?;
            {
                let mut state = self.shared.state.lock().unwrap();
                if !state.available() || self.generation.is_cancelled() {
                    return Err(Status::GONE);
                }
                state.auth.check_pin(self.ip, pin, Instant::now())?;
            }
            let text = path.ends_with("/text");
            let name = if text {
                "文字".into()
            } else {
                let (name, folder) = upload_path(headers)?;
                if folder.is_some() {
                    return Err(Status::BAD_REQUEST);
                }
                name
            };
            self.direct
                .set(direct::Offer {
                    target: String::new(),
                    sender: "iOS 快捷指令".into(),
                    name,
                    size: length(headers)?,
                    text,
                })
                .map_err(|_| Status::CONFLICT)?;
            return self.receive_payload(body, headers, text).await;
        }
        let login = method == Method::POST && matches!(path, "/api/auth/qr" | "/api/auth/pin");
        {
            let mut state = self.shared.state.lock().unwrap();
            let listing = method == Method::GET && path == "/api/items";
            if self.generation.is_cancelled() || (state.draining && !listing) {
                return Err(Status::GONE);
            }
            if !login {
                let cookie = cookie.ok_or(Status::UNAUTHORIZED)?;
                let device = state
                    .auth
                    .cookies
                    .get_mut(cookie)
                    .ok_or(Status::UNAUTHORIZED)?;
                let connection_id = random_id();
                device
                    .connections
                    .insert(connection_id.clone(), self.generation.clone());
                self.device.get_or_init(|| RequestDevice {
                    cookie: cookie.to_owned(),
                    connection_id,
                    folders: device.folders.clone(),
                });
            }
        }
        if method == Method::POST {
            check_origin(headers, host)?;
        }
        if login {
            let bytes = collect(body, 1024, None).await?;
            let json: Value = serde_json::from_slice(&bytes).map_err(|_| Status::BAD_REQUEST)?;
            let qr = path.ends_with("/qr");
            let value = json[if qr { "token" } else { "pin" }]
                .as_str()
                .ok_or(Status::BAD_REQUEST)?;
            let id = {
                let mut state = self.shared.state.lock().unwrap();
                if self.generation.is_cancelled() || !state.available() {
                    return Err(Status::GONE);
                }
                let id = state.auth.login(
                    self.ip,
                    qr,
                    value,
                    &self.endpoint.url,
                    cookie,
                    header(headers, "user-agent").unwrap_or_default(),
                )?;
                state.active = Instant::now();
                id
            };
            (self.shared.notify)(Event::Changed);
            let mut response = reply(Status::NO_CONTENT, "");
            response.headers_mut().insert(
                SET_COOKIE,
                format!("inkcap={id}; Path=/; HttpOnly; SameSite=Strict")
                    .parse()
                    .unwrap(),
            );
            return Ok(response);
        }
        let cookie = cookie.ok_or(Status::UNAUTHORIZED)?;
        if method == Method::POST && matches!(path, "/api/upload/file" | "/api/upload/text") {
            if let Some(id) = identifier(headers, "x-upload-id")? {
                let mut state = self.shared.state.lock().unwrap();
                let device = state
                    .auth
                    .cookies
                    .get_mut(cookie)
                    .ok_or(Status::UNAUTHORIZED)?;
                match device.uploads.get(id) {
                    Some(UploadStatus::Complete) => return Ok(reply(Status::NO_CONTENT, "")),
                    Some(UploadStatus::Pending) => return Err(Status::CONFLICT),
                    None if device.uploads.len() >= 4096 => return Err(Status::TOO_MANY_REQUESTS),
                    None => {
                        self.upload_id.set(id.to_owned()).unwrap();
                        device.uploads.insert(id.to_owned(), UploadStatus::Pending);
                    }
                }
            }
        }
        match (method, path) {
            (Method::GET, "/api/me") => {
                let name = self
                    .shared
                    .state
                    .lock()
                    .unwrap()
                    .auth
                    .cookies
                    .get(cookie)
                    .ok_or(Status::UNAUTHORIZED)?
                    .name
                    .clone();
                let mut response = reply(
                    Status::OK,
                    json!({"name": name,"host":self.shared.host}).to_string(),
                );
                response
                    .headers_mut()
                    .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
                Ok(response)
            }
            (Method::POST, "/api/nickname") => {
                let bytes = collect(body, 1024, None).await?;
                let json: Value =
                    serde_json::from_slice(&bytes).map_err(|_| Status::BAD_REQUEST)?;
                let name = json["name"].as_str().ok_or(Status::BAD_REQUEST)?.trim();
                if name.is_empty()
                    || name.chars().count() > 32
                    || name.chars().any(char::is_control)
                {
                    return Err(Status::BAD_REQUEST);
                }
                let mut state = self.shared.state.lock().unwrap();
                let device = state
                    .auth
                    .cookies
                    .get_mut(cookie)
                    .ok_or(Status::UNAUTHORIZED)?;
                if device.name == name {
                    return Ok(reply(Status::NO_CONTENT, ""));
                }
                device.name = name.to_owned();
                let id = device.id.clone();
                for item in state.items.iter_mut().filter(|item| item.source_id == id) {
                    Arc::make_mut(item).source_name = name.to_owned();
                }
                drop(state);
                let _ = self.shared.events.send("items_changed");
                (self.shared.notify)(Event::Changed);
                Ok(reply(Status::NO_CONTENT, ""))
            }
            (Method::GET, "/api/items") => {
                let items = self.shared.state.lock().unwrap().items.clone();
                let view: Vec<_> = items
                    .iter()
                    .filter(|item| !item.private)
                    .map(Arc::as_ref)
                    .collect();
                let bytes = serde_json::to_vec(&view).unwrap();
                let mut response = reply(Status::OK, bytes);
                response
                    .headers_mut()
                    .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
                Ok(response)
            }
            (Method::GET, "/api/archive") => {
                self.archive(parts.uri.query().unwrap_or_default()).await
            }
            (Method::GET, "/api/events") => self.events(cookie),
            (Method::GET, path) => {
                let id = path
                    .strip_prefix("/api/download/")
                    .ok_or(Status::NOT_FOUND)?;
                self.download(id, headers).await
            }
            (Method::POST, "/api/upload/text") => self.receive_payload(body, headers, true).await,
            (Method::POST, "/api/upload/file") => self.upload(headers, body).await,
            _ => Err(Status::NOT_FOUND),
        }
    }

    fn commit(&self, mut item: Item) -> Reply {
        let text = if item.kind == "text" {
            item.byte_size
        } else {
            0
        };
        let id = {
            let mut state = self.shared.state.lock().unwrap();
            if self.generation.is_cancelled() {
                return Err(Status::GONE);
            }
            if !state.capacity(text) {
                return Err(Status::INSUFFICIENT_STORAGE);
            }
            if let Some(offer) = self.direct.get() {
                item.private = true;
                item.source_name = format!("直传 · {}", offer.sender);
            } else {
                let cookie = &self.device.get().ok_or(Status::UNAUTHORIZED)?.cookie;
                let device = state
                    .auth
                    .cookies
                    .get_mut(cookie)
                    .ok_or(Status::UNAUTHORIZED)?;
                item.source_name = device.name.clone();
                item.source_id = device.id.clone();
                if let Some(id) = self.upload_id.get() {
                    device.uploads.insert(id.clone(), UploadStatus::Complete);
                }
            }
            let id = item.id.clone();
            state.insert(item, &self.shared.temp);
            id
        };
        if self.direct.get().is_some() {
            (self.shared.notify)(Event::Received(id));
            (self.shared.notify)(Event::Changed);
            let mut response = reply(Status::OK, "接收成功");
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            return Ok(response);
        }
        self.shared.added(Some(id));
        Ok(reply(Status::NO_CONTENT, ""))
    }

    async fn upload(self: &Arc<Self>, headers: &HeaderMap, mut body: Incoming) -> Reply {
        let total = length(headers)?;
        let limit = self.shared.limit();
        if total > limit {
            return Err(Status::PAYLOAD_TOO_LARGE);
        }
        let (name, folder) = match self.direct.get() {
            Some(offer) => (offer.name.clone(), None),
            None => upload_path(headers)?,
        };
        let image = match header(headers, "x-file-kind") {
            Some("image") => true,
            Some("file") => false,
            None => image_type(Path::new(&name)).is_some(),
            _ => return Err(Status::BAD_REQUEST),
        };
        self.begin(name.clone(), total, "inbound").await?;
        let temporary =
            folder.is_none() && image && !self.shared.config.save_received_image_to_disk;
        let folders = self.device.get().map(|device| device.folders.clone());
        let dir = if temporary {
            self.shared.temp.clone()
        } else {
            self.shared.save.clone()
        };
        let (file, part, base, destination) = self
            .shared
            .tasks
            .spawn_blocking(move || {
                if !temporary {
                    std::fs::create_dir_all(&dir)?;
                }
                fs_util::check_destination(&dir, &dir)?;
                let base = dir.canonicalize()?;
                if total > 0 && fs2::available_space(&base).is_ok_and(|free| free < total) {
                    return Err(io::Error::from_raw_os_error(DISK_FULL));
                }
                let destination = match folder {
                    Some((batch, components)) => folders
                        .ok_or_else(|| io::Error::other("缺少设备"))?
                        .lock()
                        .unwrap()
                        .directory(&base, &batch, &components)?,
                    None => base.clone(),
                };
                let (file, part) = fs_util::create_part(&base)?;
                Ok((file, part, base, destination))
            })
            .await
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
            .map_err(storage_status)?;
        // Coalesce small HTTP frames before dispatching writes to the blocking pool.
        let mut file = tokio::io::BufWriter::with_capacity(CHUNK, file);
        let mut size = 0;
        while let Some(frame) = body.frame().await {
            let Ok(bytes) = frame.map_err(|_| Status::BAD_REQUEST)?.into_data() else {
                continue;
            };
            size += bytes.len() as u64;
            if size > limit {
                return Err(Status::PAYLOAD_TOO_LARGE);
            }
            for chunk in bytes.chunks(CHUNK) {
                file.write_all(chunk).await.map_err(storage_status)?;
                self.advance(chunk.len());
            }
        }
        if headers.contains_key(CONTENT_LENGTH) && size != total {
            return Err(Status::BAD_REQUEST);
        }
        file.flush().await.map_err(storage_status)?;
        let file = file.into_inner().into_std().await;
        let client = self.clone();
        // Blocking tasks can outlive the socket. Track them through cleanup and
        // recheck the generation before committing a published file to the list.
        self.shared
            .tasks
            .spawn_blocking(move || {
                // Windows finalizes last-write timestamps on handle close.
                #[cfg(windows)]
                drop(file);
                let metadata = part.symlink_metadata().map_err(storage_status)?;
                if !metadata.is_file() || metadata.len() != size {
                    return Err(Status::CONFLICT);
                }
                let modified = metadata
                    .modified()
                    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
                if client.generation.is_cancelled() {
                    return Err(Status::GONE);
                }
                fs_util::check_destination(&base, &destination).map_err(storage_status)?;
                let path = fs_util::publish(part, &destination, &name).map_err(storage_status)?;
                #[cfg(not(windows))]
                drop(file);
                let result =
                    client.commit(Item::file(path.clone(), image, size, modified, "inbound"));
                if result.is_err()
                    && path.symlink_metadata().is_ok_and(|current| {
                        current.is_file()
                            && current.len() == size
                            && current.modified().ok() == Some(modified)
                    })
                {
                    let _ = std::fs::remove_file(path);
                }
                result
            })
            .await
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
    }

    async fn download(self: &Arc<Self>, id: &str, headers: &HeaderMap) -> Reply {
        let item = self
            .shared
            .state
            .lock()
            .unwrap()
            .item(id)
            .filter(|item| !item.private)
            .cloned()
            .ok_or(Status::NOT_FOUND)?;
        let size = item.byte_size;
        let range = if headers.contains_key(RANGE) {
            let Some(range) = header(headers, "range").and_then(|v| parse_range(v, size)) else {
                let mut response = reply(Status::RANGE_NOT_SATISFIABLE, "");
                response
                    .headers_mut()
                    .insert(CONTENT_RANGE, format!("bytes */{size}").parse().unwrap());
                return Ok(response);
            };
            Some(range)
        } else {
            None
        };
        let (start, end) = range.unwrap_or((0, size));
        let count = end - start;
        self.begin(item.name.clone(), count, "outbound").await?;
        let mut mime = "application/octet-stream";
        let body = match &item.source {
            Source::Text(value) => {
                mime = "text/plain; charset=utf-8";
                self.advance(count as usize);
                full(Bytes::copy_from_slice(
                    &value.as_bytes()[start as usize..end as usize],
                ))
            }
            Source::File(path, _) => {
                let source = item.clone();
                let file = self
                    .shared
                    .tasks
                    .spawn_blocking(move || archive::open_source(&source))
                    .await
                    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
                    .map_err(|e| match e.kind() {
                        io::ErrorKind::PermissionDenied => Status::FORBIDDEN,
                        io::ErrorKind::NotFound => Status::NOT_FOUND,
                        _ => Status::CONFLICT,
                    })?;
                let mut file = tokio::fs::File::from_std(file);
                if start != 0 {
                    file.seek(io::SeekFrom::Start(start))
                        .await
                        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
                }
                if item.kind == "image" {
                    mime = image_type(path).unwrap_or(mime);
                }
                let client = self.clone();
                let stream = stream::try_unfold(
                    (file, count, client, item.clone()),
                    |(mut file, left, client, item)| async move {
                        if left == 0 {
                            return Ok(None);
                        }
                        let mut buffer = vec![0; left.min(CHUNK as u64) as usize];
                        file.read_exact(&mut buffer).await?;
                        client.advance(buffer.len());
                        let left = left - buffer.len() as u64;
                        Ok(Some((
                            Frame::data(Bytes::from(buffer)),
                            (file, left, client, item),
                        )))
                    },
                );
                StreamBody::new(stream).boxed_unsync()
            }
        };
        let mut response = Response::new(body);
        if range.is_some() {
            *response.status_mut() = Status::PARTIAL_CONTENT;
            response.headers_mut().insert(
                CONTENT_RANGE,
                format!("bytes {start}-{}/{size}", end - 1).parse().unwrap(),
            );
        }
        let headers = response.headers_mut();
        headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        headers.insert(CONTENT_LENGTH, count.into());
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
        let filename = if item.kind == "text" {
            "text.txt"
        } else {
            &item.name
        };
        let encoded = utf8_percent_encode(filename, NON_ALPHANUMERIC);
        headers.insert(
            CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{encoded}")
                .parse()
                .unwrap(),
        );
        Ok(response)
    }

    fn events(self: &Arc<Self>, cookie: &str) -> Reply {
        let rx = self.shared.events.subscribe();

        {
            let mut state = self.shared.state.lock().unwrap();
            if self.generation.is_cancelled() || !state.available() {
                return Err(Status::GONE);
            }
            if state.clients.values().sum::<usize>() >= 24 {
                return Err(Status::TOO_MANY_REQUESTS);
            }
            *state.clients.entry(cookie.to_owned()).or_default() += 1;
            self.sse.store(true, Ordering::Relaxed);
        }
        (self.shared.notify)(Event::Changed);
        let _ = self.shared.events.send("client_count");
        let subscription = Subscription {
            client: self.clone(),
            cookie: cookie.into(),
            rx,
        };
        let stream = stream::unfold(Some(subscription), |sub| async move {
            let mut sub = sub?;
            let client = &sub.client;
            let event = tokio::select! {
                biased;
                _ = client.generation.cancelled() => "session_closed",
                result = sub.rx.recv() => result.unwrap_or("item_added"),
                _ = time::sleep(Duration::from_secs(15)) => "heartbeat",
            };
            let data = match event {
                "heartbeat" => ": heartbeat\n\n".to_string(),
                "client_count" => format!(
                    "event: client_count\ndata: {}\n\n",
                    client.shared.state.lock().unwrap().clients.len()
                ),
                _ => format!("event: {event}\ndata: {{}}\n\n"),
            };
            *client.progress.lock().unwrap() = time::Instant::now();
            Some((
                Ok(Frame::data(Bytes::from(data))),
                (event != "session_closed").then_some(sub),
            ))
        });
        let mut response = Response::new(StreamBody::new(stream).boxed_unsync());
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
        Ok(response)
    }
}

struct Subscription {
    client: Arc<Connection>,
    cookie: String,
    rx: broadcast::Receiver<&'static str>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let shared = &self.client.shared;
        let mut state = shared.state.lock().unwrap();
        if let Some(count) = state.clients.get_mut(&self.cookie) {
            *count -= 1;
            if *count == 0 {
                state.clients.remove(&self.cookie);
            }
            drop(state);
            let _ = shared.events.send("client_count");
            (shared.notify)(Event::Changed);
        }
    }
}

#[cfg(windows)]
pub(super) const DISK_FULL: i32 = 112;
#[cfg(not(windows))]
pub(super) const DISK_FULL: i32 = 28;

pub(super) fn storage_status(error: io::Error) -> Status {
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(39 | 112 | 1816)) {
        return Status::INSUFFICIENT_STORAGE;
    }
    #[cfg(unix)]
    if matches!(error.raw_os_error(), Some(28 | 69 | 122)) {
        return Status::INSUFFICIENT_STORAGE;
    }
    #[cfg(unix)]
    if error.raw_os_error() == Some(30) {
        return Status::FORBIDDEN;
    }
    match error.kind() {
        io::ErrorKind::PermissionDenied => Status::FORBIDDEN,
        io::ErrorKind::InvalidInput => Status::BAD_REQUEST,
        io::ErrorKind::AlreadyExists => Status::CONFLICT,
        _ => Status::INTERNAL_SERVER_ERROR,
    }
}

type FolderPath = (String, Vec<String>);
fn upload_path(headers: &HeaderMap) -> Result<(String, Option<FolderPath>), Status> {
    let batch = identifier(headers, "x-folder-id")?;
    if headers.contains_key("x-file-path") != batch.is_some() {
        return Err(Status::BAD_REQUEST);
    }
    let Some(batch) = batch else {
        let raw = header(headers, "x-file-name").ok_or(Status::BAD_REQUEST)?;
        let name = percent_decode_str(raw)
            .decode_utf8()
            .map_err(|_| Status::BAD_REQUEST)?;
        return Ok((fs_util::clean_name(&name), None));
    };
    let raw = header(headers, "x-file-path").ok_or(Status::BAD_REQUEST)?;
    let path = percent_decode_str(raw)
        .decode_utf8()
        .map_err(|_| Status::BAD_REQUEST)?;
    if path.len() > 2048 || path.contains(['\\', ':']) || path.chars().any(char::is_control) {
        return Err(Status::BAD_REQUEST);
    }
    let mut components: Vec<_> = path.split('/').map(str::to_owned).collect();
    if !(2..=33).contains(&components.len())
        || components
            .iter()
            .any(|part| part.trim_matches([' ', '.']).is_empty())
    {
        return Err(Status::BAD_REQUEST);
    }
    let name = fs_util::clean_name(&components.pop().unwrap());
    Ok((name, Some((batch.to_owned(), components))))
}

fn identifier<'a>(headers: &'a HeaderMap, key: &str) -> Result<Option<&'a str>, Status> {
    if !headers.contains_key(key) {
        return Ok(None);
    }
    let id = header(headers, key).ok_or(Status::BAD_REQUEST)?;
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || headers.get_all(key).iter().count() != 1
    {
        return Err(Status::BAD_REQUEST);
    }
    Ok(Some(id))
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn check_origin(headers: &HeaderMap, host: &str) -> Result<(), Status> {
    let expected = format!("http://{host}");
    for name in ["origin", "referer"] {
        for value in headers.get_all(name) {
            let value = value.to_str().map_err(|_| Status::FORBIDDEN)?;
            let same_host = value.eq_ignore_ascii_case(&expected);
            let local_page = name == "referer"
                && value
                    .get(..expected.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&expected))
                && value.as_bytes().get(expected.len()) == Some(&b'/');
            if !(same_host || local_page) {
                return Err(Status::FORBIDDEN);
            }
        }
    }
    if header(headers, "sec-fetch-site").is_some_and(|s| s != "same-origin" && s != "none") {
        return Err(Status::FORBIDDEN);
    }
    Ok(())
}

fn length(headers: &HeaderMap) -> Result<u64, Status> {
    header(headers, "content-length")
        .unwrap_or("0")
        .parse()
        .map_err(|_| Status::BAD_REQUEST)
}

async fn collect(
    mut body: Incoming,
    limit: u64,
    client: Option<&Connection>,
) -> Result<Vec<u8>, Status> {
    let mut data = Vec::new();
    while let Some(frame) = body.frame().await {
        let Ok(bytes) = frame.map_err(|_| Status::BAD_REQUEST)?.into_data() else {
            continue;
        };
        if (data.len() + bytes.len()) as u64 > limit {
            return Err(Status::PAYLOAD_TOO_LARGE);
        }
        data.extend_from_slice(&bytes);
        if let Some(client) = client {
            client.advance(bytes.len());
        }
    }
    Ok(data)
}

fn full(bytes: Bytes) -> Body {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed_unsync()
}

fn reply(status: Status, bytes: impl Into<Bytes>) -> Response<Body> {
    let mut response = Response::new(full(bytes.into()));
    *response.status_mut() = status;
    response
}

// Return a half-open range, including suffix and open-ended HTTP ranges.
fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let (start, end) = if start.is_empty() {
        (size.saturating_sub(number(end)?), size)
    } else {
        let end = if end.is_empty() {
            size
        } else {
            number(end)?.saturating_add(1).min(size)
        };
        (number(start)?, end)
    };
    (start < end).then_some((start, end))
}
