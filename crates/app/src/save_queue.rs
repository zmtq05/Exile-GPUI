use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

use exile_core::{
    log::tail::FileIdentity,
    state::store::{StoreError, save_atomic_bytes},
    timer::CampaignCsv,
};
use exile_platform::file_id::identity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDone {
    pub path: PathBuf,
    pub generation: u64,
    pub result: Result<(), String>,
}

struct CsvPosition {
    identity: FileIdentity,
    len: u64,
}

struct PartialCsvWrite {
    start: CsvPosition,
    payload: Vec<u8>,
    written: usize,
    rows_len: usize,
}

impl PartialCsvWrite {
    fn can_resume(&self, file: &mut fs::File, current: &CsvPosition) -> io::Result<bool> {
        if current.identity != self.start.identity
            || current.len != self.start.len + self.written as u64
        {
            return Ok(false);
        }
        let mut bytes = vec![0; self.written];
        file.seek(SeekFrom::Start(self.start.len))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes.as_slice() == &self.payload[..self.written]
            && file.metadata()?.len() == current.len)
    }
}

/// Rewrites a whole CSV text, or returns `None` when it cannot pick its one target row.
pub(crate) type CsvEdit = Box<dyn Fn(&str) -> Option<String> + Send>;

#[derive(Default)]
struct CsvBatch {
    partial: Option<PartialCsvWrite>,
    header: String,
    rows: String,
    /// Applied in order to the file after `rows` are appended.
    edits: Vec<CsvEdit>,
}

impl CsvBatch {
    fn from_csv(csv: CampaignCsv) -> Self {
        Self {
            partial: None,
            header: csv.header,
            rows: csv.row,
            edits: Vec::new(),
        }
    }

    fn append_newer(&mut self, newer: CsvBatch) {
        debug_assert!(newer.partial.is_none());
        if self.header.is_empty() {
            self.header = newer.header;
        }
        self.rows.push_str(&newer.rows);
        self.edits.extend(newer.edits);
    }

    fn pending_write(&mut self, file: &mut fs::File) -> io::Result<PartialCsvWrite> {
        let position = CsvPosition {
            identity: identity(file)?,
            len: file.metadata()?.len(),
        };
        if let Some(partial) = &self.partial
            && !partial.can_resume(file, &position)?
        {
            self.partial = None;
        }
        if let Some(partial) = self.partial.take() {
            return Ok(partial);
        }

        let mut payload = Vec::new();
        if position.len == 0 {
            payload.extend_from_slice("\u{FEFF}".as_bytes());
            payload.extend_from_slice(self.header.as_bytes());
        } else {
            file.seek(SeekFrom::Start(position.len - 1))?;
            let mut last = [0];
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                payload.push(b'\n');
            }
        }
        Ok(PartialCsvWrite {
            start: position,
            payload,
            written: 0,
            rows_len: 0,
        })
    }
}

enum Operation {
    Write(Vec<u8>),
    AppendCsv(CsvBatch),
    Remove,
}

fn write_csv_batch(
    writer: &mut impl Write,
    mut pending: PartialCsvWrite,
    batch: &mut CsvBatch,
) -> io::Result<()> {
    pending
        .payload
        .extend_from_slice(&batch.rows.as_bytes()[pending.rows_len..]);
    pending.rows_len = batch.rows.len();

    let error = loop {
        if pending.written == pending.payload.len() {
            return Ok(());
        }
        match writer.write(&pending.payload[pending.written..]) {
            Ok(0) => {
                break io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer");
            }
            Ok(n) => pending.written += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break error,
        }
    };
    if pending.written > 0 {
        batch.partial = Some(pending);
    }
    Err(error)
}

/// `SaveDone` error when at least one edit found no single target row. Such edits are dropped, not retried.
pub(crate) const CSV_EDIT_SKIPPED: &str = "고칠 행을 하나로 찾지 못함";

/// Returns how many edits were skipped because their target row was missing or ambiguous.
fn append_csv(path: &Path, batch: &mut CsvBatch) -> io::Result<usize> {
    if batch.partial.is_some() || !batch.rows.is_empty() {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)?;
        let pending = batch.pending_write(&mut file)?;
        write_csv_batch(&mut file, pending, batch)?;
        batch.rows.clear();
    }
    if batch.edits.is_empty() {
        return Ok(0);
    }
    let mut text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut changed = false;
    let mut skipped = 0;
    for edit in &batch.edits {
        match edit(&text) {
            Some(edited) => {
                text = edited;
                changed = true;
            }
            None => {
                log::warn!(
                    "고칠 CSV 행을 하나로 찾지 못해 건너뜁니다: {}",
                    path.display()
                );
                skipped += 1;
            }
        }
    }
    if changed {
        save_atomic_bytes(path, text.as_bytes()).map_err(io::Error::other)?;
    }
    batch.edits.clear();
    Ok(skipped)
}

