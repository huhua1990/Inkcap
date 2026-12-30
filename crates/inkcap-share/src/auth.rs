use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hyper::StatusCode;
use qrcode::{render::svg, QrCode};
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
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

pub(crate) struct Auth {
    pub pin: String,
    pub token: String,
    pub svg: Arc<str>,
    pub cookies: HashSet<String>,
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
            cookies: HashSet::new(),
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

    fn check_pin(&mut self, ip: IpAddr, value: &str, now: Instant) -> Result<(), StatusCode> {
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
    ) -> Result<String, StatusCode> {
        if qr {
            if value != self.token {
                return Err(StatusCode::UNAUTHORIZED);
            }
        } else {
            self.check_pin(ip, value, Instant::now())?;
        }
        let cookie = if let Some(old) = existing.filter(|v| self.cookies.contains(*v)) {
            old.to_owned()
        } else {
            if self.cookies.len() >= 64 {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            let id = random_id();
            self.cookies.insert(id.clone());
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
