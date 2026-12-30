#![cfg(windows)]

//! 다른 시험 스레드의 핸들이 집계되지 않도록 별도 실행 파일에서 검사한다.

use std::time::Duration;

use exile_platform::{elevation, file_id, game, instance, process};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

fn handle_count() -> u32 {
    let mut count = 0;
    // SAFETY: 현재 프로세스의 의사 핸들을 빌리고 호출 동안 쓸 수 있는 출력 변수를 넘긴다.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
    count
}

#[test]
fn handles_return_to_baseline_after_success_error_and_early_return() {
    let pid = std::process::id();
    let created = process::current_process_creation_time().unwrap();
    let executable = std::env::current_exe().unwrap();
    let names = [executable
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()];
    let mutex = format!("Local\\Exile-lifetime-mutex-{pid}");
    let event = format!("Local\\Exile-lifetime-event-{pid}");
    let exercise = || {
        let _owner = instance::single_instance(&mutex).unwrap().unwrap();
        assert!(instance::single_instance(&mutex).unwrap().is_none());
        assert!(instance::create_wake_receiver(&mutex).is_err());
        let receiver = instance::create_wake_receiver(&event).unwrap();
        assert!(instance::signal_wake(&event));
        assert!(receiver.try_take());
        assert!(!receiver.try_take());

        assert!(game::is_process_running(&names));
        assert!(process::start_time(pid).is_some());
        assert!(!process::wait_process_instance_exit(pid, created, Duration::ZERO).unwrap());
        assert!(process::wait_process_instance_exit(pid, created ^ 1, Duration::ZERO).unwrap());
        assert_eq!(
            elevation::is_elevated(pid).unwrap(),
            elevation::self_elevated()
        );
        assert!(elevation::is_elevated(0).is_err());
        let file = file_id::open_shared(&executable).unwrap();
        file_id::identity(&file).unwrap();
    };

    exercise();
    let before = handle_count();
    for _ in 0..32 {
        exercise();
    }
    assert_eq!(handle_count(), before);
}
