use super::*;

impl Fixture {
    fn peer(&self) -> discovery::Peer {
        discovery::Peer {
            id: self.session.shared().discovery.id(),
            name: "测试设备".into(),
            addr: self.host.parse().unwrap(),
        }
    }

    async fn decide(&self, accept: bool) {
        until(|| {
            self.events.lock().unwrap().iter().any(|event| {
                if let Event::Incoming { reply, .. } = event {
                    if let Some(sender) = reply.lock().unwrap().take() {
                        sender.send(accept).unwrap();
                        return true;
                    }
                }
                false
            })
        })
        .await
    }
}

#[tokio::test]
async fn direct_stream_never_enters_browser_list_download_or_zip() {
    let from = Fixture::new();
    let to = Fixture::new();
    let cookie = to.pin().await;
    let file = from.dir.path().join("原图.png");
    let bytes = vec![42; 512 * 1024 + 7];
    fs::write(&file, &bytes).unwrap();
    let item = Item::file(
        file.clone(),
        true,
        bytes.len() as u64,
        file.metadata().unwrap().modified().unwrap(),
        "outbound",
    );
    from.session.queue_direct(to.peer(), item).unwrap();
    to.decide(true).await;
    until(|| !from.session.has_transfers()).await;
    assert!(from.session.snapshot()["items"]
        .as_array()
        .unwrap()
        .is_empty());
    let id = to.id();
    assert!(to.session.is_private(&id));
    assert_eq!(fs::read(to.session.path(&id).unwrap()).unwrap(), bytes);
    let listing = to.request("GET /api/items", &cookie, "", "").await;
    assert!(listing.ends_with("[]"), "{listing}");
    for route in [
        format!("GET /api/download/{id}"),
        format!("GET /api/archive?ids={id}"),
    ] {
        let response = to.request(&route, &cookie, "", "").await;
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    }
}

