use super::*;
use std::{net::IpAddr, time::Duration};
pub(crate) mod send;

#[derive(serde::Deserialize, Serialize)]
pub(super) struct Offer {
    pub target: String,
    pub sender: String,
    pub name: String,
    pub size: u64,
    pub text: bool,
}

pub(super) struct Grant {
    pub offer: Offer,
    pub ip: IpAddr,
    pub expires: Instant,
}

const DISCOVERY_OFF: i32 = -2;

#[derive(Default)]
pub(super) struct Control {
    pub minutes: i32,
    pub hidden: bool,
    pub error: String,
    pub grants: HashMap<String, Grant>,
    pub tasks: HashMap<String, CancellationToken>,
    deadline: Option<Instant>,
}

impl Control {
    pub fn new(minutes: i32) -> Self {
        let mut control = Self::default();
        control.set_minutes(minutes);
        control
    }

    fn set_minutes(&mut self, minutes: i32) {
        // Unknown values from manually edited settings use panel-only discovery.
        self.minutes = match minutes {
            DISCOVERY_OFF | -1 | 10 | 30 | 60 => minutes,
            _ => 0,
        };
        self.deadline = (self.minutes > 0)
            .then(|| Instant::now() + Duration::from_secs(self.minutes as u64 * 60));
        if !self.enabled() {
            self.grants.clear();
        }
    }

    pub fn reset(&mut self) {
        self.grants.clear();
        self.tasks.clear();
    }

    pub fn enabled(&self) -> bool {
        self.minutes != DISCOVERY_OFF
            && (!self.hidden || self.minutes != 0)
            && self.remaining() != Some(0)
    }

    pub fn remaining(&self) -> Option<u64> {
        if self.minutes == -1 {
            return Some(u32::MAX as u64);
        }
        self.deadline.map(|until| {
            until
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil() as u64
        })
    }

    pub fn progress(&self, state: &State) -> Vec<Value> {
        self.tasks
            .keys()
            .filter_map(|id| {
                let task = state.transfers.get(id)?;
                let status = match task.direction {
                    "inbound" => "receiving",
                    "queued" => "等待接收",
                    _ => "sending",
                };
                Some(json!({
                    "id": id,
                    "name": task.name,
                    "total": task.total,
                    "done": task.done,
                    "status": status,
                }))
            })
            .collect()
    }
}

impl Shared {
    pub(super) fn stop_discovery(&self) {
        let _lock = self.discovery_lock.lock().unwrap();
        self.discovery.stop();
    }

    pub(super) fn sync_discovery(self: &Arc<Self>) {
        let _lock = self.discovery_lock.lock().unwrap();
        let (ip, port, browse) = {
            let state = self.state.lock().unwrap();
            let Some(listener) = state
                .listener
                .as_ref()
                .filter(|_| state.direct.enabled() && !state.draining)
            else {
                drop(state);
                self.discovery.stop();
                return;
            };
            let ip = state.endpoint.ip;
            if ip.is_loopback() {
                return;
            }
            let Ok(addr) = listener.local_addr() else {
                return;
            };
            (ip, addr.port(), !state.direct.hidden)
        };
        let weak = Arc::downgrade(self);
        let _runtime = self.runtime.enter();
        let result = self.discovery.start(
            ip,
            port,
            self.host.clone(),
            browse,
            Arc::new(move || {
                if let Some(shared) = weak.upgrade() {
                    (shared.notify)(Event::Changed);
                }
            }),
        );
        self.state.lock().unwrap().direct.error = result.err().unwrap_or_default();
    }

    fn direct_advance(&self, id: &str, amount: usize) {
        let mut state = self.state.lock().unwrap();
        if let Some(task) = state.transfers.get_mut(id) {
            task.done += amount as u64;
            task.direction = "outbound";
            state.active = Instant::now();
        }
    }
}

impl Session {
    pub fn refresh_peers(&self) -> Result<(), String> {
        self.shared().discovery.refresh()
    }

    /// Returns true when an existing mDNS-only device can be selected directly.
    pub fn add_peer(&self, address: &str) -> Result<bool, String> {
        self.shared().discovery.add(address)
    }

