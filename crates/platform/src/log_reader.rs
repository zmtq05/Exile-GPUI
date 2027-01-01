//! 250 ms마다 로그 경로를 확인하고, 파일이 교체되면 기존 핸들의 남은 줄부터 읽는다.
//!
//! 일시 정지는 읽는 위치를 계속 옮기되 완성된 줄과 긴 줄 알림을 버리고 막힌 전송을 깨운다.
//! 채널은 호출자가 `async_channel::bounded(1024)`로 만든다.
//! 멈춤 요청은 채널을 닫아 막힌 전송도 깨운다. 이미 큐에 든 메시지는 받을 수 있다.
//! 핸들을 버려도 멈춤을 요청한다. 종료를 기다릴 때는 request_stop 뒤에 join을 부른다.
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
use exile_core::ids::AreaId;
use exile_core::log::tail::{
    FileIdentity, MAX_READ, TailChunk, TailState, WEB_ROOT_SEARCH_LIMIT, scan_startup_with_lines,
};
use exile_core::log::{
    LogEvent, LogTime, has_startup_prefix, is_stale_log, parse_line, parse_log_time,
};
use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, SYSTEMTIME};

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
    InitialArea(AreaId),
    Oversized(u32),
    Status(LogStatus),
}

pub struct LogReader;

pub struct LogReaderHandle {
    path: PathBuf,
    resume: Arc<Mutex<Option<io::Result<ResumePoint>>>>,
    pause_generation: Arc<AtomicU64>,
    tx: Sender<LogMessage>,
    join: Option<JoinHandle<()>>,
}

impl LogReader {
    pub fn spawn(
        path: PathBuf,
        game_started: Option<SystemTime>,
        tx: Sender<LogMessage>,
    ) -> io::Result<LogReaderHandle> {
        Self::start(path, game_started, None, tx)
    }

    pub fn spawn_for_game(
        path: PathBuf,
        game_started: Option<SystemTime>,
        game_pid: u32,
        tx: Sender<LogMessage>,
    ) -> io::Result<LogReaderHandle> {
        Self::start(path, game_started, Some(game_pid), tx)
    }

    fn start(
        path: PathBuf,
        game_started: Option<SystemTime>,
        game_pid: Option<u32>,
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
                    game_pid,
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
            join: Some(join),
        })
    }
}

fn is_paused(generation: u64) -> bool {
    generation & 1 != 0
}

impl LogReaderHandle {
    /// 재개할 때 파일 끝을 확인하므로 재개 요청은 백그라운드에서 실행한다.
    pub fn set_paused(&self, on: bool) {
        if self.tx.is_closed() || is_paused(self.pause_generation.load(Ordering::Relaxed)) == on {
            return;
        }
        let point = (!on).then(|| ResumePoint::capture(&self.path));
        let mut resume = self.resume.lock().unwrap();
        if !self.tx.is_closed() && is_paused(self.pause_generation.load(Ordering::Relaxed)) != on {
            *resume = point;
            self.pause_generation.fetch_add(1, Ordering::Relaxed);
            self.wake();
        }
    }

    pub fn request_stop(&self) {
        self.tx.close();
        self.wake();
        let point = self
            .resume
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take();
        drop(point);
    }

    fn wake(&self) {
        if let Some(worker) = &self.join {
            worker.thread().unpark();
        }
    }

    pub fn join(mut self) -> thread::Result<()> {
        self.join.take().expect("reader owns its worker").join()
    }
}

