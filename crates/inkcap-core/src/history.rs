use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use miniz_oxide::deflate::core::{compress_to_output, CompressorOxide, TDEFLFlush, TDEFLStatus};
use miniz_oxide::inflate::decompress_slice_iter_to_slice;
use miniz_oxide::DataFormat;

use crate::SceneGraph;

#[derive(Clone, Debug)]
pub struct Screenshot {
    pub rgba: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

impl Screenshot {
    pub fn new(rgba: impl Into<Arc<Vec<u8>>>, width: u32, height: u32, scale: f64) -> Self {
        Self {
            rgba: rgba.into(),
            width,
            height,
            scale,
        }
    }
}

const MAX_ENTRIES: usize = 20;
const LARGE_CAPTURE_BYTES: usize = 16 * 1024 * 1024;
const HISTORY_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone)]
enum Pixels {
    Raw(Arc<Vec<u8>>),
    Compressed { data: Arc<Vec<u8>>, raw_len: usize },
}

impl Pixels {
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Raw(data) | Self::Compressed { data, .. } => data.capacity(),
        }
    }

    fn compress(slot: &Arc<Mutex<Self>>) {
        let Self::Raw(raw) = slot.lock().unwrap().clone() else {
            return;
        };
        // Sample across the frame before allocating a second near-4K buffer
        // for noise or other data unlikely to meet the 5% saving threshold.
        if raw.len() >= LARGE_CAPTURE_BYTES {
            let sample_size = 32 * 1024;
            let incompressible =
                [0, raw.len() / 2, raw.len() - sample_size]
                    .into_iter()
                    .all(|start| {
                        let sample = &raw[start..start + sample_size];
                        miniz_oxide::deflate::compress_to_vec(sample, 1).len() >= sample_size
                    });
            if incompressible {
                return;
            }
        }
        // Stream off-lock and stop if evicted or if compression cannot save space.
        let mut encoder = CompressorOxide::default();
        encoder.set_format_and_level(DataFormat::Zlib, 1);
        // Avoid decoding a large screenshot later for a marginal saving.
        // Limit the final Vec growth so doubling cannot exceed this budget.
        let minimum_saving = if raw.len() >= LARGE_CAPTURE_BYTES {
            raw.len() / 20
        } else {
            1
        };
        let limit = raw.len().saturating_sub(minimum_saving);
        let mut data = Vec::new();
        let (status, consumed) =
            compress_to_output(&mut encoder, &raw, TDEFLFlush::Finish, |chunk| {
                let needed = data.len() + chunk.len();
                if Arc::strong_count(slot) == 1 || needed > limit {
                    return false;
                }
                if needed > data.capacity() && data.capacity() > limit / 2 {
                    data.reserve_exact(limit - data.len());
                }
                data.extend_from_slice(chunk);
                true
            });
        if status != TDEFLStatus::Done || consumed != raw.len() {
            return;
        }
        data.shrink_to_fit();
        *slot.lock().unwrap() = Self::Compressed {
            data: Arc::new(data),
            raw_len: raw.len(),
        };
    }
}

/// A single on-demand worker per history. Queued jobs never keep evicted
/// screenshots alive. A burst can only displace jobs older than the ring.
#[derive(Debug, Default)]
struct CompressionQueue {
    pending: VecDeque<(Weak<Mutex<Pixels>>, Instant)>,
    running: bool,
}

impl CompressionQueue {
    fn enqueue(queue: &Arc<Mutex<Self>>, pixels: &Arc<Mutex<Pixels>>, large: bool) {
        let mut state = queue.lock().unwrap();
        state.pending.retain(|(slot, _)| slot.strong_count() != 0);
        if state.pending.len() == MAX_ENTRIES * 2 {
            state.pending.pop_front();
        }
        // During a burst, let superseded large frames expire before the
        // worker takes a strong reference and allocates compression buffers.
        let mut ready = Instant::now();
        if large {
            ready += Duration::from_millis(120);
        }
        state.pending.push_back((Arc::downgrade(pixels), ready));
        if state.running {
            return;
        }

        let worker = Arc::clone(queue);
        state.running = thread::Builder::new()
            .name("inkcap-history".into())
            .spawn(move || Self::run(worker))
            .is_ok();
    }

