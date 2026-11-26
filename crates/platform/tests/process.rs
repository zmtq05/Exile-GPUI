#![cfg(windows)]

use std::{os::windows::process::CommandExt, process::Command, time::Duration};

use exile_platform::process::wait_process_exit;

#[test]
fn missing_pid_counts_as_exited() {
    assert!(wait_process_exit(u32::MAX, Duration::from_millis(100)).unwrap());
}

#[test]
fn running_child_times_out_then_exits() {
    let mut child = Command::new("cmd")
        .arg("/c")
        .raw_arg("ping -n 3 127.0.0.1 >nul")
        .spawn()
        .unwrap();
    let pid = child.id();
    let running = wait_process_exit(pid, Duration::from_millis(100));
    let exited = wait_process_exit(pid, Duration::from_secs(5));
    if !matches!(exited, Ok(true)) {
        let _ = child.kill();
    }
    child.wait().unwrap();
    assert!(!running.unwrap());
    assert!(exited.unwrap());
}
