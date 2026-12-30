#![cfg(windows)]

use std::{
    process::{Command, Stdio},
    time::Duration,
};

use exile_platform::process::{is_windows_executable, wait_process_exit};

#[test]
fn executable_type_is_checked_without_launching_the_file() {
    let current = std::env::current_exe().unwrap();
    assert!(is_windows_executable(&current));
    let mut malformed = current.into_os_string();
    malformed.push("\0.missing");
    assert!(!is_windows_executable(std::path::Path::new(&malformed)));
    assert!(!is_windows_executable(std::path::Path::new("")));
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("잘못된 앱.exe");
    assert!(!is_windows_executable(&exe));
    std::fs::write(&exe, b"not an exe").unwrap();
    assert!(!is_windows_executable(&exe));
}

#[test]
fn missing_pid_counts_as_exited() {
    assert!(wait_process_exit(u32::MAX, Duration::from_millis(100)).unwrap());
}

#[test]
fn running_child_times_out_then_exits() {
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
