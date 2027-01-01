//! On-demand LAN sharing over HTTP/1.1.
mod archive;
pub use archive::Prepared;
mod auth;
mod direct;
mod discovery;
mod fs_util;
mod net;
mod server;
#[cfg(test)]
mod tests;

use auth::{random_id, Auth};
use fs_util::Scratch;
use inkcap_core::config::LanShareConfig;
use net::{Endpoint, Interfaces};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::TcpListener,
    sync::{broadcast, Notify},
};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

const MIB: u64 = 1024 * 1024;
const MAX_ITEMS: usize = 512;
const MAX_TEXT_BYTES: u64 = 16 * MIB;
const PER_DIRECTION: usize = 2;
const QUEUE_DEPTH: usize = 8;

struct Lane {
    admission: Arc<tokio::sync::Semaphore>,
    running: Arc<tokio::sync::Semaphore>,
}

impl Lane {
    fn new() -> Self {
        Self {
            admission: Arc::new(tokio::sync::Semaphore::new(PER_DIRECTION + QUEUE_DEPTH)),
            running: Arc::new(tokio::sync::Semaphore::new(PER_DIRECTION)),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Changed,
    Progress,
    Received(String),
    Incoming {
        sender: String,
        ip: std::net::IpAddr,
        name: String,
        size: u64,
        text: bool,
        deadline: Instant,
        reply: Arc<Mutex<Option<tokio::sync::oneshot::Sender<bool>>>>,
    },
    DirectSent(String),
    DirectError(String, String),
    Stopped,
}

#[derive(Clone)]
pub struct Session(Arc<Owner>, String);
struct Owner {
    shared: Arc<Shared>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

struct Shared {
    discovery: discovery::Discovery,
    discovery_lock: Mutex<()>,
    prompts: Arc<tokio::sync::Semaphore>,
    uploads: Lane,
    downloads: Lane,
    runtime: tokio::runtime::Handle,
    rebound: Notify,
    activity: Notify,
    host: String,
    tasks: TaskTracker,
    config: LanShareConfig,
    temp: PathBuf,
    save: PathBuf,
    state: Mutex<State>,
    shutdown: CancellationToken,
    events: broadcast::Sender<&'static str>,
    notify: Box<dyn Fn(Event) + Send + Sync>,
}

struct State {
    direct: direct::Control,
    auth: Auth,
    generation: CancellationToken,
    endpoint: Arc<Endpoint>,
    listener: Option<TcpListener>,
    draining: bool,
    active: Instant,
    items: VecDeque<Arc<Item>>,
    temporary: HashMap<PathBuf, Weak<tempfile::TempPath>>,
    interfaces: Arc<Interfaces>,
    adapter: String,
    text_bytes: u64,
    clients: HashMap<String, usize>,
    transfers: HashMap<String, Transfer>,
}

#[derive(Clone, Serialize)]
struct Transfer {
    name: String,
    direction: &'static str,
    total: u64,
    done: u64,
}

#[derive(Clone, Serialize)]
struct Item {
    id: String,
    private: bool,
    source_name: String,
    #[serde(skip)]
    source_id: String,
    #[serde(skip)]
    temporary: Option<Arc<tempfile::TempPath>>,
    kind: &'static str,
    direction: &'static str,
    name: String,
    byte_size: u64,
    created_at: u128,
    #[serde(skip)]
    source: Source,
}

#[derive(Clone)]
enum Source {
    Text(String),
    File(PathBuf, SystemTime),
}

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jfif" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "tiff" | "tif" => Some("image/tiff"),
        _ => None,
    }
}

impl Item {
    fn new(
        source: Source,
        kind: &'static str,
        name: String,
        byte_size: u64,
        direction: &'static str,
    ) -> Self {
        Self {
            id: random_id(),
            private: false,
            source_name: String::new(),
            source_id: String::new(),
            temporary: None,
            source,
            kind,
            name,
            byte_size,
            direction,
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        }
    }

