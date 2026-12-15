#![cfg(windows)]

use std::{path::Path, sync::atomic::Ordering};

use exile_core::input::OmniProfile::Immediate;
use exile_core::input::{
    Action, ActionKey, ActionPhase, BindingKind, Mode, OmniProfile, build_tables,
};
use exile_core::settings::{Hotkey, Settings};
use exile_platform::hook::{Dispatcher, HookEvent, HookStats, KeyEvent, ReplayTap, emit};
use exile_platform::keys;

// Retry는 훅 스레드 내부 구현이므로 제품의 공개 API를 늘리지 않고 시험한다.
#[allow(dead_code)]
#[path = "../../src/hook/dispatch.rs"]
mod dispatch;
#[allow(dead_code)]
#[path = "../../src/hook/wheel.rs"]
mod wheel;

#[test]
fn full_queue_preserves_both_tree_hide_releases_and_each_tree_hold_release() {
    use dispatch::{EventRetry, HookEvent, HookStats};

    let (tx, rx) = async_channel::bounded(1);
    let mut retry = EventRetry::default();
    let stats = HookStats::default();
    let filler = HookEvent::DismissItemMenu { id: 1 };
    tx.try_send(filler).unwrap();

    let releases = [
        ActionKey::TreeHide,
        ActionKey::TreeAscendancy(1),
        ActionKey::TreeHide,
        ActionKey::TreeAscendancy(4),
    ]
    .into_iter()
    .enumerate()
    .map(|(at, key)| HookEvent::Action {
        action: Action {
            key,
            phase: ActionPhase::Release,
        },
        at: at as u32,
    })
    .collect::<Vec<_>>();
    for &release in &releases {
        assert!(!retry.emit(&tx, release, &stats, true));
    }

    assert_eq!(rx.try_recv(), Ok(filler));
    for release in releases {
        assert!(!retry.accepts_input(&tx, &stats, true));
        assert_eq!(rx.try_recv(), Ok(release));
    }
    assert!(retry.accepts_input(&tx, &stats, true));
}

#[test]
fn full_queue_delivers_latest_gem_cut_alt_release_before_new_input() {
    use dispatch::{EventRetry, HookEvent, HookStats};

    let (tx, rx) = async_channel::bounded(1);
    let mut retry = EventRetry::default();
    let stats = HookStats::default();
    let filler = HookEvent::DismissItemMenu { id: 1 };
    let release = HookEvent::GemCutAlt { id: 2, held: false };
    tx.try_send(filler).unwrap();
    assert!(!retry.emit(
        &tx,
        HookEvent::GemCutAlt { id: 2, held: true },
        &stats,
        true
    ));
    assert!(!retry.emit(&tx, release, &stats, true));

    assert_eq!(rx.try_recv(), Ok(filler));
    assert!(!retry.accepts_input(&tx, &stats, true));
    assert_eq!(rx.try_recv(), Ok(release));
    assert!(retry.accepts_input(&tx, &stats, true));
}

#[test]
fn gem_cut_alt_release_replaces_pending_press_when_a_slot_opens() {
    use dispatch::{EventRetry, HookEvent, HookStats};

    let (tx, rx) = async_channel::bounded(1);
    let mut retry = EventRetry::default();
    let stats = HookStats::default();
    let filler = HookEvent::DismissItemMenu { id: 1 };
    let release = HookEvent::GemCutAlt { id: 2, held: false };
    tx.try_send(filler).unwrap();
    assert!(!retry.emit(
        &tx,
        HookEvent::GemCutAlt { id: 2, held: true },
        &stats,
        true
    ));
    assert_eq!(rx.try_recv(), Ok(filler));

    assert!(retry.emit(&tx, release, &stats, true));
    assert_eq!(rx.try_recv(), Ok(release));
    assert!(retry.accepts_input(&tx, &stats, true));
}

fn dispatcher() -> Dispatcher {
    let mut s = Settings::default();
    s.hotkeys.guide_prev = Hotkey::parse("Ctrl+F5").unwrap();
    s.hotkeys.guide_next = Hotkey::parse("F4").unwrap();
    let tables = build_tables(&s, keys::resolve).unwrap();
    Dispatcher::new(tables, 1000, 200, 200)
}

fn ev(index: u16, pressed: bool, time: u32) -> KeyEvent {
    KeyEvent {
        index,
        pressed,
        time,
        injected: false,
        ours: false,
    }
}