    fn run(queue: Arc<Mutex<Self>>) {
        loop {
            let (job, ready) = {
                let mut state = queue.lock().unwrap();
                let Some(job) = state.pending.pop_front() else {
                    state.running = false;
                    return;
                };
                job
            };
            if let Some(delay) = ready.checked_duration_since(Instant::now()) {
                thread::sleep(delay);
            }
            if let Some(pixels) = job.upgrade() {
                Pixels::compress(&pixels);
            }
        }
    }
}

#[derive(Debug)]
struct Editable {
    pixels: Arc<Mutex<Pixels>>,
    width: u32,
    height: u32,
    scale: f64,
    scene: SceneGraph,
}

/// Cloning an entry shares its backing storage, including during compression.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: u64,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub captured_at: DateTime<Local>,
    pixels: Arc<Mutex<Pixels>>,
    editable: Option<Arc<Editable>>,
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

    /// Call on a worker with a cloned entry. Cold images decode on demand
    /// without promoting them or holding a lock during decompression.
    pub fn rgba(&self) -> Option<Arc<Vec<u8>>> {
        Self::decode(&self.pixels, self.width, self.height)
    }

    pub fn edit(&self) -> Option<(Screenshot, SceneGraph)> {
        if let Some(base) = &self.editable {
            let rgba = Self::decode(&base.pixels, base.width, base.height)?;
            return Some((
                Screenshot::new(rgba, base.width, base.height, base.scale),
                base.scene.snapshot(),
            ));
        }
        Some((
            Screenshot::new(self.rgba()?, self.width, self.height, self.scale_factor),
            SceneGraph::new(),
        ))
    }

    fn buffers(&self) -> impl Iterator<Item = &Arc<Mutex<Pixels>>> {
        std::iter::once(&self.pixels).chain(
            self.editable
                .iter()
                .map(|base| &base.pixels)
                .filter(|slot| !Arc::ptr_eq(slot, &self.pixels)),
        )
    }

    fn retained_bytes(&self) -> usize {
        let scene_bytes = self
            .editable
            .as_ref()
            .map_or(0, |base| base.scene.retained_bytes());
        self.buffers().fold(scene_bytes, |total, slot| {
            total.saturating_add(slot.lock().unwrap().retained_bytes())
        })
    }

    fn decode(slot: &Mutex<Pixels>, width: u32, height: u32) -> Option<Arc<Vec<u8>>> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let pixels = slot.lock().ok()?.clone();
        match pixels {
            Pixels::Raw(data) => (data.len() == expected).then_some(data),
            Pixels::Compressed { data, raw_len } => {
                if raw_len != expected {
                    return None;
                }
                let mut rgba = vec![0; raw_len];
                let written = decompress_slice_iter_to_slice(
                    &mut rgba,
                    std::iter::once(data.as_slice()),
                    true,
                    false,
                )
                .ok()?;
                (written == expected).then(|| Arc::new(rgba))
            }
        }
    }
}

/// Newest-first, in-memory screenshot history.
#[derive(Debug)]
pub struct MemoryHistory {
    limit: usize,
    next_id: u64,
    entries: VecDeque<HistoryEntry>,
    compressor: Arc<Mutex<CompressionQueue>>,
}

