use if_addrs::{IfAddr, Ifv4Addr};
use mdns_sd::{IfKind, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
};

const SERVICE: &str = "_inkcap-share._tcp.local.";
const MAX_PEERS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Peer {
    pub id: String,
    pub name: String,
    pub addr: SocketAddr,
}

pub(super) struct Discovery {
    id: String,
    session: Mutex<Option<Session>>,
}

impl Default for Discovery {
    fn default() -> Self {
        Self {
            id: super::random_id(),
            session: Mutex::new(None),
        }
    }
}

struct Session {
    daemon: ServiceDaemon,
    fullname: String,
    browser: Option<tokio::task::JoinHandle<()>>,
    peers: Arc<Mutex<Peers>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = self.browser.take() {
            task.abort();
            let _ = self.daemon.stop_browse(SERVICE);
        }
        // The daemon processes unregister before shutdown on its own thread.
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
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
        let runtime = browse
            .then(tokio::runtime::Handle::try_current)
            .transpose()
            .map_err(|e| e.to_string())?;
        let interface = if_addrs::get_if_addrs()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|i| i.is_oper_up())
            .find_map(|i| match i.addr {
                IfAddr::V4(v4) if v4.ip == ip => Some(v4),
                _ => None,
            })
            .ok_or("所选局域网地址不可用")?;
        let service = advertisement(&self.id, ip, port, &name).map_err(|e| e.to_string())?;
        let mut session = Session {
            daemon: ServiceDaemon::new().map_err(|e| e.to_string())?,
            fullname: service.get_fullname().to_owned(),
            browser: None,
            peers: Arc::default(),
        };
        let daemon = &session.daemon;
        daemon
            .disable_interface(IfKind::All)
            .and_then(|_| daemon.enable_interface(IfKind::Addr(ip.into())))
            .and_then(|_| daemon.register(service))
            .map_err(|e| e.to_string())?;

        if let Some(runtime) = runtime {
            let events = daemon.browse(SERVICE).map_err(|e| e.to_string())?;
            // Each registration owns a separate cache. Late events cannot repopulate
            // a replacement session, and callbacks may safely call peers or stop.
            let cache = Arc::downgrade(&session.peers);
            let id = self.id();
            session.browser = Some(runtime.spawn(async move {
                while let Ok(event) = events.recv_async().await {
                    let Some(peers) = cache.upgrade() else { break };
                    let updated = peers.lock().unwrap().apply(event, &id, &interface);
                    if updated {
                        changed();
                    }
                }
            }));
        }
        *current = Some(session);
        Ok(())
    }

    pub(super) fn stop(&self) {
        *self.session.lock().unwrap() = None;
    }

    pub(super) fn peers(&self) -> Vec<Peer> {
        let current = self.session.lock().unwrap();
        let Some(session) = current.as_ref() else {
            return Vec::new();
        };
        let peers = session.peers.lock().unwrap();
        peers.0.values().cloned().collect()
    }
}

fn advertisement(id: &str, ip: Ipv4Addr, port: u16, name: &str) -> mdns_sd::Result<ServiceInfo> {
    let host = format!("inkcap-{}.local.", id.replace('_', "-"));
    let txt = [("ver", "1"), ("device", name), ("fp", id)];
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
        let mask = u32::from(interface.netmask);
        let network = u32::from(interface.ip) & mask;
        let ip = service
            .get_addresses_v4()
            .into_iter()
            .filter(|&ip| {
                if interface.ip.is_loopback() {
                    return ip == interface.ip;
                }
                ip != interface.ip
                    && ip.is_private()
                    && Some(ip) != interface.broadcast
                    && u32::from(ip) & mask == network
                    && (interface.prefixlen >= 31 || u32::from(ip) != network)
            })
            .min()?;
        Some(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            addr: (ip, service.port).into(),
        })
    }
}

// Removal events carry the instance fullname, without the TXT fingerprint.
#[derive(Default)]
struct Peers(BTreeMap<String, Peer>);

