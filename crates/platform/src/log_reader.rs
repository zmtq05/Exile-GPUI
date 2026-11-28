//! 250 ms마다 로그를 다시 연다. 주기 사이에는 파일 핸들을 보관하지 않는다.
//!
//! 일시 정지는 읽는 위치를 계속 옮기되 완성된 줄과 긴 줄 알림을 버린다.
//! 채널은 호출자가 `async_channel::bounded(1024)`로 만든다.
//! 멈춤 요청은 채널을 닫아 막힌 전송도 깨운다. 이미 큐에 든 메시지는 받을 수 있다.
//! 핸들도 Sender를 소유하므로 스레드가 스스로 끝난 경우 마지막 핸들이 해제되거나
//! `join`으로 소비될 때 채널이 닫힌다(호출자가 별도 Sender를 보관하지 않은 경우).
//! 시작 파일의 열기·읽기 실패는 재시도하고, NotFound일 때만 첫 파일을 처음부터 읽는다.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::Sender;
use exile_core::log::tail::{MAX_READ, TailChunk, TailState, find_last_web_root};
use exile_core::log::{LogEvent, LogTime, parse_line, parse_log_time};

use crate::file_id::{identity, open_shared};

const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// `Event`에 캐릭터명이 들어갈 수 있으므로 Debug 출력을 로그에 남기지 않는다.
/// `LastLine`은 읽은 줄 가운데 마지막으로 유효한 게임 시각만 담고 줄 원문은 담지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogMessage {
    Event(LogEvent),
    LastLine(LogTime),
    StartPatch(Option<String>),
    Oversized(u32),
    Error(String),
}

pub struct LogReader;

pub struct LogReaderHandle {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    tx: Sender<LogMessage>,
    join: JoinHandle<()>,
}

impl LogReader {
    pub fn spawn(path: PathBuf, tx: Sender<LogMessage>) -> io::Result<LogReaderHandle> {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_paused = Arc::clone(&paused);
        let handle_tx = tx.clone();
        let join = thread::Builder::new()
            .name("exile-log-reader".into())
            .spawn(move || run(&path, tx, &thread_stop, &thread_paused))?;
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

fn startup(
    path: &Path,
    cancelled: impl FnMut() -> bool,
) -> io::Result<(TailState, Option<String>)> {
    let mut file = open_shared(path)?;
    let id = identity(&file)?;
    let len = file.metadata()?.len();
    let patch = find_last_web_root(len, cancelled, |offset, buffer| {
        file.seek(SeekFrom::Start(offset))?;
        file.read(buffer)
    })?;
    Ok((TailState::at_end(id, len), patch))
}

fn read_chunk(
    path: &Path,
    tail: &mut Option<TailState>,
    buffer: &mut [u8],
) -> io::Result<TailChunk> {
    let mut file = open_shared(path)?;
    let id = identity(&file)?;
    let len = file.metadata()?.len();
    let tail = tail.get_or_insert_with(|| TailState::at_end(id, 0));
    let offset = tail.next_offset(id, len);
    file.seek(SeekFrom::Start(offset))?;
    let count = file.read(buffer)?;
    Ok(tail.on_bytes(&buffer[..count]))
}

fn report_error(
    tx: &Sender<LogMessage>,
    last_error: &mut Option<String>,
    error: io::Error,
) -> bool {
    let message = error.to_string();
    if last_error.as_ref() == Some(&message) {
        return true;
    }
    *last_error = Some(message.clone());
    tx.send_blocking(LogMessage::Error(message)).is_ok()
}

fn run(path: &Path, tx: Sender<LogMessage>, stop: &AtomicBool, paused: &AtomicBool) {
    let stopped = || stop.load(Ordering::Relaxed) || tx.is_closed();
    let mut last_error = None;
    let mut tail = loop {
        if stopped() {
            return;
        }
        match startup(path, stopped) {
            _ if stopped() => return,
            Ok((tail, patch)) => {
                if tx.send_blocking(LogMessage::StartPatch(patch)).is_err() {
                    return;
                }
                last_error = None;
                break Some(tail);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if tx.send_blocking(LogMessage::StartPatch(None)).is_err()
                    || !report_error(&tx, &mut last_error, error)
                {
                    return;
                }
                break None;
            }
            Err(error) => {
                if !report_error(&tx, &mut last_error, error) {
                    return;
                }
                thread::park_timeout(POLL_INTERVAL);
            }
        }
    };
    let mut buffer = vec![0; MAX_READ];
    loop {
        thread::park_timeout(POLL_INTERVAL);
        if stopped() {
            return;
        }
        let chunk = match read_chunk(path, &mut tail, &mut buffer) {
            Ok(chunk) => {
                last_error = None;
                chunk
            }
            Err(error) => {
                if !report_error(&tx, &mut last_error, error) {
                    return;
                }
                continue;
            }
        };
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
