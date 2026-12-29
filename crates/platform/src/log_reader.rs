//! 250 ms마다 로그 경로를 확인하고, 파일이 교체되면 기존 핸들의 남은 줄부터 읽는다.
//!
//! 일시 정지는 읽는 위치를 계속 옮기되 완성된 줄과 긴 줄 알림을 버리고 막힌 전송을 깨운다.
//! 채널은 호출자가 `async_channel::bounded(1024)`로 만든다.
//! 멈춤 요청은 채널을 닫아 막힌 전송도 깨운다. 이미 큐에 든 메시지는 받을 수 있다.
//! 핸들도 Sender를 소유하므로 스레드가 스스로 끝난 경우 마지막 핸들이 해제되거나
//! `join`으로 소비될 때 채널이 닫힌다(호출자가 별도 Sender를 보관하지 않은 경우).
//! 시작 파일의 열기·읽기 실패는 재시도하고, NotFound일 때만 첫 파일을 처음부터 읽는다.

use std::fs::{File, Metadata};
use std::future::Future;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use async_channel::Sender;
use exile_core::log::tail::{
    FileIdentity, MAX_READ, TailChunk, TailState, WEB_ROOT_SEARCH_LIMIT, scan_startup,
};
use exile_core::log::{LogEvent, LogTime, is_stale_log, parse_line, parse_log_time};
use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

use crate::file_id::{identity, open_shared};

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const ROTATION_RETRIES: usize = 3;
const SAMPLE: usize = 4 * 1024;
const CHECKPOINT_LEN: usize = 2 * SAMPLE;

pub use crate::types::LogStatus;

/// `Event`에 캐릭터명이 들어갈 수 있으므로 Debug 출력을 로그에 남기지 않는다.
/// `LastLine`은 읽은 줄 가운데 마지막으로 유효한 게임 시각만 담고 줄 원문은 담지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogMessage {
    Event(LogEvent),
    LastLine(LogTime),
    StartPatch(Option<String>),
    Oversized(u32),
    Status(LogStatus),
}

pub struct LogReader;

pub struct LogReaderHandle {
    path: PathBuf,
    resume: Arc<Mutex<Option<io::Result<ResumePoint>>>>,
    pause_generation: Arc<AtomicU64>,
    tx: Sender<LogMessage>,
    join: JoinHandle<()>,
}

impl LogReader {
    pub fn spawn(
        path: PathBuf,
        game_started: Option<SystemTime>,
        tx: Sender<LogMessage>,
    ) -> io::Result<LogReaderHandle> {
        let attached = Instant::now();
        let pause_generation = Arc::new(AtomicU64::new(0));
        let thread_pause_generation = Arc::clone(&pause_generation);
        let resume = Arc::new(Mutex::new(None));
        let thread_resume = Arc::clone(&resume);
        let thread_path = path.clone();
        let handle_tx = tx.clone();
        let join = thread::Builder::new()
            .name("exile-log-reader".into())
            .spawn(move || {
                run(
                    &thread_path,
                    attached,
                    game_started,
                    tx,
                    &thread_pause_generation,
                    &thread_resume,
                )
            })?;
        Ok(LogReaderHandle {
            path,
            resume,
            pause_generation,
            tx: handle_tx,
            join,
        })
    }
}

fn is_paused(generation: u64) -> bool {
    generation & 1 != 0
}

impl LogReaderHandle {
    /// 재개할 때 파일 끝을 확인하므로 재개 요청은 백그라운드에서 실행한다.
    pub fn set_paused(&self, on: bool) {
        if is_paused(self.pause_generation.load(Ordering::Relaxed)) == on {
            return;
        }
        let point = (!on).then(|| ResumePoint::capture(&self.path));
        let mut resume = self.resume.lock().unwrap();
        if is_paused(self.pause_generation.load(Ordering::Relaxed)) != on {
            *resume = point;
            self.pause_generation.fetch_add(1, Ordering::Relaxed);
            self.join.thread().unpark();
        }
    }

    pub fn request_stop(&self) {
        self.tx.close();
        self.join.thread().unpark();
    }

    pub fn join(self) -> thread::Result<()> {
        self.join.join()
    }
}

struct ResumePoint {
    file: File,
    id: FileIdentity,
    len: u64,
    checkpoint: Vec<u8>,
}