impl MemoryHistory {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, MAX_ENTRIES),
            next_id: 1,
            entries: VecDeque::new(),
            compressor: Arc::default(),
        }
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.clamp(1, MAX_ENTRIES);
        self.entries.truncate(self.limit);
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

    pub fn push(
        &mut self,
        title: impl Into<String>,
        width: u32,
        height: u32,
        rgba: impl Into<Arc<Vec<u8>>>,
    ) -> u64 {
        self.push_with_scale(title, width, height, rgba, 1.0)
    }

    pub fn push_with_scale(
        &mut self,
        title: impl Into<String>,
        width: u32,
        height: u32,
        rgba: impl Into<Arc<Vec<u8>>>,
        scale: f64,
    ) -> u64 {
        self.push_capture(title, Screenshot::new(rgba, width, height, scale), None)
    }

    /// The optional base must already have privacy masks baked into its pixels.
    /// The finished image may have different dimensions after export at 1x.
    pub fn push_capture(
        &mut self,
        title: impl Into<String>,
        image: Screenshot,
        editable: Option<(Screenshot, SceneGraph)>,
    ) -> u64 {
        let Screenshot {
            rgba,
            width,
            height,
            scale,
        } = image;
        let pixels = Arc::new(Mutex::new(Pixels::Raw(rgba.clone())));
        // Never retain recoverable pixels if a caller skipped privacy flattening.
        let editable =
            editable.filter(|(_, scene)| !scene.items().iter().any(crate::Annotation::is_privacy));
        let editable = editable.map(|(base, scene)| {
            Arc::new(Editable {
                pixels: if Arc::ptr_eq(&rgba, &base.rgba)
                    || (scene.is_empty() && width == base.width && height == base.height && rgba == base.rgba)
                {
                    pixels.clone()
                } else {
                    Arc::new(Mutex::new(Pixels::Raw(base.rgba)))
                },
                width: base.width,
                height: base.height,
                scale: base.scale,
                scene: scene.snapshot(),
            })
        });
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push_front(HistoryEntry {
            id,
            title: title.into(),
            width,
            height,
            scale_factor: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            captured_at: Local::now(),
            pixels,
            editable,
        });
        self.entries.truncate(self.limit);
        self.trim_to_budget(HISTORY_BYTES);
        self.queue_compression(LARGE_CAPTURE_BYTES);
        id
    }

    fn queue_compression(&self, large_bytes: usize) {
        // Queue a large image once, on arrival, even with a one-entry history.
        // Small images stay hot until displaced by two newer captures.
        for index in [0, 2] {
            let Some(entry) = self.entries.get(index) else {
                break;
            };
            for slot in entry.buffers() {
                let large = match &*slot.lock().unwrap() {
                    Pixels::Raw(data) => data.capacity() >= large_bytes,
                    Pixels::Compressed { .. } => continue,
                };
                let cold_index = if large { 0 } else { 2 };
                if index == cold_index {
                    CompressionQueue::enqueue(&self.compressor, slot, large);
                }
            }
        }
    }

    fn trim_to_budget(&mut self, budget: usize) {
        // Count queued images at their current size. Compression only shrinks
        // storage. Always keep the latest capture, even if oversized on its own.
        let mut retained = 0usize;
        for (index, entry) in self.entries.iter().enumerate() {
            retained = retained.saturating_add(entry.retained_bytes());
            if retained > budget {
                self.entries.truncate(index.max(1));
                break;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.entries.iter()
    }

    pub fn get(&self, id: u64) -> Option<&HistoryEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Previous moves towards older captures, next towards newer ones.
    pub fn adjacent(&self, current: Option<u64>, previous: bool) -> Option<&HistoryEntry> {
        let Some(id) = current else {
            return self.entries.front();
        };
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        self.entries.get(if previous {
            index + 1
        } else {
            index.checked_sub(1)?
        })
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.compressor.lock().unwrap().pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn editable_history_keeps_product_and_clean_scene_after_compression() {
        use crate::{Annotation, Point, StrokeSize};
        let mut history = MemoryHistory::new(4);
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Text {
            pos: Point::new(2., 4.),
            text: "测试".repeat(100),
            color: [10; 4],
            size: StrokeSize::Medium,
        });
        scene.selected_index = Some(0);
        let expected = scene.snapshot();
        let base = Screenshot::new(vec![42; 16384], 64, 64, 2.);
        let product = Screenshot::new(vec![17; 4096], 32, 32, 1.);
        let id = history.push_capture("edit", product.clone(), Some((base.clone(), scene)));
        let entry = history.get(id).unwrap();
        assert_eq!(
            entry.retained_bytes(),
            16384 + 4096 + expected.retained_bytes()
        );
        history.push("second", 1, 1, vec![0; 4]);
        history.push("third", 1, 1, vec![0; 4]);
        wait_for_worker(&history);
        let entry = history.get(id).unwrap();
        assert!(entry.retained_bytes() < 4096 + expected.retained_bytes());
        assert_eq!(entry.rgba().unwrap(), product.rgba);
        let (image, restored) = entry.edit().unwrap();
        assert_eq!((image.width, image.height, image.scale), (64, 64, 2.));
        assert_eq!(image.rgba, base.rgba);
        assert_eq!(restored.items(), expected.items());
        assert!(!restored.can_undo() && !restored.can_redo());
        assert!(restored.selected_index.is_none());
        history.trim_to_budget(entry.retained_bytes() + 7);
        assert!(history.get(id).is_none());
    }

    #[test]
    fn unflattened_privacy_falls_back_to_product_only() {
        let mut history = MemoryHistory::new(1);
        let mut scene = SceneGraph::new();
        scene.push(crate::Annotation::Solid {
            rect: crate::Rect::new(0., 0., 1., 1.),
        });
        let raw = Screenshot::new(vec![88; 4], 1, 1, 1.);
        let product = Screenshot::new(vec![0; 4], 1, 1, 1.);
        let id = history.push_capture("masked", product.clone(), Some((raw.clone(), scene)));
        assert_eq!(Arc::strong_count(&raw.rgba), 1);
        let (image, scene) = history.get(id).unwrap().edit().unwrap();
        assert_eq!(image.rgba, product.rgba);
        assert!(scene.is_empty());
    }

    #[test]
    fn navigation_uses_ids_and_stops_at_edges_and_evictions() {
        let mut history = MemoryHistory::new(2);
        let image = Screenshot::new(vec![5; 4], 1, 1, 1.);
        let old = history.push_capture("old", image.clone(), Some((image, SceneGraph::new())));
        assert_eq!(history.get(old).unwrap().retained_bytes(), 4);
        let new = history.push("new", 1, 1, vec![1; 4]);
        assert_eq!(history.adjacent(None, true).unwrap().id, new);
        assert_eq!(history.adjacent(Some(new), true).unwrap().id, old);
        assert_eq!(history.adjacent(Some(old), false).unwrap().id, new);
        assert!(history.adjacent(Some(old), true).is_none());
        assert!(history.adjacent(Some(new), false).is_none());
        history.set_limit(1);
        assert!(history.adjacent(Some(old), false).is_none());
        history.clear();
        assert!(history.adjacent(None, true).is_none());
    }

    fn wait_for_worker(history: &MemoryHistory) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while history.compressor.lock().unwrap().running {
            assert!(Instant::now() < deadline, "history compression stalled");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn cold_clone_round_trips_after_clear_and_newest_two_share_buffers() {
        let mut history = MemoryHistory::new(3);
        let rgba = Arc::new([0, 25, 255, 128, 40, 0, 17, 0].repeat(2048));
        let first = history.push_with_scale("first", 64, 64, rgba.clone(), 1.5);
        let entry = history.get(first).cloned().unwrap();
        assert!(Arc::ptr_eq(&entry.rgba().unwrap(), &rgba));
        let second = history.push("second", 64, 64, rgba.clone());
        let third = history.push("third", 64, 64, rgba.clone());
        wait_for_worker(&history);

        assert_eq!(
            history.iter().map(|e| e.id).collect::<Vec<_>>(),
            [third, second, first]
        );
        assert_eq!(entry.scale_factor, 1.5);
        assert!(entry.summary().starts_with("64×64 · "));
        assert!(entry.pixels.lock().unwrap().retained_bytes() < rgba.len());
        for hot in history.iter().take(2) {
            assert_eq!(hot.scale_factor, 1.0);
            assert!(Arc::ptr_eq(&hot.rgba().unwrap(), &rgba));
        }

        history.clear();
        assert!(history.get(first).is_none());
        let decoded = thread::spawn(move || entry.rgba()).join().unwrap().unwrap();
        assert_eq!(decoded, rgba);
    }

    #[test]
    fn latest_large_capture_round_trips_even_with_a_single_history_slot() {
        let mut history = MemoryHistory::new(1);
        let rgba = Arc::new([42, 100, 155, 255].repeat(2048 * 2048));
        let id = history.push("latest", 2048, 2048, rgba.clone());
        let entry = history.get(id).unwrap();
        assert_eq!(entry.rgba().unwrap(), rgba);
        wait_for_worker(&history);
        assert!(entry.pixels.lock().unwrap().retained_bytes() < rgba.len());
        assert_eq!(entry.rgba().unwrap(), rgba);
    }

    #[test]
    fn keeps_original_buffer_if_encoding_would_grow_it() {
        let mut history = MemoryHistory::new(3);
        let rgba = Arc::new(vec![1, 2, 3, 4]);
        let id = history.push("tiny", 1, 1, rgba.clone());
        history.push("second", 1, 1, vec![0; 4]);
        history.push("third", 1, 1, vec![0; 4]);
        wait_for_worker(&history);
        assert!(Arc::ptr_eq(
            &history.get(id).unwrap().rgba().unwrap(),
            &rgba
        ));
    }

    #[test]
    fn budget_counts_allocated_capacity_and_compressed_storage() {
        let mut history = MemoryHistory::new(10);
        let first = history.push("first", 64, 64, vec![0; 16384]);
        let second = history.push("second", 1, 1, vec![0; 4]);
        let mut oversized = Vec::with_capacity(1024);
        oversized.extend([0; 4]);
        let third = history.push("third", 1, 1, oversized);
        wait_for_worker(&history);
        history.trim_to_budget(2048);
        assert_eq!(history.len(), 3);
        history.trim_to_budget(1028);
        assert!(history.get(first).is_none());
        assert!(history.get(second).is_some());
        history.trim_to_budget(32);
        assert_eq!(history.len(), 1);
        assert!(history.get(third).is_some());
    }

    #[test]
    fn queued_jobs_are_bounded_and_do_not_pin_evicted_images() {
        let mut history = MemoryHistory::new(usize::MAX);
        // Simulate a busy worker so the burst and eviction are deterministic.
        history.compressor.lock().unwrap().running = true;
        let first = Arc::new(vec![0; 4]);
        history.push("old", 1, 1, first.clone());
        for _ in 0..MAX_ENTRIES {
            history.push("new", 1, 1, vec![0; 4]);
        }
        assert_eq!(Arc::strong_count(&first), 1);
        for _ in 0..MAX_ENTRIES {
            history.push("new", 1, 1, vec![0; 4]);
        }
        assert_eq!(history.len(), MAX_ENTRIES);
        assert!(history.compressor.lock().unwrap().pending.len() <= MAX_ENTRIES);
        history.set_limit(0);
        assert_eq!(history.len(), 1);
        history.clear();
        assert!(history.compressor.lock().unwrap().pending.is_empty());
    }

    #[test]
    fn invalid_dimensions_and_corrupt_compression_fail_cleanly() {
        let mut history = MemoryHistory::new(5);
        let id = history.push_with_scale("bad", u32::MAX, u32::MAX, vec![], f64::NAN);
        let entry = history.get(id).unwrap();
        assert_eq!(entry.scale_factor, 1.0);
        assert!(entry.rgba().is_none());
        let id = history.push("short", 1, 1, vec![0; 3]);
        let entry = history.get(id).unwrap();
        assert!(entry.rgba().is_none());
        *entry.pixels.lock().unwrap() = Pixels::Compressed {
            data: Arc::new(vec![1, 2, 3]),
            raw_len: 4,
        };
        assert!(entry.rgba().is_none());
    }
}
