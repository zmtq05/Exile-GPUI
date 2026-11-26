use exile_app::{
    restart::{may_check_single_instance, parse, take_from_env},
    ui::settings_window::SettingsSection,
};

#[test]
fn parse_accepts_pid_and_token() {
    for (encoded, section) in [
        ("12:character", SettingsSection::Character),
        ("12:display", SettingsSection::Display),
        ("12:input", SettingsSection::Input),
        ("12:advanced", SettingsSection::Advanced),
    ] {
        let request = parse(encoded).unwrap();
        assert_eq!(request.pid, 12);
        assert_eq!(request.section, section);
    }
}

#[test]
fn parse_rejects_bad_values() {
    for value in ["", "12", "x:input", "12:unknown", "12:input:advanced"] {
        assert!(parse(value).is_none(), "{value:?}");
    }
}

#[test]
fn take_from_env_removes_variable() {
    for (value, expected) in [
        ("12:input", Some((12, SettingsSection::Input))),
        ("invalid", None),
    ] {
        // SAFETY: Windows에서는 환경 변수 변경이 다른 스레드와 경쟁해도 안전하다.
        unsafe { std::env::set_var("EXILE_GPUI_RESTART", value) };
        assert_eq!(
            take_from_env().map(|request| (request.pid, request.section)),
            expected
        );
        assert!(std::env::var_os("EXILE_GPUI_RESTART").is_none());
    }
}

#[test]
fn startup_checks_single_instance_only_after_exit_or_without_restart() {
    for (wait, starts) in [
        (None, true),
        (Some(Ok(true)), true),
        (Some(Ok(false)), false),
        (Some(Err("OpenProcess failed")), false),
    ] {
        // 단일 실행 뮤텍스가 비어 있어도 실패한 대기 뒤에는 잡지 않는다.
        let available_singleton = || Some(());
        let instance = may_check_single_instance(wait.as_ref())
            .then(available_singleton)
            .flatten();
        assert_eq!(instance.is_some(), starts, "{wait:?}");
    }
}