impl ResumePoint {
    fn capture(path: &Path) -> io::Result<Self> {
        let (mut file, id, metadata) = open_log(path)?;
        let len = metadata.len();
        let mut checkpoint = vec![0; len.min(CHECKPOINT_LEN as u64) as usize];
        read_checkpoint(&mut file, len, &mut checkpoint)?;
        Ok(Self {
            file,
            id,
            len,
            checkpoint,
        })
    }
}

fn open_log(path: &Path) -> io::Result<(File, FileIdentity, Metadata)> {
    let file = open_shared(path)?;
    let id = identity(&file)?;
    let metadata = file.metadata()?;
    Ok((file, id, metadata))
}

// 같은 파일을 비우고 다시 쓴 뒤 끝부분이 같아도 첫 줄이 다르면 처음부터 읽는다.
// 짧은 파일은 읽은 부분 전체, 긴 파일은 시작과 직전 오프셋 양쪽만 비교한다.
fn read_checkpoint(file: &mut File, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
    file.rewind()?;
    if offset <= CHECKPOINT_LEN as u64 {
        return file.read_exact(bytes);
    }
    let (head, tail) = bytes.split_at_mut(SAMPLE);
    file.read_exact(head)?;
    file.seek(SeekFrom::Start(offset - SAMPLE as u64))?;
    file.read_exact(tail)
}

fn extend_checkpoint(checkpoint: &mut Vec<u8>, bytes: &[u8]) {
    let fill = SAMPLE.saturating_sub(checkpoint.len()).min(bytes.len());
    checkpoint.extend_from_slice(&bytes[..fill]);
    if fill == bytes.len() {
        return;
    }
    let suffix = &bytes[fill.max(bytes.len().saturating_sub(SAMPLE))..];
    let discard = (checkpoint.len() + suffix.len()).saturating_sub(CHECKPOINT_LEN);
    checkpoint.drain(SAMPLE..SAMPLE + discard);
    checkpoint.extend_from_slice(suffix);
}

fn seek_tail(
    file: &mut File,
    id: FileIdentity,
    len: u64,
    tail: &mut TailState,
    checkpoint: &mut Vec<u8>,
    partial_generation: &mut Option<u64>,
) -> io::Result<()> {
    let mut offset = tail.next_offset(id, len);
    if offset == 0 {
        checkpoint.clear();
        *partial_generation = None;
    } else if !checkpoint.is_empty() {
        let mut bytes = [0; CHECKPOINT_LEN];
        let bytes = &mut bytes[..checkpoint.len()];
        let matches = match read_checkpoint(file, offset, bytes) {
            Ok(()) => &*bytes == checkpoint.as_slice(),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => false,
            Err(error) => return Err(error),
        };
        if matches {
            return Ok(());
        }
        *tail = TailState::at_end(id, 0);
        checkpoint.clear();
        *partial_generation = None;
        offset = 0;
    }
    file.seek(SeekFrom::Start(offset))?;
    Ok(())
}

fn read_chunk(
    tail: &mut TailState,
    mut bytes: &[u8],
    partial_generation: &mut Option<u64>,
    generation: u64,
) -> TailChunk {
    if bytes.is_empty() {
        return TailChunk::default();
    }
    if partial_generation.is_some_and(|previous| previous != generation) {
        let Some(newline) = bytes.iter().position(|&byte| byte == b'\n') else {
            tail.on_bytes(bytes);
            return TailChunk::default();
        };
        tail.on_bytes(&bytes[..=newline]);
        bytes = &bytes[newline + 1..];
    }
    *partial_generation = bytes
        .last()
        .is_some_and(|&byte| byte != b'\n')
        .then_some(generation);
    tail.on_bytes(bytes)
}

fn report_status(tx: &Sender<LogMessage>, status: &mut LogStatus, next: LogStatus) -> bool {
    if *status == next {
        return true;
    }
    *status = next.clone();
    tx.send_blocking(LogMessage::Status(next)).is_ok()
}

fn report_error(
    tx: &Sender<LogMessage>,
    status: &mut LogStatus,
    path: &Path,
    error: io::Error,
) -> bool {
    let kind = error.kind();
    let reason = error.to_string();
    if let LogStatus::Unreadable {
        kind: previous_kind,
        reason: previous_reason,
        ..
    } = status
        && *previous_kind == kind
        && *previous_reason == reason
    {
        return true;
    }
    report_status(
        tx,
        status,
        LogStatus::Unreadable {
            path: path.to_path_buf(),
            kind,
            reason,
        },
    )
}

struct ReaderWake(thread::Thread);