#[derive(Default)]
struct Pending {
    operations: HashMap<PathBuf, (u64, Operation)>,
    generations: HashMap<PathBuf, u64>,
    failed_csv: HashMap<PathBuf, CsvBatch>,
    failed_removes: HashMap<PathBuf, u64>,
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
        self.current_slot(done, epoch).is_some()
    }

    pub fn current_slot(
        &self,
        done: &SaveDone,
        epoch: impl FnOnce(u8) -> Option<u64>,
    ) -> Option<u8> {
        self.latest
            .get(&done.path)
            .and_then(|&(generation, slot, expected_epoch)| {
                (generation == done.generation && epoch(slot) == Some(expected_epoch))
                    .then_some(slot)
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
        Self::start_with_writer(done, save_atomic_bytes)
    }

    fn start_with_writer(
        done: async_channel::Sender<SaveDone>,
        mut write: impl FnMut(&Path, &[u8]) -> Result<(), StoreError> + Send + 'static,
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
                    Operation::Write(bytes) => {
                        write(&path, &bytes).map_err(|_| "파일 저장 실패".into())
                    }
                    Operation::AppendCsv(mut batch) => match append_csv(&path, &mut batch) {
                        Ok(0) => Ok(()),
                        Ok(_) => Err(CSV_EDIT_SKIPPED.into()),
                        Err(_) => {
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
                            Err("CSV 기록 실패".into())
                        }
                    },
                    Operation::Remove => match fs::remove_file(&path) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(_) => {
                            let mut pending = lock.lock().expect("save queue mutex poisoned");
                            if !pending.shutdown_retried
                                && pending.generations.get(&path) == Some(&generation)
                            {
                                pending.failed_removes.insert(path.clone(), generation);
                            }
                            Err("파일 삭제 실패".into())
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

    /// Rewrites the file after every row queued for it, including rows queued later, is appended.
    pub(crate) fn edit_csv(&self, path: PathBuf, edit: CsvEdit) {
        self.enqueue(
            path,
            Operation::AppendCsv(CsvBatch {
                edits: vec![edit],
                ..CsvBatch::default()
            }),
        );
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
                save_atomic_bytes(path, bytes)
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
        assert_eq!(failed.result, Err("CSV 기록 실패".into()));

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
    fn queued_csv_append_keeps_the_previous_map_row_and_its_line_ending() {
        use exile_core::map_tracker::{MAP_RUNS_CSV_HEADER, parse_all_map_runs_csv};

        let dir = TempDir::new();
        let path = dir.0.join("map-runs.csv");
        let first = format!("\u{feff}{MAP_RUNS_CSV_HEADER}first,MapTest,지도,80,21,0,1");
        let second = "second,MapTest,지도,80,23,0,1\n";
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        for (ending, expected) in [("\n", "\n"), ("\r\n", "\r\n"), ("", "\n"), ("\r", "\r\n")] {
            fs::write(&path, format!("{first}{ending}")).unwrap();
            queue.append_csv(
                path.clone(),
                CampaignCsv {
                    header: MAP_RUNS_CSV_HEADER.into(),
                    row: second.into(),
                },
            );
            assert!(rx.recv_blocking().unwrap().result.is_ok());
            let contents = fs::read_to_string(&path).unwrap();
            let times: Vec<_> = parse_all_map_runs_csv(&contents)
                .iter()
                .map(|run| run.elapsed_secs)
                .collect();
            assert_eq!(times, [23, 21], "line ending: {ending:?}");
            assert_eq!(contents, format!("{first}{expected}{second}"));
        }
    }

    fn replace(from: &'static str, to: &'static str) -> CsvEdit {
        Box::new(move |text| text.contains(from).then(|| text.replace(from, to)))
    }

    #[test]
    fn csv_edits_rewrite_the_file_after_queued_rows_are_appended() {
        let dir = TempDir::new();
        let path = dir.0.join("map-runs.csv");
        fs::write(&path, "\u{FEFF}date,total\nsaved,1:00\n").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused.queue.request(dir.0.join("slot.json"), Vec::new());
        paused.wait_for_write();
        paused
            .queue
            .append_csv(path.clone(), campaign_csv("queued,2:00\n"));
        paused
            .queue
            .edit_csv(path.clone(), replace("queued", "edited"));
        paused
            .queue
            .edit_csv(path.clone(), replace("saved", "fixed"));
        paused.queue.edit_csv(path.clone(), replace("missing", "x"));
        paused
            .queue
            .append_csv(path.clone(), campaign_csv("later,3:00\n"));
        drop(paused);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\nfixed,1:00\nedited,2:00\nlater,3:00\n"
        );
        let csv_results: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|done| done.path == path)
            .map(|done| done.result)
            .collect();
        assert_eq!(csv_results, [Err(CSV_EDIT_SKIPPED.into())]);
    }

    #[test]
    fn rows_queued_after_an_edit_keep_their_header_for_a_new_file() {
        let dir = TempDir::new();
        let path = dir.0.join("map-runs.csv");
        let (tx, _rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused.queue.request(dir.0.join("slot.json"), Vec::new());
        paused.wait_for_write();
        paused.queue.edit_csv(path.clone(), replace("missing", "x"));
        paused
            .queue
            .append_csv(path.clone(), campaign_csv("new,1:00\n"));
        drop(paused);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\nnew,1:00\n"
        );
    }

    #[test]
    fn csv_edit_of_a_missing_file_is_reported_without_creating_it() {
        let dir = TempDir::new();
        let path = dir.0.join("map-runs.csv");
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.edit_csv(path.clone(), replace("a", "b"));
        assert_eq!(
            rx.recv_blocking().unwrap().result,
            Err(CSV_EDIT_SKIPPED.into())
        );
        queue.shutdown();
        assert!(!path.exists());
    }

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

    #[test]
    fn csv_retry_resumes_after_writing_only_the_missing_line_ending() {
        let dir = TempDir::new();
        let path = dir.0.join("runs.csv");
        fs::write(&path, "date,total\nold,1:00").unwrap();
        let mut file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&path)
            .unwrap();
        let mut batch = CsvBatch::from_csv(campaign_csv("new,2:00\n"));
        let pending = batch.pending_write(&mut file).unwrap();
        let mut writer = ShortWriter { file, remaining: 1 };
        assert_eq!(
            write_csv_batch(&mut writer, pending, &mut batch)
                .unwrap_err()
                .kind(),
            io::ErrorKind::StorageFull,
        );
        drop(writer);
        assert_eq!(fs::read_to_string(&path).unwrap(), "date,total\nold,1:00\n");
        batch.append_newer(CsvBatch::from_csv(campaign_csv("later,3:00\n")));
        append_csv(&path, &mut batch).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "date,total\nold,1:00\nnew,2:00\nlater,3:00\n"
        );
    }

    #[test]
    fn csv_partial_utf8_write_resumes_only_when_written_bytes_match() {
        #[cfg(windows)]
        use std::os::windows::fs::OpenOptionsExt;

        enum Retry {
            Unchanged,
            #[cfg(windows)]
            ReadSharingDenied,
            Replacement,
            Rewrite,
        }
        let header = "\u{FEFF}date,total\n";
        for retry in [
            Retry::Unchanged,
            #[cfg(windows)]
            Retry::ReadSharingDenied,
            Retry::Replacement,
            Retry::Rewrite,
        ] {
            let dir = TempDir::new();
            let path = dir.0.join("runs.csv");
            fs::write(&path, header).unwrap();
            let mut file = fs::OpenOptions::new()
                .read(true)
                .append(true)
                .open(&path)
                .unwrap();
            let original_id = identity(&file).unwrap();
            let mut batch = CsvBatch::from_csv(campaign_csv("0,첫째\n"));
            let pending = batch.pending_write(&mut file).unwrap();
            let mut writer = ShortWriter {
                file,
                remaining: "0,".len() + 1,
            };
            assert!(write_csv_batch(&mut writer, pending, &mut batch).is_err());
            drop(writer);
            let damaged = fs::read(&path).unwrap();
            assert!(std::str::from_utf8(&damaged).is_err());
            let existing_row = match retry {
                Retry::Unchanged => "",
                #[cfg(windows)]
                Retry::ReadSharingDenied => {
                    let locked = fs::OpenOptions::new()
                        .append(true)
                        .share_mode(2) // FILE_SHARE_WRITE
                        .open(&path)
                        .unwrap();
                    assert!(fs::OpenOptions::new().append(true).open(&path).is_ok());
                    let verification_error =
                        exile_platform::file_id::open_shared(&path).unwrap_err();
                    let error = append_csv(&path, &mut batch).unwrap_err();
                    assert_eq!(error.raw_os_error(), verification_error.raw_os_error());
                    assert_eq!(
                        batch.partial.as_ref().unwrap().written,
                        damaged.len() - header.len()
                    );
                    drop(locked);
                    assert_eq!(fs::read(&path).unwrap(), damaged);
                    append_csv(&path, &mut batch).unwrap();
                    assert_eq!(
                        fs::read_to_string(path).unwrap(),
                        format!("{header}0,첫째\n")
                    );
                    continue;
                }
                Retry::Replacement => {
                    fs::rename(&path, dir.0.join("damaged.csv")).unwrap();
                    fs::File::create(&path).unwrap();
                    ""
                }
                Retry::Rewrite => {
                    let replacement = format!("{header}1,\n");
                    assert_eq!(replacement.len(), damaged.len());
                    fs::write(&path, replacement).unwrap();
                    assert_eq!(
                        identity(&fs::File::open(&path).unwrap()).unwrap(),
                        original_id
                    );
                    "1,\n"
                }
            };
            batch.append_newer(CsvBatch::from_csv(campaign_csv("2,둘째\n")));
            append_csv(&path, &mut batch).unwrap();
            assert_eq!(
                fs::read_to_string(path).unwrap(),
                format!("{header}{existing_row}0,첫째\n2,둘째\n")
            );
        }
    }

    #[test]
    fn csv_intervening_remove_prevents_failed_row_resurrection() {
        let mut pending = Pending::default();
        let path = PathBuf::from("runs.csv");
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
        assert_eq!(retried.result, Err("CSV 기록 실패".into()));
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
