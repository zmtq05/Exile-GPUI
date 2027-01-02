use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

use exile_core::{
    log::tail::FileIdentity,
    map_tracker::{
        MAP_RUNS_CSV_HEADER, MapRunChanges, MapRunKey, apply_map_run_notes, map_run_row,
        parse_all_map_runs_csv,
    },
    notepad::NotepadStore,
    state::store::{
        ConditionalSave, StoreError, recover_backup_if_missing, save_atomic_bytes,
        save_atomic_if_matches,
    },
    timer::CampaignCsv,
};
use exile_platform::file_id::identity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    Slot { id: u8, epoch: u64 },
    AppState,
    MapPresets,
    BetrayalPresets,
    Notes,
    Stock,
    StashConfig,
    Safety,
    MapRuns,
    CampaignRuns,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDone {
    pub target: SaveTarget,
    pub path: PathBuf,
    pub generation: u64,
    pub result: Result<(), String>,
}

struct CsvPosition {
    identity: FileIdentity,
    len: u64,
}

impl CsvPosition {
    fn read(file: &fs::File) -> io::Result<Self> {
        Ok(Self {
            identity: identity(file)?,
            len: file.metadata()?.len(),
        })
    }
}

struct PartialCsvWrite {
    start: CsvPosition,
    payload: Vec<u8>,
    written: usize,
    rows_len: usize,
}

impl PartialCsvWrite {
    fn matches_prefix(&self, file: &mut fs::File, current: &CsvPosition) -> io::Result<bool> {
        if current.identity != self.start.identity
            || current.len < self.start.len + self.written as u64
        {
            return Ok(false);
        }
        let mut bytes = vec![0; self.written];
        file.seek(SeekFrom::Start(self.start.len))?;
        file.read_exact(&mut bytes)?;
        if file.metadata()?.len() != current.len {
            return Err(io::Error::other("확인 중 CSV 파일 크기가 변경되었습니다"));
        }
        Ok(bytes.as_slice() == &self.payload[..self.written])
    }

    fn complete_rows_len(&self) -> usize {
        let start = self.payload.len() - self.rows_len;
        self.payload[start..self.written.max(start)]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1)
    }
}

#[derive(Default)]
struct CsvBatch {
    partial: Option<Box<PartialCsvWrite>>,
    header: String,
    rows: String,
    maps: MapRunChanges,
    // 이 묶음에 이미 들어 있던 판을 나중에 고친 경우에만 복구 행에 메모를 붙인다.
    pending_edits: HashSet<MapRunKey>,
    skipped_edits: usize,
}

impl CsvBatch {
    fn from_csv(csv: CampaignCsv) -> Self {
        Self {
            header: csv.header,
            rows: csv.row,
            ..Self::default()
        }
    }

    fn append_newer(&mut self, newer: CsvBatch) {
        debug_assert!(newer.partial.is_none());
        if self.header.is_empty() {
            self.header = newer.header;
        }
        if !newer.maps.notes.is_empty() {
            let pending = parse_all_map_runs_csv(&self.rows);
            for run in pending.iter().chain(&self.maps.finished) {
                let key = run.key();
                if newer.maps.notes.contains_key(&key) {
                    self.pending_edits.insert(key);
                }
            }
        }
        self.pending_edits.extend(newer.pending_edits);
        self.rows.push_str(&newer.rows);
        self.maps.finished.extend(newer.maps.finished);
        self.maps.notes.extend(newer.maps.notes);
        self.skipped_edits += newer.skipped_edits;
    }

    fn materialize_map_rows(&mut self) {
        if !self.maps.finished.is_empty() {
            self.header = MAP_RUNS_CSV_HEADER.to_owned();
            for run in self.maps.finished.drain(..) {
                self.rows.push_str(&map_run_row(&run));
            }
        }
    }

    fn discard_written_rows(&mut self, len: usize) {
        // 이미 쓴 판의 수정은 같은 키를 가진 다음 판으로 옮기지 않는다.
        if !self.pending_edits.is_empty() {
            for run in parse_all_map_runs_csv(&self.rows[..len]) {
                self.pending_edits.remove(&run.into_key());
            }
        }
        self.rows.drain(..len);
    }

    fn new_file_header(&self) -> Vec<u8> {
        let bom = "\u{FEFF}".as_bytes();
        let mut bytes = Vec::with_capacity(bom.len() + self.header.len() + self.rows.len());
        bytes.extend_from_slice(bom);
        bytes.extend_from_slice(self.header.as_bytes());
        bytes
    }