#[test]
fn guide_hint_short_tap_replays_the_bound_extended_scan_and_modifiers() {
    let mut settings = Settings::default();
    let hint = Hotkey::parse("Ctrl+Enter").unwrap();
    settings.hotkeys.guide_hint = Some(hint);
    let tables = build_tables(&settings, |hotkey| {
        let mut resolved = keys::resolve(hotkey)?;
        if *hotkey == hint {
            resolved.extended = true;
        }
        Ok(resolved)
    })
    .unwrap();
    let mut d = Dispatcher::new(tables, 1000, 200, 200);
    let index = 0x11c;
    let start = u32::MAX - 100;
    d.on_key(
        ev(0x1d, true, start - 1),
        true,
        Mode::Default,
        Immediate,
        || true,
    );
    for time in [start, start + 50] {
        let down = d
            .on_key(
                ev(index, true, time),
                true,
                Mode::Default,
                Immediate,
                || true,
            )
            .unwrap();
        assert!(down.consume);
        assert_eq!(down.action, None);
        assert_eq!(down.replay_tap, None);
    }
    d.on_key(
        ev(0x1d, false, start + 60),
        true,
        Mode::Default,
        Immediate,
        || true,
    );
    let up = d
        .on_key(
            ev(index, false, start.wrapping_add(199)),
            true,
            Mode::Default,
            Immediate,
            || true,
        )
        .unwrap();
    assert!(up.consume);
    assert_eq!(
        up.replay_tap,
        Some(ReplayTap {
            scan: index,
            modifiers: hint.modifiers.0
        })
    );
    assert_eq!(up.action, None);
    d.on_deadline(start.wrapping_add(200), |_| panic!("짧게 뗀 뒤 힌트 표시"));
}

#[test]
fn guide_hint_long_hold_never_replays_with_or_without_a_timer() {
    let mut d = dispatcher();
    let key = |d: &mut Dispatcher, pressed, time| {
        let verdict = d
            .on_key(
                ev(0x0f, pressed, time),
                true,
                Mode::Default,
                Immediate,
                || true,
            )
            .unwrap();
        assert!(verdict.consume);
        assert_eq!(verdict.replay_tap, None);
        verdict
    };
    let hint = |phase| Action {
        key: ActionKey::GuideHint,
        phase,
    };
    assert_eq!(key(&mut d, true, 100).action, None);
    assert_eq!(key(&mut d, true, 150).action, None);
    d.on_deadline(299, |_| panic!("200 ms 전에 표시"));
    let mut actions = Vec::new();
    d.on_deadline(300, |action| actions.push(action));
    assert_eq!(actions, [hint(ActionPhase::Long)]);
    assert_eq!(key(&mut d, true, 310).action, None);
    let up = key(&mut d, false, 320);
    assert_eq!(up.action, Some(hint(ActionPhase::Release)));
    assert_eq!(up.trailing_action, None);

    for (start, elapsed) in [(500, 200), (900, 201)] {
        assert_eq!(key(&mut d, true, start).action, None);
        let up = key(&mut d, false, start + elapsed);
        assert_eq!(up.action, Some(hint(ActionPhase::Long)));
        assert_eq!(up.trailing_action, Some(hint(ActionPhase::Release)));
        d.on_deadline(start + elapsed + 1, |_| panic!("뗀 뒤 다시 표시"));
    }
}

#[test]
fn guide_hint_uses_release_timestamp_even_if_the_timer_has_fired() {
    let mut d = dispatcher();
    let scan = 0x0f;
    let start = u32::MAX - 100;
    for (elapsed, replay) in [(199, Some(ReplayTap { scan, modifiers: 0 })), (200, None)] {
        let down = d
            .on_key(
                ev(scan, true, start),
                true,
                Mode::Default,
                Immediate,
                || true,
            )
            .unwrap();
        assert!(down.consume);
        let mut opened = None;
        d.on_deadline(start.wrapping_add(201), |action| opened = Some(action));
        assert_eq!(
            opened,
            Some(Action {
                key: ActionKey::GuideHint,
                phase: ActionPhase::Long
            })
        );
        let up = d
            .on_key(
                ev(scan, false, start.wrapping_add(elapsed)),
                true,
                Mode::Default,
                Immediate,
                || true,
            )
            .unwrap();
        assert!(up.consume);
        assert_eq!(up.replay_tap, replay);
        assert_eq!(
            up.action,
            Some(Action {
                key: ActionKey::GuideHint,
                phase: ActionPhase::Release
            })
        );
        assert_eq!(up.trailing_action, None);
    }
}

