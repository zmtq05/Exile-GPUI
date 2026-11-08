//! 250 ms마다 로그를 다시 연다. 주기 사이에는 파일 핸들을 보관하지 않는다.
//!
//! 일시 정지는 읽는 위치를 계속 옮기되 완성된 줄을 버린다. 채널은 호출자가
//! `async_channel::bounded(1024)`로 만들며, 수신자는 스레드 종료 전까지 비워야 한다.
//! `send_blocking` 중에는 멈춤 요청도 채널에 자리가 날 때까지 기다린다.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::Sender;
use exile_core::log::tail::{MAX_READ, TailChunk, TailState, find_last_web_root};
use exile_core::log::{LogEvent, parse_line};

use crate::file_id::{identity, open_shared};

const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// `Event`에 캐릭터명이 들어갈 수 있으므로 Debug 출력을 로그에 남기지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogMessage {
    Event(LogEvent),
    StartPatch(Option<String>),
    Oversized(u32),
    Error(String),
}

pub struct LogReader;

pub struct LogReaderHandle {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    join: JoinHandle<()>,
}

impl LogReader {
    pub fn spawn(path: PathBuf, tx: Sender<LogMessage>) -> io::Result<LogReaderHandle> {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_paused = Arc::clone(&paused);
        let join = thread::Builder::new()
            .name("exile-log-reader".into())
            .spawn(move || run(&path, tx, &thread_stop, &thread_paused))?;
        Ok(LogReaderHandle { stop, paused, join })
    }
}

impl LogReaderHandle {
    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.join.thread().unpark();
    }

    pub fn join(self) -> thread::Result<()> {
        self.join.join()
    }
}

fn startup(path: &Path) -> io::Result<(TailState, Option<String>)> {
    let mut file = open_shared(path)?;
    let id = identity(&file)?;
    let len = file.metadata()?.len();
    let patch = find_last_web_root(len, |offset, buffer| {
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
    let (mut tail, patch, error) = match startup(path) {
        Ok((tail, patch)) => (Some(tail), patch, None),
        Err(error) => (None, None, Some(error)),
    };
    if tx.send_blocking(LogMessage::StartPatch(patch)).is_err() {
        return;
    }
    let mut last_error = None;
    if let Some(error) = error
        && !report_error(&tx, &mut last_error, error)
    {
        return;
    }
    let mut buffer = vec![0; MAX_READ];
    loop {
        thread::park_timeout(POLL_INTERVAL);
        if stop.load(Ordering::Relaxed) || tx.is_closed() {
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
            for line in chunk.lines {
                if let Some(event) = parse_line(&line)
                    && tx.send_blocking(LogMessage::Event(event)).is_err()
                {
                    return;
                }
            }
        }
        if chunk.oversized > 0
            && tx
                .send_blocking(LogMessage::Oversized(chunk.oversized))
                .is_err()
        {
            return;
        }
    }
}
