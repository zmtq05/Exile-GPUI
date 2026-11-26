#![cfg(windows)]

use std::{
    process::{Command, Stdio},
    time::Duration,
};

use exile_platform::process::wait_process_exit;

#[test]
fn missing_pid_counts_as_exited() {
    assert!(wait_process_exit(u32::MAX, Duration::from_millis(100)).unwrap());
}

#[test]
fn running_child_times_out_then_exits() {
    // sort는 표준 입력이 닫혀야 종료하므로 첫 대기와 자연 종료가 경쟁하지 않는다.
    let mut child = Command::new("sort.exe")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let running = wait_process_exit(pid, Duration::from_millis(100));
    drop(child.stdin.take());
    let exited = wait_process_exit(pid, Duration::from_secs(5));
    if !matches!(exited, Ok(true)) {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    assert!(!running.unwrap());
    assert!(exited.unwrap());
    assert!(status.success());
}