#[test]
fn guide_hint_does_not_intercept_background_or_unbound_modifier_combos() {
    let mut d = dispatcher();
    let key = |d: &mut Dispatcher, index, pressed, time, foreground| {
        let verdict = d
            .on_key(
                ev(index, pressed, time),
                foreground,
                Mode::Default,
                Immediate,
                || true,
            )
            .unwrap();
        assert!(!verdict.consume);
        assert_eq!(verdict.action, None);
        assert_eq!(verdict.replay_tap, None);
    };
    key(&mut d, 0x0f, true, 100, false);
    key(&mut d, 0x0f, true, 120, true);
    key(&mut d, 0x0f, false, 130, true);
    for modifier in [0x2a, 0x38] {
        key(&mut d, modifier, true, 200, true);
        key(&mut d, 0x0f, true, 210, true);
        key(&mut d, modifier, false, 220, true);
        key(&mut d, 0x0f, true, 230, true);
        key(&mut d, 0x0f, false, 240, true);
    }
}

#[test]
fn popup_only_consumes_unmodified_foreground_top_row() {
    let mut d = dispatcher();
    d.set_acquire_digits(20, 42);
    let key = |d: &mut Dispatcher, index, pressed, fg| {
        d.on_key(ev(index, pressed, 0), fg, Mode::Default, Immediate, || true)
            .unwrap()
    };
    for (index, foreground) in [(0x4f, true), (0xb, true), (2, false)] {
        assert!(!key(&mut d, index, true, foreground).consume);
        assert!(!key(&mut d, index, false, true).consume);
    }
    for modifier in [0x1d, 0x2a, 0x38, 0x15b] {
        key(&mut d, modifier, true, true);
        assert!(!key(&mut d, 2, true, true).consume);
        key(&mut d, modifier, false, true);
        assert!(!key(&mut d, 2, false, true).consume);
    }
    assert_eq!(key(&mut d, 0xa, true, true).acquire_digit, Some((9, 42)));
}

#[test]
fn f4_short_consumes_both_edges() {
    let mut d = dispatcher();
    let a = d
        .on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(a.consume);
    assert_eq!(a.action, None);
    let b = d
        .on_key(ev(0x3E, false, 80), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(b.consume);
    assert_eq!(b.action.unwrap().phase, ActionPhase::Short);
}

#[test]
fn blocked_release_after_focus_loss() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true);
    let up = d
        .on_key(ev(0x3E, false, 90), false, Mode::Default, Immediate, || {
            true
        })
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action.unwrap().phase, ActionPhase::Short);
}

