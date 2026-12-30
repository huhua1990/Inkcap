mod recent;
mod udp;

use hyper::StatusCode;
use if_addrs::{IfAddr, Ifv4Addr};
use mdns_sd::{IfKind, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, Notify},
    task::JoinHandle,
    time,
};

const SERVICE: &str = "_inkcap-share._tcp.local.";
const MAX_PEERS: usize = 64;
const TTL: Duration = Duration::from_secs(120);
const DISABLED: &str = "设备发现未开启";

pub(super) fn trace(message: impl std::fmt::Display) {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ENABLED.get_or_init(|| std::env::var_os("INKCAP_DISCOVERY_DEBUG").is_some()) {
        eprintln!("[Inkcap discovery] {message}");
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Peer {
    pub id: String,
    pub name: String,
    pub addr: SocketAddr,
}

#[derive(Clone, Serialize, Deserialize)]
struct Hello {
    version: u8,
    id: String,
    name: String,
    platform: String,
    port: u16,
    reverse: bool,
}

impl Hello {
    fn valid(&self, own: &Self) -> bool {
        self.version == 1
            && self.id != own.id
            && !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            && self.port != 0
            && !self.name.trim().is_empty()
            && self.name.len() <= 255
            && !self.name.contains(char::is_control)
            && self.platform.len() <= 32
    }
}

fn on_link(interface: &Ifv4Addr, ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    if interface.ip.is_loopback() {
        return ip == interface.ip;
    }
    let mask = u32::from(interface.netmask);
    let network = u32::from(interface.ip) & mask;
    ip != interface.ip
        && ip.is_private()
        && u32::from(ip) & mask == network
        && (interface.prefixlen >= 31
            || (u32::from(ip) != network && u32::from(ip) != (network | !mask)))
}

pub(super) struct Discovery {
    id: String,
    session: Mutex<Option<Session>>,
}

impl Default for Discovery {
    fn default() -> Self {
        let mut bytes = [0; 16];
        getrandom::getrandom(&mut bytes).expect("OS randomness unavailable");
        // mdns-sd indexes registrations by lowercase fullname, including on resend.
        Self {
            id: format!("{:032x}", u128::from_be_bytes(bytes)),
            session: Mutex::new(None),
        }
    }
}

struct Session {
    local: Arc<Local>,
    tasks: Vec<JoinHandle<()>>,
    mdns: Option<(ServiceDaemon, String)>,
}

impl Drop for Session {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        if let Some((daemon, fullname)) = &self.mdns {
            if self.local.browse {
                let _ = daemon.stop_browse(SERVICE);
            }
            let _ = daemon.unregister(fullname);
            let _ = daemon.shutdown();
        }
    }
}

#[derive(Default)]
struct Cache {
    // Legacy peers rely on mDNS withdrawal and have no HTTP verification timestamp.
    entries: BTreeMap<String, (Peer, Option<Instant>)>,
    lookup: Option<Lookup>,
}

struct Lookup {
    addr: SocketAddr,
    started: Instant,
    error: String,
}

impl Cache {
    fn clear_lookup(&mut self, addr: SocketAddr) -> bool {
        if self
            .lookup
            .as_ref()
            .is_some_and(|lookup| lookup.addr == addr)
        {
            self.lookup = None;
            return true;
        }
        false
    }

    fn fail(&mut self, probe: &Probe, started: Instant, reason: &str) -> bool {
        // A refresh or a newer manual request supersedes an outstanding lookup.
        if probe.manual.is_some()
            && probe.manual != self.lookup.as_ref().map(|lookup| lookup.started)
        {
            return false;
        }
        let before = self.entries.len();
        self.entries.retain(|_, (peer, seen)| {
            peer.addr != probe.addr || !seen.is_some_and(|at| at <= started)
        });
        if self
            .entries
            .values()
            .any(|(peer, _)| peer.addr == probe.addr)
        {
            return self.clear_lookup(probe.addr);
        }
        if let Some(lookup) = self.lookup.as_mut().filter(|_| probe.manual.is_some()) {
            lookup.error = format!("{}：{}", probe.addr, reason);
            return true;
        }
        before != self.entries.len()
    }

    fn update(&mut self, peer: Peer, now: Option<Instant>) -> bool {
        if let Some((old, seen)) = self.entries.get_mut(&peer.id) {
            if *old == peer {
                *seen = now;
                return self.clear_lookup(peer.addr);
            }
        }
        self.entries.retain(|_, (old, _)| old.addr != peer.addr);
        if self.entries.len() >= MAX_PEERS && !self.entries.contains_key(&peer.id) {
            return false;
        }
        self.clear_lookup(peer.addr);
        self.entries.insert(peer.id.clone(), (peer, now));
        true
    }
}

struct Local {
    interface: Ifv4Addr,
    hello: Hello,
    browse: bool,
    cache: Mutex<Cache>,
    probes: mpsc::Sender<Probe>,
    rescan: Notify,
    refresh: Notify,
    broadcast: Notify,
    changed: Arc<dyn Fn() + Send + Sync>,
}

struct Probe {
    addr: SocketAddr,
    reverse: bool,
    manual: Option<Instant>,
    expected: Option<String>,
}

impl Local {
    fn apply_mdns(&self, event: ServiceEvent, instances: &mut HashMap<String, String>) {
        match event {
            ServiceEvent::ServiceResolved(service) => {
                let Some(peer) = Peer::resolve(&service, &self.hello.id, &self.interface) else {
                    return;
                };
                if instances.len() < MAX_PEERS {
                    instances.insert(service.fullname.to_ascii_lowercase(), peer.id.clone());
                }
                trace(format_args!("mDNS resolved {}", peer.addr));
                if service.get_property_val_str("hello") == Some("1") {
                    self.enqueue(peer.addr, true, Some(peer.id));
                } else {
                    self.update(peer, None);
                }
            }
            ServiceEvent::ServiceRemoved(_, name) => {
                if let Some(id) = instances.remove(&name.to_ascii_lowercase()) {
                    self.remove(&id);
                }
            }
            _ => {}
        }
    }

    fn recheck(&self, refresh: bool) {
        let cache = self.cache.lock().unwrap();
        for (peer, seen) in cache.entries.values() {
            if seen.is_some_and(|at| refresh || at.elapsed() >= TTL) {
                self.enqueue(peer.addr, refresh, None);
            }
        }
    }

    fn failed(&self, probe: &Probe, started: Instant, error: String) {
        trace(format_args!("{}: {error}", probe.addr));
        if self.cache.lock().unwrap().fail(probe, started, &error) {
            (self.changed)();
        }
    }

    fn enqueue(&self, addr: SocketAddr, reverse: bool, expected: Option<String>) {
        if self.browse && addr.port() != 0 && on_link(&self.interface, addr.ip()) {
            let _ = self.probes.try_send(Probe {
                addr,
                reverse,
                expected,
                manual: None,
            });
        }
    }

    fn update(&self, peer: Peer, seen: Option<Instant>) {
        if self.cache.lock().unwrap().update(peer, seen) {
            (self.changed)();
        }
    }

    fn remove(&self, id: &str) {
        if self.cache.lock().unwrap().entries.remove(id).is_some() {
            (self.changed)();
        }
    }
}

impl Discovery {
    pub(super) fn id(&self) -> String {
        self.id.clone()
    }

    pub(super) fn start(
        &self,
        ip: Ipv4Addr,
        port: u16,
        name: String,
        browse: bool,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        let mut current = self.session.lock().unwrap();
        *current = None;
        let runtime = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
        let interface = if_addrs::get_if_addrs()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|i| i.is_oper_up())
            .find_map(|i| match i.addr {
                IfAddr::V4(v4) if v4.ip == ip => Some(v4),
                _ => None,
            })
            .ok_or("所选局域网地址不可用")?;
        let (probes, receiver) = mpsc::channel(MAX_PEERS);
        let hello = Hello {
            version: 1,
            id: self.id(),
            name: name.chars().take(60).collect(),
            platform: std::env::consts::OS.into(),
            port,
            reverse: false,
        };
        let local = Arc::new(Local {
            interface,
            hello,
            browse,
            cache: Mutex::default(),
            probes,
            rescan: Notify::new(),
            refresh: Notify::new(),
            broadcast: Notify::new(),
            changed,
        });
        let mut session = Session {
            local: local.clone(),
            tasks: Vec::new(),
            mdns: None,
        };
        if !ip.is_loopback() {
            session.tasks.push(runtime.spawn(udp::run(local.clone())));
        }
        if browse {
            session
                .tasks
                .push(runtime.spawn(worker(local.clone(), receiver)));
        }
        if let Err(error) = session.register() {
            trace(format_args!("mDNS: {error}"));
        }
        trace(format_args!("start {ip}:{port} browse={browse}"));
        *current = Some(session);
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn disable_mdns(&self) {
        let mut current = self.session.lock().unwrap();
        let session = current.as_mut().unwrap();
        if let Some((daemon, name)) = session.mdns.take() {
            let _ = daemon.unregister(&name);
            let _ = daemon.shutdown();
        }
    }

    pub(super) fn stop(&self) {
        *self.session.lock().unwrap() = None;
    }

    fn local(&self) -> Option<Arc<Local>> {
        self.session
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.local.clone())
    }

    pub(super) fn peers(&self) -> Vec<Peer> {
        self.snapshot().0
    }

    pub(super) fn snapshot(&self) -> (Vec<Peer>, String) {
        let Some(local) = self.local() else {
            return Default::default();
        };
        let cache = local.cache.lock().unwrap();
        let peers = cache.entries.values().map(|(p, _)| p.clone()).collect();
        let error = cache
            .lookup
            .as_ref()
            .map(|lookup| lookup.error.clone())
            .unwrap_or_default();
        (peers, error)
    }

    pub(super) fn refresh(&self) -> Result<(), String> {
        let local = self.local().filter(|l| l.browse).ok_or(DISABLED)?;
        local.cache.lock().unwrap().lookup = None;
        (local.changed)();
        local.rescan.notify_one();
        local.refresh.notify_one();
        local.broadcast.notify_one();
        Ok(())
    }

    pub(super) fn add(&self, input: &str) -> Result<bool, String> {
        let local = self.local().filter(|l| l.browse).ok_or(DISABLED)?;
        let addr = parse_address(input).ok_or("请输入局域网 IPv4 地址，可附带端口")?;
        if !on_link(&local.interface, addr.ip()) {
            return Err("请填写当前子网内其他设备的地址".into());
        }
        let mut cache = local.cache.lock().unwrap();
        // Older clients advertise their direct-send endpoint via mDNS only.
        // They have no /hello route, so use the already discovered card.
        let legacy = cache
            .entries
            .values()
            .any(|(peer, seen)| peer.addr == addr && seen.is_none());
        if legacy {
            cache.lookup = None;
        } else {
            let started = Instant::now();
            local
                .probes
                .try_send(Probe {
                    addr,
                    reverse: true,
                    manual: Some(started),
                    expected: None,
                })
                .map_err(|_| "正在查找设备，请稍后重试")?;
            cache.lookup = Some(Lookup {
                addr,
                started,
                error: String::new(),
            });
        }
        drop(cache);
        (local.changed)();
        Ok(legacy)
    }

    pub(super) fn hello(&self, ip: IpAddr, bytes: &[u8]) -> Result<Vec<u8>, StatusCode> {
        let local = self.local().ok_or(StatusCode::GONE)?;
        let request: Hello = serde_json::from_slice(bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
        if !on_link(&local.interface, ip) || !request.valid(&local.hello) {
            return Err(StatusCode::FORBIDDEN);
        }
        if request.reverse {
            local.enqueue(SocketAddr::new(ip, request.port), false, Some(request.id));
        }
        serde_json::to_vec(&local.hello).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }
}

fn parse_address(input: &str) -> Option<SocketAddr> {
    let value = input.trim();
    let value = value.strip_prefix("http://").unwrap_or(value);
    let value = value.strip_suffix('/').unwrap_or(value);
    let addr = if let Ok(ip) = value.parse::<Ipv4Addr>() {
        (ip, 7890).into()
    } else {
        value.parse::<SocketAddr>().ok()?
    };
    (addr.is_ipv4() && addr.port() != 0).then_some(addr)
}

impl Session {
    fn register(&mut self) -> mdns_sd::Result<()> {
        let local = &self.local;
        let ip = local.interface.ip;
        let service = advertisement(&local.hello.id, ip, local.hello.port, &local.hello.name)?;
        let daemon = ServiceDaemon::new()?;
        self.mdns = Some((daemon.clone(), service.get_fullname().to_owned()));
        daemon.disable_interface(IfKind::All)?;
        daemon.enable_interface(IfKind::Addr(ip.into()))?;
        daemon.register(service)?;
        if local.browse {
            let local = local.clone();
            let mut events = daemon.browse(SERVICE)?;
            self.tasks.push(tokio::spawn(async move {
                let mut instances = HashMap::new();
                loop {
                    tokio::select! {
                        _ = local.refresh.notified() => {
                            let _ = daemon.stop_browse(SERVICE);
                            let Ok(next) = daemon.browse(SERVICE) else { break };
                            events = next;
                        }
                        result = events.recv_async() => {
                            let Ok(event) = result else { break };
                            local.apply_mdns(event, &mut instances);
                        }
                    }
                }
            }));
        }
        Ok(())
    }
}

fn advertisement(id: &str, ip: Ipv4Addr, port: u16, name: &str) -> mdns_sd::Result<ServiceInfo> {
    let host = format!("inkcap-{}.local.", id.replace('_', "-"));
    let txt = [("ver", "1"), ("device", name), ("fp", id), ("hello", "1")];
    let mut service =
        ServiceInfo::new(SERVICE, id, &host, std::net::IpAddr::V4(ip), port, &txt[..])?;
    service.set_interfaces(vec![IfKind::Addr(ip.into())]);
    Ok(service)
}

impl Peer {
    fn resolve(service: &ResolvedService, own_id: &str, interface: &Ifv4Addr) -> Option<Self> {
        let id = service.get_property_val_str("fp")?.trim();
        let name = service.get_property_val_str("device")?.trim();
        if service.get_property_val_str("ver") != Some("1")
            || id.is_empty()
            || id == own_id
            || name.is_empty()
            || service.port == 0
        {
            return None;
        }
        let ip = service
            .get_addresses_v4()
            .into_iter()
            .filter(|ip| on_link(interface, (*ip).into()))
            .min()?;
        Some(Self {
            id: id.into(),
            name: name.into(),
            addr: (ip, service.port).into(),
        })
    }
}

async fn check(local: &Local, probe: &Probe) -> Result<Peer, String> {
    use http_body_util::Full;
    use hyper::{body::Bytes, Request};
    let hello = Hello {
        reverse: probe.reverse,
        ..local.hello.clone()
    };
    let body = serde_json::to_vec(&hello).map_err(|e| e.to_string())?;
    let request = Request::post("/api/direct/hello")
        .header("host", probe.addr.to_string())
        .header("x-inkcap-direct", "1")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .map_err(|e| e.to_string())?;
    let bytes = super::direct::send::post(probe.addr, local.interface.ip, request, 1024).await?;
    let response: Hello =
        serde_json::from_slice(&bytes).map_err(|_| "请检查是否填写了对方 Inkcap 面板上的端口")?;
    if !response.valid(&local.hello)
        || response.port != probe.addr.port()
        || probe.expected.as_ref().is_some_and(|id| id != &response.id)
    {
        return Err("设备信息不匹配".into());
    }
    Ok(Peer {
        id: response.id,
        name: response.name,
        addr: probe.addr,
    })
}

async fn verify(local: &Local, probe: Probe) -> (Probe, Instant, Result<Peer, String>) {
    let started = Instant::now();
    let result = time::timeout(Duration::from_secs(1), check(local, &probe))
        .await
        .unwrap_or_else(|_| Err("连接超时，请确认对方互传面板已打开并检查防火墙".into()));
    (probe, started, result)
}

async fn worker(local: Arc<Local>, mut receiver: mpsc::Receiver<Probe>) {
    use futures_util::{stream::FuturesUnordered, StreamExt};
    let mut recent = recent::Recent::load(&local.interface).await;
    let mut pending = FuturesUnordered::new();
    let mut attempted = HashMap::<SocketAddr, Instant>::new();
    let mut sweep = time::interval(Duration::from_secs(15));
    sweep.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    for addr in recent.addresses() {
        local.enqueue(addr, true, None);
    }
    loop {
        tokio::select! {
            _ = local.rescan.notified() => {
                attempted.clear();
                local.recheck(true);
                for addr in recent.addresses() {
                    local.enqueue(addr, true, None);
                }
            }
            _ = sweep.tick() => local.recheck(false),
            Some(probe) = receiver.recv(), if pending.len() < 2 => {
                attempted.retain(|_, at| at.elapsed() < Duration::from_secs(2));
                if probe.manual.is_none() && (attempted.contains_key(&probe.addr) || attempted.len() >= MAX_PEERS) {
                    continue;
                }
                attempted.insert(probe.addr, Instant::now());
                pending.push(verify(&local, probe));
            }
            Some((probe, started, result)) = pending.next(), if !pending.is_empty() => {
                match result {
                    Ok(peer) => {
                        trace(format_args!("verified {}", peer.addr));
                        local.update(peer, Some(Instant::now()));
                        if recent.remember(probe.addr) {
                            recent.save().await;
                        }
                    }
                    Err(error) => local.failed(&probe, started, error),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 10);
    const REMOTE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 11);

    fn interface() -> Ifv4Addr {
        Ifv4Addr {
            ip: LOCAL,
            netmask: Ipv4Addr::new(255, 255, 255, 0),
            prefixlen: 24,
            broadcast: Some(Ipv4Addr::new(192, 168, 1, 255)),
        }
    }

    #[test]
    fn rejects_self_off_link_and_incompatible_records() {
        for ip in [
            LOCAL,
            Ipv4Addr::new(192, 168, 2, 11),
            Ipv4Addr::new(192, 168, 1, 255),
            Ipv4Addr::new(192, 168, 1, 0),
        ] {
            assert!(!on_link(&interface(), ip.into()));
        }
        for (id, port, version) in [("me", 80, "1"), ("other", 0, "1"), ("other", 80, "2")] {
            let txt = [("ver", version), ("fp", id), ("device", "Laptop")];
            let service = ServiceInfo::new(
                SERVICE,
                id,
                "other.local.",
                IpAddr::V4(REMOTE),
                port,
                &txt[..],
            )
            .unwrap();
            assert!(Peer::resolve(&service.as_resolved_service(), "me", &interface()).is_none());
        }
    }

    #[test]
    fn cache_deduplicates_sessions_and_addresses() {
        let mut cache = Cache::default();
        let peer = |id: u16, port: u16| Peer {
            id: id.to_string(),
            name: "工作电脑".into(),
            addr: (REMOTE, port).into(),
        };
        for i in 1..=64 {
            assert!(cache.update(peer(i, i), None));
        }
        assert!(!cache.update(peer(65, 65), None));
        assert!(!cache.update(peer(1, 1), None));
        assert!(cache.update(peer(1, 81), None));
        assert!(cache.update(peer(65, 81), None));
        assert!(!cache.entries.contains_key("1"));
        assert_eq!(cache.entries.len(), 64);
    }

    #[test]
    fn manual_error_tracks_one_address_and_ignores_late_results() {
        let mut cache = Cache::default();
        let addr = (REMOTE, 7890).into();
        let now = Instant::now();
        let probe = Probe {
            addr,
            manual: Some(now),
            reverse: true,
            expected: None,
        };
        cache.lookup = Some(Lookup {
            addr,
            started: now,
            error: String::new(),
        });
        assert!(cache.fail(&probe, now, "连接超时"));
        let mut peer = Peer {
            id: "win".into(),
            name: "Laptop".into(),
            addr,
        };
        peer.addr.set_port(7891);
        assert!(cache.update(peer.clone(), Some(now)));
        assert!(cache.lookup.as_ref().unwrap().error.contains("连接超时"));
        peer.addr = addr;
        assert!(cache.update(peer, Some(now)));
        assert!(cache.lookup.is_none());
        assert!(!cache.fail(&probe, now, "连接超时"));
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.lookup.is_none());
    }

    #[tokio::test]
    async fn manual_add_reuses_legacy_mdns_card_without_hello() {
        let discovery = Discovery::default();
        discovery
            .start(
                Ipv4Addr::LOCALHOST,
                8100,
                "Test".into(),
                true,
                Arc::new(|| {}),
            )
            .unwrap();
        discovery.disable_mdns();
        let local = discovery.local().unwrap();
        let txt = [("ver", "1"), ("device", "Laptop"), ("fp", "windows")];
        let service = ServiceInfo::new(
            SERVICE,
            "windows",
            "win.local.",
            "127.0.0.1",
            7890,
            &txt[..],
        )
        .unwrap();
        local.apply_mdns(
            ServiceEvent::ServiceResolved(Box::new(service.as_resolved_service())),
            &mut HashMap::new(),
        );
        assert!(discovery.add("http://127.0.0.1:7890/").unwrap());
        assert_eq!(local.probes.capacity(), MAX_PEERS);
        let (peers, error) = discovery.snapshot();
        assert_eq!(peers.len(), 1);
        assert!(error.is_empty());
    }

    #[test]
    fn manual_address_formats() {
        for input in [
            "192.168.1.11",
            "192.168.1.11:7890",
            "http://192.168.1.11:7890/",
        ] {
            assert_eq!(parse_address(input), Some((REMOTE, 7890).into()));
        }
        for input in [
            "localhost",
            "192.168.1.11:0",
            "http://192.168.1.11/pin",
            "[::1]:80",
        ] {
            assert!(parse_address(input).is_none());
        }
    }

    #[tokio::test]
    async fn replaces_and_stops_on_loopback() {
        let discovery = Discovery::default();
        let id = discovery.id();
        assert!(discovery.peers().is_empty());
        for browse in [true, false] {
            discovery
                .start(
                    Ipv4Addr::LOCALHOST,
                    8080,
                    "Test".into(),
                    browse,
                    Arc::new(|| {}),
                )
                .unwrap();
            assert_eq!(
                discovery
                    .session
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .local
                    .browse,
                browse
            );
            assert_eq!(discovery.id(), id);
        }
        discovery.stop();
        discovery.stop();
        assert!(discovery.session.lock().unwrap().is_none());
        assert!(discovery.peers().is_empty());
    }

    #[tokio::test]
    #[ignore = "requires multicast on the loopback interface"]
    async fn repeats_announcement() {
        let publisher = Discovery::default();
        publisher
            .start(
                Ipv4Addr::LOCALHOST,
                8101,
                "MacBook".into(),
                false,
                Arc::new(|| {}),
            )
            .unwrap();
        let daemon = publisher
            .session
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .mdns
            .as_ref()
            .unwrap()
            .0
            .clone();
        time::timeout(Duration::from_secs(6), async {
            loop {
                time::sleep(Duration::from_millis(250)).await;
                let metrics = daemon.get_metrics().unwrap().recv_async().await.unwrap();
                if metrics.get("register-resend").copied().unwrap_or_default() >= 1 {
                    break;
                }
            }
        })
        .await
        .expect("second mDNS announcement");
    }
}
