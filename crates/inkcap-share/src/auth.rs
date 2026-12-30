use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hyper::StatusCode;
use qrcode::{render::svg, QrCode};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(crate) fn random_id() -> String {
    let mut bytes = [0; 16];
    getrandom::getrandom(&mut bytes).expect("OS randomness unavailable");
    URL_SAFE_NO_PAD.encode(bytes)
}

struct Attempts {
    failures: u8,
    last: Instant,
}

pub(crate) struct Device {
    pub id: String,
    pub name: String,
    pub connections: HashMap<String, tokio_util::sync::CancellationToken>,
    pub uploads: HashMap<String, UploadStatus>,
    pub folders: Arc<Mutex<crate::fs_util::Folders>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum UploadStatus {
    Pending,
    Complete,
}

fn default_name(agent: &str) -> String {
    let platform = if agent.contains("Macintosh") && agent.contains("Mobile/") {
        "iPad"
    } else {
        [
            ("iPhone", "iPhone"),
            ("iPad", "iPad"),
            ("iPod", "iPod"),
            ("Android", "Android"),
            ("Windows", "Windows"),
            ("CrOS", "ChromeOS"),
            ("Macintosh", "Mac"),
            ("Mac OS X", "Mac"),
            ("Linux", "Linux"),
        ]
        .into_iter()
        .find_map(|(token, name)| agent.contains(token).then_some(name))
        .unwrap_or("未知设备")
    };
    // Chromium variants advertise both Chrome and Safari. iOS uses its own tokens.
    let browser = [
        ("EdgiOS/", "Edge"),
        ("EdgA/", "Edge"),
        ("Edg/", "Edge"),
        ("Edge/", "Edge"),
        ("FxiOS/", "Firefox"),
        ("Firefox/", "Firefox"),
        ("OPR/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Chromium/", "Chromium"),
        ("Safari/", "Safari"),
    ]
    .into_iter()
    .find_map(|(token, name)| agent.contains(token).then_some(name))
    .unwrap_or("浏览器");
    format!("{platform} · {browser}")
}

impl Device {
    fn new(name: String) -> Self {
        Self {
            id: random_id(),
            name,
            connections: HashMap::new(),
            uploads: HashMap::new(),
            folders: Default::default(),
        }
    }
}

pub(crate) struct Auth {
    pub pin: String,
    pub token: String,
    pub svg: Arc<str>,
    pub cookies: HashMap<String, Device>,
    attempts: HashMap<IpAddr, Attempts>,
}

impl Auth {
    pub fn new(url: &str, previous: &str) -> Self {
        let pin = loop {
            let mut bytes = [0; 2];
            getrandom::getrandom(&mut bytes).expect("OS randomness unavailable");
            let n = u16::from_le_bytes(bytes);
            if n < 60000 {
                let pin = format!("{:04}", n % 10000);
                if pin != previous {
                    break pin;
                }
            }
        };
        let mut auth = Self {
            pin,
            token: String::new(),
            svg: Arc::from(""),
            cookies: HashMap::new(),
            attempts: HashMap::new(),
        };
        auth.refresh_qr(url);
        auth
    }

    fn refresh_qr(&mut self, url: &str) {
        self.token = random_id();
        let code = QrCode::new(format!("{url}/#t={}", self.token)).expect("bounded IPv4 URL");
        let svg = code.render::<svg::Color>().min_dimensions(200, 200).build();
        self.svg = Arc::from(&svg[svg.find("<svg").unwrap()..]);
    }

    pub(crate) fn check_pin(
        &mut self,
        ip: IpAddr,
        value: &str,
        now: Instant,
    ) -> Result<(), StatusCode> {
        const WINDOW: Duration = Duration::from_secs(60);
        self.attempts
            .retain(|_, entry| now.duration_since(entry.last) < WINDOW);
        if self
            .attempts
            .get(&ip)
            .is_some_and(|entry| entry.failures >= 5)
        {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        if value == self.pin {
            self.attempts.remove(&ip);
            return Ok(());
        }
        if self.attempts.len() >= 256 && !self.attempts.contains_key(&ip) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let entry = self.attempts.entry(ip).or_insert(Attempts {
            last: now,
            failures: 0,
        });
        entry.last = now;
        entry.failures += 1;
        Err(if entry.failures >= 5 {
            StatusCode::TOO_MANY_REQUESTS
        } else {
            StatusCode::UNAUTHORIZED
        })
    }

    pub fn login(
        &mut self,
        ip: IpAddr,
        qr: bool,
        value: &str,
        url: &str,
        existing: Option<&str>,
        agent: &str,
    ) -> Result<String, StatusCode> {
        if qr {
            if value != self.token {
                return Err(StatusCode::UNAUTHORIZED);
            }
        } else {
            self.check_pin(ip, value, Instant::now())?;
        }
        let cookie = if let Some(old) = existing.filter(|v| self.cookies.contains_key(*v)) {
            old.to_owned()
        } else {
            if self.cookies.len() >= 64 {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            let id = random_id();
            let base = default_name(agent);
            let mut name = base.clone();
            let mut number = 2;
            while self.cookies.values().any(|device| device.name == name) {
                name = format!("{base} {number}");
                number += 1;
            }
            self.cookies.insert(id.clone(), Device::new(name));
            id
        };
        if qr {
            self.refresh_qr(url);
        }
        Ok(cookie)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_precedence_on_desktop_and_mobile() {
        for (agent, expected) in [
            (
                "iPhone AppleWebKit/605 Mobile/15 Safari/604",
                "iPhone · Safari",
            ),
            ("iPad CriOS/130 Mobile/15 Safari/604", "iPad · Chrome"),
            ("iPhone EdgiOS/120 Mobile/15 Safari/604", "iPhone · Edge"),
            (
                "Android Linux Chrome/120 Mobile Safari/537 EdgA/120",
                "Android · Edge",
            ),
            (
                "Windows NT 10.0 Chrome/130 Safari/537 Edg/130",
                "Windows · Edge",
            ),
            (
                "Macintosh Intel Mac OS X Chrome/120 Safari/537",
                "Mac · Chrome",
            ),
            (
                "Macintosh Intel Mac OS X Mobile/15 Safari/605",
                "iPad · Safari",
            ),
            ("X11 Linux Firefox/128", "Linux · Firefox"),
        ] {
            assert_eq!(default_name(agent), expected);
        }
    }

    #[test]
    fn pin_lock_is_per_ip_and_expires() {
        let mut auth = Auth::new("http://127.0.0.1:7890", "");
        let pin = auth.pin.clone();
        let ip = "10.0.0.1".parse().unwrap();
        let now = Instant::now();
        for _ in 0..4 {
            assert_eq!(
                auth.check_pin(ip, "wrong", now),
                Err(StatusCode::UNAUTHORIZED)
            );
        }
        assert_eq!(
            auth.check_pin(ip, "wrong", now),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
        assert!(auth
            .check_pin("10.0.0.2".parse().unwrap(), &pin, now)
            .is_ok());
        assert!(auth
            .check_pin(ip, &pin, now + Duration::from_secs(59))
            .is_err());
        assert!(auth
            .check_pin(ip, &pin, now + Duration::from_secs(60))
            .is_ok());
    }
}