    fn pending_write(&mut self, file: &mut fs::File) -> io::Result<PartialCsvWrite> {
        let position = CsvPosition::read(file)?;
        if let Some(partial) = &self.partial {
            if partial.matches_prefix(file, &position)? {
                if position.len == partial.start.len + partial.written as u64 {
                    return self
                        .partial
                        .take()
                        .map(|partial| *partial)
                        .ok_or_else(|| io::Error::other("CSV 부분 쓰기 정보가 없습니다"));
                }
                // 다른 행이 뒤에 붙었으면 반 줄부터 이어 쓸 수 없다.
                self.discard_written_rows(partial.complete_rows_len());
            }
            self.partial = None;
        }

        let payload = if position.len == 0 {
            self.new_file_header()
        } else {
            file.seek(SeekFrom::Start(position.len - 1))?;
            let mut last = [0];
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                vec![b'\n']
            } else {
                Vec::new()
            }
        };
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
    Notepad(NotepadStore),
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
        batch.partial = Some(Box::new(pending));
    }
    Err(error)
}

/// `SaveDone` error when at least one edit found no single target row. Such edits are dropped, not retried.
pub(crate) const CSV_EDIT_SKIPPED: &str = "고칠 행을 하나로 찾지 못함";

/// Returns how many edits were skipped because their target row was missing or ambiguous.
fn append_csv(path: &Path, batch: &mut CsvBatch) -> io::Result<usize> {
    batch.materialize_map_rows();
    recover_backup_if_missing(path)?;
    if batch.partial.is_some() || !batch.rows.is_empty() {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)?;
        let pending = batch.pending_write(&mut file)?;
        write_csv_batch(&mut file, pending, batch)?;
        batch.rows.clear();
        batch.pending_edits.clear();
    }
    if batch.maps.notes.is_empty() {
        return Ok(0);
    }
    let original = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    save_map_notes(path, batch, &original)
}

fn save_recovery(path: &Path, name: &str, extension: &str, bytes: &[u8]) -> bool {
    let Some(recovery) = (1..=u64::MAX)
        .map(|n| path.with_file_name(format!("{name}-recovery-{n}.{extension}")))
        .find(|recovery| !recovery.exists())
    else {
        log::error!("{name} 복구 파일 이름을 정할 수 없습니다");
        return false;
    };
    if save_atomic_bytes(&recovery, bytes).is_err() {
        log::error!("{name} 복구 파일을 저장하지 못했습니다");
        return false;
    }
    true
}

fn save_csv_recovery(path: &Path, mut batch: CsvBatch) -> serde_json::Result<()> {
    batch.materialize_map_rows();
    if let Some(partial) = &batch.partial
        && let Ok(mut file) = fs::File::open(path)
        && let Ok(position) = CsvPosition::read(&file)
        && partial
            .matches_prefix(&mut file, &position)
            .unwrap_or(false)
    {
        batch.discard_written_rows(partial.complete_rows_len());
    }
    if !batch.rows.is_empty() {
        let mut csv = batch.new_file_header();
        csv.extend_from_slice(batch.rows.as_bytes());
        if batch.header != MAP_RUNS_CSV_HEADER {
            save_recovery(path, "campaign-runs", "csv", &csv);
            return Ok(());
        }
        let mut pending: HashMap<_, _> = batch
            .maps
            .notes
            .iter()
            .filter(|(key, _)| batch.pending_edits.contains(*key))
            .map(|(key, note)| (key.clone(), note.clone()))
            .collect();
        let csv = apply_map_run_notes(&csv, &mut pending).unwrap_or(csv);
        if save_recovery(path, "map-runs", "csv", &csv) {
            batch.maps.notes.retain(|key, _| !pending.contains_key(key));
        }
    }
    if !batch.maps.notes.is_empty() {
        let notes: Vec<_> = batch
            .maps
            .notes
            .into_iter()
            .map(|(key, note)| {
                serde_json::json!({
                    "started_at": key.started_at, "area_id": key.area_id, "note": note
                })
            })
            .collect();
        save_recovery(
            path,
            "map-notes",
            "json",
            &serde_json::to_vec_pretty(&notes)?,
        );
    }
    Ok(())
}

fn save_map_notes(path: &Path, batch: &mut CsvBatch, original: &[u8]) -> io::Result<usize> {
    let notes = &mut batch.maps.notes;
    let requested = notes.len();
    let updated = apply_map_run_notes(original, notes);
    batch.skipped_edits += requested - notes.len();
    if let Some(bytes) = updated
        && save_atomic_if_matches(path, Some(original), &bytes).map_err(io::Error::other)?
            == ConditionalSave::Stale
    {
        return Err(io::Error::other(
            "메모를 고치는 동안 CSV 파일이 변경되었습니다",
        ));
    }
    notes.clear();
    Ok(std::mem::take(&mut batch.skipped_edits))
}

/// 한 경로의 대기 작업을 바꿔도 채널에서 이미 받은 순서는 유지한다.
#[derive(Default)]
struct Pending {
    generation: u64,
    operation: Option<(SaveTarget, Operation)>,
    // 다음 추가 요청이 앞선 덮어쓰기나 삭제를 대체해도 그 이전의 실패한 행은 버린다.
    discard_retry: bool,
}