impl Peers {
    fn apply(&mut self, event: ServiceEvent, own_id: &str, interface: &Ifv4Addr) -> bool {
        let (key, peer) = match event {
            ServiceEvent::ServiceResolved(service) => (
                service.fullname.to_ascii_lowercase(),
                Peer::resolve(&service, own_id, interface),
            ),
            ServiceEvent::ServiceRemoved(_, fullname) => (fullname.to_ascii_lowercase(), None),
            _ => return false,
        };
        let Some(peer) = peer else {
            return self.0.remove(&key).is_some();
        };
        if self.0.get(&key) == Some(&peer) {
            return false;
        }
        self.0.retain(|_, existing| existing.id != peer.id);
        if self.0.len() >= MAX_PEERS && !self.0.contains_key(&key) {
            return false;
        }
        self.0.insert(key, peer);
        true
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

    fn resolved(id: &str, ip: Ipv4Addr, port: u16) -> ServiceEvent {
        let service = advertisement(id, ip, port, "工作电脑").unwrap();
        ServiceEvent::ServiceResolved(Box::new(service.as_resolved_service()))
    }

    #[test]
    fn rejects_self_off_link_and_incompatible_records() {
        let mut peers = Peers::default();
        let txt = [("ver", "2"), ("fp", "other"), ("device", "Laptop")];
        let other = ServiceInfo::new(
            SERVICE,
            "other",
            "other.local.",
            "192.168.1.11",
            80,
            &txt[..],
        )
        .unwrap();
        for event in [
            resolved("me", REMOTE, 80),
            resolved("other", LOCAL, 80),
            resolved("other", Ipv4Addr::new(192, 168, 2, 11), 80),
            resolved("other", REMOTE, 0),
            ServiceEvent::ServiceResolved(Box::new(other.as_resolved_service())),
        ] {
            assert!(!peers.apply(event, "me", &interface()));
        }
        assert!(peers.0.is_empty());
    }

    #[test]
    fn reports_only_changes_and_removes_by_instance() {
        let mut peers = Peers::default();
        let mut apply = |event| peers.apply(event, "me", &interface());
        assert!(apply(resolved("peer", REMOTE, 80)));
        assert!(!apply(resolved("peer", REMOTE, 80)));
        assert!(apply(resolved("peer", REMOTE, 81)));
        let key = format!("peer.{SERVICE}");
        assert_eq!(
            peers.0[&key],
            Peer {
                id: "peer".into(),
                name: "工作电脑".into(),
                addr: (REMOTE, 81).into()
            }
        );
        let removed = || ServiceEvent::ServiceRemoved(SERVICE.into(), key.to_uppercase());
        assert!(peers.apply(removed(), "me", &interface()));
        assert!(!peers.apply(removed(), "me", &interface()));
    }

    #[test]
    fn full_cache_accepts_updates_and_reclaims_slots() {
        let mut peers = Peers::default();
        let mut apply = |event| peers.apply(event, "me", &interface());
        for i in 0..64 {
            assert!(apply(resolved(&i.to_string(), REMOTE, 80)));
        }
        assert!(!apply(resolved("extra", REMOTE, 80)));
        assert!(apply(resolved("0", REMOTE, 81)));
        assert!(apply(resolved("0", LOCAL, 81)));
        assert!(apply(resolved("extra", REMOTE, 80)));
        assert_eq!(peers.0.len(), 64);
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
                    .browser
                    .is_some(),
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
    async fn two_daemons_discover_and_withdraw() {
        use tokio::time::{timeout, Duration};
        let browser = Discovery::default();
        let publisher = Discovery::default();
        let changed = Arc::new(tokio::sync::Notify::new());
        let notify = changed.clone();
        browser
            .start(
                Ipv4Addr::LOCALHOST,
                8100,
                "Browser".into(),
                true,
                Arc::new(move || notify.notify_one()),
            )
            .unwrap();
        publisher
            .start(
                Ipv4Addr::LOCALHOST,
                8101,
                "Publisher".into(),
                false,
                Arc::new(|| {}),
            )
            .unwrap();
        timeout(Duration::from_secs(8), async {
            while !browser.peers().iter().any(|p| p.id == publisher.id()) {
                changed.notified().await;
            }
        })
        .await
        .expect("publisher discovery");
        let peers = browser.peers();
        assert!(peers.iter().all(|p| p.id != browser.id()));
        let peer = peers.iter().find(|p| p.id == publisher.id()).unwrap();
        assert_eq!(peer.name, "Publisher");
        assert_eq!(peer.addr, (Ipv4Addr::LOCALHOST, 8101).into());
        assert!(publisher.peers().is_empty());
        publisher.stop();
        timeout(Duration::from_secs(8), async {
            while browser.peers().iter().any(|p| p.id == publisher.id()) {
                changed.notified().await;
            }
        })
        .await
        .expect("publisher withdrawal");
    }
}