    fn text(value: String, direction: &'static str) -> Self {
        let size = value.len() as u64;
        let name = "文本".into();
        Self::new(Source::Text(value), "text", name, size, direction)
    }

    fn file(
        path: PathBuf,
        image: bool,
        size: u64,
        modified: SystemTime,
        direction: &'static str,
    ) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self::new(
            Source::File(path, modified),
            if image { "image" } else { "file" },
            name,
            size,
            direction,
        )
    }
}

impl State {
    fn available(&self) -> bool {
        self.listener.is_some() && !self.draining
    }

    fn can_rebind(&self) -> Result<(), String> {
        if !self.available() {
            return Err("会话已关闭或正在结束".into());
        }
        if !self.transfers.is_empty() {
            return Err("传输过程中无法切换网络地址".into());
        }
        Ok(())
    }

    fn rotate(&mut self, shutdown: &CancellationToken, auth: Auth) {
        self.generation.cancel();
        self.direct.reset();
        self.generation = shutdown.child_token();
        self.auth = auth;
        self.clients.clear();
        self.transfers.clear();
        self.active = Instant::now();
    }

    fn transfers(&self) -> Vec<Transfer> {
        self.transfers
            .iter()
            .filter(|(id, _)| !self.direct.tasks.contains_key(*id))
            .map(|(_, t)| t.clone())
            .collect()
    }

    fn item(&self, id: &str) -> Option<&Arc<Item>> {
        self.items.iter().find(|item| item.id == id)
    }

    fn capacity(&self, text: u64) -> bool {
        self.items.len() < MAX_ITEMS && self.text_bytes + text <= MAX_TEXT_BYTES
    }

    fn retain_temp(&mut self, item: &mut Item, temp: &Path) {
        if let Source::File(path, _) = &item.source {
            if path.starts_with(temp) {
                // A resent capture and any in-flight readers share one deletion guard.
                let guard = self.temporary.entry(path.clone()).or_default();
                if let Some(file) = &item.temporary {
                    *guard = Arc::downgrade(file);
                    return;
                }
                item.temporary = guard.upgrade().or_else(|| {
                    let file = Arc::new(tempfile::TempPath::try_from_path(path.clone()).ok()?);
                    *guard = Arc::downgrade(&file);
                    Some(file)
                });
            }
        }
    }

    fn insert(&mut self, mut item: Item, temp: &Path) {
        self.retain_temp(&mut item, temp);
        if item.kind == "text" {
            self.text_bytes += item.byte_size;
        }
        self.items.push_front(Arc::new(item));
        self.active = Instant::now();
    }
}

impl Shared {
    fn limit(&self) -> u64 {
        self.config.max_file_size_mb.min(2048) * MIB
    }

    fn added(&self, received: Option<String>) {
        let _ = self.events.send("item_added");
        (self.notify)(received.map_or(Event::Changed, Event::Received));
    }

    fn bind_address(
        self: &Arc<Self>,
        previous: Arc<Endpoint>,
        pin: String,
        interfaces: Interfaces,
        ip: String,
    ) -> Result<(), String> {
        let shared = self;
        let (endpoint, listener) =
            Endpoint::bind(&interfaces.ips, Some(ip), shared.config.preferred_port)?;
        let listener = {
            let _runtime = shared.runtime.enter();
            TcpListener::from_std(listener).map_err(|e| e.to_string())?
        };
        let auth = Auth::new(&endpoint.url, &pin);
        {
            // A transfer, rotation or another rebind may have won the race while binding.
            let mut state = shared.state.lock().unwrap();
            state.can_rebind()?;
            if !Arc::ptr_eq(&previous, &state.endpoint) || pin != state.auth.pin {
                return Err("会话已更新，请重新选择网络地址".into());
            }
            state.listener = Some(listener);
            state.adapter = interfaces.names[&endpoint.ip].clone();
            state.interfaces = Arc::new(interfaces);
            state.endpoint = Arc::new(endpoint);
            state.rotate(&shared.shutdown, auth);
        }
        shared.sync_discovery();
        shared.rebound.notify_one();
        (shared.notify)(Event::Changed);
        Ok(())
    }

