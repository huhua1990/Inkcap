use std::collections::VecDeque;

use chrono::{DateTime, Local};

/// In-memory history entry. Never persisted to disk or a database.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: u64,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub captured_at: DateTime<Local>,
    pub rgba: Vec<u8>,
}

impl HistoryEntry {
    pub fn summary(&self) -> String {
        format!(
            "{}×{} · {}",
            self.width,
            self.height,
            self.captured_at.format("%H:%M:%S")
        )
    }
}

/// Bounded in-memory ring buffer storing the most recent screenshots (default 10).
#[derive(Debug)]
pub struct MemoryHistory {
    limit: usize,
    next_id: u64,
    entries: VecDeque<HistoryEntry>,
}

impl MemoryHistory {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, 20),
            next_id: 1,
            entries: VecDeque::new(),
        }
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.clamp(1, 20);
        while self.entries.len() > self.limit {
            self.entries.pop_back();
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn push(&mut self, title: impl Into<String>, width: u32, height: u32, rgba: Vec<u8>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push_front(HistoryEntry {
            id,
            title: title.into(),
            width,
            height,
            captured_at: Local::now(),
            rgba,
        });
        while self.entries.len() > self.limit {
            self.entries.pop_back();
        }
        id
    }

    pub fn iter(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.entries.iter()
    }

    pub fn get(&self, id: u64) -> Option<&HistoryEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