impl Operation {
    fn followed_by(self, newer: Self) -> Self {
        match (self, newer) {
            (Self::AppendCsv(mut earlier), Self::AppendCsv(later)) => {
                earlier.append_newer(later);
                Self::AppendCsv(earlier)
            }
            (Self::AppendCsv(_) | Self::Write(_) | Self::Notepad(_) | Self::Remove, newer) => newer,
        }
    }
}

/// Foreground completion barrier: path/generation and slot lifetime must all match.
#[derive(Default)]
pub struct SaveTracker {
    latest: HashMap<PathBuf, (u64, SaveTarget)>,
}

impl SaveTracker {
    pub fn record(&mut self, path: PathBuf, generation: u64, target: SaveTarget) {
        self.latest.insert(path, (generation, target));
    }

    pub fn accepts(&self, done: &SaveDone, epoch: impl FnOnce(u8) -> Option<u64>) -> bool {
        self.current_slot(done, epoch).is_some()
    }

    pub fn current_slot(
        &self,
        done: &SaveDone,
        epoch: impl FnOnce(u8) -> Option<u64>,
    ) -> Option<u8> {
        let SaveTarget::Slot {
            id,
            epoch: expected,
        } = done.target
        else {
            return None;
        };
        (self.latest.get(&done.path) == Some(&(done.generation, done.target))
            && epoch(id) == Some(expected))
        .then_some(id)
    }
}

pub struct SaveQueue {
    pending: Arc<Mutex<HashMap<PathBuf, Pending>>>,
    ready: async_channel::Sender<PathBuf>,
    done: async_channel::Sender<SaveDone>,
    worker: Option<JoinHandle<()>>,
}

impl SaveQueue {
    /// 완료 채널은 종료 중에도 작업자가 기다리지 않도록 unbounded를 쓴다.
    pub fn start(done: async_channel::Sender<SaveDone>) -> SaveQueue {
        Self::start_with_writer(done, save_atomic_bytes)
    }

