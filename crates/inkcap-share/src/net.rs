use std::net::{IpAddr, Ipv4Addr, TcpListener};

pub(crate) struct Endpoint {
    pub ip: Ipv4Addr,
    pub ips: Vec<Ipv4Addr>,
    pub url: String,
    pub hostname: Option<String>,
}

fn priority(name: &str, ip: Ipv4Addr) -> Option<bool> {
    let name = name.to_lowercase();
    if !ip.is_private()
        || [
            "lo", "utun", "awdl", "llw", "bridge", "docker", "vmnet", "veth", "tun", "tap", "wg",
            "br-", "virbr", "zt", "vbox", "ham", "p2p",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || [
            "virtual",
            "hyper-v",
            "vmware",
            "tailscale",
            "wireguard",
            "vpn",
            "zerotier",
            "虚拟",
        ]
        .iter()
        .any(|part| name.contains(part))
    {
        return None;
    }
    Some(
        !["en", "eth", "wl", "wi-fi", "以太网", "无线"]
            .iter()
            .any(|p| name.starts_with(p)),
    )
}

pub(crate) fn candidates() -> Result<Vec<Ipv4Addr>, String> {
    let mut choices = Vec::new();
    for interface in if_addrs::get_if_addrs().map_err(|e| e.to_string())? {
        if let IpAddr::V4(ip) = interface.ip() {
            if let Some(rank) = priority(&interface.name, ip).filter(|_| interface.is_oper_up()) {
                choices.push((rank, interface.name, ip));
            }
        }
    }
    choices.sort();
    let mut ips = Vec::new();
    for (_, _, ip) in choices {
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    Ok(ips)
}

impl Endpoint {
    pub fn bind(
        ips: Vec<Ipv4Addr>,
        selected: Option<String>,
        port: u16,
    ) -> Result<(Self, TcpListener), String> {
        let ip = match selected {
            Some(value) => ips
                .iter()
                .find(|ip| ip.to_string() == value)
                .ok_or("所选局域网地址不可用")?,
            None => ips.first().ok_or("未找到可用的局域网 IPv4 地址")?,
        };
        let ip = *ip;
        let listener = (port..=port.saturating_add(20))
            .chain([0])
            .find_map(|p| TcpListener::bind((ip, p)).ok())
            .ok_or("无法绑定局域网端口")?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let hostname = hostname::get()
            .ok()
            .and_then(|s| s.into_string().ok())
            .and_then(|s| s.split('.').next().map(str::to_owned))
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            .map(|s| format!("http://{s}.local:{port}"));
        Ok((
            Self {
                ip,
                ips,
                url: format!("http://{ip}:{port}"),
                hostname,
            },
            listener,
        ))
    }

    pub fn allows_host(&self, host: &str) -> bool {
        std::iter::once(&self.url).chain(&self.hostname).any(|url| {
            let authority = &url["http://".len()..];
            authority.eq_ignore_ascii_case(host)
                || authority
                    .strip_suffix(":80")
                    .is_some_and(|s| s.eq_ignore_ascii_case(host))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_physical_only() {
        let ip = Ipv4Addr::new(192, 168, 1, 1);
        assert_eq!(priority("en0", ip), Some(false));
        for name in [
            "utun1",
            "vEthernet (WSL)",
            "VMware",
            "bridge0",
            "Tailscale",
            "WireGuard",
        ] {
            assert!(priority(name, ip).is_none());
        }
        for ip in ["127.0.0.1", "169.254.0.1", "172.32.0.1", "8.8.8.8"] {
            assert!(priority("en0", ip.parse().unwrap()).is_none());
        }
        assert!(Endpoint::bind(vec![ip], Some("0.0.0.0".into()), 0).is_err());
    }

    #[test]
    fn port_conflict() {
        let ip = Ipv4Addr::LOCALHOST;
        let occupied = TcpListener::bind((ip, 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let (_, listener) = Endpoint::bind(vec![ip], None, port).unwrap();
        assert_ne!(listener.local_addr().unwrap().port(), port);
    }
}