    pub fn target(&self) -> &str {
        &self.1
    }

    pub fn is_private(&self, id: &str) -> bool {
        self.shared()
            .state
            .lock()
            .unwrap()
            .item(id)
            .is_some_and(|item| item.private)
    }

    pub fn select_peer(&mut self, id: String) -> Result<(), String> {
        if !id.is_empty() && !self.shared().discovery.peers().iter().any(|p| p.id == id) {
            return Err("设备已离线，请重新选择".into());
        }
        self.1 = id;
        (self.shared().notify)(Event::Changed);
        Ok(())
    }

    pub fn set_receive_minutes(&self, minutes: i32) {
        let shared = &self.0.shared;
        let update_discovery = {
            let mut state = shared.state.lock().unwrap();
            let was_enabled = state.direct.enabled();
            state.direct.set_minutes(minutes);
            state.direct.error.clear();
            state.active = Instant::now();
            was_enabled != state.direct.enabled()
        };
        shared.activity.notify_one();
        if update_discovery {
            shared.sync_discovery();
        }
        (shared.notify)(Event::Changed);
    }

    pub fn set_visible(&self, visible: bool) {
        let shared = &self.0.shared;
        {
            let mut state = shared.state.lock().unwrap();
            if state.direct.hidden != visible {
                return;
            }
            state.direct.hidden = !visible;
            if !state.direct.enabled() {
                state.direct.grants.clear()
            }
        }
        shared.sync_discovery();
        (shared.notify)(Event::Changed);
    }

    pub fn cancel_direct(&self, id: &str) {
        if let Some(cancel) = self.shared().state.lock().unwrap().direct.tasks.get(id) {
            cancel.cancel()
        }
    }

    pub(super) fn send_direct(&self, item: Item) -> Result<(), String> {
        let peer = self
            .shared()
            .discovery
            .peers()
            .into_iter()
            .find(|peer| peer.id == self.1)
            .ok_or("目标已离线，请重新选择设备")?;
        self.queue_direct(peer, item).map(|_| ())
    }

    pub(super) fn queue_direct(
        &self,
        peer: discovery::Peer,
        mut item: Item,
    ) -> Result<String, String> {
        let shared = self.0.shared.clone();
        let admission = shared
            .downloads
            .admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| "发送队列已满")?;
        let id = random_id();
        let cancel = {
            let mut state = shared.state.lock().unwrap();
            if !state.available() {
                return Err("会话已结束".into());
            }
            state.temporary.retain(|_, guard| guard.strong_count() > 0);
            state.retain_temp(&mut item, &shared.temp);
            let cancel = state.generation.child_token();
            state.direct.tasks.insert(id.clone(), cancel.clone());
            let name = if item.kind == "text" {
                "文字"
            } else {
                &item.name
            };
            state.transfers.insert(
                id.clone(),
                Transfer {
                    name: format!("{} → {}", name, peer.name),
                    total: item.byte_size,
                    done: 0,
                    direction: "queued",
                },
            );
            state.active = Instant::now();
            cancel
        };
        shared.activity.notify_one();
        (shared.notify)(Event::Changed);
        let tracker = shared.tasks.clone();
        let runtime = shared.runtime.clone();
        let task_id = id.clone();
        let transfer = async move {
            let _admission = admission;
            let send = async {
                let _running = shared
                    .downloads
                    .running
                    .acquire()
                    .await
                    .map_err(|_| "会话已结束")?;
                send::send(shared.clone(), peer, Arc::new(item), id.clone()).await
            };
            let result = tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                result = send => Some(result),
            };
            {
                let mut state = shared.state.lock().unwrap();
                state.direct.tasks.remove(&id);
                state.transfers.remove(&id);
            }
            shared.activity.notify_one();
            shared.stop_if(|s| s.draining && s.transfers.is_empty());
            (shared.notify)(match result {
                Some(Ok(())) => Event::DirectSent(id),
                Some(Err(message)) => Event::DirectError(id, message),
                None => Event::DirectError(id, "传输已取消".into()),
            });
            (shared.notify)(Event::Changed);
        };
        tracker.spawn_on(transfer, &runtime);
        Ok(task_id)
    }
}