    fn refresh_ips(self: &Arc<Self>, endpoint: &Arc<Endpoint>, interfaces: Interfaces) {
        let mut state = self.state.lock().unwrap();
        if !state.available() || !Arc::ptr_eq(endpoint, &state.endpoint) {
            return;
        }
        let missing = !interfaces.ips.contains(&endpoint.ip);
        if missing && state.direct.enabled() && state.transfers.is_empty() {
            // Only follow DHCP on the selected adapter. Other networks require explicit selection.
            let mut matches = interfaces
                .names
                .iter()
                .filter(|(_, name)| **name == state.adapter);
            if let Some((&ip, _)) = matches.next() {
                if matches.next().is_none() {
                    let pin = state.auth.pin.clone();
                    drop(state);
                    if let Err(error) =
                        self.bind_address(endpoint.clone(), pin, interfaces, ip.to_string())
                    {
                        discovery::trace(error);
                        self.sync_discovery();
                    }
                    return;
                }
            }
        }
        if *state.interfaces != interfaces {
            state.interfaces = Arc::new(interfaces);
            drop(state);
            self.sync_discovery();
            (self.notify)(Event::Changed);
        }
    }

    fn stop(&self) {
        self.stop_if(|_| true);
    }

    fn stop_if(&self, condition: impl FnOnce(&State) -> bool) {
        let mut state = self.state.lock().unwrap();
        if state.listener.is_none() || !condition(&state) {
            return;
        }
        // Close the port synchronously, before waking the shutdown task.
        drop(state.listener.take());
        self.shutdown.cancel();
        state.clients.clear();
        state.transfers.clear();
        state.auth.cookies.clear();
        let items = std::mem::take(&mut state.items);
        drop(state);
        drop(items);
        self.stop_discovery();
    }

    fn remaining(&self, state: &State) -> u64 {
        if state.listener.is_none() {
            return 0;
        }
        if let Some(seconds) = state.direct.remaining() {
            return seconds;
        }
        self.config
            .idle_timeout_secs
            .max(1)
            .saturating_sub(state.active.elapsed().as_secs())
    }
}

impl Session {
    pub fn start(
        config: LanShareConfig,
        ip: Option<String>,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::bind(config, net::candidates()?, ip, notify)
    }

    #[cfg(test)]
    pub fn start_loopback(
        config: LanShareConfig,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::bind(
            config,
            Interfaces::from_ordered([(std::net::Ipv4Addr::LOCALHOST, "lo".into())]),
            None,
            notify,
        )
    }

    fn bind(
        config: LanShareConfig,
        interfaces: Interfaces,
        ip: Option<String>,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if !config.enabled {
            return Err("局域网互传已禁用".into());
        }
        let runtime = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
        let (endpoint, listener) = Endpoint::bind(&interfaces.ips, ip, config.preferred_port)?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let save = fs_util::save_dir(&config.save_dir)?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let temp = scratch
            .dir
            .path()
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let shutdown = CancellationToken::new();
        let state = State {
            direct: direct::Control::new(config.discovery_minutes),
            auth: Auth::new(&endpoint.url, ""),
            generation: shutdown.child_token(),
            adapter: interfaces.names[&endpoint.ip].clone(),
            interfaces: Arc::new(interfaces),
            temporary: HashMap::new(),
            endpoint: Arc::new(endpoint),
            listener: Some(listener),
            draining: false,
            active: Instant::now(),
            items: VecDeque::new(),
            text_bytes: 0,
            clients: HashMap::new(),
            transfers: HashMap::new(),
        };
        let shared = Arc::new(Shared {
            discovery: Default::default(),
            discovery_lock: Mutex::new(()),
            prompts: Arc::new(tokio::sync::Semaphore::new(5)),
            uploads: Lane::new(),
            downloads: Lane::new(),
            runtime: runtime.clone(),
            rebound: Notify::new(),
            activity: Notify::new(),
            host: hostname::get()
                .ok()
                .and_then(|v| v.into_string().ok())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Inkcap".into()),
            tasks: TaskTracker::new(),
            config,
            temp,
            save,
            state: Mutex::new(state),
            shutdown,
            events: broadcast::channel(32).0,
            notify: Box::new(notify),
        });
        runtime.spawn(server::serve(scratch, shared.clone()));
        shared.sync_discovery();
        Ok(Self(Arc::new(Owner { shared }), String::new()))
    }

