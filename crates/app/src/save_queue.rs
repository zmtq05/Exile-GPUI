use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

use exile_core::{log::tail::FileIdentity, state::store::save_atomic_bytes, timer::CampaignCsv};
use exile_platform::file_id::identity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDone {
    pub path: PathBuf,
    pub generation: u64,
    pub result: Result<(), String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CsvPosition {
    identity: Option<FileIdentity>,
    len: u64,
}

struct PartialCsvWrite {
    position: CsvPosition,
    unwritten: Vec<u8>,
    // Rows added after this attempt follow the suffix if the same file is reopened.
    rows_len: usize,
}

#[derive(Default)]
struct CsvBatch {
    partial: Option<PartialCsvWrite>,
    header: String,
    rows: String,
}

impl CsvBatch {
    fn from_csv(csv: CampaignCsv) -> Self {
        Self {
            partial: None,
            header: csv.header,
            rows: csv.row,
        }
    }

    fn append_newer(&mut self, newer: CsvBatch) {
        debug_assert!(newer.partial.is_none());
        self.rows.push_str(&newer.rows);
    }
}

enum Operation {
    Write(Vec<u8>),
    AppendCsv(CsvBatch),
    Remove,
}

fn write_csv_batch(
    writer: &mut impl Write,
    position: CsvPosition,
    batch: &mut CsvBatch,
) -> io::Result<()> {
    let mut payload = Vec::new();
    batch.partial = batch
        .partial
        .take()
        .filter(|partial| partial.position == position);
    if let Some(partial) = &batch.partial {
        payload.extend_from_slice(&partial.unwritten);
        payload.extend_from_slice(&batch.rows.as_bytes()[partial.rows_len..]);
    } else {
        if position.len == 0 {
            payload.extend_from_slice("\u{FEFF}".as_bytes());
            payload.extend_from_slice(batch.header.as_bytes());
        }
        payload.extend_from_slice(batch.rows.as_bytes());
    }

    let mut written = 0;
    let error = loop {
        if written == payload.len() {
            return Ok(());
        }
        match writer.write(&payload[written..]) {
            Ok(0) => {
                break io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer");
            }
            Ok(n) => written += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break error,
        }
    };
    if written > 0 {
        batch.partial = Some(PartialCsvWrite {
            position: CsvPosition {
                len: position.len + written as u64,
                ..position
            },
            unwritten: payload[written..].to_vec(),
            rows_len: batch.rows.len(),
        });
    }
    Err(error)
}

fn append_csv(path: &Path, batch: &mut CsvBatch) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?;
    let position = CsvPosition {
        identity: identity(&file).ok(),
        len: file.metadata()?.len(),
    };
    write_csv_batch(&mut file, position, batch)
}

#[derive(Default)]
struct Pending {
    operations: HashMap<PathBuf, (u64, Operation)>,
    generations: HashMap<PathBuf, u64>,
    failed_csv: HashMap<PathBuf, CsvBatch>,
    failed_removes: HashMap<PathBuf, u64>,
    /// Latest generation of a superseding `Write` or `Remove` per path so an
    /// in-flight `AppendCsv` failure never resurrects rows across a reset/delete.
    csv_barrier: HashMap<PathBuf, u64>,
    stopping: bool,
    shutdown_retried: bool,
}

/// Foreground completion barrier: path/generation and slot lifetime must all match.
#[derive(Default)]
pub struct SaveTracker {
    latest: HashMap<PathBuf, (u64, u8, u64)>,
}

impl SaveTracker {
    pub fn record(&mut self, path: PathBuf, generation: u64, slot: u8, epoch: u64) {
        self.latest.insert(path, (generation, slot, epoch));
    }

    pub fn accepts(&self, done: &SaveDone, epoch: impl FnOnce(u8) -> Option<u64>) -> bool {
        self.latest
            .get(&done.path)
            .is_some_and(|&(generation, slot, expected_epoch)| {
                generation == done.generation && epoch(slot) == Some(expected_epoch)
            })
    }
}