impl Wake for ReaderWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn dispatch_chunk(
    chunk: TailChunk,
    tx: &Sender<LogMessage>,
    pause_generation: &AtomicU64,
    generation: u64,
    waker: &Waker,
) -> bool {
    let running = || !tx.is_closed();
    let cancelled = || pause_generation.load(Ordering::Relaxed) != generation || !running();
    if is_paused(generation) || cancelled() {
        return running();
    }
    let send = |message| {
        let mut send = std::pin::pin!(tx.send(message));
        let mut cx = Context::from_waker(waker);
        while !cancelled() {
            match send.as_mut().poll(&mut cx) {
                Poll::Ready(result) => return result.is_ok(),
                Poll::Pending => thread::park(),
            }
        }
        false
    };
    let mut last_time = None;
    for line in chunk.lines {
        if cancelled() {
            return running();
        }
        last_time = parse_log_time(&line).or(last_time);
        if let Some(event) = parse_line(&line)
            && !send(LogMessage::Event(event))
        {
            return running();
        }
    }
    if let Some(time) = last_time
        && !send(LogMessage::LastLine(time))
    {
        return running();
    }
    if chunk.oversized > 0 {
        send(LogMessage::Oversized(chunk.oversized));
    }
    running()
}

fn report_and_dispatch(
    tx: &Sender<LogMessage>,
    status: &mut LogStatus,
    next: LogStatus,
    (chunk, generation): (TailChunk, u64),
    pause_generation: &AtomicU64,
    waker: &Waker,
) -> bool {
    report_status(tx, status, next)
        && dispatch_chunk(chunk, tx, pause_generation, generation, waker)
}

