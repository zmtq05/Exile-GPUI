use exile_core::settings::Hotkey;
use exile_platform::keys::resolve;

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
