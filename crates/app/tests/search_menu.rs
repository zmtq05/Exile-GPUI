use exile_app::{
    omni::{self, MenuEffect, MenuRequest, MenuState, PasteState},
    paste::PasteOutcome,
    ui::search_menu::{MenuRow, rows_for},
};
use exile_core::{
    input::{Action, ActionKey, ActionPhase},
    search_strings::{Entry, EntryBody, List, SearchStrings},
};

fn search(values: &[&str]) -> SearchStrings {
    SearchStrings {
        lists: vec![List {
            id: "universal".into(),
            name: "범용".into(),
            entries: values
                .iter()
                .enumerate()
                .map(|(i, s)| Entry {
                    name: format!("항목 {i}"),
                    body: EntryBody::Strings(vec![s.to_string()]),
                })
                .collect(),
        }],
    }
}
fn press(state: &mut MenuState, key: ActionKey, search: &SearchStrings) -> MenuEffect {
    omni::on_action(
        state,
        Action {
            key,
            phase: ActionPhase::Press,
        },
        search,
    )
}
#[test]
fn universal_opens_list() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &search(&["a", "b"])
        ),
        MenuEffect::Open(MenuRequest::Universal)
    ));
}
#[test]
fn universal_single_entry_pastes_now() {
    assert!(
        matches!(press(&mut MenuState::default(), ActionKey::Universal, &search(&["a"])), MenuEffect::PasteNow { list_id, entry_index: 0 } if list_id == "universal")
    );
}
#[test]
fn universal_single_disabled_entry_notifies() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &search(&[""])
        ),
        MenuEffect::Notice(_)
    ));
}
#[test]
fn universal_missing_list_notifies() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &SearchStrings { lists: vec![] }
        ),
        MenuEffect::Notice(_)
    ));
}
#[test]
fn universal_again_closes_open_menu() {
    let mut state = MenuState {
        open: Some(MenuRequest::Universal),
    };
    assert!(matches!(
        press(&mut state, ActionKey::Universal, &search(&["a", "b"])),
        MenuEffect::Close
    ));
    assert!(state.open.is_none());
}
#[test]
fn omni_opens_all_lists_with_headers() {
    let mut data = search(&["a", ""]);
    data.lists.insert(
        0,
        List {
            id: "vendor".into(),
            name: "상인".into(),
            entries: vec![],
        },
    );
    assert!(matches!(
        press(&mut MenuState::default(), ActionKey::Omni, &data),
        MenuEffect::Open(MenuRequest::All)
    ));
    assert_eq!(
        rows_for(&MenuRequest::All, &data),
        vec![
            MenuRow::Header("상인".into()),
            MenuRow::Header("범용".into()),
            MenuRow::Item {
                list_id: "universal".into(),
                entry_index: 0,
                name: "항목 0".into(),
                enabled: true
            },
            MenuRow::Item {
                list_id: "universal".into(),
                entry_index: 1,
                name: "항목 1".into(),
                enabled: false
            }
        ]
    );
    assert_eq!(rows_for(&MenuRequest::Universal, &data).len(), 2);
}
#[test]
fn omni_with_only_empty_lists_notifies() {
    assert!(matches!(
        press(&mut MenuState::default(), ActionKey::Omni, &search(&[""])),
        MenuEffect::Notice(_)
    ));
}
#[test]
fn universal_while_all_open_switches_menu() {
    let mut state = MenuState {
        open: Some(MenuRequest::All),
    };
    assert!(matches!(
        press(&mut state, ActionKey::Universal, &search(&["a", "b"])),
        MenuEffect::Open(MenuRequest::Universal)
    ));
    assert_eq!(state.open, Some(MenuRequest::Universal));
}
#[test]
fn universal_with_disabled_row_does_not_paste_directly() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &search(&["a", ""])
        ),
        MenuEffect::Open(_)
    ));
}
#[test]
fn releases_do_not_toggle_menu() {
    let mut state = MenuState {
        open: Some(MenuRequest::All),
    };
    assert!(matches!(
        omni::on_action(
            &mut state,
            Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Release
            },
            &search(&["a"])
        ),
        MenuEffect::None
    ));
    assert_eq!(state.open, Some(MenuRequest::All));
}
#[test]
fn stale_paste_outcome_ignored() {
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut state = PasteState::default();
    let first = state.pick(&data, "universal", 0).unwrap().unwrap();
    let latest = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert!(
        state
            .outcome(
                PasteOutcome::Done {
                    id: first.id,
                    restored: true
                },
                &data
            )
            .is_none()
    );
    assert!(state.wheel.is_none());
    assert_eq!(state.pending_id(), Some(latest.id));
    assert_eq!(
        state
            .outcome(
                PasteOutcome::Done {
                    id: latest.id,
                    restored: true
                },
                &data
            )
            .unwrap()
            .key,
        "wheel"
    );
    assert!(state.wheel.is_some());
    state.clear();
    assert!(state.wheel.is_none());
    assert!(state.pending_id().is_none());
}
#[test]
fn invalid_search_strings_keeps_file_and_notifies() {
    let path =
        std::env::temp_dir().join(format!("exile-search-invalid-{}.toml", std::process::id()));
    std::fs::write(&path, "[[list]\n").unwrap();
    let (data, notice) = omni::load_search_strings(&path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[[list]\n");
    assert_eq!(data.lists[0].id, "vendor");
    let notice = notice.unwrap();
    assert_eq!(notice.key, "search_strings");
    assert!(notice.text.contains("내장 기본값을 씁니다"));
    assert!(notice.text.contains(&path.display().to_string()));
    std::fs::remove_file(path).unwrap();
}
#[test]
fn wheel_steps_update_one_notice_and_stop_at_end() {
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut state = PasteState::default();
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert_eq!(
        state
            .outcome(
                PasteOutcome::Done {
                    id: req.id,
                    restored: true
                },
                &data
            )
            .unwrap()
            .text,
        "항목 0 1/2"
    );
    let req = state.step(&data, false).unwrap().unwrap();
    assert_eq!(req.text, "b");
    assert_eq!(
        state
            .outcome(
                PasteOutcome::Done {
                    id: req.id,
                    restored: false
                },
                &data
            )
            .unwrap()
            .text,
        "항목 0 2/2"
    );
    assert!(state.step(&data, false).is_none());
}
#[test]
fn disabled_and_oversized_entries_never_submit() {
    let mut state = PasteState::default();
    assert!(state.pick(&search(&[""]), "universal", 0).is_none());
    let long = "가".repeat(251);
    let notice = state
        .pick(&search(&[&long]), "universal", 0)
        .unwrap()
        .err()
        .unwrap();
    assert_eq!(notice.text, "범용/항목 0: 250자를 넘습니다(251자)");
    assert!(state.pending_id().is_none());
}
#[test]
fn matching_failures_notify_and_cancelled_is_silent() {
    let data = search(&["a"]);
    let mut state = PasteState::default();
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert_eq!(
        state
            .outcome(PasteOutcome::ModifiersHeld { id: req.id }, &data)
            .unwrap()
            .text,
        "수정키가 눌려 있어 붙여넣지 않았습니다"
    );
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert_eq!(
        state
            .outcome(
                PasteOutcome::Failed {
                    id: req.id,
                    error: "시험 오류".into()
                },
                &data
            )
            .unwrap()
            .text,
        "붙여넣기 실패: 시험 오류"
    );
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert!(
        state
            .outcome(PasteOutcome::Cancelled { id: req.id }, &data)
            .is_none()
    );
    assert!(state.pending_id().is_none());
}
#[test]
fn missing_search_file_creates_default() {
    let path =
        std::env::temp_dir().join(format!("exile-search-missing-{}.toml", std::process::id()));
    let (data, notice) = omni::load_search_strings(&path);
    assert!(notice.is_none());
    assert_eq!(data.lists[0].id, "vendor");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn press_before_foreground_loss_and_return_never_submits_or_opens_menu() {
    use exile_app::omni::ForegroundEpoch;
    use exile_platform::hook::HookEvent;

    for values in [&["a"][..], &["a", "b"][..]] {
        for key in [ActionKey::Universal, ActionKey::Omni] {
            let data = search(values);
            let epoch = ForegroundEpoch::default();
            let mut queued = Vec::new();
            // 훅 펌프가 한 배치를 전달한 뒤 조정 작업이 시작하는 순서를 재현한다.
            for event in [
                HookEvent::Action(Action {
                    key,
                    phase: ActionPhase::Press,
                }),
                HookEvent::Foreground(false),
                HookEvent::Foreground(true),
            ] {
                match event {
                    HookEvent::Action(action) => queued.push((epoch.current(), action)),
                    HookEvent::Foreground(on) => epoch.foreground(on),
                    _ => unreachable!(),
                }
            }
            let mut menu = MenuState::default();
            let mut submits = 0;
            for (generation, action) in queued {
                let effect = epoch.on_action(generation, &mut menu, action, &data);
                if matches!(effect, MenuEffect::PasteNow { .. }) {
                    submits += 1;
                }
                assert!(matches!(effect, MenuEffect::None));
            }
            assert_eq!(submits, 0);
            assert!(menu.open.is_none());
        }
    }
}

#[test]
fn press_after_foreground_return_still_pastes_or_opens_menu() {
    use exile_app::omni::ForegroundEpoch;

    let epoch = ForegroundEpoch::default();
    let previous = epoch.current();
    epoch.foreground(false);
    epoch.foreground(true);
    assert!(!epoch.accepts(previous));
    assert!(epoch.accepts(epoch.current()));
    let mut menu = MenuState::default();
    let action = Action {
        key: ActionKey::Universal,
        phase: ActionPhase::Press,
    };
    assert!(matches!(
        epoch.on_action(epoch.current(), &mut menu, action, &search(&["a"])),
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    assert!(matches!(
        epoch.on_action(epoch.current(), &mut menu, action, &search(&["a", "b"])),
        MenuEffect::Open(MenuRequest::Universal)
    ));
}
