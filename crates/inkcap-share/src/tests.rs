use super::*;
use std::{fs, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

struct Fixture {
    session: Session,
    dir: tempfile::TempDir,
    host: String,
    received: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Fixture {
    fn new() -> Self {
        Self::with_config(LanShareConfig::default())
    }

    fn with_config(mut config: LanShareConfig) -> Self {
        let dir = tempfile::tempdir().unwrap();
        config.save_dir = dir.path().to_str().unwrap().to_owned();
        config.preferred_port = 0;
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = received.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = events.clone();
        let session = Session::start_loopback(config, move |event| {
            log.lock().unwrap().push(event.clone());
            if let Event::Received(id) = event {
                sink.lock().unwrap().push(id);
            }
        })
        .unwrap();
        let host = session.snapshot()["url"].as_str().unwrap()[7..].to_owned();
        Self {
            session,
            dir,
            host,
            received,
            events,
        }
    }

    async fn open(&self, route: &str, cookie: &str, headers: &str) -> TcpStream {
        self.send(route, cookie, headers, "").await
    }

    async fn send(&self, route: &str, cookie: &str, headers: &str, body: &str) -> TcpStream {
        let mut stream = TcpStream::connect(&self.host).await.unwrap();
        let request = format!(
            "{route} HTTP/1.1\r\nHost: {}\r\nCookie: {cookie}\r\n{headers}\r\n{body}",
            self.host
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        stream
    }

    async fn request(&self, route: &str, cookie: &str, headers: &str, body: &str) -> String {
        let headers = format!("{headers}Content-Length: {}\r\n", body.len());
        let stream = self.send(route, cookie, &headers, body).await;
        read_reply(stream).await
    }

    async fn pin(&self) -> String {
        let pin = self.session.snapshot()["pin"].clone();
        let reply = self
            .request(
                "POST /api/auth/pin",
                "",
                "",
                &json!({"pin":pin}).to_string(),
            )
            .await;
        cookie(&reply)
    }

    async fn upload(&self, cookie: &str, size: u64) -> TcpStream {
        self.open(
            "POST /api/upload/file",
            cookie,
            &format!("X-File-Name: large.bin\r\nContent-Length: {size}\r\n"),
        )
        .await
    }

    fn id(&self) -> String {
        self.session.snapshot()["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

async fn read_reply(mut stream: TcpStream) -> String {
    let mut value = String::new();
    timeout(Duration::from_secs(5), stream.read_to_string(&mut value))
        .await
        .unwrap()
        .unwrap();
    value
}

fn cookie(reply: &str) -> String {
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    assert!(reply.contains("HttpOnly; SameSite=Strict"));
    reply
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn until(condition: impl Fn() -> bool) {
    timeout(Duration::from_secs(4), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn event(reader: &mut BufReader<TcpStream>, name: &str) {
    timeout(Duration::from_secs(3), async {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            if line.trim() == format!("event: {name}") {
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn login_events_text_rotation() {
    let f = Fixture::new();
    let s = &f.session;
    let snap = s.snapshot();
    assert_eq!(snap["pin"].as_str().unwrap().len(), 4);
    assert!(snap["qr"].as_str().unwrap().starts_with("<svg"));
    let token = s.shared().state.lock().unwrap().auth.token.clone();
    let body = json!({"token":token}).to_string();
    let qr = f.request("POST /api/auth/qr", "", "", &body).await;
    let first = cookie(&qr);
    assert_ne!(s.snapshot()["qr"], snap["qr"]);
    assert!(f
        .request("POST /api/auth/qr", "", "", &body)
        .await
        .starts_with("HTTP/1.1 401"));
    let second = f.pin().await;
    assert_ne!(first, second);
    assert!(f
        .request("GET /api/items", "", "", "")
        .await
        .starts_with("HTTP/1.1 401"));
    assert!(f
        .request(
            "POST /api/upload/text",
            &first,
            "Origin: http://foreign\r\n",
            "x"
        )
        .await
        .starts_with("HTTP/1.1 403"));
    let mut stream = BufReader::new(f.open("GET /api/events", &first, "").await);
    event(&mut stream, "client_count").await;
    assert_eq!(s.snapshot()["clients"], 1);
    s.add_text("local".into()).unwrap();
    event(&mut stream, "item_added").await;
    assert!(f
        .request("POST /api/upload/text", &second, "", "中文\n123")
        .await
        .starts_with("HTTP/1.1 204"));
    event(&mut stream, "item_added").await;
    let id = f.id();
    assert_eq!(
        f.received.lock().unwrap().as_slice(),
        std::slice::from_ref(&id)
    );
    assert_eq!(s.text(&id).as_deref(), Some("中文\n123"));
    let items = f.request("GET /api/items", &first, "", "").await;
    let items: Value = serde_json::from_str(items.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(items, s.snapshot()["items"]);
    assert_eq!(items[0]["name"], "中文");
    assert_eq!(items[1]["direction"], "outbound");
    assert!(f
        .request(&format!("GET /api/download/{id}"), &first, "", "")
        .await
        .ends_with("中文\n123"));
    s.rotate();
    event(&mut stream, "session_closed").await;
    assert_ne!(snap["pin"], s.snapshot()["pin"]);
    assert_eq!(s.snapshot()["clients"], 0);
    for old in [first, second] {
        assert!(f
            .request("GET /api/items", &old, "", "")
            .await
            .starts_with("HTTP/1.1 401"));
    }
    f.pin().await;
}

#[tokio::test]
async fn upload_download_ranges_and_cleanup() {
    let f = Fixture::new();
    let c = f.pin().await;
    let headers = "X-File-Name: ..%2F%E7%8C%AB.png\r\nX-File-Kind: image\r\n";
    for name in ["猫.png", "猫 (1).png"] {
        assert!(f
            .request("POST /api/upload/file", &c, headers, "abcdefgh")
            .await
            .starts_with("HTTP/1.1 204"));
        assert_eq!(fs::read(f.dir.path().join(name)).unwrap(), b"abcdefgh");
    }
    let id = f.id();
    assert!(f.session.is_image(&id));
    assert_ne!(f.session.snapshot()["items"][0]["can_reveal"], false);
    let path = format!("GET /api/download/{id}");
    for (range, expected) in [
        ("1-3", "bcd"),
        ("-2", "gh"),
        ("3-", "defgh"),
        ("6-100", "gh"),
    ] {
        let reply = f
            .request(&path, &c, &format!("Range: bytes={range}\r\n"), "")
            .await;
        assert!(
            reply.starts_with("HTTP/1.1 206") && reply.ends_with(expected),
            "{reply}"
        );
    }
    for range in ["8-", "4-1", "-0", "0-1,4-5"] {
        let reply = f
            .request(&path, &c, &format!("Range: bytes={range}\r\n"), "")
            .await;
        assert!(reply.starts_with("HTTP/1.1 416") && reply.contains("bytes */8"));
    }
    let local = f.dir.path().join("local.bin");
    fs::write(&local, "original").unwrap();
    f.session.add_file(local.clone()).unwrap();
    assert!(!f
        .request("GET /api/items", &c, "", "")
        .await
        .contains(f.dir.path().to_str().unwrap()));
    let file = fs::File::create(&local).unwrap();
    file.set_len(8).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(1000000000))
        .unwrap();
    let response = f
        .request(
            &format!("GET /api/download/{}", f.id()),
            &c,
            "Range: bytes=2-\r\n",
            "",
        )
        .await;
    assert!(response.starts_with("HTTP/1.1 409"));
    let temp = f.session.temp_dir();
    f.session.stop();
    until(|| !temp.exists()).await;
    assert!(local.exists() && f.dir.path().join("猫.png").exists());
    assert!(f.session.add_text("after stop".into()).is_err());
}

#[tokio::test]
async fn limits_cancellation_and_drain() {
    let f = Fixture::with_config(LanShareConfig {
        max_file_size_mb: 1,
        ..Default::default()
    });
    let c = f.pin().await;
    assert!(read_reply(f.upload(&c, MIB + 1).await)
        .await
        .starts_with("HTTP/1.1 413"));
    let mut chunked = f
        .open(
            "POST /api/upload/file",
            &c,
            "X-File-Name: x\r\nTransfer-Encoding: chunked\r\n",
        )
        .await;
    chunked.write_all(b"100001\r\n").await.unwrap();
    chunked.write_all(&vec![0; MIB as usize + 1]).await.unwrap();
    assert!(read_reply(chunked).await.starts_with("HTTP/1.1 413"));
    let mut active = Vec::new();
    for _ in 0..PER_DIRECTION + QUEUE_DEPTH {
        active.push(f.upload(&c, 100).await);
    }
    until(|| {
        f.session.snapshot()["transfers"].as_array().unwrap().len() == PER_DIRECTION
            && f.session.shared().uploads.admission.available_permits() == 0
    })
    .await;
    assert!(read_reply(f.upload(&c, 100).await)
        .await
        .starts_with("HTTP/1.1 429"));
    drop(active.remove(0));
    until(|| {
        f.session.shared().uploads.admission.available_permits() == 1
            && fs::read_dir(f.dir.path()).unwrap().count() == PER_DIRECTION
    })
    .await;
    f.session.rotate();
    until(|| fs::read_dir(f.dir.path()).unwrap().count() == 0).await;
    assert!(!f.session.has_transfers());
    let c = f.pin().await;
    let mut pending = f.upload(&c, 5).await;
    until(|| f.session.has_transfers() && fs::read_dir(f.dir.path()).unwrap().count() == 1).await;
    f.session.drain();
    assert!(f
        .request("GET /api/items", &c, "", "")
        .await
        .starts_with("HTTP/1.1 200"));
    assert!(f
        .request("GET /api/items", "", "", "")
        .await
        .starts_with("HTTP/1.1 401"));
    assert!(f
        .request("GET /api/download/id", &c, "", "")
        .await
        .starts_with("HTTP/1.1 410"));
    assert!(f.session.add_text("late".into()).is_err());
    assert!(f
        .request("POST /api/upload/text", &c, "", "late")
        .await
        .starts_with("HTTP/1.1 410"));
    pending.write_all(b"hello").await.unwrap();
    assert!(read_reply(pending).await.starts_with("HTTP/1.1 204"));
    until(|| !f.session.temp_dir().exists()).await;
    assert_eq!(fs::read(f.dir.path().join("large.bin")).unwrap(), b"hello");
}

#[tokio::test]
async fn idle_cleanup_and_unsaved_image() {
    let f = Fixture::with_config(LanShareConfig {
        idle_timeout_secs: 1,
        save_received_image_to_disk: false,
        ..Default::default()
    });
    let c = f.pin().await;
    let reply = f
        .request(
            "POST /api/upload/file",
            &c,
            "X-File-Name: photo.jpg\r\nX-File-Kind: image\r\n",
            "photo",
        )
        .await;
    assert!(reply.starts_with("HTTP/1.1 204"));
    let path = f.session.path(&f.id()).unwrap();
    assert!(path.starts_with(f.session.temp_dir()) && path.exists());
    assert_eq!(f.session.snapshot()["items"][0]["can_reveal"], false);
    until(|| !f.session.temp_dir().exists()).await;
    assert!(!path.exists());
    assert!(!f.session.temp_dir().exists());
    assert!(TcpStream::connect(&f.host).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "writes and reads 2 GiB"]
async fn large_transfer() {
    let f = Fixture::new();
    let c = f.pin().await;
    let size = 2048 * MIB;
    let mut upload = f.upload(&c, size).await;
    let mut data = vec![0u8; 65536];
    let blocks = size / data.len() as u64;
    let start = Instant::now();
    for n in 0..blocks {
        data.fill((n % 251) as u8);
        upload.write_all(&data).await.unwrap();
    }
    assert!(read_reply(upload).await.starts_with("HTTP/1.1 204"));
    eprintln!("Uploaded {size} bytes in {:?}", start.elapsed());
    assert_eq!(
        fs::metadata(f.dir.path().join("large.bin")).unwrap().len(),
        size
    );
    let start = Instant::now();
    let mut response = BufReader::new(
        f.open(&format!("GET /api/download/{}", f.id()), &c, "")
            .await,
    );
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert_ne!(response.read_line(&mut headers).await.unwrap(), 0);
    }
    assert!(
        headers.starts_with("HTTP/1.1 200") && headers.contains(&format!("content-length: {size}"))
    );
    let mut expected = vec![0u8; data.len()];
    for n in 0..blocks {
        response.read_exact(&mut data).await.unwrap();
        expected.fill((n % 251) as u8);
        assert!(data == expected, "block {n}");
    }
    assert_eq!(response.read(&mut data).await.unwrap(), 0);
    eprintln!(
        "Downloaded and verified {size} bytes in {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn heartbeat_survives_stalled_upload() {
    let f = Fixture::new();
    let c = f.pin().await;
    let mut events = BufReader::new(f.open("GET /api/events", &c, "").await);
    event(&mut events, "client_count").await;
    let _stalled = f.upload(&c, 100).await;
    until(|| f.session.has_transfers() && fs::read_dir(f.dir.path()).unwrap().count() == 1).await;
    for _ in 0..2 {
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(16)).await;
        tokio::time::resume();
        timeout(Duration::from_secs(2), async {
            loop {
                let mut line = String::new();
                assert_ne!(events.read_line(&mut line).await.unwrap(), 0);
                if line.trim() == ": heartbeat" {
                    break;
                }
            }
        })
        .await
        .unwrap();
    }
    until(|| !f.session.has_transfers()).await;
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 0);
    assert_eq!(f.session.snapshot()["clients"], 1);
    f.session.stop();
    event(&mut events, "session_closed").await;
}

#[tokio::test]
async fn independent_download_and_upload_queues() {
    let f = Fixture::new();
    let c = f.pin().await;
    let path = f.dir.path().join("sparse.bin");
    fs::File::create(&path).unwrap().set_len(128 * MIB).unwrap();
    f.session.add_file(path).unwrap();
    let route = format!("GET /api/download/{}", f.id());
    let mut active = Vec::new();
    for _ in 0..PER_DIRECTION {
        active.push(f.upload(&c, 100).await);
        active.push(f.open(&route, &c, "").await);
    }
    until(|| f.session.snapshot()["transfers"].as_array().unwrap().len() == 2 * PER_DIRECTION)
        .await;
    let queued = f.open(&route, &c, "Range: bytes=0-0\r\n").await;
    until(|| f.session.shared().downloads.admission.available_permits() == QUEUE_DEPTH - 1).await;
    drop(active.pop());
    let response = read_reply(queued).await;
    assert!(response.starts_with("HTTP/1.1 206") && response.ends_with('\0'));
    assert_eq!(f.session.shared().uploads.running.available_permits(), 0);
    f.session.rotate();
    until(|| f.session.shared().downloads.running.available_permits() == PER_DIRECTION).await;
}

#[tokio::test]
async fn access_boundaries_and_text_limit() {
    let f = Fixture::new();
    for route in [
        "GET /api/items",
        "GET /api/events",
        "GET /api/download/missing",
        "POST /api/upload/text",
        "POST /api/upload/file",
    ] {
        assert!(f
            .request(route, "", "", "")
            .await
            .starts_with("HTTP/1.1 401"));
    }
    let c = f.pin().await;
    let spoofed = f
        .open("GET /api/items", &c, "Host: attacker.invalid\r\n")
        .await;
    assert!(read_reply(spoofed).await.starts_with("HTTP/1.1 403"));
    let referer = format!("Referer: http://{}.example.org/\r\n", f.host);
    assert!(f
        .request("POST /api/upload/text", &c, &referer, "invalid")
        .await
        .starts_with("HTTP/1.1 403"));
    let oversized = f
        .open("POST /api/upload/text", &c, "Content-Length: 1048577\r\n")
        .await;
    assert!(read_reply(oversized).await.starts_with("HTTP/1.1 413"));
    assert!(f.session.add_text("x".repeat(MIB as usize + 1)).is_err());
    assert!(f.session.snapshot()["items"].as_array().unwrap().is_empty());
    let mut body = f
        .open(
            "POST /api/upload/file",
            &c,
            "X-File-Name: split.bin\r\nTransfer-Encoding: chunked\r\n",
        )
        .await;
    body.write_all(b"2\r\nab\r\n3\r\ncde\r\n0\r\n\r\n")
        .await
        .unwrap();
    assert!(read_reply(body).await.starts_with("HTTP/1.1 204"));
    assert_eq!(fs::read(f.dir.path().join("split.bin")).unwrap(), b"abcde");
}

#[tokio::test]
async fn rebind_preserves_items_and_revokes_old_connections() {
    let mut f = Fixture::new();
    let old = f.pin().await;
    let mut stream = BufReader::new(f.open("GET /api/events", &old, "").await);
    event(&mut stream, "client_count").await;
    let session = f.session.clone();
    let temp = session.temp_dir();
    let nested = temp.join("nested");
    fs::create_dir(&nested).unwrap();
    session.add_text("retained".into()).unwrap();
    for path in [temp.join("direct.png"), nested.join("capture.png")] {
        fs::write(&path, b"image").unwrap();
        session.add_file(path).unwrap();
    }
    let id = f.id();
    let before = session.snapshot();
    assert_eq!(before["items"][0]["can_reveal"], false);
    assert_eq!(before["items"][1]["can_reveal"], false);
    assert!(session.rebind("0.0.0.0".into()).is_err());
    assert_eq!(session.snapshot()["qr"], before["qr"]);
    let view = f.request("GET /api/items", &old, "", "").await;
    assert!(view.starts_with("HTTP/1.1 200") && !view.contains("can_reveal"));

    // Reuse loopback with a new ephemeral port, including a call outside Tokio.
    let worker = session.clone();
    std::thread::spawn(move || worker.rebind("127.0.0.1".into()))
        .join()
        .unwrap()
        .unwrap();
    let after = session.snapshot();
    assert_ne!(before["url"], after["url"]);
    assert_ne!(before["pin"], after["pin"]);
    assert_ne!(before["qr"], after["qr"]);
    assert_eq!(before["items"], after["items"]);
    assert_eq!(after["clients"], 0);
    assert_eq!(session.temp_dir(), temp);
    assert!(temp.exists());
    event(&mut stream, "session_closed").await;
    assert!(TcpStream::connect(&f.host).await.is_err());
    f.host = after["url"].as_str().unwrap()[7..].to_owned();
    assert!(f
        .request("GET /api/items", &old, "", "")
        .await
        .starts_with("HTTP/1.1 401"));
    let new = f.pin().await;
    let file = f
        .request(&format!("GET /api/download/{id}"), &new, "", "")
        .await;
    assert!(file.ends_with("image"));
    assert!(!f
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, Event::Stopped)));
}

#[tokio::test]
async fn incremental_progress_and_busy_rebind() {
    let f = Fixture::new();
    let c = f.pin().await;
    let session = &f.session;
    let progress_count = || {
        f.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, Event::Progress))
            .count()
    };
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(400)).await;
    tokio::time::resume();
    assert_eq!(progress_count(), 0);
    let before = session.snapshot();
    let mut pending = f.upload(&c, 6).await;
    pending.write_all(b"abc").await.unwrap();
    until(|| session.progress()["transfers"][0]["done"] == 3).await;
    assert!(session.rebind("127.0.0.1".into()).is_err());
    assert_eq!(session.snapshot()["url"], before["url"]);
    assert_eq!(session.snapshot()["pin"], before["pin"]);
    let value = session.progress();
    assert_eq!(value.as_object().unwrap().len(), 2);
    assert_eq!(value["transfers"], session.snapshot()["transfers"]);
    assert!(value["remaining"].is_u64());
    tokio::time::pause();
    for _ in 0..2 {
        let count = progress_count();
        tokio::time::advance(Duration::from_millis(200)).await;
        tokio::task::yield_now().await;
        assert_eq!(progress_count(), count + 1);
    }
    tokio::time::resume();
    pending.write_all(b"def").await.unwrap();
    assert!(read_reply(pending).await.starts_with("HTTP/1.1 204"));
    until(|| !session.has_transfers()).await;
    assert_eq!(session.progress()["transfers"], json!([]));
    let count = progress_count();
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(400)).await;
    tokio::task::yield_now().await;
    assert_eq!(progress_count(), count);
}

#[tokio::test]
async fn stopped_follows_listener_connections_and_cleanup() {
    let f = Fixture::new();
    let c = f.pin().await;
    let mut stream = BufReader::new(f.open("GET /api/events", &c, "").await);
    event(&mut stream, "client_count").await;
    let mut pending = f.upload(&c, 100).await;
    pending.write_all(b"incomplete").await.unwrap();
    until(|| fs::read_dir(f.dir.path()).unwrap().count() == 1).await;
    f.session.stop();
    f.session.stop();
    assert!(f.session.rebind("127.0.0.1".into()).is_err());
    until(|| matches!(f.events.lock().unwrap().last(), Some(Event::Stopped))).await;
    assert_eq!(
        f.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, Event::Stopped))
            .count(),
        1
    );
    assert!(f.session.shared().tasks.is_empty());
    assert!(TcpStream::connect(&f.host).await.is_err());
    assert!(!f.session.temp_dir().exists());
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 0);
    event(&mut stream, "session_closed").await;
    let mut bytes = Vec::new();
    timeout(Duration::from_secs(1), stream.read_to_end(&mut bytes))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn browser_identity_reconnect_and_targeted_disconnect() {
    let f = Fixture::new();
    let a = f.pin().await;
    let b = f.pin().await;
    let mut events = BufReader::new(f.open("GET /api/events", &a, "").await);
    event(&mut events, "client_count").await;
    let mut second = BufReader::new(f.open("GET /api/events", &b, "").await);
    event(&mut second, "client_count").await;
    assert_eq!(f.session.snapshot()["clients"], 2);
    let sent = f.request("POST /api/upload/text", &a, "", "first").await;
    assert!(sent.starts_with("HTTP/1.1 204"));
    assert!(f
        .request("POST /api/nickname", &a, "", r#"{"name":"  手机  "}"#)
        .await
        .starts_with("HTTP/1.1 204"));
    let profile = f.request("GET /api/me", &a, "", "").await;
    let me: Value = serde_json::from_str(profile.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(me["name"], "手机");
    assert!(!me["host"].as_str().unwrap().is_empty());
    f.session.add_text("from host".into()).unwrap();
    let snap = f.session.snapshot();
    assert_eq!(snap["items"][0]["source_name"], me["host"]);
    assert_eq!(snap["items"][1]["source_name"], "手机");
    let devices = snap["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let id = devices.iter().find(|v| v["name"] == "手机").unwrap()["id"]
        .as_str()
        .unwrap();
    assert!(!a.contains(id));
    let mut reconnected = BufReader::new(f.open("GET /api/events", &a, "").await);
    event(&mut reconnected, "client_count").await;
    assert_eq!(f.session.snapshot()["clients"], 2);
    let _pending = f.upload(&a, 500).await;
    until(|| fs::read_dir(f.dir.path()).unwrap().count() == 1).await;
    f.session.disconnect(id).unwrap();
    event(&mut events, "session_closed").await;
    event(&mut reconnected, "session_closed").await;
    until(|| !f.session.has_transfers() && fs::read_dir(f.dir.path()).unwrap().count() == 0).await;
    assert_eq!(f.session.snapshot()["clients"], 1);
    assert_eq!(f.session.snapshot()["devices"].as_array().unwrap().len(), 1);
    assert!(f
        .request("GET /api/items", &a, "", "")
        .await
        .starts_with("HTTP/1.1 401"));
    let items = f.request("GET /api/items", &b, "", "").await;
    assert!(items.starts_with("HTTP/1.1 200") && items.contains("手机") && !items.contains(id));
    f.session.add_text("still connected".into()).unwrap();
    event(&mut second, "item_added").await;
}

#[tokio::test]
async fn remove_shared_temporary_items_and_clear() {
    let f = Fixture::new();
    let c = f.pin().await;
    let temp = f.session.temp_dir().join("shared.png");
    fs::write(&temp, b"image").unwrap();
    f.session.add_file(temp.clone()).unwrap();
    let first = f.id();
    f.session.add_file(temp.clone()).unwrap();
    let last = f.id();
    let external = f.dir.path().join("original");
    fs::write(&external, b"original").unwrap();
    f.session.add_file(external.clone()).unwrap();
    f.session.add_text("a".into()).unwrap();
    let permanent = f
        .request(
            "POST /api/upload/file",
            &c,
            "X-File-Name: saved.txt\r\n",
            "saved",
        )
        .await;
    assert!(permanent.starts_with("HTTP/1.1 204"));
    let mut events = BufReader::new(f.open("GET /api/events", &c, "").await);
    event(&mut events, "client_count").await;
    f.session.remove(std::slice::from_ref(&first)).unwrap();
    event(&mut events, "item_removed").await;
    assert!(temp.exists());
    assert!(f
        .request(&format!("GET /api/download/{first}"), &c, "", "")
        .await
        .starts_with("HTTP/1.1 404"));
    let reader = f
        .session
        .shared()
        .state
        .lock()
        .unwrap()
        .item(&last)
        .cloned()
        .unwrap();
    let ids: Vec<_> = f.session.snapshot()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap().to_owned())
        .collect();
    f.session.remove(&ids).unwrap();
    assert!(temp.exists());
    drop(reader);
    assert!(!temp.exists());
    assert_eq!(f.session.snapshot()["items"], json!([]));
    assert_eq!(f.session.shared().state.lock().unwrap().text_bytes, 0);
    assert!(external.exists() && f.dir.path().join("saved.txt").exists());
}

#[tokio::test]
async fn upload_retry_is_scoped_to_cookie_and_atomic() {
    let f = Fixture::new();
    let a = f.pin().await;
    let b = f.pin().await;
    let key = "X-Upload-Id: 0123456789abcdef0123456789abcdef\r\n";
    let route = "POST /api/upload/file";
    let headers = format!("{key}X-File-Name: test.bin\r\n");
    let pending = f
        .open(route, &a, &format!("{headers}Content-Length: 99\r\n"))
        .await;
    until(|| f.session.has_transfers()).await;
    assert!(f
        .request(route, &a, &headers, "try")
        .await
        .starts_with("HTTP/1.1 409"));
    drop(pending);
    until(|| !f.session.has_transfers()).await;
    for data in ["once", "again"] {
        assert!(f
            .request(route, &a, &headers, data)
            .await
            .starts_with("HTTP/1.1 204"));
    }
    assert_eq!(fs::read(f.dir.path().join("test.bin")).unwrap(), b"once");
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 1);
    for _ in 0..2 {
        assert!(f
            .request("POST /api/upload/text", &b, key, "other")
            .await
            .starts_with("HTTP/1.1 204"));
    }
    assert_eq!(f.received.lock().unwrap().len(), 2);
    assert!(f
        .request(route, &a, "X-Upload-Id: bad\r\n", "")
        .await
        .starts_with("HTTP/1.1 400"));
}

#[tokio::test]
async fn browser_folders_preserve_hierarchy_without_overwrite() {
    let f = Fixture::with_config(LanShareConfig {
        save_received_image_to_disk: false,
        ..Default::default()
    });
    let c = f.pin().await;
    let route = "POST /api/upload/file";
    let headers =
        "X-Folder-Id: 0123456789abcdef0123456789abcdef\r\nX-File-Kind: image\r\nX-File-Path: ";
    let path = "album%2F%E5%AD%90%2Fphoto.jpg";
    let send = |file: &str| format!("{headers}{file}\r\n");
    for malformed in [
        "%2Foutside%2Ffile",
        "a%2F..%2Fescape",
        "a%5Cfile",
        "a//b",
        "C%3A%2Ffile",
        "a/./file",
        "a/%00file",
        "a/..",
    ] {
        assert!(
            f.request(route, &c, &send(malformed), "")
                .await
                .starts_with("HTTP/1.1 400"),
            "{malformed}"
        );
    }
    let first = send(path);
    let second = send("album%2F%E5%AD%90%2Fother.jpg");
    let (a, b) = tokio::join!(
        f.request(route, &c, &first, "original"),
        f.request(route, &c, &second, "sibling")
    );
    assert!(
        a.starts_with("HTTP/1.1 204") && b.starts_with("HTTP/1.1 204"),
        "{a} {b}"
    );
    assert!(f
        .request(route, &c, &first, "copy")
        .await
        .starts_with("HTTP/1.1 204"));
    let dir = f.dir.path().join("album/子");
    assert_eq!(fs::read(dir.join("photo.jpg")).unwrap(), b"original");
    assert_eq!(fs::read(dir.join("photo (1).jpg")).unwrap(), b"copy");
    assert_eq!(fs::read(dir.join("other.jpg")).unwrap(), b"sibling");
    let new_batch = first.replacen("0123", "1123", 1);
    assert!(f
        .request(route, &c, &new_batch, "new")
        .await
        .starts_with("HTTP/1.1 204"));
    assert_eq!(
        fs::read(f.dir.path().join("album (1)/子/photo.jpg")).unwrap(),
        b"new"
    );
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        fs::rename(&dir, dir.with_file_name("moved")).unwrap();
        std::os::unix::fs::symlink(outside.path(), &dir).unwrap();
        assert!(f
            .request(route, &c, &first, "escape")
            .await
            .starts_with("HTTP/1.1 403"));
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn idle_ip_refresh_ignores_stale_probes() {
    let f = Fixture::new();
    let shared = f.session.shared();
    let previous = shared.state.lock().unwrap().endpoint.clone();
    tokio::time::pause();
    let probe = tokio::spawn(server::watch_network(f.session.0.shared.clone(), || {
        Ok(Interfaces::default())
    }));
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(16)).await;
    tokio::time::resume();
    until(|| f.session.snapshot()["ips"] == json!([])).await;
    shared.refresh_ips(&previous, Interfaces::default());
    assert_eq!(f.events.lock().unwrap().len(), 1);
    assert_eq!(f.session.snapshot()["ips"], json!([]));
    assert_eq!(f.session.snapshot()["ip"], "127.0.0.1");
    f.session.rebind("127.0.0.1".into()).unwrap();
    shared.refresh_ips(&previous, Interfaces::default());
    assert_eq!(f.session.snapshot()["ips"], json!(["127.0.0.1"]));
    f.session.stop();
    probe.await.unwrap();
}

#[test]
fn orphan_cleanup_respects_locks_and_user_files() {
    let dir = tempfile::tempdir().unwrap();
    let ordinary = dir.path().join("important.part");
    fs::write(&ordinary, "keep").unwrap();
    let (file, part) = fs_util::create_part(dir.path()).unwrap();
    fs_util::cleanup_parts(dir.path());
    assert!(part.exists());
    drop(file);
    let orphan = part.keep().unwrap();
    fs_util::cleanup_parts(dir.path());
    assert!(ordinary.exists() && !orphan.exists());
}

#[test]
fn storage_errors_are_distinct() {
    use hyper::StatusCode;
    use std::io;
    assert_eq!(
        server::storage_status(io::Error::from_raw_os_error(server::DISK_FULL)),
        StatusCode::INSUFFICIENT_STORAGE
    );
    assert_eq!(
        server::storage_status(io::ErrorKind::PermissionDenied.into()),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server::storage_status(io::ErrorKind::AlreadyExists.into()),
        StatusCode::CONFLICT
    );
}

#[tokio::test]
#[cfg(unix)]
async fn folder_link_swap_during_upload_cannot_publish() {
    let f = Fixture::new();
    let c = f.pin().await;
    let headers="X-Folder-Id: 0123456789abcdef0123456789abcdef\r\nX-File-Path: folder%2Ffile.txt\r\nContent-Length: 4\r\n";
    let mut pending = f.open("POST /api/upload/file", &c, headers).await;
    let dir = f.dir.path().join("folder");
    until(|| fs::read_dir(f.dir.path()).unwrap().count() == 2 && dir.is_dir()).await;
    let outside = tempfile::tempdir().unwrap();
    fs::rename(&dir, f.dir.path().join("old")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir).unwrap();
    pending.write_all(b"test").await.unwrap();
    assert!(read_reply(pending).await.starts_with("HTTP/1.1 403"));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 2);
    assert!(f.received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn numbered_devices_include_revocable_offline_authorizations() {
    let f = Fixture::new();
    let agent = "User-Agent: Mozilla/5.0 (iPhone; CPU iPhone OS) Mobile/15 Safari/604\r\n";
    let body = json!({"pin":f.session.snapshot()["pin"]}).to_string();
    let mut cookies = Vec::new();
    for _ in 0..3 {
        cookies.push(cookie(
            &f.request("POST /api/auth/pin", "", agent, &body).await,
        ));
    }
    let mut live = BufReader::new(f.open("GET /api/events", &cookies[1], "").await);
    event(&mut live, "client_count").await;
    let snapshot = f.session.snapshot();
    assert_eq!(snapshot["clients"], 1);
    let devices = snapshot["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 3);
    for (index, name) in ["iPhone · Safari", "iPhone · Safari 2", "iPhone · Safari 3"]
        .iter()
        .enumerate()
    {
        assert_eq!(devices[index]["name"], *name);
        assert_eq!(devices[index]["online"], index == 1);
    }
    let id = devices[0]["id"].as_str().unwrap();
    f.session.disconnect(id).unwrap();
    assert!(f
        .request("GET /api/me", &cookies[0], "", "")
        .await
        .starts_with("HTTP/1.1 401"));
    assert_eq!(f.session.snapshot()["clients"], 1);
    let same = cookie(
        &f.request("POST /api/auth/pin", &cookies[1], agent, &body)
            .await,
    );
    assert_eq!(same, cookies[1]);
    let profile = f.request("GET /api/me", &same, "", "").await;
    assert!(profile.contains("iPhone · Safari 2"));
    assert_eq!(f.session.snapshot()["devices"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn interface_names_refresh_even_when_addresses_stay_the_same() {
    let f = Fixture::new();
    let shared = f.session.shared();
    let endpoint = shared.state.lock().unwrap().endpoint.clone();
    let primary = "192.168.0.10".parse().unwrap();
    let second = "10.0.0.1".parse().unwrap();
    for name in ["en0", "en1"] {
        let interfaces = Interfaces::from_ordered([
            (primary, name.into()),
            (second, "Ethernet".into()),
            (primary, "duplicate".into()),
        ]);
        shared.refresh_ips(&endpoint, interfaces);
        let snap = f.session.snapshot();
        assert_eq!(snap["ips"], json!(["192.168.0.10", "10.0.0.1"]));
        assert_eq!(
            snap["interfaces"],
            json!({"192.168.0.10":name,"10.0.0.1":"Ethernet"})
        );
    }
    assert_eq!(f.events.lock().unwrap().len(), 2);
    shared.refresh_ips(&endpoint, Interfaces::default());
    assert_eq!(f.session.snapshot()["interfaces"], json!({}));
}

#[tokio::test]
async fn thumbnails_share_a_bounded_cache_until_removal() {
    let f = Fixture::new();
    f.session.set_thumbnailer(|path| fs::read(path).ok());
    let path = f.dir.path().join("photo.png");
    fs::write(&path, b"preview").unwrap();
    for _ in 0..33 {
        f.session.add_file(path.clone()).unwrap();
        assert!(f.session.thumbnail(&f.id()).is_some());
    }
    let id = f.id();
    assert_eq!(f.session.shared().thumbnails.lock().unwrap().len(), 32);
    let cookie = f.pin().await;
    let reply = f
        .request(&format!("GET /api/thumbnail/{id}"), &cookie, "", "")
        .await;
    assert!(reply.ends_with("preview"));
    f.session.remove(std::slice::from_ref(&id)).unwrap();
    assert_eq!(f.session.shared().thumbnails.lock().unwrap().len(), 31);
    assert!(f.session.thumbnail(&id).is_none());
}