    fn shared(&self) -> &Arc<Shared> {
        &self.0.shared
    }

    pub fn stop(&self) {
        self.shared().stop();
    }

    pub fn drain(&self) {
        let shared = self.shared();
        shared.state.lock().unwrap().draining = true;
        shared.stop_discovery();
        shared.stop_if(|state| state.transfers.is_empty());
    }

    pub fn rotate(&self) {
        let shared = self.shared();
        {
            let mut state = shared.state.lock().unwrap();
            if !state.available() {
                return;
            }
            let auth = Auth::new(&state.endpoint.url, &state.auth.pin);
            state.rotate(&shared.shutdown, auth);
        }
        (shared.notify)(Event::Changed);
    }

    pub fn rebind(&self, ip: String) -> Result<(), String> {
        let shared = self.shared();
        let (previous, pin) = {
            let state = shared.state.lock().unwrap();
            state.can_rebind()?;
            (state.endpoint.clone(), state.auth.pin.clone())
        };
        let interfaces = if cfg!(test) && previous.ip.is_loopback() {
            Interfaces::from_ordered([(previous.ip, "lo".into())])
        } else {
            net::candidates()?
        };
        self.0.shared.bind_address(previous, pin, interfaces, ip)
    }

    pub fn progress(&self) -> Value {
        let shared = self.shared();
        let (remaining, transfers, direct) = {
            let state = shared.state.lock().unwrap();
            (
                shared.remaining(&state),
                state.transfers(),
                state.direct.progress(&state),
            )
        };
        json!({"remaining": remaining, "transfers": transfers, "directTransfers":direct})
    }

    pub fn snapshot(&self) -> Value {
        let shared = self.shared();
        let state = shared.state.lock().unwrap();
        let endpoint = state.endpoint.clone();
        let pin = state.auth.pin.clone();
        let qr = state.auth.svg.clone();
        let clients = state.clients.len();
        let interfaces = state.interfaces.clone();
        let mut devices: Vec<_> = state
            .auth
            .cookies
            .iter()
            .map(|(cookie, device)| {
                (
                    device.name.clone(),
                    device.id.clone(),
                    state.clients.contains_key(cookie),
                )
            })
            .collect();
        let remaining = shared.remaining(&state);
        let transfers = state.transfers();
        let direct = state.direct.progress(&state);
        let minutes = state.direct.minutes;
        let error = state.direct.error.clone();
        let items = state.items.clone();
        drop(state);

        devices.sort_unstable();
        let devices: Vec<_> = devices
            .into_iter()
            .map(|(name, id, online)| json!({"id":id,"name":name,"online":online}))
            .collect();
        let (nearby, lookup_error) = shared.discovery.snapshot();
        let mut snapshot = json!({
            "devices": devices,
            "nearby":nearby,
            "target":self.1,
            "receiveMinutes":minutes,
            "discoveryError": if error.is_empty() {lookup_error} else {error},
            "directTransfers":direct,
            "url": endpoint.url,
            "hostname": endpoint.hostname,
            "ips": interfaces.ips,
            "interfaces": interfaces.names,
            "ip": endpoint.ip,
            "pin": pin,
            "qr": &*qr,
            "clients": clients,
            "remaining": remaining,
            "transfers": transfers
        });
        snapshot["items"] = Value::Array(items.iter().map(|item| {
            let mut value = serde_json::to_value(item.as_ref()).unwrap();
            if matches!(&item.source, Source::File(path, _) if path.starts_with(&shared.temp)) {
                value["can_reveal"] = Value::Bool(false);
            }
            value
        }).collect());
        snapshot
    }

