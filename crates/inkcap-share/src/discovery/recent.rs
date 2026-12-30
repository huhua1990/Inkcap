use super::*;
use std::{
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize)]
struct Entry {
    addr: SocketAddr,
    timestamp: u64,
}

#[derive(Default)]
pub(super) struct Recent {
    path: Option<PathBuf>,
    entries: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Recent {
    pub async fn load(interface: &Ifv4Addr) -> Self {
        if interface.ip.is_loopback() {
            return Self::default();
        }
        let Some(dir) = dirs::cache_dir() else {
            return Self::default();
        };
        let path = dir.join("Inkcap").join("recent-peers.json");
        Self::read(path).await
    }

    async fn read(path: PathBuf) -> Self {
        use tokio::io::AsyncReadExt;
        let mut bytes = Vec::new();
        if let Ok(file) = tokio::fs::File::open(&path).await {
            if file.take(4096).read_to_end(&mut bytes).await.is_err() {
                bytes.clear();
            }
        }
        let mut entries: Vec<Entry> = serde_json::from_slice(&bytes).unwrap_or_default();
        let timestamp = now();
        entries.retain(|e| e.timestamp <= timestamp && timestamp - e.timestamp < 30 * 86400);
        entries.truncate(10);
        Self {
            path: Some(path),
            entries,
        }
    }

    pub fn addresses(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.entries.iter().map(|e| e.addr)
    }

    pub fn remember(&mut self, addr: SocketAddr) -> bool {
        let timestamp = now();
        if self
            .entries
            .iter()
            .any(|e| e.addr == addr && timestamp.saturating_sub(e.timestamp) < 86400)
        {
            return false;
        }
        self.entries.retain(|e| e.addr != addr);
        self.entries.insert(0, Entry { addr, timestamp });
        self.entries.truncate(10);
        true
    }

    pub async fn save(&self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(&self.entries) else {
            return;
        };
        let result = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let dir = path.parent().unwrap();
            std::fs::create_dir_all(dir)?;
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            file.write_all(&bytes)?;
            file.persist(path)?;
            Ok(())
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            trace("recent cache write failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn bounded_atomic_cache_expires_and_recovers_from_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.json");
        std::fs::write(&path, b"bad").unwrap();
        let mut recent = Recent::read(path.clone()).await;
        assert_eq!(recent.addresses().count(), 0);
        for port in 1..=12 {
            assert!(recent.remember((Ipv4Addr::LOCALHOST, port).into()));
        }
        assert!(!recent.remember((Ipv4Addr::LOCALHOST, 12).into()));
        recent.entries[0].timestamp = now() - 30 * 86400;
        recent.save().await;
        let loaded = Recent::read(path).await;
        assert_eq!(loaded.addresses().count(), 9);
        assert_eq!(loaded.addresses().next().unwrap().port(), 11);
    }
}