    fn start_with_writer(
        done: async_channel::Sender<SaveDone>,
        mut write: impl FnMut(&Path, &[u8]) -> Result<(), StoreError> + Send + 'static,
    ) -> SaveQueue {
        let pending = Arc::new(Mutex::new(HashMap::<PathBuf, Pending>::new()));
        let files = Arc::clone(&pending);
        let (ready, paths) = async_channel::unbounded::<PathBuf>();
        let completion = done.clone();
        let worker = thread::spawn(move || {
            let mut save = |path: &Path, generation, target, mut operation: Operation| {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if let Operation::Notepad(notes) = &operation {
                        operation = Operation::Write(notes.to_file_bytes());
                    }
                    match &mut operation {
                        Operation::Write(bytes) => match write(path, bytes) {
                            Ok(()) => (Ok(()), false),
                            Err(_) => (Err("파일 저장 실패".into()), true),
                        },
                        Operation::Notepad(_) => (Ok(()), false),
                        Operation::AppendCsv(batch) => match append_csv(path, batch) {
                            Ok(0) => (Ok(()), false),
                            Ok(_) => (Err(CSV_EDIT_SKIPPED.into()), false),
                            Err(_) => (Err("CSV 기록 실패".into()), true),
                        },
                        Operation::Remove => match fs::remove_file(path) {
                            Ok(()) => (Ok(()), false),
                            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                                (Ok(()), false)
                            }
                            Err(_) => (Err("파일 삭제 실패".into()), true),
                        },
                    }
                }));
                let (result, retry) = match outcome {
                    Ok((result, true)) => (result, Some(operation)),
                    Ok((result, false)) => (result, None),
                    Err(_) => {
                        log::error!("저장 작업 중 패닉이 발생했습니다");
                        (
                            Err("저장 작업 중 오류가 발생했습니다".into()),
                            Some(operation),
                        )
                    }
                };
                let _ = done.send_blocking(SaveDone {
                    target,
                    path: path.to_owned(),
                    generation,
                    result,
                });
                retry
            };

            // 실패한 작업은 이 스레드만 소유한다. 같은 경로에 새 요청이 오거나 종료할 때 다시 시도한다.
            let mut failed = HashMap::<PathBuf, (u64, SaveTarget, Operation)>::new();
            while let Ok(path) = paths.recv_blocking() {
                let (generation, (target, mut operation), discard_retry) = {
                    let mut files = files
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let Some(entry) = files.get_mut(&path) else {
                        log::error!("저장 대기 경로가 없습니다");
                        continue;
                    };
                    let Some(operation) = entry.operation.take() else {
                        log::error!("저장할 작업이 없습니다");
                        continue;
                    };
                    (
                        entry.generation,
                        operation,
                        std::mem::take(&mut entry.discard_retry),
                    )
                };
                if let Some((_, _, previous)) = failed.remove(&path)
                    && !discard_retry
                {
                    operation = previous.followed_by(operation);
                }
                if let Some(retry) = save(&path, generation, target, operation) {
                    failed.insert(path, (generation, target, retry));
                }
            }
            for (path, (generation, target, operation)) in failed {
                if let Some(Operation::AppendCsv(batch)) =
                    save(&path, generation, target, operation)
                    && let Err(error) = save_csv_recovery(&path, batch)
                {
                    log::error!("지도 메모 복구 파일 직렬화 실패: {error}");
                }
            }
        });
        SaveQueue {
            pending,
            ready,
            done: completion,
            worker: Some(worker),
        }
    }

    /// Returns this path's monotonically increasing generation, starting at 1.
    pub fn write(&self, target: SaveTarget, path: PathBuf, bytes: Vec<u8>) -> u64 {
        self.enqueue(target, path, Operation::Write(bytes))
    }

    pub(crate) fn save_notepad(&self, path: PathBuf, notes: NotepadStore) -> u64 {
        self.enqueue(SaveTarget::Notes, path, Operation::Notepad(notes))
    }

    pub(crate) fn append_csv(&self, path: PathBuf, csv: CampaignCsv) {
        self.enqueue(
            SaveTarget::CampaignRuns,
            path,
            Operation::AppendCsv(CsvBatch::from_csv(csv)),
        );
    }

    pub(crate) fn save_map_runs(&self, path: &Path, maps: MapRunChanges) {
        if !maps.finished.is_empty() || !maps.notes.is_empty() {
            self.enqueue(
                SaveTarget::MapRuns,
                path.to_owned(),
                Operation::AppendCsv(CsvBatch {
                    maps,
                    ..CsvBatch::default()
                }),
            );
        }
    }

    /// A remove supersedes a pending write and follows any in-flight operation.
    pub fn remove(&self, target: SaveTarget, path: PathBuf) -> u64 {
        self.enqueue(target, path, Operation::Remove)
    }

    fn enqueue(&self, target: SaveTarget, path: PathBuf, operation: Operation) -> u64 {
        let mut files = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = files.entry(path.clone()).or_default();
        entry.generation = entry.generation.wrapping_add(1);
        entry.discard_retry |= !matches!(operation, Operation::AppendCsv(_));
        let previous = entry.operation.take();
        let queued = previous.is_some();
        let operation = match previous {
            Some((_, previous)) => previous.followed_by(operation),
            None => operation,
        };
        entry.operation = Some((target, operation));
        if self.ready.is_closed() || (!queued && self.ready.try_send(path.clone()).is_err()) {
            log::error!("저장 작업자가 중단됐습니다");
            let _ = self.done.try_send(SaveDone {
                path,
                generation: entry.generation,
                target,
                result: Err("저장 작업자가 중단됐습니다".into()),
            });
        }
        entry.generation
    }

    /// Flushes every remaining path's latest operation and joins the worker.
    pub fn shutdown(self) {}
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        self.ready.close();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            log::error!("save queue worker panicked");
        }
        let mut files = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (path, entry) in files.iter_mut() {
            if let Some((_, operation)) = entry.operation.take() {
                log::error!("저장하지 못한 작업을 종료 시 직접 처리합니다");
                match operation {
                    Operation::Write(bytes) => {
                        if save_atomic_bytes(path, &bytes).is_err() {
                            log::error!("종료 시 남은 파일 저장에 실패했습니다");
                        }
                    }
                    Operation::Notepad(notes) => {
                        if save_atomic_bytes(path, &notes.into_file_bytes()).is_err() {
                            log::error!("종료 시 남은 메모 저장에 실패했습니다");
                        }
                    }
                    Operation::Remove => {
                        if let Err(error) = fs::remove_file(path)
                            && error.kind() != io::ErrorKind::NotFound
                        {
                            log::error!("종료 시 남은 파일 삭제에 실패했습니다");
                        }
                    }
                    Operation::AppendCsv(mut batch) => {
                        if append_csv(path, &mut batch).is_err()
                            && let Err(error) = save_csv_recovery(path, batch)
                        {
                            log::error!("지도 메모 복구 파일 직렬화 실패: {error}");
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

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

    #[test]
    fn pending_paths_keep_their_turn_when_a_snapshot_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused
            .queue
            .write(SaveTarget::AppState, dir.path().join("busy"), vec![]);
        paused.wait_for_write();
        let paths = (0..12)
            .map(|i| dir.path().join(i.to_string()))
            .collect::<Vec<_>>();
        for path in &paths {
            paused
                .queue
                .write(SaveTarget::AppState, path.clone(), vec![1]);
        }
        for path in paths.iter().rev() {
            paused
                .queue
                .write(SaveTarget::AppState, path.clone(), vec![2]);
        }
        drop(paused);
        let written = std::iter::from_fn(|| rx.try_recv().ok())
            .skip(1)
            .map(|done| {
                assert_eq!(done.result, Ok(()));
                assert_eq!(done.generation, 2);
                assert_eq!(fs::read(&done.path).unwrap(), [2]);
                done.path
            })
            .collect::<Vec<_>>();
        assert_eq!(written, paths);
    }

    fn campaign_csv(row: &str) -> CampaignCsv {
        CampaignCsv {
            header: "date,total\n".into(),
            row: row.into(),
        }
    }

    #[test]
    fn stopped_worker_reports_each_generation_and_flushes_or_recovers_pending_work() {
        let dir = tempfile::tempdir().unwrap();
        let blocked_campaign = dir.path().join("campaign-dir");
        fs::create_dir(&blocked_campaign).unwrap();
        let blocked_maps = dir.path().join("maps-dir");
        fs::create_dir(&blocked_maps).unwrap();
        let slot_path = dir.path().join("slot.json");
        let remove_path = dir.path().join("old.json");
        fs::write(&remove_path, b"old").unwrap();

        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.ready.close();
        for n in 1..=2 {
            queue.append_csv(
                blocked_campaign.clone(),
                campaign_csv(&format!("day,{n}\n")),
            );
            let done = rx.try_recv().unwrap();
            assert_eq!(done.generation, n);
            assert!(done.result.is_err());
        }
        let record = map_record("2026-01-01T00:00:00Z");
        queue.save_map_runs(
            &blocked_maps,
            MapRunChanges {
                finished: vec![record.clone()],
                notes: HashMap::new(),
            },
        );
        assert!(rx.try_recv().unwrap().result.is_err());
        queue.write(SaveTarget::AppState, slot_path.clone(), b"{}\n".to_vec());
        assert!(rx.try_recv().unwrap().result.is_err());
        queue.remove(SaveTarget::Slot { id: 1, epoch: 1 }, remove_path.clone());
        assert!(rx.try_recv().unwrap().result.is_err());
        queue.shutdown();

        assert_eq!(
            fs::read_to_string(dir.path().join("campaign-runs-recovery-1.csv")).unwrap(),
            "\u{FEFF}date,total\nday,1\nday,2\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("map-runs-recovery-1.csv")).unwrap(),
            format!("\u{FEFF}{MAP_RUNS_CSV_HEADER}{}", map_run_row(&record))
        );
        assert_eq!(fs::read(&slot_path).unwrap(), b"{}\n");
        assert!(!remove_path.exists());
    }

    #[test]
    fn worker_survives_a_panicking_write_and_retries_on_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("panic.json");
        let good = dir.path().join("ok.json");
        let (tx, rx) = async_channel::unbounded();
        let bad_path = bad.clone();
        let mut panicked_once = false;
        let queue = SaveQueue::start_with_writer(tx, move |path, bytes| {
            if path == bad_path && !panicked_once {
                panicked_once = true;
                panic!("simulated write panic");
            }
            save_atomic_bytes(path, bytes)
        });
        let first_gen = queue.write(SaveTarget::AppState, bad.clone(), b"retried\n".to_vec());
        let first = rx.recv_blocking().unwrap();
        assert_eq!(first.generation, first_gen);
        assert!(first.result.is_err());

        let second_gen = queue.write(SaveTarget::AppState, good.clone(), b"ok\n".to_vec());
        let second = rx.recv_blocking().unwrap();
        assert_eq!(second.generation, second_gen);
        assert!(second.result.is_ok());

        queue.shutdown();
        let retry = rx.recv_blocking().unwrap();
        assert_eq!(retry.path, bad);
        assert_eq!(retry.generation, first_gen);
        assert!(retry.result.is_ok());
        assert_eq!(fs::read(&bad).unwrap(), b"retried\n");
        assert_eq!(fs::read(&good).unwrap(), b"ok\n");
    }

    #[test]
    fn campaign_csv_keeps_both_pending_rows_under_one_header() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused.queue.write(
            SaveTarget::AppState,
            dir.path().join("slot.json"),
            Vec::new(),
        );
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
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
                target: SaveTarget::CampaignRuns,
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
    fn recovered_campaign_matches_a_fresh_csv() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
        let batch = || CsvBatch::from_csv(campaign_csv("첫날,1:00\n"));
        save_csv_recovery(&path, batch()).unwrap();
        append_csv(&path, &mut batch()).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(dir.path().join("campaign-runs-recovery-1.csv")).unwrap()
        );
    }

    #[test]
    fn csv_append_writes_bom_and_header_only_to_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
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

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let first = format!("\u{feff}{MAP_RUNS_CSV_HEADER}first,MapTest,지도,80,21,0,1,,");
        let second = "second,MapTest,지도,80,23,0,1,,\n";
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

    fn map_changes(stamp: &str, note: &str) -> MapRunChanges {
        use exile_core::map_tracker::MapRunKey;
        let key = MapRunKey {
            started_at: stamp.into(),
            area_id: "MapX".into(),
        };
        MapRunChanges {
            notes: HashMap::from([(key, note.into())]),
            ..MapRunChanges::default()
        }
    }

    fn map_record(stamp: &str) -> exile_core::map_tracker::MapRunRecord {
        exile_core::map_tracker::MapRunRecord {
            started_at: stamp.into(),
            area_id: "MapX".into(),
            name: "지도".into(),
            level: 80,
            elapsed_secs: 10,
            deaths: 0,
            portals: 1,
            mechanics: vec![],
            note: String::new(),
        }
    }

    #[test]
    fn map_note_edit_preserves_invalid_utf8_in_an_unrelated_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let csv = |note: &str| {
            let mut bytes = format!("\u{feff}{MAP_RUNS_CSV_HEADER}").into_bytes();
            bytes.extend_from_slice(b"other,MapY,\xff,80,12,0,1,,\r\n");
            bytes.extend_from_slice(format!("saved,MapX,지도,80,10,0,1,,{note}\r\n").as_bytes());
            bytes.extend_from_slice(b"\"cut\",\"MapY\",\"\xec");
            bytes
        };
        fs::write(&path, csv("old")).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.save_map_runs(&path, map_changes("saved", "새, \"메모\""));
        assert_eq!(rx.recv_blocking().unwrap().result, Ok(()));
        queue.shutdown();
        assert_eq!(fs::read(&path).unwrap(), csv("\"새, \"\"메모\"\"\""));
    }

    #[test]
    fn csv_edits_rewrite_the_file_after_queued_rows_are_appended() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let first = "saved,MapX,지도,80,10,0,1,,\n";
        fs::write(&path, first).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused
            .queue
            .write(SaveTarget::AppState, dir.path().join("busy"), vec![]);
        paused.wait_for_write();
        let mut changes = map_changes("saved", "첫 번째 수정");
        changes.finished.push(map_record("queued"));
        paused.queue.save_map_runs(&path, changes);
        paused
            .queue
            .save_map_runs(&path, map_changes("queued", "방금 추가"));
        paused
            .queue
            .save_map_runs(&path, map_changes("saved", "최종"));
        let mut changes = map_changes("missing", "건너뜀");
        changes.finished.push(map_record("later"));
        paused.queue.save_map_runs(&path, changes);
        drop(paused);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            concat!(
                "saved,MapX,지도,80,10,0,1,,\"최종\"\n",
                "\"queued\",\"MapX\",\"지도\",80,10,0,1,\"\",\"방금 추가\"\n",
                "\"later\",\"MapX\",\"지도\",80,10,0,1,\"\",\"\"\n"
            )
        );
        let csv_results: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|done| done.path == path)
            .map(|done| done.result)
            .collect();
        assert_eq!(csv_results, [Err(CSV_EDIT_SKIPPED.into())]);
    }

    #[test]
    fn rows_queued_after_an_edit_keep_their_header_for_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (tx, _rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused
            .queue
            .write(SaveTarget::AppState, dir.path().join("busy"), vec![]);
        paused.wait_for_write();
        paused
            .queue
            .save_map_runs(&path, map_changes("missing", "무시"));
        let mut changes = MapRunChanges::default();
        changes.finished.push(map_record("new"));
        paused.queue.save_map_runs(&path, changes);
        drop(paused);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("\u{FEFF}{MAP_RUNS_CSV_HEADER}\"new\",\"MapX\",\"지도\",80,10,0,1,\"\",\"\"\n")
        );
    }

    #[test]
    fn a_concurrent_append_survives_the_note_rewrite_and_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let mut batch = CsvBatch::default();
        batch.maps.finished.push(map_record("first"));
        append_csv(&path, &mut batch).unwrap();
        let original = fs::read_to_string(&path).unwrap();
        let external = "external,MapX,지도,80,20,0,1,,\n";
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(external.as_bytes())
            .unwrap();
        batch.maps = map_changes("first", "수정");
        assert!(save_map_notes(&path, &mut batch, original.as_bytes()).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{original}{external}")
        );
        batch.maps.finished.push(map_record("last"));
        assert_eq!(append_csv(&path, &mut batch).unwrap(), 0);
        let first = original.replace(",\"\",\"\"\n", ",\"\",\"수정\"\n");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{first}{external}{}", map_run_row(&map_record("last")))
        );
    }

    #[test]
    fn a_skipped_note_cannot_target_a_row_that_arrives_before_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let original = "first,MapX,X,80,10,0,1,,\n";
        let later = "later,MapX,X,80,20,0,1,,\n";
        let mut batch = CsvBatch {
            maps: map_changes("later", "메모"),
            ..CsvBatch::default()
        };
        batch.maps.notes.extend(map_changes("first", "메모").notes);
        fs::write(&path, format!("{original}{later}")).unwrap();
        assert!(save_map_notes(&path, &mut batch, original.as_bytes()).is_err());
        assert_eq!(append_csv(&path, &mut batch).unwrap(), 1);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("first,MapX,X,80,10,0,1,,\"메모\"\n{later}")
        );
    }

    #[test]
    fn csv_append_recovers_an_interrupted_note_save_before_creating_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let backup = dir.path().join("map-runs.csv.saving-backup");
        fs::write(&backup, "date,total\nsaved,1:00\n").unwrap();
        let mut batch = CsvBatch::from_csv(campaign_csv("later,2:00\n"));
        append_csv(&path, &mut batch).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "date,total\nsaved,1:00\nlater,2:00\n"
        );
        assert!(!backup.exists());
    }

    #[test]
    fn csv_edit_of_a_missing_file_is_reported_without_creating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.save_map_runs(&path, map_changes("a", "b"));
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.csv");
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
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("runs.csv");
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
                    fs::rename(&path, dir.path().join("damaged.csv")).unwrap();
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
    fn csv_intervening_remove_prevents_a_failed_edit_from_reaching_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.csv");
        fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        paused
            .queue
            .save_map_runs(&path, map_changes("saved", "stale"));
        let first = rx.recv_blocking().unwrap();
        assert_eq!(first.generation, 1);
        assert!(first.result.is_err());

        paused
            .queue
            .write(SaveTarget::AppState, dir.path().join("busy"), vec![]);
        paused.wait_for_write();
        fs::remove_dir(&path).unwrap();
        assert_eq!(paused.queue.remove(SaveTarget::MapRuns, path.clone()), 2);
        let mut changes = MapRunChanges::default();
        changes.finished.push(map_record("saved"));
        paused.queue.save_map_runs(&path, changes);
        drop(paused);
        let last = std::iter::from_fn(|| rx.try_recv().ok())
            .find(|done| done.path == path)
            .unwrap();
        assert_eq!((last.generation, last.result), (3, Ok(())));
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}{}",
                map_run_row(&map_record("saved"))
            )
        );
    }

    #[test]
    fn shutdown_flushes_failed_csv_after_path_is_available() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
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
                target: SaveTarget::CampaignRuns,
                path: path.clone(),
                generation: 1,
                result: Ok(()),
            }
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n"
        );
    }

    #[test]
    fn recovery_does_not_put_an_earlier_edit_on_a_later_run_with_the_same_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.save_map_runs(&path, map_changes("same", "이전 판"));
        assert!(rx.recv_blocking().unwrap().result.is_err());
        queue.save_map_runs(
            &path,
            MapRunChanges {
                finished: vec![map_record("same")],
                ..Default::default()
            },
        );
        queue.shutdown();
        assert_eq!(
            fs::read_to_string(dir.path().join("map-runs-recovery-1.csv")).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}{}",
                map_run_row(&map_record("same"))
            )
        );
        assert!(
            fs::read_to_string(dir.path().join("map-notes-recovery-1.json"))
                .unwrap()
                .contains("이전 판")
        );
    }

    #[cfg(windows)]
    #[test]
    fn recovery_keeps_edits_even_when_the_row_is_already_on_disk() {
        use std::os::windows::fs::OpenOptionsExt;
        for append in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("map-runs.csv");
            fs::write(&path, MAP_RUNS_CSV_HEADER).unwrap();
            let _lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .open(&path)
                .unwrap();
            let mut changes = map_changes("saved", "=새, \"값\"");
            if append {
                changes.finished.push(map_record("saved"));
            } else {
                fs::write(&path, map_run_row(&map_record("saved"))).unwrap();
            }
            let (tx, rx) = async_channel::unbounded();
            let queue = SaveQueue::start(tx);
            queue.save_map_runs(&path, changes);
            queue.shutdown();
            assert!(rx.try_recv().unwrap().result.is_err());
            assert!(fs::read_to_string(&path).unwrap().contains("saved"));
            assert!(!dir.path().join("map-runs-recovery-1.csv").exists());
            let bytes = fs::read(dir.path().join("map-notes-recovery-1.json")).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                serde_json::json!([{"started_at":"saved","area_id":"MapX","note":"=새, \"값\""}])
            );
        }
    }

    #[test]
    fn recovery_does_not_retarget_a_pending_edit_after_its_row_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let mut file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)
            .unwrap();
        let first = map_run_row(&map_record("same"));
        let second = map_run_row(&exile_core::map_tracker::MapRunRecord {
            deaths: 1,
            ..map_record("same")
        });
        let mut batch = CsvBatch {
            header: MAP_RUNS_CSV_HEADER.into(),
            rows: first.clone(),
            ..Default::default()
        };
        batch.append_newer(CsvBatch {
            maps: map_changes("same", "첫 판"),
            ..Default::default()
        });
        batch.rows.push_str(&second);
        let pending = batch.pending_write(&mut file).unwrap();
        let remaining = pending.payload.len() + first.len() + 1;
        let mut writer = ShortWriter { file, remaining };
        assert!(write_csv_batch(&mut writer, pending, &mut batch).is_err());
        drop(writer);
        save_csv_recovery(&path, batch).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("map-runs-recovery-1.csv")).unwrap(),
            format!("\u{FEFF}{MAP_RUNS_CSV_HEADER}{second}")
        );
        assert!(
            fs::read_to_string(dir.path().join("map-notes-recovery-1.json"))
                .unwrap()
                .contains("첫 판")
        );
    }

    #[test]
    fn recovery_and_retry_skip_complete_rows_after_external_growth() {
        for recover in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("map-runs.csv");
            let mut file = fs::OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .open(&path)
                .unwrap();
            let first = map_run_row(&map_record("first"));
            let second = map_run_row(&map_record("second"));
            let mut batch = CsvBatch {
                header: MAP_RUNS_CSV_HEADER.into(),
                rows: format!("{first}{second}"),
                ..Default::default()
            };
            let pending = batch.pending_write(&mut file).unwrap();
            let remaining = pending.payload.len() + first.len() + 3;
            let mut writer = ShortWriter { file, remaining };
            assert!(write_csv_batch(&mut writer, pending, &mut batch).is_err());
            writeln!(writer.file).unwrap();
            writer
                .file
                .write_all(map_run_row(&map_record("external")).as_bytes())
                .unwrap();
            drop(writer);
            if recover {
                save_csv_recovery(&path, batch).unwrap();
                assert_eq!(
                    fs::read_to_string(dir.path().join("map-runs-recovery-1.csv")).unwrap(),
                    format!("\u{FEFF}{MAP_RUNS_CSV_HEADER}{second}")
                );
            } else {
                append_csv(&path, &mut batch).unwrap();
                let text = fs::read_to_string(&path).unwrap();
                assert_eq!(text.matches(&first).count(), 1);
                assert!(text.contains("external"));
                assert!(text.ends_with(&second));
            }
        }
    }

    #[test]
    fn rc01_shutdown_recovers_failed_campaign_rows_without_overwriting_previous_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign_runs.csv");
        fs::create_dir(&path).unwrap();
        let previous = dir.path().join("campaign-runs-recovery-1.csv");
        fs::write(&previous, "previous").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.append_csv(path.clone(), campaign_csv("2026-01-01,1:00\n"));
        assert!(rx.recv_blocking().unwrap().result.is_err());
        queue.append_csv(path, campaign_csv("2026-01-02,2:00\n"));
        queue.shutdown();

        assert_eq!(fs::read_to_string(previous).unwrap(), "previous");
        assert_eq!(
            fs::read_to_string(dir.path().join("campaign-runs-recovery-2.csv")).unwrap(),
            "\u{FEFF}date,total\n2026-01-01,1:00\n2026-01-02,2:00\n"
        );
    }

    #[test]
    fn shutdown_keeps_unwritten_map_rows_in_a_new_recovery_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        fs::create_dir(&path).unwrap();
        let previous = dir.path().join("map-runs-recovery-1.csv");
        fs::write(&previous, "이전 기록").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.save_map_runs(
            &path,
            MapRunChanges {
                finished: vec![map_record("new"), map_record("later")],
                ..MapRunChanges::default()
            },
        );
        assert!(rx.recv_blocking().unwrap().result.is_err());
        queue.save_map_runs(&path, map_changes("later", "수정한 메모"));
        queue.shutdown();

        assert_eq!(fs::read_to_string(previous).unwrap(), "이전 기록");
        assert_eq!(
            fs::read_to_string(dir.path().join("map-runs-recovery-2.csv")).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}{}{}",
                map_run_row(&map_record("new")),
                map_run_row(&exile_core::map_tracker::MapRunRecord {
                    note: "수정한 메모".into(),
                    ..map_record("later")
                })
            )
        );
    }

    #[test]
    fn shutdown_reports_failure_and_exits_after_one_csv_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("campaign-runs.csv");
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
        assert_eq!(retried.generation, 1);
        assert_eq!(retried.result, Err("CSV 기록 실패".into()));
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }

    #[test]
    fn delete_after_inflight_write_does_not_resurrect_slot() {
        check_inflight_delete(false);
    }

    #[test]
    fn delete_then_recreate_after_inflight_write_keeps_latest_bytes() {
        check_inflight_delete(true);
    }

    fn check_inflight_delete(recreate: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot.json");
        fs::write(&path, b"existing").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        let old = SaveTarget::Slot { id: 1, epoch: 1 };
        let new = SaveTarget::Slot { id: 1, epoch: 2 };
        assert_eq!(paused.queue.write(old, path.clone(), b"old".to_vec()), 1);
        paused.wait_for_write();
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(paused.queue.remove(new, path.clone()), 2);
        if recreate {
            assert_eq!(
                paused.queue.write(new, path.clone(), b"recreated".to_vec()),
                3
            );
        }
        assert!(rx.try_recv().is_err(), "the old write is not complete");
        drop(paused);
        let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        let expected = [1, if recreate { 3 } else { 2 }].map(|generation| SaveDone {
            target: if generation == 1 { old } else { new },
            path: path.clone(),
            generation,
            result: Ok(()),
        });
        assert_eq!(completions, expected);
        if recreate {
            assert_eq!(fs::read(path).unwrap(), b"recreated");
        } else {
            assert!(!path.exists());
        }
    }
}
