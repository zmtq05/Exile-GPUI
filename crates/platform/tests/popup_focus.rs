use exile_core::input::scene::DigitTarget::Purchase;
use exile_core::input::{Mode, OmniProfile, build_tables};
use exile_core::settings::Settings;
use exile_platform::hook::{Dispatcher, KeyEvent};
use exile_platform::keys;

#[test]
fn held_digits_do_not_select_rows_in_a_reopened_popup() {
    let tables = build_tables(&Settings::default(), keys::resolve).unwrap();
    let mut dispatcher = Dispatcher::new(tables, 1000, 200, 200);
    let owner = std::cell::Cell::new(None);
    let key = |d: &mut Dispatcher, index, pressed, foreground| {
        let event = KeyEvent {
            index,
            pressed,
            time: 0,
            injected: false,
            ours: false,
            digit: owner.get(),
        };
        let verdict = d
            .on_key(
                event,
                foreground,
                Mode::Default,
                OmniProfile::Immediate,
                || true,
            )
            .unwrap();
        (verdict.consume, verdict.digit)
    };
    let (one, two) = (0x02, 0x03);

    owner.set(Some(Purchase(41)));
    assert_eq!(
        key(&mut dispatcher, one, true, true),
        (true, Some((1, Purchase(41))))
    );
    dispatcher.reset(); // 전경을 잃고 이전 팝업이 닫혔다.
    owner.set(None);
    assert_eq!(key(&mut dispatcher, two, true, false), (false, None));

    dispatcher.reset(); // 두 키를 모두 누른 채 새 팝업으로 돌아왔다.
    owner.set(Some(Purchase(42)));
    for (index, consumed) in [(one, true), (two, false)] {
        assert_eq!(key(&mut dispatcher, index, true, true), (consumed, None));
        assert_eq!(key(&mut dispatcher, index, false, true), (consumed, None));
    }
    assert_eq!(
        key(&mut dispatcher, two, true, true),
        (true, Some((2, Purchase(42))))
    );
}
