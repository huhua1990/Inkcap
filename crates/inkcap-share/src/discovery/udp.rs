use super::*;
use tokio::net::UdpSocket;

const PORT: u16 = 17890;
const QUERY: &[u8] = b"INKCAP/1 FIND";
const RESPONSE: &[u8] = b"INKCAP/1 HERE ";

fn destination(interface: &Ifv4Addr) -> Option<SocketAddr> {
    if interface.prefixlen >= 31 {
        return None;
    }
    let broadcast = Ipv4Addr::from(u32::from(interface.ip) | !u32::from(interface.netmask));
    broadcast.is_private().then_some((broadcast, PORT).into())
}

pub(super) async fn run(local: Arc<Local>) {
    let Some(dest) = destination(&local.interface) else {
        return;
    };
    exchange(local, dest, PORT).await;
}

async fn exchange(local: Arc<Local>, dest: SocketAddr, listen_port: u16) {
    let Ok(socket) = UdpSocket::bind((local.interface.ip, 0)).await else {
        trace("UDP bind failed");
        return;
    };
    let responder = async {
        let mut buffer = [0; 64];
        let mut response = RESPONSE.to_vec();
        response.extend(local.hello.port.to_be_bytes());
        // Receive subnet broadcasts on wildcard, send only through the selected NIC.
        let listener = loop {
            match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, listen_port)).await {
                Ok(listener) => break listener,
                Err(error) => {
                    trace(format_args!("UDP {PORT}: {error}"));
                    time::sleep(Duration::from_secs(2)).await;
                }
            }
        };
        let mut window = Instant::now();
        let mut replies = 0;
        while let Ok((len, addr)) = listener.recv_from(&mut buffer).await {
            if &buffer[..len] != QUERY || !on_link(&local.interface, addr.ip()) {
                continue;
            }
            if window.elapsed() >= Duration::from_secs(1) {
                window = Instant::now();
                replies = 0;
            }
            if replies < MAX_PEERS {
                replies += 1;
                let _ = socket.send_to(&response, addr).await;
            }
        }
    };
    if !local.browse {
        responder.await;
        return;
    }
    let queries = async {
        if socket.set_broadcast(true).is_err() {
            return;
        }
        loop {
            for delay in [0, 1, 2] {
                if delay > 0 {
                    time::sleep(Duration::from_secs(delay)).await;
                    if !local.cache.lock().unwrap().entries.is_empty() {
                        break;
                    }
                }
                if let Err(error) = socket.send_to(QUERY, dest).await {
                    trace(error);
                }
            }
            local.broadcast.notified().await;
        }
    };
    let responses = async {
        let mut buffer = [0; 64];
        loop {
            let (len, addr) = match socket.recv_from(&mut buffer).await {
                Ok(packet) => packet,
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                Err(error) => {
                    trace(error);
                    break;
                }
            };
            if let Some(&[a, b]) = buffer[..len].strip_prefix(RESPONSE) {
                trace(format_args!("UDP response from {addr}"));
                local.enqueue(
                    SocketAddr::new(addr.ip(), u16::from_be_bytes([a, b])),
                    true,
                    None,
                );
            }
        }
    };
    tokio::join!(responder, queries, responses);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn udp_response_only_queues_a_verification() {
        let listener = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let discovery = Discovery::default();
        discovery
            .start(
                Ipv4Addr::LOCALHOST,
                7890,
                "Test".into(),
                false,
                Arc::new(|| {}),
            )
            .unwrap();
        let (probes, mut received) = mpsc::channel(1);
        let local = discovery.local().unwrap();
        let client = Arc::new(Local {
            interface: local.interface.clone(),
            hello: local.hello.clone(),
            browse: true,
            cache: Mutex::default(),
            probes,
            rescan: Notify::new(),
            refresh: Notify::new(),
            broadcast: Notify::new(),
            changed: Arc::new(|| {}),
        });
        let task = tokio::spawn(exchange(client.clone(), listener.local_addr().unwrap(), 0));
        let mut buf = [0u8; 64];
        let (len, source) = time::timeout(Duration::from_secs(2), listener.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..len], QUERY);
        let mut reply = RESPONSE.to_vec();
        reply.extend(7893u16.to_be_bytes());
        listener.send_to(&reply, source).await.unwrap();
        let probe = time::timeout(Duration::from_secs(2), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(probe.addr, (Ipv4Addr::LOCALHOST, 7893).into());
        assert!(probe.reverse);
        assert!(client.cache.lock().unwrap().entries.is_empty());
        task.abort();
        let _ = task.await;
    }

    #[test]
    fn uses_actual_subnet_mask() {
        let mut interface = Ifv4Addr {
            ip: "192.168.2.34".parse().unwrap(),
            prefixlen: 23,
            netmask: "255.255.254.0".parse().unwrap(),
            broadcast: None,
        };
        assert_eq!(
            destination(&interface),
            Some("192.168.3.255:17890".parse().unwrap())
        );
        interface.prefixlen = 31;
        assert_eq!(destination(&interface), None);
    }
}
