use super::*;
use direct::{Grant, Offer};

impl Connection {
    pub(super) async fn receive_direct(
        self: &Arc<Self>,
        path: &str,
        headers: &HeaderMap,
        body: Incoming,
    ) -> Reply {
        if header(headers, "x-inkcap-direct") != Some("1")
            || headers.contains_key(ORIGIN)
            || headers.contains_key("sec-fetch-site")
        {
            return Err(Status::FORBIDDEN);
        }
        {
            let state = self.shared.state.lock().unwrap();
            if !state.available() || !state.direct.enabled() || self.generation.is_cancelled() {
                return Err(Status::GONE);
            }
        }
        if path == "/api/direct/hello" {
            let bytes = collect(body, 1024, None).await?;
            let state = self.shared.state.lock().unwrap();
            if !state.available() || !state.direct.enabled() || self.generation.is_cancelled() {
                return Err(Status::GONE);
            }
            let response = self.shared.discovery.hello(self.ip, &bytes)?;
            return Ok(reply(Status::OK, response));
        }
        if path == "/api/direct/offer" {
            return self.offer(body).await;
        }
        if path != "/api/direct/send" {
            return Err(Status::NOT_FOUND);
        }
        let token = header(headers, "x-inkcap-token").ok_or(Status::UNAUTHORIZED)?;
        let offer = {
            let mut state = self.shared.state.lock().unwrap();
            let grants = &mut state.direct.grants;
            let grant = grants.get(token).ok_or(Status::UNAUTHORIZED)?;
            if grant.ip != self.ip || grant.expires <= Instant::now() {
                return Err(Status::FORBIDDEN);
            }
            grants.remove(token).unwrap().offer
        };
        if !headers.contains_key(CONTENT_LENGTH)
            || length(headers)? != offer.size
            || headers.contains_key("x-file-kind")
        {
            return Err(Status::BAD_REQUEST);
        }
        let text = offer.text;

        self.direct.set(offer).map_err(|_| Status::CONFLICT)?;
        self.receive_payload(body, headers, text).await
    }

    pub(super) async fn receive_payload(
        self: &Arc<Self>,
        body: Incoming,
        headers: &HeaderMap,
        text: bool,
    ) -> Reply {
        if text {
            let size = length(headers)?;
            if size > MIB {
                return Err(Status::PAYLOAD_TOO_LARGE);
            }
            self.begin("文本".into(), size, "inbound").await?;
            let bytes = collect(body, MIB, Some(self)).await?;
            if headers.contains_key(CONTENT_LENGTH) && bytes.len() as u64 != size {
                return Err(Status::BAD_REQUEST);
            }
            let value = String::from_utf8(bytes).map_err(|_| Status::BAD_REQUEST)?;
            self.commit(Item::text(value, "inbound"))
        } else {
            self.upload(headers, body).await
        }
    }

    async fn offer(&self, body: Incoming) -> Reply {
        let mut offer: Offer = serde_json::from_slice(&collect(body, 4096, None).await?)
            .map_err(|_| Status::BAD_REQUEST)?;
        if offer.target != self.shared.discovery.id() {
            return Err(Status::GONE);
        }
        if offer.size > if offer.text { MIB } else { self.shared.limit() } {
            return Err(Status::PAYLOAD_TOO_LARGE);
        }
        offer.name = if offer.text {
            "文字".into()
        } else {
            fs_util::clean_name(&offer.name)
        };
        offer.sender = fs_util::clean_name(&offer.sender)
            .chars()
            .take(64)
            .collect();
        let _slot = self
            .shared
            .prompts
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::TOO_MANY_REQUESTS)?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let (sender, decision) = tokio::sync::oneshot::channel();
        *self.progress.lock().unwrap() = time::Instant::now();
        (self.shared.notify)(Event::Incoming {
            sender: offer.sender.clone(),
            ip: self.ip,
            name: offer.name.clone(),
            size: offer.size,
            text: offer.text,
            deadline,
            reply: Arc::new(Mutex::new(Some(sender))),
        });
        if !matches!(
            time::timeout_at(deadline.into(), decision).await,
            Ok(Ok(true))
        ) {
            return Err(Status::FORBIDDEN);
        }
        let mut state = self.shared.state.lock().unwrap();
        if self.generation.is_cancelled() || !state.available() || !state.direct.enabled() {
            return Err(Status::GONE);
        }
        let now = Instant::now();
        let grants = &mut state.direct.grants;
        grants.retain(|_, grant| grant.expires > now);
        if grants.len() >= 10 {
            return Err(Status::TOO_MANY_REQUESTS);
        }
        let token = random_id();
        grants.insert(
            token.clone(),
            Grant {
                ip: self.ip,
                offer,
                expires: now + Duration::from_secs(30),
            },
        );
        state.active = now;
        Ok(reply(Status::OK, token))
    }
}
