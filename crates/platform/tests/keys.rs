use exile_core::settings::Hotkey;
use exile_platform::keys::{
    input_key_label, input_key_name, key_name_param, local_ms_of_day, resolve,
};

#[test]
fn resolves_f4_and_capslock() {
    let r = resolve(&Hotkey::parse("F4").unwrap()).unwrap();
    assert_eq!(
        (r.vk, r.scan, r.extended, r.modifiers),
        (0x73, 0x3E, false, 0)
    );
    assert_eq!(
        resolve(&Hotkey::parse("CapsLock").unwrap()).unwrap().scan,
        0x3A
    );
    let q = resolve(&Hotkey::parse("Ctrl+Shift+Q").unwrap()).unwrap();
    assert_eq!((q.vk, q.scan, q.modifiers), (0x51, 0x10, 3));
}

#[test]
fn backtick_resolves_to_oem_3_with_modifiers() {
    let key = resolve(&Hotkey::parse("Ctrl+`").unwrap()).unwrap();
    assert_eq!(key.vk, 0xC0);
    assert_ne!(key.scan, 0);
    assert_eq!(key.modifiers, 1);
}

#[test]
fn key_name_param_packs_scan_code_and_extended_bit() {
    assert_eq!(key_name_param(0x3E), 0x003E_0000);
    assert_eq!(key_name_param(0x3A), 0x003A_0000);
    // 오른쪽 Ctrl: 스캔 코드 0x1D에 확장 비트(24).
    assert_eq!(key_name_param(0x11D), 0x011D_0000);
}

#[test]
fn recorded_index_becomes_the_windows_key_name() {
    assert_eq!(input_key_name(0x3E), "F4");
    let left = input_key_name(0x1D);
    let right = input_key_name(0x11D);
    assert!(!left.is_empty() && !left.starts_with("0x"), "{left}");
    assert!(!right.is_empty() && !right.starts_with("0x"), "{right}");
    assert_ne!(left, right, "확장 비트가 이름에 반영돼야 한다");
}

#[test]
fn unnamed_index_falls_back_to_hex_index() {
    assert_eq!(input_key_label("", 0x3A), "0x3A");
    assert_eq!(input_key_label("", 0x11D), "0x11D");
    assert_eq!(input_key_label("F4", 0x3E), "F4");
}

#[test]
fn local_clock_is_a_millisecond_of_day() {
    assert!(local_ms_of_day() < 86_400_000);
}
