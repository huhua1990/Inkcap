use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Serialize;
use tracing::warn;

use crate::{ClipboardEntry, ClipboardStoreError, Quicklink, Snippet};

type WriteResult = Result<(), ClipboardStoreError>;

#[derive(Default)]
pub(crate) struct Snapshot {
    pub callbacks: Vec<Box<dyn FnOnce(bool) + Send>>,
    pub removed_images: Vec<String>,
    pub history: Option<Arc<Vec<ClipboardEntry>>>,
    pub snippets: Option<Arc<Vec<Snippet>>>,
    pub quicklinks: Option<Arc<Vec<Quicklink>>>,
}

impl Snapshot {
    fn merge(&mut self, newer: Self) {
        self.callbacks.extend(newer.callbacks);
        self.removed_images.extend(newer.removed_images);
        self.history = newer.history.or(self.history.take());
        self.snippets = newer.snippets.or(self.snippets.take());
        self.quicklinks = newer.quicklinks.or(self.quicklinks.take());
    }

    // A failure in one index must not prevent the others from being saved.
    // Only failed indexes survive for the retry.
    fn write(&mut self, root: &Path) -> WriteResult {
        let history = write_index(root, "history.json", &mut self.history, true);
        // Keep files recoverable until both indexes have stopped referencing them.
        if history.is_ok() {
            for id in self.removed_images.drain(..) {
                if id.contains(['/', '\\', ':']) {
                    continue;
                }
                for (dir, ext) in [("blobs", "png"), ("thumbs", "jpg")] {
                    let path = root.join(dir).join(format!("{id}.{ext}"));
                    if let Err(e) = fs::remove_file(&path) {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            warn!("Clipboard cleanup deferred to next startup: {e}");
                        }
                    }
                }
            }
        }
        let snippets = write_index(root, "snippets.json", &mut self.snippets, false);
        let quicklinks = write_index(root, "quicklinks.json", &mut self.quicklinks, false);
        history.and(snippets).and(quicklinks)
    }
}

#[derive(Default)]
struct Pending {
    snapshot: Snapshot,
    scheduled: bool,
    barrier: Option<mpsc::Sender<WriteResult>>,
    stopping: bool,
}

// One active snapshot and one replaceable slot. The writer owns all file
// operations, including barriers, so a clear cannot race an earlier rename.
pub(crate) struct IndexWriter {
    queue: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl IndexWriter {
    pub fn start(root: PathBuf) -> std::io::Result<Self> {
        let queue = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let shared = queue.clone();
        let worker = thread::Builder::new()
            .name("clipboard-index".into())
            .spawn(move || run(&root, &shared))?;
        Ok(Self {
            queue,
            worker: Some(worker),
        })
    }

    pub fn submit(&mut self, snapshot: Snapshot, wait: bool) -> WriteResult {
        let (lock, wake) = &*self.queue;
        let mut pending = lock.lock().unwrap();
        pending.snapshot.merge(snapshot);
        pending.scheduled = true;
        // Only a synchronous flush can install a barrier. It borrows the
        // store exclusively until the worker acknowledges this batch.
        let receipt = wait.then(|| {
            let (tx, rx) = mpsc::channel();
            pending.barrier = Some(tx);
            rx
        });
        drop(pending);
        wake.notify_one();
        if let Some(receipt) = receipt {
            return receipt
                .recv()
                .map_err(|_| std::io::Error::other("clipboard writer stopped"))?;
        }
        Ok(())
    }
}

impl Drop for IndexWriter {
    fn drop(&mut self) {
        let (lock, wake) = &*self.queue;
        lock.lock().unwrap().stopping = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(root: &Path, (lock, wake): &(Mutex<Pending>, Condvar)) {
    let mut snapshot = Snapshot::default();
    let mut retry = false;
    loop {
        let pending = lock.lock().unwrap();
        let idle = |p: &mut Pending| !p.scheduled && !p.stopping;
        let mut pending = if retry {
            wake.wait_timeout_while(pending, Duration::from_secs(1), idle)
                .unwrap()
                .0
        } else {
            wake.wait_while(pending, idle).unwrap()
        };
        let batch = std::mem::take(&mut *pending);
        drop(pending);

        snapshot.merge(batch.snapshot);
        let result = snapshot.write(root);
        if let Err(e) = &result {
            if !retry || batch.stopping {
                warn!("Failed to save clipboard indexes: {e}");
            }
        }
        retry = result.is_err();
        for callback in snapshot.callbacks.drain(..) {
            callback(result.is_ok());
        }
        if let Some(barrier) = batch.barrier {
            let _ = barrier.send(result);
        }
        if batch.stopping {
            return;
        }
    }
}

fn write_index<T: Serialize>(
    root: &Path,
    name: &str,
    snapshot: &mut Option<Arc<Vec<T>>>,
    mirror: bool,
) -> WriteResult {
    let Some(entries) = snapshot.as_deref() else {
        return Ok(());
    };
    let path = root.join(name);
    write_atomic(&path, |tmp| {
        let mut out = BufWriter::with_capacity(64 * 1024, fs::File::create(tmp)?);
        serde_json::to_writer(&mut out, entries)?;
        out.flush()?;
        Ok(())
    })?;
    if mirror {
        let backup = root.join("history.json.bak");
        if let Err(e) = write_atomic(&backup, |tmp| {
            fs::copy(&path, tmp)?;
            Ok(())
        }) {
            // Never recover an older snapshot after a successful clear.
            let _ = fs::remove_file(backup);
            return Err(e);
        }
    }
    *snapshot = None;
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, write: impl FnOnce(&Path) -> WriteResult) -> WriteResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(".tmp");
    let tmp = PathBuf::from(temp_name);
    if let Err(e) = write(&tmp).and_then(|_| fs::rename(&tmp, path).map_err(Into::into)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}
