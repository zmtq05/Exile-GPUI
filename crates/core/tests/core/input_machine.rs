use exile_core::input::*;

fn m() -> KeyMachine {
    KeyMachine::new(ActionKey::GuideNext, 1000)
}
fn short() -> Option<Action> {
    Some(Action {
        key: ActionKey::GuideNext,
        phase: ActionPhase::Short,
    })
}
fn long() -> Option<Action> {
    Some(Action {
        key: ActionKey::GuideNext,
        phase: ActionPhase::Long,
    })
}

#[test]
fn fifty_short_presses() {
    let mut k = m();
    let mut n = 0;
    for i in 0..50u32 {
        let t = i * 200;
        k.on_event(RawKey::Down, t);
        if k.on_event(RawKey::Up, t + 80) == short() {
            n += 1
        }
    }
    assert_eq!(n, 50);
}

#[test]
fn autorepeat_ignored() {
    let mut k = m();
    assert_eq!(k.on_event(RawKey::Down, 0), None);
    assert_eq!(k.on_event(RawKey::Down, 30), None);
    assert_eq!(k.on_event(RawKey::Up, 60), short());
}

#[test]
fn long_fires_once_at_deadline() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    assert_eq!(k.deadline(), Some(1000));
    assert_eq!(k.on_deadline(999), None);
    assert_eq!(k.on_deadline(1000), long());
    assert_eq!(k.on_event(RawKey::Down, 1030), None);
    assert_eq!(k.on_event(RawKey::Up, 1200), None);
}

#[test]
fn release_after_deadline_without_timer_is_long() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    assert_eq!(k.on_event(RawKey::Up, 1001), long());
}

#[test]
fn wraparound_long() {
    let mut k = m();
    let t0 = u32::MAX - 100;
    k.on_event(RawKey::Down, t0);
    assert_eq!(k.deadline(), Some(899));
    assert_eq!(k.on_deadline(898), None);
    assert_eq!(k.on_deadline(899), long());
}

#[test]
fn reset_then_normal() {
    let mut k = m();
    k.on_event(RawKey::Down, 0);
    k.reset();
    assert_eq!(k.on_event(RawKey::Up, 50), None);
    k.on_event(RawKey::Down, 100);
    assert_eq!(k.on_event(RawKey::Up, 150), short());
}
