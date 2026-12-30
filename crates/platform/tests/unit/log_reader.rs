#![cfg(windows)]

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, TryRecvError};
use exile_core::ids::AreaId;
use exile_core::log::tail::MAX_PARTIAL;
use exile_core::log::{LogEvent, LogTime};
use exile_platform::file_id::{identity, open_shared};
use exile_platform::log_reader::{LogMessage, LogReader, LogReaderHandle, LogStatus};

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
            path: dir.join("synthetic.log"),
        };
        if let Some(contents) = contents {
            fs::write(&log.path, contents).unwrap();
        }
        log
    }

    fn start(&self) -> (LogReaderHandle, Receiver<LogMessage>) {
        let (tx, rx) = async_channel::bounded(1024);
        (LogReader::spawn(self.path.clone(), None, tx).unwrap(), rx)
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
        seed: Some(1),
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

fn start_reader_at_rotation_gate(log: &TempLog) -> (LogReaderHandle, Receiver<LogMessage>) {
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), None, tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(
        "2026/10/03 19:11:46 1 a [DEBUG Client 1] Generating level 2 area \"gate\" with seed 1\n",
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.is_empty() {
        assert!(Instant::now() < deadline, "reader did not fill channel");
        thread::sleep(Duration::from_millis(5));
    }
    (handle, rx)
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
fn start_patch_waits_for_an_unterminated_web_root() {
    let log = TempLog::new(Some(
        "[INFO Client 1] Web root: https://example.invalid/patch/3.3",
    ));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    assert_quiet(&rx);
    log.append("0.0/\r\n");
    assert_eq!(
        receive(&rx),
        LogMessage::Event(LogEvent::WebRoot {
            patch: "3.30.0".into()
        })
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
fn rotation_retries_locked_tail_and_bounds_permanent_failure() {
    for release in [true, false] {
        let log = TempLog::new(Some(""));
        let (handle, rx) = start_reader_at_rotation_gate(&log);
        log.append(&area_line("outgoing"));
        let lock = fs::File::open(&log.path).unwrap();
        lock.lock().unwrap();
        fs::rename(&log.path, log.path.with_file_name("outgoing.log")).unwrap();
        fs::write(&log.path, area_line("replacement")).unwrap();
        assert_eq!(receive(&rx), event("gate"));
        assert_eq!(receive(&rx), LogMessage::LastLine(at(46)));
        assert!(matches!(
            receive(&rx),
            LogMessage::Status(LogStatus::Unreadable { .. })
        ));
        if release {
            lock.unlock().unwrap();
            assert_eq!(receive(&rx), event("outgoing"));
        }
        assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
        assert_eq!(receive(&rx), event("replacement"));
        stop(handle);
    }
}

#[test]
fn rotation_drains_outgoing_tail_before_reading_replacement() {
    let log = TempLog::new(Some(&area_line("old")));
    let replacement = log.path.with_file_name("replacement.log");
    fs::write(&replacement, area_line("replacement")).unwrap();

    let (handle, rx) = start_reader_at_rotation_gate(&log);
    log.append(&area_line("outgoing"));
    fs::rename(&log.path, log.path.with_file_name("outgoing.log")).unwrap();
    fs::rename(replacement, &log.path).unwrap();
    assert_eq!(receive(&rx), event("gate"));
    assert_eq!(receive(&rx), LogMessage::LastLine(at(46)));
    assert_eq!(receive(&rx), event("outgoing"));
    assert_eq!(receive(&rx), event("replacement"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn rotation_drains_outgoing_tail_after_missing_path_notification() {
    let log = TempLog::new(Some(&area_line("old")));
    let (handle, rx) = start_reader_at_rotation_gate(&log);
    log.append(&area_line("outgoing"));
    fs::rename(&log.path, log.path.with_file_name("outgoing.log")).unwrap();

    assert_eq!(receive(&rx), event("gate"));
    assert_eq!(receive(&rx), LogMessage::LastLine(at(46)));
    assert!(matches!(receive(&rx),
        LogMessage::Status(LogStatus::Unreadable { path, kind: ErrorKind::NotFound, .. })
        if path == log.path
    ));
    fs::write(&log.path, area_line("replacement")).unwrap();

    assert_eq!(receive(&rx), event("outgoing"));
    assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
    assert_eq!(receive(&rx), event("replacement"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn in_place_rewrites_read_from_start_after_equal_or_longer_refill() {
    let initial = area_line("old");
    let equal = area_line("new");
    let longer = area_line("longer-replacement");
    assert_eq!(initial.len(), equal.len());
    assert!(longer.len() > equal.len());

    let log = TempLog::new(Some(&initial));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    fs::write(&log.path, equal).unwrap();
    assert_eq!(receive(&rx), event("new"));
    fs::write(&log.path, longer).unwrap();
    assert_eq!(receive(&rx), event("longer-replacement"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn immediate_resume_skips_unpolled_bytes_but_keeps_the_first_new_line() {
    let log = TempLog::new(None);
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), None, tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    assert!(matches!(
        receive(&rx),
        LogMessage::Status(LogStatus::Unreadable { .. })
    ));
    handle.set_paused(true);
    fs::write(&log.path, "").unwrap();
    assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
    log.append(&area_line("paused"));
    handle.set_paused(false);
    log.append(&area_line("resumed"));
    assert_eq!(receive(&rx), event("resumed"));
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
fn paused_partial_line_is_discarded_after_resume_even_during_rotation() {
    for rotate in [false, true] {
        let log = TempLog::new(Some(""));
        let outgoing = log.path.with_file_name("outgoing.log");
        let (handle, rx) = log.start();
        assert_eq!(receive(&rx), LogMessage::StartPatch(None));
        handle.set_paused(true);
        fs::rename(&log.path, &outgoing).unwrap();
        assert!(matches!(
            receive(&rx),
            LogMessage::Status(LogStatus::Unreadable { .. })
        ));
        let paused = area_line("paused");
        fs::write(&outgoing, paused.strip_suffix('\n').unwrap()).unwrap();
        fs::rename(&outgoing, &log.path).unwrap();
        assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));

        if rotate {
            fs::rename(&log.path, &outgoing).unwrap();
            assert!(matches!(
                receive(&rx),
                LogMessage::Status(LogStatus::Unreadable { .. })
            ));
            handle.set_paused(false);
            let mut old_file = OpenOptions::new().append(true).open(&outgoing).unwrap();
            old_file.write_all(b"\n").unwrap();
            fs::write(&log.path, area_line("resumed")).unwrap();
            assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
        } else {
            handle.set_paused(false);
            log.append(&("\n".to_owned() + &area_line("resumed")));
        }
        assert_eq!(receive(&rx), event("resumed"));
        assert_quiet(&rx);
        stop(handle);
    }
}

#[test]
fn pause_unblocks_a_full_channel_and_drops_the_rest_of_the_chunk() {
    let log = TempLog::new(Some(""));
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), None, tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&format!(
        "2026/10/03 19:11:46 1 a [INFO Client 1] synthetic timestamp\n{}{}{}",
        area_line("first"),
        area_line("second"),
        area_line("third")
    ));
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.is_empty() {
        assert!(Instant::now() < deadline, "reader did not fill channel");
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(50));
    handle.set_paused(true);
    assert_eq!(receive(&rx), event("first"));
    assert_quiet(&rx);

    handle.set_paused(false);
    log.append(&area_line("resumed"));
    assert_eq!(receive(&rx), event("resumed"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn immediate_resume_keeps_the_blocked_chunk_cancelled() {
    let log = TempLog::new(Some(""));
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), None, tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&format!(
        "{}{}{}",
        area_line("queued"),
        area_line("blocked"),
        area_line("discarded")
    ));
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.is_empty() {
        assert!(Instant::now() < deadline, "reader did not fill channel");
        thread::sleep(Duration::from_millis(5));
    }

    handle.set_paused(true);
    handle.set_paused(false);
    assert_eq!(receive(&rx), event("queued"));
    log.append(&area_line("fresh"));
    assert_eq!(receive(&rx), event("fresh"));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn missing_file_reports_once_and_reads_first_file_from_start() {
    let log = TempLog::new(None);
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    assert!(matches!(receive(&rx),
        LogMessage::Status(LogStatus::Unreadable { path, kind: ErrorKind::NotFound, reason })
        if path == log.path && !reason.is_empty()
    ));
    assert_quiet(&rx);
    fs::write(&log.path, area_line("created")).unwrap();
    assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
    assert_eq!(receive(&rx), event("created"));
    fs::remove_file(&log.path).unwrap();
    assert!(matches!(receive(&rx),
        LogMessage::Status(LogStatus::Unreadable { path, kind: ErrorKind::NotFound, .. })
        if path == log.path
    ));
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
fn dropping_reader_unblocks_a_full_channel_and_releases_its_sender() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = start_reader_at_rotation_gate(&log);
    drop(handle);
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.sender_count() != 0 {
        assert!(Instant::now() < deadline, "worker still owns the sender");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(rx.is_closed());
    assert_eq!(receive(&rx), event("gate"));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Closed));
    OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&log.path)
        .unwrap();
}

#[test]
fn resuming_a_stopped_reader_does_not_reopen_the_log() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    handle.set_paused(true);
    handle.request_stop();
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.sender_count() > 1 {
        assert!(Instant::now() < deadline, "worker has not stopped");
        thread::sleep(Duration::from_millis(5));
    }
    handle.set_paused(false);
    let exclusive = OpenOptions::new().read(true).share_mode(0).open(&log.path);
    stop(handle);
    exclusive.unwrap();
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
    drop(old);
    fs::write(&log.path, "replacement").unwrap();
    let replacement = open_shared(&log.path).unwrap();
    assert_ne!(identity(&replacement).unwrap(), old_id);
}

#[test]
fn stop_unblocks_full_channel_without_draining() {
    let log = TempLog::new(Some(""));
    let (tx, rx) = async_channel::bounded(1);
    let handle = LogReader::spawn(log.path.clone(), None, tx).unwrap();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(&(area_line("first") + &area_line("second") + &area_line("third")));
    let deadline = Instant::now() + Duration::from_secs(2);
    while rx.is_empty() {
        assert!(Instant::now() < deadline, "reader did not fill channel");
        thread::sleep(Duration::from_millis(5));
    }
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
    assert!(matches!(receive(&rx),
        LogMessage::Status(LogStatus::Unreadable { path, kind, reason })
        if path == log.path && kind != ErrorKind::NotFound && !reason.is_empty()
    ));
    assert_quiet(&rx);
    drop(exclusive);
    assert_eq!(receive(&rx), LogMessage::Status(LogStatus::Healthy));
    assert_eq!(
        receive(&rx),
        LogMessage::StartPatch(Some("3.29.3.3".into()))
    );
    assert_quiet(&rx);
    log.append(&area_line("new"));
    assert_eq!(receive(&rx), event("new"));
    stop(handle);
}

fn at(second: u8) -> LogTime {
    LogTime {
        year: 2026,
        month: 10,
        day: 3,
        hour: 19,
        minute: 11,
        second,
    }
}

#[test]
fn last_line_time_is_sent_once_per_read_even_for_non_events() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(
        "2026/10/03 19:11:46 1 a [INFO Client 1] 합성 하나\n\
         2026/10/03 19:11:47 2 b [INFO Client 1] 합성 둘\n",
    );
    assert_eq!(receive(&rx), LogMessage::LastLine(at(47)));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn last_line_time_follows_the_events_of_the_same_read() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    log.append(
        "2026/10/03 19:11:46 1 a [DEBUG Client 1] Generating level 2 area \"first\" with seed 1\n",
    );
    assert_eq!(receive(&rx), event("first"));
    assert_eq!(receive(&rx), LogMessage::LastLine(at(46)));
    assert_quiet(&rx);
    stop(handle);
}

#[test]
fn paused_lines_do_not_report_a_time() {
    let log = TempLog::new(Some(""));
    let (handle, rx) = log.start();
    assert_eq!(receive(&rx), LogMessage::StartPatch(None));
    handle.set_paused(true);
    log.append("2026/10/03 19:11:46 1 a [INFO Client 1] 멈춤 중\n");
    assert_quiet(&rx);
    handle.set_paused(false);
    log.append("2026/10/03 19:11:48 1 a [INFO Client 1] 다시\n");
    assert_eq!(receive(&rx), LogMessage::LastLine(at(48)));
    stop(handle);
}