#[test]
fn ctrl_released_first_still_short() {
    let mut d = dispatcher();
    d.on_key(ev(0x1D, true, 0), true, Mode::Default, Immediate, || true);
    assert!(
        d.on_key(ev(0x3F, true, 10), true, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
    assert!(
        !d.on_key(ev(0x1D, false, 20), true, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
    let up = d
        .on_key(ev(0x3F, false, 60), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(
        up.action.unwrap(),
        Action {
            key: ActionKey::GuidePrev,
            phase: ActionPhase::Short
        }
    );
}

#[test]
fn extra_modifier_passes() {
    let mut d = dispatcher();
    d.on_key(ev(0x2A, true, 0), true, Mode::Default, Immediate, || true);
    let v = d
        .on_key(ev(0x3E, true, 10), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!v.consume);
    assert_eq!(v.action, None);
}

#[test]
fn not_foreground_passes() {
    let mut d = dispatcher();
    assert!(
        !d.on_key(ev(0x3E, true, 0), false, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
}

#[test]
fn own_injection_ignored_other_injection_judged() {
    let mut d = dispatcher();
    assert!(
        d.on_key(
            KeyEvent {
                injected: true,
                ours: true,
                ..ev(0x3E, true, 0)
            },
            true,
            Mode::Default,
            Immediate,
            || true,
        )
        .is_none()
    );
    assert!(
        d.on_key(
            KeyEvent {
                injected: true,
                ours: false,
                ..ev(0x3E, true, 0)
            },
            true,
            Mode::Default,
            Immediate,
            || true,
        )
        .unwrap()
        .consume
    );
}

#[test]
fn reset_keeps_block_but_drops_judgement() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true);
    d.reset();
    let up = d
        .on_key(ev(0x3E, false, 50), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, None);
}

#[test]
fn deadline_emits_long() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true);
    assert_eq!(d.next_deadline(0), Some(1000));
    let mut got = vec![];
    d.on_deadline(1000, |a| got.push(a));
    assert_eq!(
        got,
        vec![Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Long
        }]
    );
}

#[test]
fn emit_counts_overflow() {
    let (tx, _rx) = async_channel::bounded(1);
    let s = HookStats::default();
    emit(&tx, HookEvent::Foreground(true), &s);
    emit(&tx, HookEvent::Foreground(false), &s);
    assert_eq!(s.overflow.load(Ordering::Relaxed), 1);
}

#[test]
fn modes_use_their_own_table_and_modifier_state_survives_focus_loss() {
    let mut d = dispatcher();
    assert!(
        d.on_key(ev(0x3E, true, 0), true, Mode::Tree, Immediate, || true)
            .unwrap()
            .consume
    );
    d.on_key(ev(0x3E, false, 10), true, Mode::Tree, Immediate, || true);
    d.on_key(ev(0x38, true, 20), true, Mode::Tree, Immediate, || true);
    d.on_key(ev(0x38, false, 30), false, Mode::Tree, Immediate, || true);
    assert!(
        d.on_key(ev(0x3E, true, 40), true, Mode::Tree, Immediate, || true)
            .unwrap()
            .consume
    );
}

#[test]
fn modifier_key_is_recorded_and_passed() {
    let mut d = dispatcher();
    let v = d
        .on_key(ev(0x1D, true, 5), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!v.consume);
    assert_eq!(v.record.index, 0x1D);
    assert_eq!(v.record.time, 5);
    assert!(!v.record.consumed);
}

#[test]
fn auto_repeat_of_blocked_key_is_consumed_without_restarting() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true);
    let r = d
        .on_key(ev(0x3E, true, 500), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(r.consume);
    assert_eq!(r.action, None);
    let up = d
        .on_key(
            ev(0x3E, false, 1200),
            true,
            Mode::Default,
            Immediate,
            || true,
        )
        .unwrap();
    assert_eq!(up.action.unwrap().phase, ActionPhase::Long);
}

#[test]
fn passed_press_stays_passed_through_repeat_and_release() {
    let mut d = dispatcher();
    d.on_key(ev(0x2A, true, 0), true, Mode::Default, Immediate, || true);
    assert!(
        !d.on_key(ev(0x3E, true, 10), true, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
    d.on_key(ev(0x2A, false, 20), true, Mode::Default, Immediate, || true);
    let rep = d
        .on_key(ev(0x3E, true, 30), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!rep.consume);
    assert_eq!(rep.action, None);
    let up = d
        .on_key(
            ev(0x3E, false, 1500),
            true,
            Mode::Default,
            Immediate,
            || true,
        )
        .unwrap();
    assert!(!up.consume);
    assert_eq!(up.action, None);
    let mut got = vec![];
    d.on_deadline(5000, |a| got.push(a));
    assert!(got.is_empty());
    assert_eq!(d.next_deadline(0), None);
}

#[test]
fn key_pressed_outside_game_keeps_passing_after_focus_returns() {
    let mut d = dispatcher();
    assert!(
        !d.on_key(ev(0x3E, true, 0), false, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
    let rep = d
        .on_key(ev(0x3E, true, 10), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!rep.consume);
    assert_eq!(rep.action, None);
    let up = d
        .on_key(ev(0x3E, false, 20), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!up.consume);
    assert_eq!(up.action, None);
    assert!(
        d.on_key(ev(0x3E, true, 30), true, Mode::Default, Immediate, || true)
            .unwrap()
            .consume
    );
}

#[test]
fn next_deadline_returns_overdue_before_later() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default, Immediate, || true);
    d.on_key(ev(0x1D, true, 900), true, Mode::Default, Immediate, || true);
    d.on_key(ev(0x3F, true, 900), true, Mode::Default, Immediate, || true);
    assert_eq!(d.next_deadline(1100), Some(1000));
}

#[test]
fn next_deadline_handles_wraparound() {
    let mut d = dispatcher();
    d.on_key(
        ev(0x3E, true, u32::MAX - 10),
        true,
        Mode::Default,
        Immediate,
        || true,
    );
    assert_eq!(d.next_deadline(u32::MAX), Some(989));
}

#[test]
fn wheel_table_used_when_mode_wheel() {
    let mut d = dispatcher();
    let v = d
        .on_key(ev(0x01, true, 0), true, Mode::Wheel, Immediate, || true)
        .unwrap();
    assert!(v.consume);
    assert_eq!(
        v.action,
        Some(Action {
            key: ActionKey::WheelExit,
            phase: ActionPhase::Press
        })
    );
    let up = d
        .on_key(ev(0x01, false, 1), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(up.consume);
}

#[test]
fn esc_passes_in_default_mode() {
    let mut d = dispatcher();
    let v = d
        .on_key(ev(0x01, true, 0), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(!v.consume);
    assert_eq!(v.action, None);
}

#[test]
fn omni_press_consumed_and_reported() {
    let mut d = dispatcher();
    let index = keys::resolve(&Settings::default().hotkeys.omni)
        .unwrap()
        .index();
    let v = d
        .on_key(ev(index, true, 0), true, Mode::Default, Immediate, || true)
        .unwrap();
    assert!(v.consume);
    assert_eq!(
        v.action,
        Some(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press
        })
    );
}

fn omni_index(settings: &Settings) -> u16 {
    keys::resolve(&settings.hotkeys.omni).unwrap().index()
}

fn omni_press(
    d: &mut Dispatcher,
    index: u16,
    mode: Mode,
    profile: OmniProfile,
    time: u32,
) -> Option<Action> {
    let verdict = d
        .on_key(ev(index, true, time), true, mode, profile, || true)
        .unwrap();
    assert!(verdict.consume);
    verdict.action
}

fn omni_action(phase: ActionPhase) -> Action {
    Action {
        key: ActionKey::Omni,
        phase,
    }
}

#[test]
fn short_before_200_long_at_200_only_once() {
    let settings = Settings::default();
    let tables = build_tables(&settings, keys::resolve).unwrap();
    let index = omni_index(&settings);
    let mut d = Dispatcher::new(
        tables,
        settings.timing.long_press_ms,
        settings.timing.omni_long_press_ms,
        settings.timing.guide_hint_hold_ms,
    );
    let profile = OmniProfile::ShortLong;
    let mut due = Vec::new();

    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, 0),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(d.next_deadline(0), Some(200));
    d.on_deadline(199, |action| due.push(action));
    assert!(due.is_empty());
    let up = d
        .on_key(ev(index, false, 199), true, Mode::Default, profile, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, Some(omni_action(ActionPhase::Short)));
    d.on_deadline(200, |action| due.push(action));
    assert!(due.is_empty());

    let start = u32::MAX - 100;
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, start),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(d.next_deadline(start), Some(99));
    d.on_deadline(98, |action| due.push(action));
    assert!(due.is_empty());
    d.on_deadline(99, |action| due.push(action));
    d.on_deadline(100, |action| due.push(action));
    assert_eq!(due, [omni_action(ActionPhase::Long)]);
    let up = d
        .on_key(ev(index, false, 101), true, Mode::Default, profile, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, None);
    assert_eq!(d.next_deadline(101), None);
}

#[test]
fn profile_changes_mid_press_are_latched() {
    let index = omni_index(&Settings::default());
    let mut d = dispatcher();
    let immediate = OmniProfile::Immediate;
    let short_long = OmniProfile::ShortLong;

    assert_eq!(
        omni_press(&mut d, index, Mode::Default, short_long, 0),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(omni_press(&mut d, index, Mode::Tree, immediate, 100), None);
    assert_eq!(d.next_deadline(100), Some(200));
    let up = d
        .on_key(ev(index, false, 199), true, Mode::Tree, immediate, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, Some(omni_action(ActionPhase::Short)));

    assert_eq!(
        omni_press(&mut d, index, Mode::Default, immediate, 300),
        Some(omni_action(ActionPhase::Press)),
    );
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, short_long, 500),
        None,
    );
    assert_eq!(d.next_deadline(500), None);
    let up = d
        .on_key(
            ev(index, false, 501),
            true,
            Mode::Default,
            short_long,
            || true,
        )
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, Some(omni_action(ActionPhase::Release)));
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, short_long, 600),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(d.next_deadline(600), Some(800));
}