pub struct SaveQueue {
    shared: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl SaveQueue {
    /// Pass a sender from `async_channel::unbounded()`: completion delivery must
    /// never block the worker or shutdown. One message is sent per finished operation.
    pub fn start(done: async_channel::Sender<SaveDone>) -> SaveQueue {
        Self::start_with_writer(done, |path, bytes| {
            save_atomic_bytes(path, bytes).map_err(|error| error.to_string())
        })
    }

    fn start_with_writer(
        done: async_channel::Sender<SaveDone>,
        mut write: impl FnMut(&Path, &[u8]) -> Result<(), String> + Send + 'static,
    ) -> SaveQueue {
        let shared = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let (lock, wake) = &*worker_shared;
            loop {
                let (path, (generation, operation)) = {
                    let mut pending = lock.lock().expect("save queue mutex poisoned");
                    while pending.operations.is_empty() && !pending.stopping {
                        pending = wake.wait(pending).expect("save queue mutex poisoned");
                    }
                    if pending.operations.is_empty() {
                        if pending.shutdown_retried
                            || (pending.failed_csv.is_empty() && pending.failed_removes.is_empty())
                        {
                            return;
                        }
                        pending.shutdown_retried = true;
                        let Pending {
                            operations,
                            generations,
                            failed_csv,
                            failed_removes,
                            ..
                        } = &mut *pending;
                        for (path, csv) in failed_csv.drain() {
                            let generation = generations.entry(path.clone()).or_default();
                            *generation =
                                generation.checked_add(1).expect("save generation overflow");
                            operations.insert(path, (*generation, Operation::AppendCsv(csv)));
                        }
                        for (path, generation) in failed_removes.drain() {
                            operations.insert(path, (generation, Operation::Remove));
                        }
                    }
                    let path = pending.operations.keys().next().cloned().unwrap();
                    let snapshot = pending.operations.remove(&path).unwrap();
                    (path, snapshot)
                };
                let result = match operation {
                    Operation::Write(bytes) => write(&path, &bytes),
                    Operation::AppendCsv(mut batch) => match append_csv(&path, &mut batch) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            let mut pending = lock.lock().expect("save queue mutex poisoned");
                            let superseded = pending
                                .csv_barrier
                                .get(&path)
                                .is_some_and(|&barrier| barrier > generation);
                            if !superseded {
                                match pending.operations.get_mut(&path) {
                                    Some((_, Operation::AppendCsv(newer))) => {
                                        batch.append_newer(std::mem::take(newer));
                                        *newer = batch;
                                    }
                                    Some(_) => {}
                                    None => {
                                        if let Some(mut older) = pending.failed_csv.remove(&path) {
                                            older.append_newer(batch);
                                            batch = older;
                                        }
                                        pending.failed_csv.insert(path.clone(), batch);
                                    }
                                }
                            }
                            Err(error.to_string())
                        }
                    },
                    Operation::Remove => match fs::remove_file(&path) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(error) => {
                            let mut pending = lock.lock().expect("save queue mutex poisoned");
                            if !pending.shutdown_retried
                                && pending.generations.get(&path) == Some(&generation)
                            {
                                pending.failed_removes.insert(path.clone(), generation);
                            }
                            Err(error.to_string())
                        }
                    },
                };
                let _ = done.send_blocking(SaveDone {
                    path,
                    generation,
                    result,
                });
            }
        });
        SaveQueue {
            shared,
            worker: Some(worker),
        }
    }

    /// Returns this path's monotonically increasing generation, starting at 1.
    pub fn request(&self, path: PathBuf, bytes: Vec<u8>) -> u64 {
        self.enqueue(path, Operation::Write(bytes))
    }

    pub(crate) fn append_csv(&self, path: PathBuf, csv: CampaignCsv) {
        self.enqueue(path, Operation::AppendCsv(CsvBatch::from_csv(csv)));
    }

    /// A remove supersedes a pending write and follows any in-flight operation.
    pub fn remove(&self, path: PathBuf) -> u64 {
        self.enqueue(path, Operation::Remove)
    }

    fn enqueue(&self, path: PathBuf, mut operation: Operation) -> u64 {
        let (lock, wake) = &*self.shared;
        let mut pending = lock.lock().expect("save queue mutex poisoned");
        let generation = pending.generations.entry(path.clone()).or_default();
        *generation = generation.checked_add(1).expect("save generation overflow");
        let generation = *generation;
        let stashed = pending.failed_csv.remove(&path);
        pending.failed_removes.remove(&path);
        match &mut operation {
            Operation::AppendCsv(batch) => {
                if let Some((_, Operation::AppendCsv(mut previous))) =
                    pending.operations.remove(&path)
                {
                    previous.append_newer(std::mem::take(batch));
                    *batch = previous;
                }
                if let Some(mut stashed) = stashed {
                    stashed.append_newer(std::mem::take(batch));
                    *batch = stashed;
                }
            }
            Operation::Write(_) | Operation::Remove => {
                pending.csv_barrier.insert(path.clone(), generation);
            }
        }
        pending.operations.insert(path, (generation, operation));
        wake.notify_one();
        generation
    }

    /// Flushes every remaining path's latest operation and joins the worker.
    pub fn shutdown(self) {}
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopping = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            log::error!("save queue worker panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "exile-save-barrier-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct PausedQueue {
        queue: SaveQueue,
        entered: mpsc::Receiver<()>,
        release: Option<mpsc::Sender<()>>,
    }

    impl PausedQueue {
        fn start(done: async_channel::Sender<SaveDone>) -> Self {
            let (entered_tx, entered) = mpsc::channel();
            let (release, release_rx) = mpsc::channel();
            let mut first = true;
            let queue = SaveQueue::start_with_writer(done, move |path, bytes| {
                if first {
                    first = false;
                    entered_tx.send(()).unwrap();
                    let _ = release_rx.recv();
                }
                save_atomic_bytes(path, bytes).map_err(|error| error.to_string())
            });
            Self {
                queue,
                entered,
                release: Some(release),
            }
        }

        fn wait_for_write(&self) {
            self.entered
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("worker must dequeue the first write");
        }
    }

    impl Drop for PausedQueue {
        fn drop(&mut self) {
            self.release.take();
        }
    }

    fn campaign_csv(row: &str) -> CampaignCsv {
        CampaignCsv {
            header: "date,total\n".into(),
            row: row.into(),
        }
    }

    #[test]
    fn campaign_csv_keeps_both_pending_rows_under_one_header() {
        let dir = TempDir::new();
        let path = dir.0.join("campaign-runs.csv");
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused.queue.request(dir.0.join("slot.json"), Vec::new());
        paused.wait_for_write();
        paused
            .queue
            .append_csv(path.clone(), campaign_csv("2026-01-01,1:00\n"));
        paused
            .queue
            .append_csv(path.clone(), campaign_csv("2026-01-02,2:00\n"));
        drop(paused);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n2026-01-02,2:00\n"
        );
        assert!(std::iter::from_fn(|| rx.try_recv().ok()).all(|done| done.result.is_ok()));
    }

    #[test]
    fn campaign_csv_prepends_failed_row_to_next_append() {
        let dir = TempDir::new();
        let path = dir.0.join("campaign-runs.csv");
        fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.append_csv(path.clone(), campaign_csv("2026-01-01,1:00\n"));
        let failed = rx.recv_blocking().unwrap();
        assert_eq!(failed.generation, 1);
        assert!(failed.result.is_err());

        fs::remove_dir(&path).unwrap();
        queue.append_csv(path.clone(), campaign_csv("2026-01-02,2:00\n"));
        assert_eq!(
            rx.recv_blocking().unwrap(),
            SaveDone {
                path: path.clone(),
                generation: 2,
                result: Ok(()),
            }
        );
        queue.shutdown();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n2026-01-02,2:00\n"
        );
    }

    #[test]
    fn csv_append_writes_bom_and_header_only_to_empty_file() {
        let dir = TempDir::new();
        let path = dir.0.join("campaign-runs.csv");
        let mut first = CsvBatch::from_csv(campaign_csv("2026-01-01,1:00\n"));
        append_csv(&path, &mut first).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n"
        );

        let mut second = CsvBatch::from_csv(campaign_csv("2026-01-02,2:00\n"));
        append_csv(&path, &mut second).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n2026-01-02,2:00\n"
        );
    }

    #[test]
    fn csv_partial_utf8_write_resumes_original_or_restarts_replacement() {
        struct ShortWriter {
            file: fs::File,
            remaining: usize,
        }
        impl Write for ShortWriter {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                if self.remaining == 0 {
                    return Err(io::Error::new(io::ErrorKind::StorageFull, "disk full"));
                }
                let written = self.file.write(&data[..self.remaining.min(data.len())])?;
                self.remaining -= written;
                Ok(written)
            }
            fn flush(&mut self) -> io::Result<()> {
                self.file.flush()
            }
        }

        for replace in [false, true] {
            let dir = TempDir::new();
            let path = dir.0.join("runs.csv");
            let file = fs::File::create(&path).unwrap();
            let position = CsvPosition {
                identity: Some(identity(&file).unwrap()),
                len: 0,
            };
            let mut writer = ShortWriter {
                file,
                remaining: "\u{FEFF}date,total\n".len() + 1,
            };
            let mut batch = CsvBatch::from_csv(campaign_csv("첫째,1:00\n"));
            assert!(write_csv_batch(&mut writer, position, &mut batch).is_err());
            drop(writer);
            assert!(String::from_utf8(fs::read(&path).unwrap()).is_err());
            if replace {
                fs::rename(&path, dir.0.join("damaged.csv")).unwrap();
                fs::File::create(&path).unwrap();
            }
            batch.append_newer(CsvBatch::from_csv(campaign_csv("둘째,2:00\n")));
            append_csv(&path, &mut batch).unwrap();
            assert_eq!(
                fs::read_to_string(path).unwrap(),
                "\u{FEFF}date,total\n첫째,1:00\n둘째,2:00\n"
            );
        }
    }

    #[test]
    fn csv_intervening_remove_prevents_failed_row_resurrection() {
        let mut pending = Pending::default();
        let path = PathBuf::from("runs.csv");
        // Simulate gen 1 AppendCsv in flight, then gen 2 Remove, then gen 3 AppendCsv queued.
        pending.generations.insert(path.clone(), 3);
        pending.csv_barrier.insert(path.clone(), 2);
        pending.operations.insert(
            path.clone(),
            (
                3,
                Operation::AppendCsv(CsvBatch::from_csv(campaign_csv("2026-01-02,2:00\n"))),
            ),
        );
        let failed_gen = 1;
        let superseded = pending
            .csv_barrier
            .get(&path)
            .is_some_and(|&barrier| barrier > failed_gen);
        assert!(superseded);
    }

    #[test]
    fn shutdown_flushes_failed_csv_after_path_is_available() {
        let dir = TempDir::new();
        let path = dir.0.join("campaign-runs.csv");
        fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.append_csv(path.clone(), campaign_csv("2026-01-01,1:00\n"));
        assert!(rx.recv_blocking().unwrap().result.is_err());

        fs::remove_dir(&path).unwrap();
        queue.shutdown();
        assert_eq!(
            rx.try_recv().unwrap(),
            SaveDone {
                path: path.clone(),
                generation: 2,
                result: Ok(()),
            }
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n"
        );
    }

    #[test]
    fn shutdown_reports_failure_and_exits_after_one_csv_retry() {
        let dir = TempDir::new();
        let path = dir.0.join("campaign-runs.csv");
        fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.append_csv(path.clone(), campaign_csv("2026-01-01,1:00\n"));
        assert!(rx.recv_blocking().unwrap().result.is_err());

        let (stopped_tx, stopped_rx) = mpsc::channel();
        let shutdown = thread::spawn(move || {
            queue.shutdown();
            stopped_tx.send(()).unwrap();
        });
        stopped_rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("shutdown must exit after the failed retry");
        shutdown.join().unwrap();

        let retried = rx.try_recv().unwrap();
        assert_eq!(retried.path, path);
        assert_eq!(retried.generation, 2);
        assert!(retried.result.is_err());
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }

    #[test]
    fn delete_after_inflight_write_does_not_resurrect_slot() {
        let dir = TempDir::new();
        let path = dir.0.join("slot.json");
        fs::write(&path, b"existing").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        assert_eq!(paused.queue.request(path.clone(), b"old".to_vec()), 1);
        paused.wait_for_write();
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(paused.queue.remove(path.clone()), 2);
        assert!(rx.try_recv().is_err(), "the old write is not complete");
        drop(paused);
        let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(
            completions,
            [
                SaveDone {
                    path: path.clone(),
                    generation: 1,
                    result: Ok(()),
                },
                SaveDone {
                    path: path.clone(),
                    generation: 2,
                    result: Ok(()),
                },
            ]
        );
        assert!(!path.exists());
    }

    #[test]
    fn delete_then_recreate_after_inflight_write_keeps_latest_bytes() {
        let dir = TempDir::new();
        let path = dir.0.join("slot.json");
        fs::write(&path, b"existing").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        assert_eq!(paused.queue.request(path.clone(), b"old".to_vec()), 1);
        paused.wait_for_write();
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(paused.queue.remove(path.clone()), 2);
        assert_eq!(paused.queue.request(path.clone(), b"recreated".to_vec()), 3);
        assert!(rx.try_recv().is_err(), "the old write is not complete");
        drop(paused);
        let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(
            completions,
            [
                SaveDone {
                    path: path.clone(),
                    generation: 1,
                    result: Ok(()),
                },
                SaveDone {
                    path: path.clone(),
                    generation: 3,
                    result: Ok(()),
                },
            ]
        );
        assert_eq!(fs::read(path).unwrap(), b"recreated");
    }
}