#[tokio::test]
async fn rejection_cancel_and_offline_never_publish() {
    let from = Fixture::new();
    let to = Fixture::new();
    let item = Item::text("私密".into(), "outbound");
    from.session.queue_direct(to.peer(), item.clone()).unwrap();
    to.decide(false).await;
    until(|| !from.session.has_transfers()).await;
    assert!(to.received.lock().unwrap().is_empty());
    from.session.queue_direct(to.peer(), item.clone()).unwrap();
    let task = from.session.progress()["directTransfers"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    from.session.cancel_direct(&task);
    until(|| !from.session.has_transfers()).await;
    let mut offline = from.session.clone();
    offline.1 = to.peer().id;
    assert!(offline.add(item).is_err());
    assert_eq!(offline.snapshot()["items"], json!([]));
    assert_eq!(to.session.snapshot()["items"], json!([]));
}

#[tokio::test]
async fn hidden_receiver_requires_opt_in_and_grants_are_single_use() {
    let to = Fixture::new();
    let offer = json!({"target":to.peer().id,"sender":"test","name":"文字","size":3,"text":true})
        .to_string();
    let request = || {
        to.request(
            "POST /api/direct/offer",
            "",
            "X-Inkcap-Direct: 1\r\n",
            &offer,
        )
    };
    to.session.set_visible(false);
    assert!(request().await.contains("410 Gone"));
    to.session.set_receive_minutes(10);
    let (response, _) = tokio::join!(request(), to.decide(true));
    let token = response.split("\r\n\r\n").nth(1).unwrap();
    let headers = format!("X-Inkcap-Direct: 1\r\nX-Inkcap-Token: {token}\r\n");
    let send = || to.request("POST /api/direct/send", "", &headers, "好");
    assert!(send().await.contains("200 OK"));
    assert!(send().await.contains("401 Unauthorized"));
    assert_eq!(to.session.text(&to.id()).unwrap(), "好");
    to.session.set_receive_minutes(0);
    assert!(request().await.contains("410 Gone"));
}

#[tokio::test]
async fn shortcut_checks_pin_and_saves_privately() {
    let to = Fixture::new();
    let send = async |pin: String| {
        let headers = format!("X-Inkcap-Pin: {pin}\r\nX-File-Name: test.bin\r\n");
        to.request("POST /api/upload/file", "", &headers, "abc")
            .await
    };
    assert!(send("bad".into()).await.contains("401 Unauthorized"));
    assert!(send(to.session.snapshot()["pin"].as_str().unwrap().into())
        .await
        .contains("200 OK"));
    assert!(to.session.is_private(&to.id()));
    assert_eq!(
        fs::read(to.session.path(&to.id()).unwrap()).unwrap(),
        b"abc"
    );
    let pin = to.session.snapshot()["pin"].as_str().unwrap().to_owned();
    let headers = format!("X-Inkcap-Pin: {pin}\r\n");
    let response = to
        .request("POST /api/upload/text", "", &headers, "跨设备")
        .await;
    assert!(response.contains("200 OK"));
    assert_eq!(to.session.text(&to.id()).as_deref(), Some("跨设备"));
    assert_eq!(to.session.snapshot()["items"][0]["name"], "文本");
    to.session.rotate();
    assert!(send(pin).await.contains("401 Unauthorized"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires loopback multicast and 2 GiB free disk"]
async fn native_large_transfer() {
    use std::net::Ipv4Addr;
    let mut from = Fixture::new();
    let to = Fixture::new();
    for (fixture, browse) in [(&from, true), (&to, false)] {
        fixture
            .session
            .shared()
            .discovery
            .start(
                Ipv4Addr::LOCALHOST,
                fixture.peer().addr.port(),
                "Inkcap".into(),
                browse,
                Arc::new(|| {}),
            )
            .unwrap();
    }
    let target = to.peer().id;
    until(|| {
        from.session
            .shared()
            .discovery
            .peers()
            .iter()
            .any(|peer| peer.id == target)
    })
    .await;
    from.session.select_peer(target).unwrap();
    let path = from.dir.path().join("native.bin");
    let size = 2048 * MIB;
    let file = fs::File::create(&path).unwrap();
    file.set_len(size).unwrap();
    drop(file);
    let start = Instant::now();
    from.session.add_file(path).unwrap();
    to.decide(true).await;
    timeout(Duration::from_secs(120), async {
        while from.session.has_transfers() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let output = to.session.path(&to.id()).unwrap();
    assert_eq!(output.metadata().unwrap().len(), size);
    assert!(from
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, Event::DirectSent)));
    eprintln!("Native {size} bytes in {:?}", start.elapsed());
}

#[tokio::test]
async fn saved_discovery_preference_applies_on_start_and_live_changes() {
    let fixture = Fixture::with_config(LanShareConfig {
        discovery_minutes: 30,
        ..Default::default()
    });
    let session = &fixture.session;
    session.set_visible(false);
    assert_eq!(session.snapshot()["receiveMinutes"], 30);
    assert!((1799..=1800).contains(&session.progress()["remaining"].as_u64().unwrap()));
    assert!(session.shared().state.lock().unwrap().direct.enabled());
    session.set_receive_minutes(0);
    assert!(!session.shared().state.lock().unwrap().direct.enabled());
    session.set_receive_minutes(-1);
    assert!(session.shared().state.lock().unwrap().direct.enabled());
}

#[tokio::test]
async fn discovery_off_blocks_native_offers_but_preserves_browser_access() {
    let to = Fixture::with_config(LanShareConfig {
        discovery_minutes: -2,
        ..Default::default()
    });
    let cookie = to.pin().await;
    let offer = json!({"target":to.peer().id,"sender":"test","name":"文字","size":3,"text":true})
        .to_string();
    let request = || {
        to.request(
            "POST /api/direct/offer",
            "",
            "X-Inkcap-Direct: 1\r\n",
            &offer,
        )
    };
    assert!(request().await.contains("410 Gone"));
    to.session.set_receive_minutes(0);
    let (reply, _) = tokio::join!(request(), to.decide(true));
    assert!(reply.contains("200 OK"));
    to.session.set_receive_minutes(-2);
    to.session.set_visible(false);
    to.session.set_visible(true);
    assert!(request().await.contains("410 Gone"));
    assert!(to
        .request("GET /api/items", &cookie, "", "")
        .await
        .contains("200 OK"));
}