#[test]
fn immediate_omni_has_no_delayed_long() {
    let index = omni_index(&Settings::default());
    let mut d = dispatcher();
    let profile = OmniProfile::Immediate;
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, 0),
        Some(omni_action(ActionPhase::Press)),
    );
    assert_eq!(d.next_deadline(0), None);
    d.on_deadline(200, |action| panic!("unexpected {action:?}"));
    let up = d
        .on_key(ev(index, false, 300), true, Mode::Default, profile, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, Some(omni_action(ActionPhase::Release)));
}

#[test]
fn omni_machine_is_preallocated_without_shortlong_binding() {
    let settings = Settings::default();
    let tables = build_tables(&settings, keys::resolve).unwrap();
    let key = keys::resolve(&settings.hotkeys.omni).unwrap();
    for table in &tables {
        assert_eq!(
            table.get(key.index(), key.modifiers).unwrap().kind,
            BindingKind::PressRelease,
        );
    }
    let mut d = Dispatcher::new(tables, 1000, 350, 200);
    assert_eq!(
        omni_press(
            &mut d,
            key.index(),
            Mode::Default,
            OmniProfile::ShortLong,
            20
        ),
        Some(omni_action(ActionPhase::Pending)),
    );
    assert_eq!(d.next_deadline(20), Some(370));
}

