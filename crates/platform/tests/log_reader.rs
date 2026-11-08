#![cfg(windows)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, TryRecvError};
use exile_core::ids::AreaId;
use exile_core::log::LogEvent;
use exile_core::log::tail::MAX_PARTIAL;
use exile_platform::file_id::{identity, open_shared};
use exile_platform::log_reader::{LogMessage, LogReader, LogReaderHandle};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TempLog {
    path: PathBuf,
}

impl TempLog {
    fn new(contents: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "exile-log-reader-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let log = Self {
            path: dir.join("KakaoClient.txt"),
        };
        if let Some(contents) = contents {
            fs::write(&log.path, contents).unwrap();
        }
        log
    }

    fn start(&self) -> (LogReaderHandle, Receiver<LogMessage>) {
        let (tx, rx) = async_channel::bounded(1024);
        (LogReader::spawn(self.path.clone(), tx).unwrap(), rx)
    }

    fn append(&self, contents: &str) {
        let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
        file.write_all(contents.as_bytes()).unwrap();
    }
}

impl Drop for TempLog {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path.parent().unwrap());
    }
}

fn receive(rx: &Receiver<LogMessage>) -> LogMessage {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match rx.try_recv() {
            Ok(message) => return message,
            Err(TryRecvError::Closed) => panic!("reader channel closed"),
            Err(TryRecvError::Empty) => {
                assert!(Instant::now() < deadline, "reader message timed out");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn assert_quiet(rx: &Receiver<LogMessage>) {
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        thread::sleep(Duration::from_millis(5));
    }
}

fn area_line(area: &str) -> String {
    format!("[test] Generating level 2 area \"{area}\" with seed 1\n")
}

fn event(area: &str) -> LogMessage {
    LogMessage::Event(LogEvent::AreaGenerated {
        level: 2,
        area: AreaId(area.into()),
    })
}

fn stop(handle: LogReaderHandle) {
    handle.request_stop();
    join_with_timeout(handle);
}

fn join_with_timeout(handle: LogReaderHandle) {
    let (tx, done) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(handle.join());
    });
    assert!(done.recv_timeout(Duration::from_secs(1)).unwrap().is_ok());
}

#[test]
fn start_patch_from_existing() {
    let log = TempLog::new(Some(&format!(
        "[test] Web root: https://example.invalid/patch/3.29.3.3/\n{}",
        area_line("old")
    )));
    let (handle, rx) = log.start();
    assert_eq!(
        receive(&rx),
        LogMessage::StartPatch(Some("3.29.3.3".into()))
    );
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn new_lines_arrive() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&(area_line("first") + &area_line("second")));
    assert_eq!(receive(&rx), event("first"));
    assert_eq!(receive(&rx), event("second"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn rotated_file_read_from_start() {
    let log = TempLog::new(Some(&area_line("old")));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    fs::remove_file(&log.path).unwrap();
    fs::write(&log.path, area_line("replacement")).unwrap();
    assert_eq!(receive(&rx), event("replacement"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn paused_drops_lines() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    handle.set_paused(true);
    log.append(&area_line("paused"));
    assert_quiet(&rx);
    handle.set_paused(false);
    log.append(&area_line("resumed"));
    assert_eq!(receive(&rx), event("resumed"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn stop_joins() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    stop(handle);
}

#[test]
fn missing_file_reports_once_and_reads_first_file_from_start() {
    let log = TempLog::new(None);
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    assert!(matches!(receive(&rx), LogMessage::Error(_)));
    assert_quiet(&rx);
    fs::write(&log.path, area_line("created")).unwrap();
    assert_eq!(receive(&rx), event("created"));
    fs::remove_file(&log.path).unwrap();
    assert!(matches!(receive(&rx), LogMessage::Error(_)));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn partial_line_waits_for_newline() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append("[test] Generating level 2 area \"partial\"");
    assert_quiet(&rx);
    log.append(" with seed 1\n");
    assert_eq!(receive(&rx), event("partial"));
    stop(handle);
}

#[test]
fn oversized_line_reports_and_recovers() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&("x".repeat(MAX_PARTIAL + 1) + "\n"));
    assert_eq!(receive(&rx), LogMessage::Oversized(1));
    log.append(&area_line("after-oversized"));
    assert_eq!(receive(&rx), event("after-oversized"));
    stop(handle);
}

#[test]
fn closed_channel_ends_reader() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    drop(rx);
    join_with_timeout(handle);
}

#[test]
fn shared_handle_allows_writer_and_replacement_identity() {
    let log = TempLog::new(Some(""));
    let old = open_shared(&log.path).unwrap();
    let old_id = identity(&old).unwrap();
    log.append("growth");
    assert_eq!(identity(&old).unwrap(), old_id);
    fs::remove_file(&log.path).unwrap();
    // 새 파일을 만들기 전에 지워진 파일의 마지막 핸들을 닫는다.
    drop(old);
    fs::write(&log.path, "replacement").unwrap();
    let replacement = open_shared(&log.path).unwrap();
    assert_ne!(identity(&replacement).unwrap(), old_id);
}

#[test]
fn stop_unblocks_full_channel_without_draining() {
    let log = TempLog::new(Some(""));
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&(area_line("first") + &area_line("second") + &area_line("third")));
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.is_empty() {
        assert!(Instant::now() < deadline, "reader did not fill channel");
        thread::sleep(Duration::from_millis(5));
    }
    // 첫 이벤트는 큐에 남겨 두고 다음 전송이 막힌 상태에서 종료한다.
    thread::sleep(Duration::from_millis(50));
    stop(handle);
    assert_eq!(receive(&rx), event("first"));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Closed));
}

#[test]
fn paused_drops_oversized_notifications() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    handle.set_paused(true);
    log.append(&("x".repeat(MAX_PARTIAL + 1) + "\n"));
    assert_quiet(&rx);
    handle.set_paused(false);
    log.append(&area_line("resumed"));
    assert_eq!(receive(&rx), event("resumed"));
    stop(handle);
}

#[test]
fn startup_sharing_failure_retries_without_replaying_existing_lines() {
    let log = TempLog::new(Some(&format!(
        "[test] Web root: https://example.invalid/patch/3.29.3.3/\n{}",
        area_line("old")
    )));
    let exclusive = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&log.path)
        .unwrap();
    let (handle, rx) = log.start();
    assert!(matches!(receive(&rx), LogMessage::Error(_)));
    assert_quiet(&rx);
    drop(exclusive);
    assert_eq!(
        receive(&rx),
        LogMessage::StartPatch(Some("3.29.3.3".into()))
    );
    assert_quiet(&rx);
    log.append(&area_line("new"));
    assert_eq!(receive(&rx), event("new"));
    stop(handle);
}
