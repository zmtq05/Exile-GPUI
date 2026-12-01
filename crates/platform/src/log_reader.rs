//! 250 ms마다 로그를 다시 연다. 주기 사이에는 파일 핸들을 보관하지 않는다.
//!
//! 일시 정지는 읽는 위치를 계속 옮기되 완성된 줄과 긴 줄 알림을 버린다.
//! 채널은 호출자가 `async_channel::bounded(1024)`로 만든다.
//! 멈춤 요청은 채널을 닫아 막힌 전송도 깨운다. 이미 큐에 든 메시지는 받을 수 있다.
//! 핸들도 Sender를 소유하므로 스레드가 스스로 끝난 경우 마지막 핸들이 해제되거나
//! `join`으로 소비될 때 채널이 닫힌다(호출자가 별도 Sender를 보관하지 않은 경우).
//! 시작 파일의 열기·읽기 실패는 재시도하고, NotFound일 때만 첫 파일을 처음부터 읽는다.

use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use async_channel::Sender;
use exile_core::log::tail::{
    FileIdentity, MAX_READ, TailState, WEB_ROOT_SEARCH_LIMIT, find_last_web_root,
};
use exile_core::log::{LogEvent, LogTime, is_stale_log, parse_line, parse_log_time};

use crate::file_id::{identity, open_shared};

const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStatus {
    Healthy,
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
        reason: String,
    },
    Stale {
        path: PathBuf,
    },
}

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
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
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
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_paused = Arc::clone(&paused);
        let handle_tx = tx.clone();
        let join = thread::Builder::new()
            .name("exile-log-reader".into())
            .spawn(move || {
                run(
                    &path,
                    attached,
                    game_started,
                    tx,
                    &thread_stop,
                    &thread_paused,
                )
            })?;
        Ok(LogReaderHandle {
            stop,
            paused,
            tx: handle_tx,
            join,
        })
    }
}

impl LogReaderHandle {
    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.tx.close();
        self.join.thread().unpark();
    }

    pub fn join(self) -> thread::Result<()> {
        self.join.join()
    }
}

fn open_log(path: &Path) -> io::Result<(File, FileIdentity, Metadata)> {
    let file = open_shared(path)?;
    let id = identity(&file)?;
    let metadata = file.metadata()?;
    Ok((file, id, metadata))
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

fn run(
    path: &Path,
    attached: Instant,
    game_started: Option<SystemTime>,
    tx: Sender<LogMessage>,
    stop: &AtomicBool,
    paused: &AtomicBool,
) {
    let stopped = || stop.load(Ordering::Relaxed) || tx.is_closed();
    let mut status = LogStatus::Healthy;
    let mut observed_since = attached;
    let mut observed = loop {
        if stopped() {
            return;
        }
        let startup = open_log(path).and_then(|(mut file, id, metadata)| {
            let len = metadata.len();
            let patch = find_last_web_root(len, stopped, |offset, buffer| {
                file.seek(SeekFrom::Start(offset))?;
                file.read(buffer)
            })?;
            Ok((id, len, patch))
        });
        match startup {
            _ if stopped() => return,
            Ok((id, len, patch)) => {
                if len > WEB_ROOT_SEARCH_LIMIT && patch.is_none() {
                    log::info!(
                        "로그 끝 16 MiB에서 패치 번호를 찾지 못했습니다: {}",
                        path.display()
                    );
                }
                if matches!(status, LogStatus::Unreadable { .. }) {
                    observed_since = Instant::now();
                }
                if !report_status(&tx, &mut status, LogStatus::Healthy)
                    || tx.send_blocking(LogMessage::StartPatch(patch)).is_err()
                {
                    return;
                }
                break Some((id, len));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if tx.send_blocking(LogMessage::StartPatch(None)).is_err()
                    || !report_error(&tx, &mut status, path, error)
                {
                    return;
                }
                break None;
            }
            Err(error) => {
                if !report_error(&tx, &mut status, path, error) {
                    return;
                }
                thread::park_timeout(POLL_INTERVAL);
            }
        }
    };
    let mut tail = observed.map(|(id, len)| TailState::at_end(id, len));
    let mut activity_seen = false;
    let mut buffer = vec![0; MAX_READ];
    loop {
        thread::park_timeout(POLL_INTERVAL);
        if stopped() {
            return;
        }
        let read = (|| -> io::Result<_> {
            let (mut file, id, metadata) = open_log(path)?;
            let len = metadata.len();
            let tail = tail.get_or_insert_with(|| TailState::at_end(id, 0));
            file.seek(SeekFrom::Start(tail.next_offset(id, len)))?;
            let count = file.read(&mut buffer)?;
            Ok((
                tail.on_bytes(&buffer[..count]),
                (id, len),
                metadata.modified().ok(),
                count > 0,
            ))
        })();
        let (chunk, (id, len), modified, read_bytes) = match read {
            Ok(result) => result,
            Err(error) => {
                if !report_error(&tx, &mut status, path, error) {
                    return;
                }
                continue;
            }
        };
        let recovered = matches!(status, LogStatus::Unreadable { .. });
        if recovered {
            observed_since = Instant::now();
            activity_seen = false;
        }
        // 같은 파일의 이전 관찰은 복구 때 버리되, 이번 읽기와 교체는 활동으로 본다.
        let previous = observed.replace((id, len));
        activity_seen |= read_bytes
            || previous.is_none_or(|(previous_id, previous_len)| {
                id != previous_id || (!recovered && len > previous_len)
            });
        if is_stale_log(
            observed_since.elapsed(),
            activity_seen,
            modified,
            game_started,
        ) {
            if !matches!(status, LogStatus::Stale { .. })
                && !report_status(
                    &tx,
                    &mut status,
                    LogStatus::Stale {
                        path: path.to_path_buf(),
                    },
                )
            {
                return;
            }
        } else if !report_status(&tx, &mut status, LogStatus::Healthy) {
            return;
        }
        if !paused.load(Ordering::Relaxed) {
            let mut last_time = None;
            for line in chunk.lines {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                last_time = parse_log_time(&line).or(last_time);
                if let Some(event) = parse_line(&line)
                    && tx.send_blocking(LogMessage::Event(event)).is_err()
                {
                    return;
                }
            }
            if let Some(time) = last_time
                && tx.send_blocking(LogMessage::LastLine(time)).is_err()
            {
                return;
            }
        }
        if !paused.load(Ordering::Relaxed)
            && !stop.load(Ordering::Relaxed)
            && chunk.oversized > 0
            && tx
                .send_blocking(LogMessage::Oversized(chunk.oversized))
                .is_err()
        {
            return;
        }
    }
}