#[test]
fn wheel_exit_cancels_pending_omni_long() {
    let index = omni_index(&Settings::default());
    let mut d = dispatcher();
    let profile = OmniProfile::ShortLong;
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, 0),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(d.next_deadline(0), Some(200));

    let escape = d
        .on_key(ev(0x01, true, 150), true, Mode::Wheel, profile, || true)
        .unwrap();
    assert!(escape.consume);
    assert_eq!(
        escape.action,
        Some(Action {
            key: ActionKey::WheelExit,
            phase: ActionPhase::Press,
        }),
    );
    assert_eq!(d.next_deadline(150), None);
    d.on_deadline(200, |action| panic!("unexpected {action:?}"));
    let up = d
        .on_key(ev(index, false, 201), true, Mode::Default, profile, || true)
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, None);
}

#[test]
fn universal_remains_immediate() {
    let mut settings = Settings::default();
    let hotkey = Hotkey::parse("F6").unwrap();
    let index = keys::resolve(&hotkey).unwrap().index();
    settings.hotkeys.universal = Some(hotkey);
    let tables = build_tables(&settings, keys::resolve).unwrap();
    let mut d = Dispatcher::new(tables, 1000, 200, 200);
    let verdict = d
        .on_key(
            ev(index, true, 0),
            true,
            Mode::Default,
            OmniProfile::ShortLong,
            || true,
        )
        .unwrap();
    assert!(verdict.consume);
    assert_eq!(
        verdict.action,
        Some(Action {
            key: ActionKey::Universal,
            phase: ActionPhase::Press,
        }),
    );
    assert_eq!(d.next_deadline(0), None);
}

#[test]
fn reset_cancels_omni_judgment_but_keeps_consuming_held_key() {
    let index = omni_index(&Settings::default());
    let mut d = dispatcher();
    let profile = OmniProfile::ShortLong;
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, 0),
        Some(omni_action(ActionPhase::Pending))
    );
    d.reset();
    assert_eq!(d.next_deadline(10), None);
    assert_eq!(omni_press(&mut d, index, Mode::Default, profile, 100), None);
    let up = d
        .on_key(ev(index, false, 210), false, Mode::Default, profile, || {
            true
        })
        .unwrap();
    assert!(up.consume);
    assert_eq!(up.action, None);
    assert_eq!(
        omni_press(&mut d, index, Mode::Default, profile, 220),
        Some(omni_action(ActionPhase::Pending))
    );
    assert_eq!(d.next_deadline(220), Some(420));
}

#[test]
fn window_toggles_consume_only_in_game_foreground() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        r#"[hotkeys]
toggle_guide = "F7"
toggle_guide_select = "F8"
toggle_settings = "F10"
toggle_debug = "F11"
"#,
    )
    .unwrap();
    let mut d = Dispatcher::new(
        build_tables(&settings, keys::resolve).unwrap(),
        1000,
        200,
        200,
    );
    for (index, key) in [
        (0x41, ActionKey::ToggleGuide),
        (0x42, ActionKey::ToggleGuideSelect),
        (0x44, ActionKey::ToggleSettings),
        (0x57, ActionKey::ToggleDebug),
    ] {
        for (time, (pressed, foreground, consume, phase)) in [
            (true, false, false, None),
            (true, true, false, None),
            (false, true, false, None),
            (true, true, true, Some(ActionPhase::Press)),
            (true, true, true, None),
            (false, false, true, Some(ActionPhase::Release)),
        ]
        .into_iter()
        .enumerate()
        {
            let verdict = d
                .on_key(
                    ev(index, pressed, time as u32),
                    foreground,
                    Mode::Default,
                    Immediate,
                    || true,
                )
                .unwrap();
            assert_eq!(
                (verdict.consume, verdict.action),
                (consume, phase.map(|phase| Action { key, phase })),
                "{key:?} at event {time}"
            );
        }
    }
}

