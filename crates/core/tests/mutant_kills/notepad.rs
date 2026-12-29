use std::time::{Duration, Instant};

use exile_core::notepad::{AlarmClock, AlarmKind, NotepadStore, Reading, SavedAlarm, format_clock};

fn countdown(seconds: u64) -> AlarmKind {
    AlarmKind::Countdown {
        total_secs: seconds,
        repeat: false,
    }
}

#[test]
fn a_clock_rollback_adjusts_running_deadlines_but_leaves_paused_timers_alone() {
    let mut alarm = SavedAlarm {
        label: "준비".into(),
        kind: countdown(60),
        at_unix_secs: 1100,
        paused_secs: Some(45),
        notified: false,
        timer: None,
    };
    assert_eq!(alarm.restored_at(900), 1100);
    alarm.paused_secs = None;
    assert_eq!(alarm.restored_at(900), 960);
}

#[test]
fn clock_minutes_and_seconds_are_independent_after_the_first_hour() {
    assert_eq!(format_clock(3723), "1:02:03");
}

#[test]
fn a_stale_tab_index_cannot_move_the_selection_or_delete_another_note() {
    let mut notes = NotepadStore::default();
    notes.add_tab();
    notes.set_body("둘째 메모");
    let stale = notes.active_tab;
    notes.toggle_pin(stale);
    assert!(notes.has_pinned_tab());
    notes.delete_tab(stale);
    assert!(!notes.has_pinned_tab());
    let remaining = notes.clone();

    notes.select_tab(stale);
    assert_eq!(notes, remaining);
    notes.delete_tab(stale);
    assert_eq!(notes, remaining);
}

#[test]
fn deleting_a_timer_preserves_alarms_that_only_share_its_label() {
    let now = Instant::now();
    let mut notes = NotepadStore::default();
    notes.timers.clear();
    assert!(notes.save_timer("  보스  ", 90));
    let mut clock = AlarmClock::default();
    clock.restart(now, countdown(90), "보스".into()).unwrap();
    clock
        .start(now, countdown(120), Some("보스".into()))
        .unwrap();
    clock.restart(now, countdown(150), "휴식".into()).unwrap();
    notes.alarms = clock.saved(now, 1000);

    assert_eq!(notes.delete_timer(0).unwrap().name, "보스");
    let mut restored = AlarmClock::default();
    restored.restore(&notes.alarms, now, 1000);
    assert!(!restored.runs_timer("보스"));
    assert!(restored.runs_timer("휴식"));
    assert_eq!(restored.active().len(), 2);
    let manual = &restored.active()[0];
    assert_eq!(manual.label, "보스");
    assert_eq!(
        manual.reading(now + Duration::from_secs(1)),
        Reading::Remaining(119)
    );
}

#[test]
fn only_displayed_expirations_are_marked_as_notified_when_saved() {
    let now = Instant::now();
    let mut clock = AlarmClock::default();
    let [first, second, future] =
        [1, 2, 3].map(|secs| clock.start(now, countdown(secs), None).unwrap());
    let later = now + Duration::from_secs(2);
    assert_eq!(clock.expired(later).len(), 2);
    assert!(clock.mark_shown(|id| id == second));
    assert!(!clock.mark_shown(|id| id == future));

    let saved = clock.saved(later, 1002);
    assert_eq!(
        saved.iter().map(|alarm| alarm.notified).collect::<Vec<_>>(),
        [false, true, false]
    );
    assert!(clock.mark_shown(|id| id == first));
}

#[test]
fn a_repeating_alarm_moves_behind_the_next_deadline_when_it_rearms() {
    let now = Instant::now();
    let mut clock = AlarmClock::default();
    let repeating = clock
        .start(
            now,
            AlarmKind::Countdown {
                total_secs: 10,
                repeat: true,
            },
            None,
        )
        .unwrap();
    let once = clock.start(now, countdown(15), None).unwrap();

    let later = now + Duration::from_secs(10);
    assert_eq!(clock.expired(later)[0].id, repeating);
    let pending: Vec<_> = clock
        .active()
        .iter()
        .map(|alarm| (alarm.id, alarm.reading(later)))
        .collect();
    assert_eq!(
        pending,
        [
            (once, Reading::Remaining(5)),
            (repeating, Reading::Remaining(10))
        ]
    );
}