impl Drop for LogReaderHandle {
    fn drop(&mut self) {
        if self.join.is_some() {
            self.request_stop();
        }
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
        let checkpoint = capture_checkpoint(&mut file, len)?;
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

fn capture_checkpoint(file: &mut File, len: u64) -> io::Result<Vec<u8>> {
    let mut checkpoint = vec![0; len.min(CHECKPOINT_LEN as u64) as usize];
    read_checkpoint(file, len, &mut checkpoint)?;
    Ok(checkpoint)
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

struct LogTail {
    state: TailState,
    checkpoint: Vec<u8>,
    partial_generation: Option<u64>,
}

fn unfinished_line_generation(bytes: &[u8], generation: u64) -> Option<u64> {
    bytes
        .last()
        .is_some_and(|&byte| byte != b'\n')
        .then_some(generation)
}

impl LogTail {
    fn new(state: TailState, checkpoint: Vec<u8>, generation: u64) -> Self {
        Self {
            state,
            partial_generation: unfinished_line_generation(&checkpoint, generation),
            checkpoint,
        }
    }

    fn seek(&mut self, file: &mut File, id: FileIdentity, len: u64) -> io::Result<()> {
        let mut offset = self.state.next_offset(id, len);
        if offset != 0 && !self.checkpoint.is_empty() {
            let mut bytes = [0; CHECKPOINT_LEN];
            let bytes = &mut bytes[..self.checkpoint.len()];
            match read_checkpoint(file, offset, bytes) {
                Ok(()) if *bytes == *self.checkpoint => return Ok(()),
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
                Err(error) => return Err(error),
            }
            self.state = TailState::at_end(id, 0);
            offset = 0;
        }
        if offset == 0 {
            self.checkpoint.clear();
            self.partial_generation = None;
        }
        file.seek(SeekFrom::Start(offset))?;
        Ok(())
    }

    fn read_chunk(&mut self, mut bytes: &[u8], generation: u64) -> TailChunk {
        if bytes.is_empty() {
            return TailChunk::default();
        }
        extend_checkpoint(&mut self.checkpoint, bytes);
        if self
            .partial_generation
            .is_some_and(|previous| previous != generation)
        {
            let Some(newline) = bytes.iter().position(|&byte| byte == b'\n') else {
                self.state.on_bytes(bytes);
                return TailChunk::default();
            };
            self.state.on_bytes(&bytes[..=newline]);
            bytes = &bytes[newline + 1..];
        }
        self.partial_generation = unfinished_line_generation(bytes, generation);
        self.state.on_bytes(bytes)
    }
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

fn local_start(started: SystemTime) -> Option<String> {
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

    local_start_with(started, |utc, local| {
        // SAFETY: 두 구조체는 호출 동안 유효하고, None은 시스템 시간대를 지정한다.
        unsafe { SystemTimeToTzSpecificLocalTime(None, utc, local) }
    })
}

fn local_start_with(
    started: SystemTime,
    convert: impl FnOnce(&SYSTEMTIME, &mut SYSTEMTIME) -> windows::core::Result<()>,
) -> Option<String> {
    // utc_civil_secs가 9999년 말로 포화시키기 전에 로그의 네 자리 연도 범위를 확인한다.
    let seconds = started
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    if seconds >= 253_402_300_800 {
        return None;
    }
    let (year, month, day, hour, minute, second) =
        exile_core::state::store::utc_civil_secs(seconds);
    let utc = SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDay: day as u16,
        wHour: hour as u16,
        wMinute: minute as u16,
        wSecond: second as u16,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    convert(&utc, &mut local).ok()?;
    if !(1601..=9999).contains(&local.wYear) {
        return None;
    }
    let stamp = format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    );
    parse_log_time(&stamp).map(|_| stamp)
}

fn startup_event(bytes: &[u8], pid: u32) -> Option<LogEvent> {
    let line = std::str::from_utf8(bytes).ok()?;
    let (header, message) = line.split_once("] ")?;
    if !has_startup_prefix(message) {
        return None;
    }
    let (_, client) = header.split_once('[')?;
    let (severity, process) = client.split_once(" Client ")?;
    if !matches!(severity, "DEBUG" | "INFO") || process.parse::<u32>().ok()? != pid {
        return None;
    }
    parse_log_time(line)?;
    parse_line(line)
}

fn run(
    path: &Path,
    attached: Instant,
    game_started: Option<SystemTime>,
    game_pid: Option<u32>,
    tx: Sender<LogMessage>,
    pause_generation: &AtomicU64,
    resume: &Mutex<Option<io::Result<ResumePoint>>>,
) {
    let stopped = || tx.is_closed();
    let mut status = LogStatus::Healthy;
    let mut observed_since = attached;
    let (mut active, mut observed, mut tail) = loop {
        if stopped() {
            return;
        }
        let generation = pause_generation.load(Ordering::Relaxed);
        let startup = open_log(path).and_then(|(mut file, id, metadata)| {
            let len = metadata.len();
            let mut area = None;
            let area_out = &mut area;
            let observe = game_pid.map(|pid| {
                move |bytes: &[u8]| match startup_event(bytes, pid) {
                    Some(LogEvent::AreaGenerated { area: id, .. }) => {
                        if game_started.is_none_or(|start| {
                            local_start(start).is_some_and(|min| bytes[..19] >= *min.as_bytes())
                        }) {
                            *area_out = Some(id);
                        }
                        false
                    }
                    Some(LogEvent::LoginServerConnected | LogEvent::WebRoot { .. }) => false,
                    _ => true,
                }
            });
            let (tail, patch) = scan_startup_with_lines(
                id,
                len,
                stopped,
                |offset, buffer| {
                    file.seek(SeekFrom::Start(offset))?;
                    file.read(buffer)
                },
                observe,
            )?;
            let checkpoint = capture_checkpoint(&mut file, len)?;
            Ok((file, id, len, tail, patch, area, checkpoint))
        });
        match startup {
            _ if stopped() => return,
            Ok((file, id, len, tail, patch, area, checkpoint)) => {
                if len > WEB_ROOT_SEARCH_LIMIT && patch.is_none() {
                    log::info!("게임 로그 끝 16 MiB에서 패치 번호를 찾지 못했습니다");
                }
                if matches!(status, LogStatus::Unreadable { .. }) {
                    observed_since = Instant::now();
                }
                if !report_status(&tx, &mut status, LogStatus::Healthy)
                    || tx.send_blocking(LogMessage::StartPatch(patch)).is_err()
                    || area.is_some_and(|id| tx.send_blocking(LogMessage::InitialArea(id)).is_err())
                {
                    return;
                }
                let tail = LogTail::new(tail, checkpoint, generation);
                break (Some(file), Some((id, len)), Some(tail));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if tx.send_blocking(LogMessage::StartPatch(None)).is_err()
                    || !report_error(&tx, &mut status, path, error)
                {
                    return;
                }
                break (None, None, None);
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
                    tail = Some(LogTail::new(
                        TailState::at_end(point.id, point.len),
                        point.checkpoint,
                        generation.wrapping_sub(1),
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    active = None;
                    observed = None;
                    tail = None;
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
                tail.seek(&mut outgoing, old_id, old_len)?;
                while !stopped() {
                    let count = outgoing.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(true);
                    }
                    if !dispatch_chunk(
                        tail.read_chunk(&buffer[..count], generation),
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
        let tail = tail
            .get_or_insert_with(|| LogTail::new(TailState::at_end(id, 0), Vec::new(), generation));
        let file = active.get_or_insert(file);
        let read = tail
            .seek(file, id, len)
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
        let chunk = tail.read_chunk(&buffer[..count], generation);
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

    #[test]
    fn invalid_or_partial_local_start_is_not_a_log_boundary() {
        let epoch = SystemTime::UNIX_EPOCH;
        assert!(local_start(epoch - Duration::from_secs(1)).is_none());
        assert!(local_start(epoch + Duration::from_secs(253_402_300_800)).is_none());
        assert!(
            local_start_with(epoch, |_, out| {
                out.wYear = 2026;
                Err(windows::Win32::Foundation::E_FAIL.into())
            })
            .is_none()
        );
        for year in [0, 10000, u16::MAX] {
            assert!(
                local_start_with(epoch, |utc, out| {
                    *out = *utc;
                    out.wYear = year;
                    Ok(())
                })
                .is_none()
            );
        }
        assert_eq!(
            local_start_with(epoch, |utc, out| {
                *out = *utc;
                Ok(())
            })
            .as_deref(),
            Some("1970/01/01 00:00:00")
        );
    }

    fn initial_messages(history: &str, pid: u32, started: Option<SystemTime>) -> Vec<LogMessage> {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        io::Write::write_all(&mut file, history.as_bytes()).unwrap();
        let (tx, rx) = async_channel::bounded(16);
        let reader = LogReader::spawn_for_game(file.path().to_owned(), started, pid, tx).unwrap();
        let mut messages = vec![rx.recv_blocking().unwrap()];
        io::Write::write_all(&mut file, b"\n[test] Generating level 2 area \"live\"\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(Instant::now() < deadline, "missing live line: {messages:?}");
            if let Ok(message) = rx.try_recv() {
                if matches!(&message, LogMessage::Event(LogEvent::AreaGenerated { area, .. }) if area.0 == "live")
                {
                    break;
                }
                messages.push(message);
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
        reader.request_stop();
        reader.join().unwrap();
        messages
    }

    const AREA: &str =
        "2026/01/02 03:04:05 1 a [DEBUG Client 1] Generating level 2 area \"gate\" with seed 1\r\n";

    #[test]
    fn startup_rejects_chat_wrong_severity_and_invalid_utf8() {
        for line in [
            AREA.replace("Generating", "#speaker: Generating"),
            AREA.replace("DEBUG", "WARN"),
        ] {
            assert_eq!(startup_event(line.as_bytes(), 1), None);
        }
        let mut binary = AREA.as_bytes().to_vec();
        binary.push(0xff);
        assert_eq!(startup_event(&binary, 1), None);
    }

    #[test]
    fn startup_reports_only_the_latest_matching_area_before_live_events() {
        let other_pid = 2;
        let history = format!(
            "2026/01/02 03:04:00 1 a [INFO Client 1] Web root: https://example.invalid/patch/3.3\n\
            {}{AREA}{}\
            2026/01/02 03:04:06 1 a [INFO Client {other_pid}] Connected to test.login.invalid\n\
            malformed [DEBUG Client 1] Generating level 2 area \"bad\"\n",
            AREA.replace("gate", "old"),
            AREA.replace("Client 1", &format!("Client {other_pid}"))
                .replace("gate", "other"),
        );
        assert_eq!(
            initial_messages(&history, 1, None),
            [
                LogMessage::StartPatch(Some("3.3".into())),
                LogMessage::InitialArea(AreaId("gate".into())),
            ]
        );
    }

    #[test]
    fn startup_keeps_the_latest_patch_while_finding_the_attached_clients_area() {
        let other_pid = 2;
        let history = format!(
            "2026/01/02 03:04:00 1 a [INFO Client 1] Web root: https://example.invalid/patch/3.3\n\
            {AREA}2026/01/02 03:04:06 1 a [INFO Client {other_pid}] Web root: https://example.invalid/patch/3.4\n"
        );
        assert_eq!(
            initial_messages(&history, 1, None),
            [
                LogMessage::StartPatch(Some("3.4".into())),
                LogMessage::InitialArea(AreaId("gate".into())),
            ]
        );
    }

    #[test]
    fn incomplete_startup_area_is_delivered_only_when_the_line_finishes() {
        let messages = initial_messages(AREA.trim_end(), 1, None);
        assert!(matches!(
            messages.as_slice(),
            [LogMessage::StartPatch(None), LogMessage::Event(LogEvent::AreaGenerated { area, .. })]
                if area.0 == "gate"
        ));
    }

    #[test]
    fn startup_does_not_restore_a_previous_login_or_reused_pid() {
        let login = "2026/01/02 03:04:06 1 a [INFO Client 1] Connected to test.login.invalid\n";
        let patch =
            "2026/01/02 03:04:06 1 a [INFO Client 1] Web root: https://example.invalid/patch/3.3\n";
        assert_eq!(
            initial_messages(&format!("{AREA}{login}"), 1, None),
            [LogMessage::StartPatch(None)]
        );
        assert_eq!(
            initial_messages(&format!("{AREA}{patch}"), 1, None),
            [LogMessage::StartPatch(Some("3.3".into()))]
        );
        assert_eq!(
            initial_messages(AREA, 2, None),
            [LogMessage::StartPatch(None)]
        );
        let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1_900_000_000);
        assert_eq!(
            initial_messages(AREA, 1, Some(later)),
            [LogMessage::StartPatch(None)]
        );
    }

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
            let expected = capture_checkpoint(&mut file, count as u64).unwrap();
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
    fn checkpoint_keeps_bytes_of_an_unfinished_line_across_resume() {
        let state = TailState::at_end(
            FileIdentity {
                volume: 1,
                index: 1,
            },
            0,
        );
        let mut tail = LogTail::new(state, Vec::new(), 1);
        for (generation, bytes) in [(1, &b"paused"[..]), (2, b" continued"), (2, b"")] {
            let chunk = tail.read_chunk(bytes, generation);
            assert!(chunk.lines.is_empty());
            assert_eq!(tail.partial_generation, Some(1));
        }
        let chunk = tail.read_chunk(b"\nnext\n", 2);
        assert_eq!(chunk.lines, ["next"]);
        assert_eq!(tail.partial_generation, None);
        assert_eq!(tail.checkpoint, b"paused continued\nnext\n");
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
            let mut checkpoint = Vec::new();
            extend_checkpoint(&mut checkpoint, before.as_bytes());
            let mut tail = LogTail::new(TailState::at_end(id, len), checkpoint, 1);
            file.rewind().unwrap();
            let after = format!("{prefix}\nnew\n{suffix}\nafter\n");
            io::Write::write_all(&mut file, after.as_bytes()).unwrap();
            tail.partial_generation = Some(1);
            tail.seek(&mut file, id, after.len() as u64).unwrap();
            assert_eq!(file.stream_position().unwrap(), 0);
            assert_eq!(tail.partial_generation, None);
            assert!(tail.checkpoint.is_empty());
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
                let state = TailState::at_end(
                    FileIdentity {
                        volume: 1,
                        index: 1,
                    },
                    0,
                );
                let mut tail = LogTail::new(state, Vec::new(), 0);
                for area in ["before-pause", "after-resume"] {
                    let generation = pause_generation.load(Ordering::Relaxed);
                    let line = format!("[test] Generating level 2 area \"{area}\" with seed 1\n");
                    let chunk = tail.read_chunk(line.as_bytes(), generation);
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
            join: Some(join),
        };
        read.recv().unwrap();
        handle.set_paused(true);
        handle.set_paused(false);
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
        handle.join().unwrap();
        assert!(rx.is_empty());
    }
}