#[test]
fn wheel_omni_is_an_immediate_exit_trigger_under_short_long() {
    let settings = Settings::default();
    let mut dispatcher = Dispatcher::new(
        build_tables(&settings, keys::resolve).unwrap(),
        settings.timing.long_press_ms,
        settings.timing.omni_long_press_ms,
        settings.timing.guide_hint_hold_ms,
    );
    let event = KeyEvent {
        index: keys::resolve(&settings.hotkeys.omni).unwrap().index(),
        pressed: true,
        time: 10,
        injected: false,
        ours: false,
    };
    let verdict = dispatcher
        .on_key(event, true, Mode::Wheel, OmniProfile::ShortLong, || true)
        .unwrap();
    assert!(verdict.consume);
    assert_eq!(
        verdict.action,
        Some(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        }),
    );
    assert_eq!(dispatcher.next_deadline(10), None);
    dispatcher.on_deadline(210, |action| panic!("unexpected {action:?}"));
}

#[test]
fn acquire_digit_takes_precedence_over_window_toggle() {
    let mut settings = Settings::default();
    settings.hotkeys.toggle_guide = Some(Hotkey::parse("5").unwrap());
    let mut d = Dispatcher::new(
        build_tables(&settings, keys::resolve).unwrap(),
        1000,
        200,
        200,
    );
    let key = |d: &mut Dispatcher, pressed, foreground| {
        d.on_key(
            KeyEvent {
                index: 6,
                pressed,
                time: 10,
                injected: false,
                ours: false,
            },
            foreground,
            Mode::Default,
            OmniProfile::Immediate,
            || true,
        )
        .unwrap()
    };
    d.set_acquire_digits(5, u64::MAX);
    let down = key(&mut d, true, true);
    assert!(down.consume);
    assert_eq!(down.acquire_digit, Some((5, u64::MAX)));
    assert_eq!(down.action, None);
    d.set_acquire_digits(0, 0);
    let repeat = key(&mut d, true, false);
    assert!(repeat.consume && repeat.acquire_digit.is_none() && repeat.action.is_none());
    let up = key(&mut d, false, false);
    assert!(up.consume && up.acquire_digit.is_none() && up.action.is_none());
    for count in [0, 4] {
        d.set_acquire_digits(count, 18);
        assert_eq!(
            key(&mut d, true, true).action.unwrap().key,
            ActionKey::ToggleGuide
        );
        key(&mut d, false, true);
    }
}

#[test]
fn split_picture_holds_use_custom_deadline_and_release_independently() {
    let settings = Settings::parse(
        std::path::Path::new("settings.toml"),
        "[hotkeys]\nzone_layout='F6'\n[timing]\nguide_hint_hold_ms=375",
    )
    .unwrap();
    let mut d = Dispatcher::new(
        build_tables(&settings, keys::resolve).unwrap(),
        1000,
        200,
        settings.timing.guide_hint_hold_ms,
    );
    let press = |d: &mut Dispatcher, scan, down, at| {
        d.on_key(ev(scan, down, at), true, Mode::Default, Immediate, || true)
            .unwrap()
    };
    for scan in [0x0f, 0x40] {
        assert!(press(&mut d, scan, true, 10).consume);
    }
    d.on_deadline(384, |_| panic!("early"));
    let mut fired = Vec::new();
    d.on_deadline(385, |a| fired.push(a));
    assert_eq!(fired.len(), 2);
    for scan in [0x0f, 0x40] {
        let release = press(&mut d, scan, false, 400).action.unwrap();
        assert_eq!(release.phase, ActionPhase::Release);
        assert!(fired.contains(&Action {
            key: release.key,
            phase: ActionPhase::Long
        }));
        assert_eq!(release.key == ActionKey::GuideHint, scan == 0x0f);
    }
}