fn run(
    path: &Path,
    attached: Instant,
    game_started: Option<SystemTime>,
    tx: Sender<LogMessage>,
    pause_generation: &AtomicU64,
    resume: &Mutex<Option<io::Result<ResumePoint>>>,
) {
    let stopped = || tx.is_closed();
    let mut status = LogStatus::Healthy;
    let mut observed_since = attached;
    let (mut active, mut observed, mut tail, mut checkpoint, mut partial_generation) = loop {
        if stopped() {
            return;
        }
        let generation = pause_generation.load(Ordering::Relaxed);
        let startup = open_log(path).and_then(|(mut file, id, metadata)| {
            let len = metadata.len();
            let (tail, patch) = scan_startup(id, len, stopped, |offset, buffer| {
                file.seek(SeekFrom::Start(offset))?;
                file.read(buffer)
            })?;
            let mut checkpoint = vec![0; len.min(CHECKPOINT_LEN as u64) as usize];
            read_checkpoint(&mut file, len, &mut checkpoint)?;
            Ok((file, id, len, tail, patch, checkpoint))
        });
        match startup {
            _ if stopped() => return,
            Ok((file, id, len, tail, patch, checkpoint)) => {
                if len > WEB_ROOT_SEARCH_LIMIT && patch.is_none() {
                    log::info!("게임 로그 끝 16 MiB에서 패치 번호를 찾지 못했습니다");
                }
                if matches!(status, LogStatus::Unreadable { .. }) {
                    observed_since = Instant::now();
                }
                if !report_status(&tx, &mut status, LogStatus::Healthy)
                    || tx.send_blocking(LogMessage::StartPatch(patch)).is_err()
                {
                    return;
                }
                let partial_generation = checkpoint
                    .last()
                    .is_some_and(|&byte| byte != b'\n')
                    .then_some(generation);
                break (
                    Some(file),
                    Some((id, len)),
                    Some(tail),
                    checkpoint,
                    partial_generation,
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if tx.send_blocking(LogMessage::StartPatch(None)).is_err()
                    || !report_error(&tx, &mut status, path, error)
                {
                    return;
                }
                break (None, None, None, Vec::new(), None);
            }
            Err(error) => {
                if !report_error(&tx, &mut status, path, error) {
                    return;
                }
                thread::park_timeout(POLL_INTERVAL);
            }
        }
    };
    let waker = Waker::from(Arc::new(ReaderWake(thread::current())));
    let mut activity_seen = false;
    let mut buffer = vec![0; MAX_READ];
    let mut retry_resume = false;
    loop {
        thread::park_timeout(POLL_INTERVAL);
        if stopped() {
            return;
        }
        // 한 폴링에서 세대를 바꾸지 않는다. 재개 전에 연 파일도 같은 경계에서부터 비운다.
        let (generation, point) = {
            let mut resume = resume.lock().unwrap();
            (pause_generation.load(Ordering::Relaxed), resume.take())
        };
        if let Some(point) = point.or_else(|| retry_resume.then(|| ResumePoint::capture(path))) {
            retry_resume = false;
            match point {
                Ok(point) => {
                    active = Some(point.file);
                    observed = Some((point.id, point.len));
                    tail = Some(TailState::at_end(point.id, point.len));
                    checkpoint = point.checkpoint;
                    partial_generation = checkpoint
                        .last()
                        .is_some_and(|&b| b != b'\n')
                        .then_some(generation.wrapping_sub(1));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    active = None;
                    observed = None;
                    tail = None;
                    checkpoint.clear();
                    partial_generation = None;
                }
                Err(error) => {
                    retry_resume = true;
                    if !report_error(&tx, &mut status, path, error) {
                        return;
                    }
                    continue;
                }
            }
        }
        let (file, id, metadata) = match open_log(path) {
            Ok(opened) => opened,
            Err(error) => {
                let locked = error.raw_os_error().is_some_and(|code| {
                    code as u32 == ERROR_SHARING_VIOLATION.0
                        || code as u32 == ERROR_LOCK_VIOLATION.0
                });
                if !locked && error.kind() != io::ErrorKind::NotFound {
                    active = None;
                }
                if !report_error(&tx, &mut status, path, error) {
                    return;
                }
                continue;
            }
        };
        if let Some((old_id, _)) = observed
            && old_id != id
            && let Some(mut outgoing) = active.take()
            && let Some(tail) = tail.as_mut()
        {
            let mut drain = || -> io::Result<bool> {
                let old_len = outgoing.metadata()?.len();
                seek_tail(
                    &mut outgoing,
                    old_id,
                    old_len,
                    tail,
                    &mut checkpoint,
                    &mut partial_generation,
                )?;
                while !stopped() {
                    let count = outgoing.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(true);
                    }
                    // 재시도 때 이미 보낸 구간을 다시 읽지 않도록 오프셋과 함께 갱신한다.
                    extend_checkpoint(&mut checkpoint, &buffer[..count]);
                    if !dispatch_chunk(
                        read_chunk(tail, &buffer[..count], &mut partial_generation, generation),
                        &tx,
                        pause_generation,
                        generation,
                        &waker,
                    ) {
                        return Ok(false);
                    }
                }
                Ok(false)
            };
            for attempt in 0..=ROTATION_RETRIES {
                match drain() {
                    Ok(true) => break,
                    Ok(false) => return,
                    Err(error) => {
                        if !report_error(&tx, &mut status, path, error) {
                            return;
                        }
                        if attempt < ROTATION_RETRIES {
                            thread::park_timeout(POLL_INTERVAL);
                            if stopped() {
                                return;
                            }
                        }
                    }
                }
            }
        }
        let len = metadata.len();
        let tail = tail.get_or_insert_with(|| TailState::at_end(id, 0));
        let file = active.get_or_insert(file);
        let read = seek_tail(
            file,
            id,
            len,
            tail,
            &mut checkpoint,
            &mut partial_generation,
        )
        .and_then(|()| file.read(&mut buffer));
        let count = match read {
            Ok(count) => count,
            Err(error) => {
                active = None;
                if !report_error(&tx, &mut status, path, error) {
                    return;
                }
                continue;
            }
        };
        extend_checkpoint(&mut checkpoint, &buffer[..count]);
        let chunk = read_chunk(tail, &buffer[..count], &mut partial_generation, generation);
        let recovered = matches!(status, LogStatus::Unreadable { .. });
        if recovered {
            observed_since = Instant::now();
            activity_seen = false;
        }
        let previous = observed.replace((id, len));
        activity_seen |= count > 0
            || previous.is_none_or(|(previous_id, previous_len)| {
                id != previous_id || (!recovered && len > previous_len)
            });
        let next = if is_stale_log(
            observed_since.elapsed(),
            activity_seen,
            metadata.modified().ok(),
            game_started,
        ) {
            LogStatus::Stale {
                path: path.to_path_buf(),
            }
        } else {
            LogStatus::Healthy
        };
        if !report_and_dispatch(
            &tx,
            &mut status,
            next,
            (chunk, generation),
            pause_generation,
            &waker,
        ) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::ids::AreaId;

    #[test]
    fn checkpoint_matches_the_file_across_chunk_boundaries() {
        let bytes: Vec<_> = (0..2 * CHECKPOINT_LEN + 13)
            .map(|i| (i % 251) as u8)
            .collect();
        let mut file = tempfile::tempfile().unwrap();
        io::Write::write_all(&mut file, &bytes).unwrap();
        for count in [
            0,
            1,
            SAMPLE - 1,
            SAMPLE,
            SAMPLE + 1,
            CHECKPOINT_LEN,
            CHECKPOINT_LEN + 1,
            bytes.len(),
        ] {
            let mut expected = vec![0; count.min(CHECKPOINT_LEN)];
            read_checkpoint(&mut file, count as u64, &mut expected).unwrap();
            assert_eq!(file.stream_position().unwrap(), count as u64);
            for split in 0..=count {
                let mut checkpoint = Vec::new();
                extend_checkpoint(&mut checkpoint, &bytes[..split]);
                extend_checkpoint(&mut checkpoint, &bytes[split..count]);
                assert_eq!(checkpoint, expected, "count={count}, split={split}");
            }
        }
    }

    #[test]
    fn rewritten_log_restarts_when_the_prefix_or_a_short_files_middle_changed() {
        for (head, tail_len) in [(0, CHECKPOINT_LEN), (64, 64)] {
            let mut file = tempfile::tempfile().unwrap();
            let id = identity(&file).unwrap();
            let prefix = "x".repeat(head);
            let suffix = "y".repeat(tail_len);
            let before = format!("{prefix}\nold\n{suffix}\n");
            let len = before.len() as u64;
            io::Write::write_all(&mut file, before.as_bytes()).unwrap();
            let mut tail = TailState::at_end(id, len);
            let mut checkpoint = Vec::new();
            extend_checkpoint(&mut checkpoint, before.as_bytes());
            file.rewind().unwrap();
            let after = format!("{prefix}\nnew\n{suffix}\nafter\n");
            io::Write::write_all(&mut file, after.as_bytes()).unwrap();
            let mut partial = Some(1);
            seek_tail(
                &mut file,
                id,
                after.len() as u64,
                &mut tail,
                &mut checkpoint,
                &mut partial,
            )
            .unwrap();
            assert_eq!(file.stream_position().unwrap(), 0);
            assert_eq!(partial, None);
        }
    }

    #[test]
    fn immediate_resume_drops_the_chunk_behind_a_blocked_recovery_status() {
        let (tx, rx) = async_channel::bounded(1);
        let mut status = LogStatus::Healthy;
        assert!(report_error(
            &tx,
            &mut status,
            Path::new("synthetic.log"),
            io::ErrorKind::NotFound.into()
        ));
        let (ready, read) = std::sync::mpsc::sync_channel(0);
        let pause_generation = Arc::new(AtomicU64::new(0));
        let join = {
            let tx = tx.clone();
            let pause_generation = Arc::clone(&pause_generation);
            thread::spawn(move || {
                let waker = Waker::from(Arc::new(ReaderWake(thread::current())));
                let mut tail = TailState::at_end(
                    FileIdentity {
                        volume: 1,
                        index: 1,
                    },
                    0,
                );
                let mut partial = None;
                for area in ["before-pause", "after-resume"] {
                    let generation = pause_generation.load(Ordering::Relaxed);
                    let line = format!("[test] Generating level 2 area \"{area}\" with seed 1\n");
                    let chunk = read_chunk(&mut tail, line.as_bytes(), &mut partial, generation);
                    assert_eq!(chunk.lines.len(), 1);
                    assert!(parse_line(&chunk.lines[0]).is_some());
                    if area == "before-pause" {
                        ready.send(()).unwrap();
                    }
                    assert!(report_and_dispatch(
                        &tx,
                        &mut status,
                        LogStatus::Healthy,
                        (chunk, generation),
                        &pause_generation,
                        &waker
                    ));
                }
            })
        };
        let handle = LogReaderHandle {
            path: PathBuf::from("synthetic.log"),
            resume: Arc::default(),
            pause_generation,
            tx,
            join,
        };
        read.recv().unwrap();
        handle.set_paused(true);
        handle.set_paused(false);
        drop(handle.tx);
        assert!(matches!(
            rx.recv_blocking().unwrap(),
            LogMessage::Status(LogStatus::Unreadable { .. })
        ));
        assert_eq!(
            rx.recv_blocking().unwrap(),
            LogMessage::Status(LogStatus::Healthy)
        );
        assert_eq!(
            rx.recv_blocking().unwrap(),
            LogMessage::Event(LogEvent::AreaGenerated {
                level: 2,
                area: AreaId("after-resume".into()),
                seed: Some(1),
            })
        );
        handle.join.join().unwrap();
        assert!(rx.is_empty());
    }
}
