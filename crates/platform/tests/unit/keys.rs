use exile_core::settings::Hotkey;
use exile_platform::keys::{input_key_label, input_key_name, key_name_param, resolve};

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
fn navigation_keys_and_numpad_differ_only_by_the_extended_bit() {
    for (navigation, numpad, scan) in [
        ("Home", "Num7", 0x47),
        ("Up", "Num8", 0x48),
        ("PageUp", "Num9", 0x49),
        ("Left", "Num4", 0x4B),
        ("Right", "Num6", 0x4D),
        ("End", "Num1", 0x4F),
        ("Down", "Num2", 0x50),
        ("PageDown", "Num3", 0x51),
        ("Insert", "Num0", 0x52),
        ("Delete", "NumDot", 0x53),
    ] {
        let index = |name| resolve(&Hotkey::parse(name).unwrap()).unwrap().index();
        assert_eq!(index(navigation), scan | 0x100, "{navigation}");
        assert_eq!(index(numpad), scan, "{numpad}");
    }
}

#[test]
fn numpad_operators_do_not_share_the_main_row_keys() {
    for (name, index) in [
        ("Num5", 0x4C),
        ("NumMul", 0x37),
        ("NumSub", 0x4A),
        ("NumAdd", 0x4E),
        ("NumDiv", 0x135),
    ] {
        let key = resolve(&Hotkey::parse(name).unwrap()).unwrap();
        assert_eq!(key.index(), index, "{name}");
    }
}

#[test]
fn every_symbol_key_resolves_to_its_own_scan_code() {
    let mut scans: Vec<_> = "`-=[]\\;',./"
        .chars()
        .map(|c| {
            resolve(&Hotkey::parse(&c.to_string()).unwrap())
                .unwrap()
                .index()
        })
        .collect();
    scans.sort_unstable();
    scans.dedup();
    assert_eq!(scans.len(), 11);
}

#[test]
fn key_name_param_packs_scan_code_and_extended_bit() {
    assert_eq!(key_name_param(0x3E), 0x003E_0000);
    assert_eq!(key_name_param(0x3A), 0x003A_0000);
    assert_eq!(key_name_param(0x11D), 0x011D_0000);
}

#[cfg(windows)]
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
fn invalid_index_does_not_alias_a_valid_scan_code() {
    assert_eq!(input_key_name(0x23e), "0x23E");
    assert_eq!(input_key_name(u16::MAX), "0xFFFF");
}

#[cfg(not(windows))]
#[test]
fn key_names_without_windows_use_the_hex_index() {
    assert_eq!(input_key_name(0x3e), "0x3E");
    assert!(!exile_platform::keys::numpad_down("0"));
    assert_eq!(exile_platform::keys::last_input_age(), None);
}