    pub fn remove(&self, ids: &[String]) -> Result<(), String> {
        let shared = self.shared();
        let ids: HashSet<_> = ids.iter().collect();
        let mut state = shared.state.lock().unwrap();
        if !state.available() {
            return Err("会话已关闭或正在结束".into());
        }
        let mut removed = Vec::new();
        state.items.retain(|item| {
            if ids.contains(&item.id) {
                removed.push(item.clone());
                return false;
            }
            true
        });
        if removed.is_empty() {
            return Ok(());
        }
        state.text_bytes -= removed
            .iter()
            .filter(|item| item.kind == "text")
            .map(|item| item.byte_size)
            .sum::<u64>();
        state.temporary.retain(|_, guard| guard.strong_count() > 0);
        drop(state);
        drop(removed);
        let _ = shared.events.send("item_removed");
        (shared.notify)(Event::Changed);
        Ok(())
    }

    pub fn disconnect(&self, id: &str) -> Result<(), String> {
        let shared = self.shared();
        let mut state = shared.state.lock().unwrap();
        let cookie = state
            .auth
            .cookies
            .iter()
            .find(|(_, device)| device.id == id)
            .map(|(cookie, _)| cookie.clone())
            .ok_or("设备已断开")?;
        let device = state.auth.cookies.remove(&cookie).unwrap();
        state.clients.remove(&cookie);
        for connection in device.connections.values() {
            connection.cancel();
        }
        drop(state);
        let _ = shared.events.send("client_count");
        (shared.notify)(Event::Changed);
        Ok(())
    }

    pub fn save_directory(&self) -> PathBuf {
        self.shared().save.clone()
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.shared().temp.clone()
    }

    pub fn has_transfers(&self) -> bool {
        !self.shared().state.lock().unwrap().transfers.is_empty()
    }

    pub fn is_image(&self, id: &str) -> bool {
        self.shared()
            .state
            .lock()
            .unwrap()
            .item(id)
            .is_some_and(|item| item.kind == "image")
    }

    pub fn text(&self, id: &str) -> Option<String> {
        let item = self.shared().state.lock().unwrap().item(id)?.clone();
        match &item.source {
            Source::Text(value) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let item = self.shared().state.lock().unwrap().item(id)?.clone();
        match &item.source {
            Source::File(path, _) => Some(path.clone()),
            _ => None,
        }
    }

    pub fn add_text(&self, value: String) -> Result<(), String> {
        if value.len() as u64 > MIB {
            return Err("文本超过 1 MiB".into());
        }
        self.add(Item::text(value, "outbound"))
    }

    pub fn add_file(&self, path: PathBuf) -> Result<(), String> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let metadata = path.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("请选择普通文件".into());
        }
        if metadata.len() > self.shared().limit() {
            return Err("超过单文件大小上限".into());
        }
        let image = image_type(&path).is_some();
        self.add(Item::file(
            path,
            image,
            metadata.len(),
            metadata.modified().map_err(|e| e.to_string())?,
            "outbound",
        ))
    }

    fn add(&self, item: Item) -> Result<(), String> {
        if !self.1.is_empty() {
            return self.send_direct(item);
        }
        self.publish(item, None)
    }

    fn publish(&self, mut item: Item, expected: Option<(&str, &str)>) -> Result<(), String> {
        let shared = self.shared();
        {
            let mut state = shared.state.lock().unwrap();
            if !state.available() {
                return Err("会话已关闭".into());
            }
            if let Some((pin, url)) = expected {
                if state.auth.pin != pin || state.endpoint.url != url {
                    return Err("扫码会话已变更，请重新确认".into());
                }
            }
            if !state.capacity(if item.kind == "text" {
                item.byte_size
            } else {
                0
            }) {
                return Err("会话容量已满".into());
            }
            item.source_name = shared.host.clone();
            state.insert(item, &shared.temp);
        }
        shared.added(None);
        Ok(())
    }
}
