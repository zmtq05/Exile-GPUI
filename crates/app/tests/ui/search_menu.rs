use exile_app::{
    omni::{self, MenuEffect, MenuRequest, MenuState, OmniContext, PasteState},
    paste::PasteOutcome,
    session::NoticeAction,
    ui::search_menu::{MenuRow, menu_width, rows_for, window_height},
};
use exile_core::{
    datapack::DataPack,
    game::Game,
    ids::AreaId,
    input::{Action, ActionKey, ActionPhase, OmniProfile},
    item_text::NotParsed,
    search_strings::{Entry, EntryBody, List, SearchStrings},
};

fn profile_test_pack() -> DataPack {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap()
}

#[test]
fn town_hideout_library_use_short_long() {
    let pack = profile_test_pack();
    for id in ["1_1_town", "SyntheticHideoutVariant", "1_3_17_1"] {
        assert_eq!(
            omni::omni_profile(Game::Poe1, Some(&AreaId(id.into())), &pack.names),
            OmniProfile::ShortLong,
            "{id}",
        );
    }
}

#[test]
fn unknown_and_field_area_are_immediate() {
    let pack = profile_test_pack();
    for id in [
        "SyntheticUnknownArea",
        "1_1_9a",
        "1_3_17_10",
        "other_1_3_17_1",
    ] {
        assert_eq!(
            omni::omni_profile(Game::Poe1, Some(&AreaId(id.into())), &pack.names),
            OmniProfile::Immediate,
            "{id}",
        );
    }
    assert_eq!(
        omni::omni_profile(Game::Poe1, None, &pack.names),
        OmniProfile::Immediate
    );
}

fn search(values: &[&str]) -> SearchStrings {
    SearchStrings {
        lists: vec![List {
            enabled: true,
            id: "universal".into(),
            name: "범용".into(),
            entries: values
                .iter()
                .enumerate()
                .map(|(i, s)| Entry {
                    when: Vec::new(),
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
fn single_scrollable_universal_entry_releases_tree_before_wheel() {
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let effect = press(&mut MenuState::default(), ActionKey::Universal, &data);
    assert!(effect.closes_tree());
    let MenuEffect::PasteNow {
        list_id,
        entry_index,
    } = effect
    else {
        panic!()
    };
    let mut paste = PasteState::default();
    let request = paste
        .pick(Default::default(), &data, &list_id, entry_index)
        .unwrap()
        .unwrap();
    paste.outcome(PasteOutcome::Done {
        id: request.id,
        restored: true,
    });
    assert_eq!(paste.step(false).unwrap().unwrap().text, "b");
}
#[test]
fn universal_single_disabled_entry_notifies() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &search(&[""])
        ),
        MenuEffect::Notice(notice) if notice.text.contains("범용 정규식을 추가하세요")
    ));
}
#[test]
fn disabled_universal_list_prompts_to_enable_it() {
    let mut data = search(&["valid"]);
    data.lists[0].enabled = false;
    let mut menu = MenuState::default();
    let MenuEffect::Notice(notice) = press(&mut menu, ActionKey::Universal, &data) else {
        panic!("꺼진 범용 목록 안내가 필요합니다");
    };
    assert!(notice.text.contains("범용 정규식을 켜세요"));
    assert!(!notice.text.contains("추가"));
    assert!(menu.open.is_none());
}

#[test]
fn universal_missing_list_notifies() {
    assert!(matches!(
        press(
            &mut MenuState::default(),
            ActionKey::Universal,
            &SearchStrings { lists: vec![] }
        ),
        MenuEffect::Notice(notice) if notice.text.contains("범용 정규식을 추가하세요")
    ));
}
#[test]
fn universal_again_closes_open_menu() {
    let mut state = MenuState::default();
    state.open = Some(MenuRequest::Universal);
    assert!(matches!(
        press(&mut state, ActionKey::Universal, &search(&["a", "b"])),
        MenuEffect::Close
    ));
    assert!(state.open.is_none());
}
#[test]
fn omni_opens_all_lists_with_item_categories() {
    let mut data = search(&["a", ""]);
    data.lists.insert(
        0,
        List {
            enabled: true,
            id: "vendor".into(),
            name: "상인".into(),
            entries: vec![],
        },
    );
    assert!(matches!(
        omni_without_capture(
            &mut MenuState::default(),
            &data,
            Ok(context()),
            &Default::default()
        ),
        MenuEffect::Open(MenuRequest::All)
    ));
    let rows = rows_for(Default::default(), &MenuRequest::All, &data, true, &|_| {
        false
    });
    assert_eq!(
        rows,
        vec![
            MenuRow::Item {
                category: "범용".into(),
                list_id: "universal".into(),
                entry_index: 0,
                name: "항목 0".into(),
            },
            MenuRow::Separator,
            MenuRow::GuideSelect,
            MenuRow::Calibrate
        ],
        "빈 목록(상인)과 빈 항목은 표시하지 않는다"
    );
    assert_eq!(
        rows_for(
            Default::default(),
            &MenuRequest::Universal,
            &data,
            true,
            &|_| false
        )
        .len(),
        1
    );
}
#[test]
fn all_search_rows_keep_calibration_and_separator_when_guide_is_disabled() {
    let data = search(&["a"]);
    let rows = rows_for(Default::default(), &MenuRequest::All, &data, false, &|_| {
        false
    });
    assert!(matches!(
        rows.as_slice(),
        [MenuRow::Item { .. }, MenuRow::Separator, MenuRow::Calibrate]
    ));
    let empty = search(&[]);
    assert_eq!(
        rows_for(
            Default::default(),
            &MenuRequest::All,
            &empty,
            false,
            &|_| false
        ),
        [MenuRow::Calibrate],
    );
}

#[test]
fn universal_while_all_open_switches_menu() {
    let mut state = MenuState::default();
    state.open = Some(MenuRequest::All);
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
    let mut state = MenuState::default();
    state.open = Some(MenuRequest::All);
    assert!(!state.omni_hold(0, ActionPhase::Release, 100, 200));
    assert_eq!(state.open, Some(MenuRequest::All));
}
#[test]
fn stale_paste_outcome_ignored() {
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut state = PasteState::default();
    let first = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    let latest = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    assert!(
        state
            .outcome(PasteOutcome::Done {
                id: first.id,
                restored: true,
            })
            .is_none()
    );
    assert!(state.wheel.is_none());
    assert_eq!(state.pending_id(), Some(latest.id));
    assert_eq!(
        state
            .outcome(PasteOutcome::Done {
                id: latest.id,
                restored: true,
            })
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
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("search_strings.toml");
    std::fs::write(&path, "[[list]\n").unwrap();
    let (data, notice) = omni::load_search_strings(&path, exile_core::game::Game::Poe1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[[list]\n");
    assert_eq!(data.lists[0].id, "vendor");
    let notice = notice.unwrap();
    assert_eq!(notice.key, "search_strings");
    assert!(notice.text.contains("내장 기본값을 씁니다"));
    assert!(notice.text.contains("search_strings.toml:1:"));
    assert!(!notice.text.contains(&dir.path().display().to_string()));
}
#[test]
fn wheel_steps_update_one_notice_and_go_round() {
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut state = PasteState::default();
    let req = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    assert_eq!(
        state
            .outcome(PasteOutcome::Done {
                id: req.id,
                restored: true,
            })
            .unwrap()
            .text,
        "항목 0 1/2"
    );
    let req = state.step(false).unwrap().unwrap();
    assert_eq!(req.text, "b");
    assert_eq!(
        state
            .outcome(PasteOutcome::Done {
                id: req.id,
                restored: false,
            })
            .unwrap()
            .text,
        "항목 0 2/2"
    );
    // 한 항목뿐인 범용은 처음 문자열로 돌아간다.
    assert_eq!(state.step(false).unwrap().unwrap().text, "a");
}
#[test]
fn disabled_and_oversized_entries_never_submit() {
    let mut state = PasteState::default();
    assert!(
        state
            .pick(Default::default(), &search(&[""]), "universal", 0)
            .is_none()
    );
    let long = "가".repeat(251);
    let notice = state
        .pick(Default::default(), &search(&[&long]), "universal", 0)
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
    let req = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    assert_eq!(
        state
            .outcome(PasteOutcome::ModifiersHeld { id: req.id })
            .unwrap()
            .text,
        "수정키가 눌려 있어 붙여넣지 않았습니다"
    );
    let req = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    assert_eq!(
        state
            .outcome(PasteOutcome::Failed {
                id: req.id,
                error: "시험 오류".into(),
            })
            .unwrap()
            .text,
        "붙여넣기 실패: 시험 오류"
    );
    let req = state
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    assert!(
        state
            .outcome(PasteOutcome::Cancelled { id: req.id })
            .is_none()
    );
    assert!(state.pending_id().is_none());
}
#[test]
fn missing_search_file_creates_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("search_strings.toml");
    let (data, notice) = omni::load_search_strings(&path, exile_core::game::Game::Poe1);
    assert!(notice.is_none());
    assert_eq!(data.lists[0].id, "vendor");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML
    );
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
            for event in [
                HookEvent::Action {
                    action: Action {
                        key,
                        phase: ActionPhase::Press,
                    },
                    at: 0,
                    mode_ticket: 0,
                    alt: false,
                },
                HookEvent::Foreground(false),
                HookEvent::Foreground(true),
            ] {
                match event {
                    HookEvent::Action { action, .. } => queued.push((epoch.current(), action)),
                    HookEvent::Foreground(on) => epoch.foreground(on),
                    HookEvent::Digit { .. }
                    | HookEvent::DismissItemMenu { .. }
                    | HookEvent::EscapeLongPress
                    | HookEvent::Calibration { .. }
                    | HookEvent::ClickOutsideWidget { .. }
                    | HookEvent::Close(_)
                    | HookEvent::StashKey { .. }
                    | HookEvent::Text { .. }
                    | HookEvent::GemCutAlt { .. }
                    | HookEvent::Mouse(_)
                    | HookEvent::ModeEnded(_) => unreachable!(),
                }
            }
            let mut menu = MenuState::default();
            let mut submits = 0;
            for (generation, action) in queued {
                let effect = if epoch.accepts(generation) {
                    if action.key == ActionKey::Omni {
                        submits += 1;
                        omni_without_capture(&mut menu, &data, Ok(context()), &Default::default())
                    } else {
                        omni::on_action(&mut menu, action, &data)
                    }
                } else {
                    MenuEffect::None
                };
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
        omni::on_action(&mut menu, action, &search(&["a"]),),
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    assert!(matches!(
        omni::on_action(&mut menu, action, &search(&["a", "b"]),),
        MenuEffect::Open(MenuRequest::Universal)
    ));
}

fn context() -> exile_core::detect::CaptureContext {
    exile_core::detect::CaptureContext {
        method: exile_core::detect::CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.5,
    }
}
fn missing_png() -> exile_app::calibration_store::TemplateError {
    exile_app::calibration_store::TemplateError {
        context: context(),
        missing: true,
        message: "PNG 없음".into(),
    }
}

fn begin_search(menu: &mut MenuState, generation: u64, profile: OmniProfile, at: u32) -> u64 {
    menu.begin_omni(
        generation,
        profile,
        at,
        omni::Fallback::Search,
        None,
        Default::default(),
    )
}

pub(super) fn pending_detection(menu: &mut MenuState) -> u64 {
    let (data, templates) = calibrated();
    let id = begin_search(menu, 0, OmniProfile::Immediate, 0);
    assert!(
        menu.prepare_detection(Ok(context()), &data, &templates)
            .is_some()
    );
    id
}

fn calibrated() -> (SearchStrings, omni::TemplateCache) {
    let (data, templates) = calibrated_templates();
    (data, omni::TemplateCache(templates))
}

fn calibrated_templates() -> (SearchStrings, exile_app::calibration_store::LoadedTemplates) {
    use exile_app::calibration_store::Template;
    use exile_core::{
        detect::{CalibrationEntry, Image},
        state::app_state::RectJson,
    };
    let mut data = search(&["a", "b"]);
    data.lists[0].id = "vendor".into();
    data.lists[0].name = "상인".into();
    let template = Template {
        entry: CalibrationEntry {
            id: "vendor".into(),
            rect: RectJson {
                x: 10,
                y: 10,
                width: 1,
                height: 1,
            },
            context: context(),
            saved_at: "2026-11-17T00:00:00Z".into(),
        },
        image: Image::new(1, 1, vec![7, 7, 7, 255]).unwrap().into(),
    };
    (data, [("vendor".into(), vec![Ok(template)])].into())
}
fn omni_without_capture(
    menu: &mut MenuState,
    data: &SearchStrings,
    context: Result<exile_core::detect::CaptureContext, String>,
    templates: &omni::TemplateCache,
) -> MenuEffect {
    let id = begin_search(menu, 0, OmniProfile::Immediate, 0);
    assert!(menu.prepare_detection(context, data, templates).is_none());
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            data,
            || panic!("작업자가 없으면 감지 맥락을 다시 읽지 않는다"),
            templates
        ),
        MenuEffect::None
    ));
    assert!(menu.omni_copy(id, 0, None));
    menu.omni_effect(
        OmniContext::new(&Default::default()),
        0,
        |_| Err(NotParsed::NotItem),
        data,
        || panic!("작업자가 없으면 감지 맥락을 다시 읽지 않는다"),
        templates,
    )
}

#[test]
fn omni_without_a_match_lists_regexes_quietly() {
    let mut menu = MenuState::default();
    assert!(matches!(
        omni_without_capture(
            &mut menu,
            &search(&["a"]),
            Ok(context()),
            &Default::default()
        ),
        MenuEffect::Open(MenuRequest::All)
    ));
    assert!(menu.take_notices().is_empty());
    assert_eq!(menu.open, Some(MenuRequest::All));
}
#[test]
fn omni_without_a_match_opens_nothing_when_no_regex_can_be_picked() {
    let mut blank = search(&["a"]);
    for entry in &mut blank.lists[0].entries {
        entry.body = EntryBody::Strings(vec!["".into()]);
    }
    let mut disabled = search(&["a"]);
    disabled.lists[0].enabled = false;
    let mut conditional = search(&["a"]);
    for entry in &mut conditional.lists[0].entries {
        entry.when = vec![exile_core::search_strings::Condition {
            town: Some(vec!["다른 마을".into()]),
            ..Default::default()
        }];
    }
    let defaults = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML,
    )
    .unwrap();
    for data in [&blank, &disabled, &conditional, &defaults] {
        for (screen, notices) in [
            (Ok(context()), &[][..]),
            (
                Err("HDR 오류".into()),
                &["HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다"][..],
            ),
        ] {
            let mut menu = MenuState::default();
            assert!(matches!(
                omni_without_capture(&mut menu, data, screen, &Default::default()),
                MenuEffect::None
            ));
            assert_eq!(menu.open, None);
            assert_eq!(
                menu.take_notices()
                    .iter()
                    .map(|n| n.text.as_str())
                    .collect::<Vec<_>>(),
                notices
            );
        }
    }
}
#[test]
fn invalid_calibration_skipped_and_reported() {
    let (data, cache) = calibrated();
    for current in [
        exile_core::detect::CaptureContext {
            scale: 1.0,
            ..context()
        },
        exile_core::detect::CaptureContext {
            client_size: (2560, 1440),
            ..context()
        },
        exile_core::detect::CaptureContext {
            hdr: true,
            ..context()
        },
        exile_core::detect::CaptureContext {
            method: exile_core::detect::CaptureMethod::BitBlt,
            ..context()
        },
    ] {
        let mut menu = MenuState::default();
        let effect = omni_without_capture(&mut menu, &data, Ok(current), &cache);
        assert!(matches!(effect, MenuEffect::Open(MenuRequest::All)));
        assert!(
            menu.take_notices()
                .iter()
                .any(|n| n.text == "다시 보정 필요: 상인")
        );
    }
    let bad = omni::TemplateCache([("vendor".into(), vec![Err(missing_png())])].into());
    let mut menu = MenuState::default();
    let effect = omni_without_capture(&mut menu, &data, Ok(context()), &bad);
    assert!(matches!(effect, MenuEffect::Open(MenuRequest::All)));
    assert!(
        menu.take_notices()
            .iter()
            .any(|n| n.text == "다시 보정 필요: 상인")
    );
}
#[test]
fn hdr_unknown_skips_detection_and_opens_all() {
    let (data, cache) = calibrated();
    let mut menu = MenuState::default();
    assert!(matches!(
        omni_without_capture(&mut menu, &data, Err("HDR 오류".into()), &cache),
        MenuEffect::Open(MenuRequest::All)
    ));
    assert_eq!(
        menu.take_notices()
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>(),
        ["HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다"]
    );
}
#[test]
fn detected_single_entry_pastes_now() {
    use exile_app::capture_worker::CaptureResult;
    let (mut data, _) = calibrated();
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["".into()]);
    let mut menu = MenuState::default();
    assert!(
        matches!(omni::capture_result(Default::default(),&mut menu, CaptureResult::Detected { list_id: "vendor".into() }, &data), MenuEffect::PasteNow { list_id, entry_index: 1 } if list_id == "vendor")
    );
    assert!(menu.open.is_none());
}
#[test]
fn stale_capture_result_ignored() {
    use exile_app::capture_worker::CaptureResult;
    let (data, templates) = calibrated();
    let mut menu = MenuState::default();
    let first = begin_search(&mut menu, 4, OmniProfile::Immediate, 0);
    assert!(
        menu.prepare_detection(Ok(context()), &data, &templates)
            .is_some()
    );
    let latest = begin_search(&mut menu, 4, OmniProfile::Immediate, 10);
    assert!(!menu.complete_capture(latest, 4, CaptureResult::NoMatch));
    assert!(
        menu.prepare_detection(Ok(context()), &data, &templates)
            .is_some()
    );
    let detected = || CaptureResult::Detected {
        list_id: "vendor".into(),
    };
    assert!(!menu.complete_capture(first, 4, detected()));
    assert!(menu.open.is_none());
    assert!(menu.take_notices().is_empty());
    assert!(!menu.omni_copy(first, 4, None));
    assert!(!menu.complete_capture(latest, 5, detected()));
    assert!(menu.complete_capture(latest, 4, detected()));
    assert!(!menu.complete_capture(latest, 4, detected()));
    assert!(menu.omni_copy(latest, 4, None));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            4,
            |_| Err(NotParsed::NotItem),
            &data,
            || Ok(context()),
            &templates
        ),
        MenuEffect::Open(MenuRequest::Detected(_))
    ));
}
#[test]
fn omni_in_wheel_mode_does_not_detect() {
    use exile_platform::hook::{EndedMode, HookEvent};
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut paste = PasteState::default();
    let pending = paste
        .pick(Default::default(), &data, "universal", 0)
        .unwrap()
        .unwrap();
    paste
        .outcome(PasteOutcome::Done {
            id: pending.id,
            restored: true,
        })
        .unwrap();
    paste.wheel.as_mut().unwrap().epoch = Some(1);
    let mut menu = MenuState::default();
    let effect = omni::on_hook_event(
        &mut menu,
        &mut paste,
        HookEvent::ModeEnded(EndedMode::Wheel { epoch: 1 }),
        &data,
        false,
    );
    assert!(matches!(effect, MenuEffect::None));
    assert!(paste.wheel.is_none());
    assert!(menu.open.is_none());
    assert!(!menu.complete_capture(1, 0, exile_app::capture_worker::CaptureResult::NoMatch));
}
#[test]
fn ready_passive_tree_precedes_valid_search_targets_in_file_order() {
    let (mut data, mut templates) = calibrated_templates();
    let mut second = data.lists[0].clone();
    second.id = "second".into();
    data.lists.push(second);
    templates.insert("second".into(), templates["vendor"].clone());
    templates.insert("passive_tree".into(), templates["vendor"].clone());
    let cache = omni::TemplateCache(templates);
    let mut menu = MenuState::default();
    let id = begin_search(&mut menu, 0, OmniProfile::Immediate, 0);
    let targets = menu
        .prepare_detection(Ok(context()), &data, &cache)
        .unwrap();
    assert_eq!(
        targets
            .iter()
            .map(|target| target.list_id.as_str())
            .collect::<Vec<_>>(),
        ["passive_tree", "vendor", "second"]
    );
    assert!(menu.complete_capture(
        id,
        0,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "passive_tree".into()
        },
    ));
    assert!(menu.omni_copy(id, 0, None));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &data,
            || Ok(context()),
            &cache
        ),
        MenuEffect::Tree
    ));
    assert!(menu.take_notices().is_empty());
}

#[test]
fn invalidated_town_long_tree_never_becomes_purchase() {
    let (data, mut entries) = calibrated_templates();
    entries.insert("passive_tree".into(), entries["vendor"].clone());
    let templates = omni::TemplateCache(entries);
    for current in [
        Ok(exile_core::detect::CaptureContext {
            hdr: true,
            ..context()
        }),
        Err("맥락 없음".into()),
    ] {
        let mut menu = MenuState::default();
        let id = begin_search(&mut menu, 0, OmniProfile::ShortLong, 0);
        assert!(
            menu.prepare_detection(Ok(context()), &data, &templates)
                .is_some()
        );
        assert!(menu.complete_capture(
            id,
            0,
            exile_app::capture_worker::CaptureResult::Detected {
                list_id: "passive_tree".into()
            }
        ));
        assert!(menu.omni_hold(0, ActionPhase::Long, 200, 200));
        assert!(menu.omni_copy(id, 0, None));
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &data,
                || current,
                &templates
            ),
            MenuEffect::None
        ));
        assert!(menu.open.is_none() && menu.take_notices().is_empty());
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &data,
                || panic!("종료된 요청"),
                &templates
            ),
            MenuEffect::None
        ));
    }
}
#[test]
fn detected_menu_has_only_its_items_and_no_header_or_calibrate() {
    let (mut data, _) = calibrated();
    data.lists.extend(search(&["x"]).lists);
    let rows = rows_for(
        Default::default(),
        &MenuRequest::Detected("vendor".into()),
        &data,
        true,
        &|_| false,
    );
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| matches!(r, MenuRow::Item { list_id, .. } if list_id == "vendor"))
    );
}

#[test]
fn invalid_target_does_not_block_other_valid_targets() {
    let (mut data, mut templates) = calibrated_templates();
    let mut broken = data.lists[0].clone();
    broken.id = "broken".into();
    broken.name = "깨진 목록".into();
    data.lists.insert(0, broken);
    templates.insert("broken".into(), vec![Err(missing_png())]);
    let templates = omni::TemplateCache(templates);
    let mut menu = MenuState::default();
    let id = begin_search(&mut menu, 0, OmniProfile::Immediate, 0);
    let targets = menu
        .prepare_detection(Ok(context()), &data, &templates)
        .unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].list_id, "vendor");
    assert!(menu.complete_capture(
        id,
        0,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into()
        },
    ));
    assert!(menu.omni_copy(id, 0, None));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &data,
            || Ok(context()),
            &templates
        ),
        MenuEffect::Open(MenuRequest::Detected(_))
    ));
    assert_eq!(menu.take_notices()[0].text, "다시 보정 필요: 깨진 목록");
}
#[test]
fn detected_empty_list_notifies_without_opening() {
    let (mut data, _) = calibrated();
    for entry in &mut data.lists[0].entries {
        entry.body = EntryBody::Strings(vec!["".into()]);
    }
    let mut menu = MenuState::default();
    let effect = omni::capture_result(
        Default::default(),
        &mut menu,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        &data,
    );
    assert!(
        matches!(effect, MenuEffect::Notice(notice) if notice.text == "상인에 항목이 없습니다"
            && notice.actions == [NoticeAction::OpenRegexSettings])
    );
    assert!(menu.open.is_none());
}
#[test]
fn detected_multiple_entries_open_only_detected_list() {
    let (data, _) = calibrated();
    let mut menu = MenuState::default();
    let effect = omni::capture_result(
        Default::default(),
        &mut menu,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        &data,
    );
    assert!(matches!(effect, MenuEffect::Open(MenuRequest::Detected(id)) if id == "vendor"));
    assert_eq!(menu.open, Some(MenuRequest::Detected("vendor".into())));
}

#[test]
fn foreground_loss_cancels_waiting_capture_and_closes_menu() {
    let mut menu = MenuState::default();
    menu.open = Some(MenuRequest::All);
    let id = begin_search(&mut menu, 0, OmniProfile::Immediate, 0);
    let (data, templates) = calibrated();
    assert!(
        menu.prepare_detection(Ok(context()), &data, &templates)
            .is_some()
    );
    let effect = omni::on_hook_event(
        &mut menu,
        &mut PasteState::default(),
        exile_platform::hook::HookEvent::Foreground(false),
        &search(&["a"]),
        false,
    );
    assert!(matches!(effect, MenuEffect::None));
    assert!(menu.open.is_none());
    assert!(!menu.complete_capture(id, 0, exile_app::capture_worker::CaptureResult::NoMatch));
    assert!(!menu.omni_copy(id, 0, None));
}

fn detect_vendor(
    menu: &mut MenuState,
    data: &SearchStrings,
    templates: &omni::TemplateCache,
    current: Result<exile_core::detect::CaptureContext, String>,
) -> (u64, MenuEffect) {
    let id = begin_search(menu, 0, OmniProfile::Immediate, 0);
    assert!(
        menu.prepare_detection(Ok(context()), data, templates)
            .is_some()
    );
    assert!(menu.complete_capture(
        id,
        0,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into()
        },
    ));
    assert!(menu.omni_copy(id, 0, None));
    (
        id,
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            data,
            || current,
            templates,
        ),
    )
}

#[test]
fn changed_or_unknown_context_discards_detected_result() {
    use exile_core::detect::{CaptureContext, CaptureMethod};
    for single in [true, false] {
        let (mut data, templates) = calibrated();
        if single {
            data.lists[0].entries.truncate(1);
        }
        for current in [
            Ok(CaptureContext {
                hdr: true,
                ..context()
            }),
            Err("HDR 조회 실패".into()),
            Ok(CaptureContext {
                client_size: (2560, 1440),
                ..context()
            }),
            Ok(CaptureContext {
                scale: 1.0,
                ..context()
            }),
            Ok(CaptureContext {
                method: CaptureMethod::BitBlt,
                ..context()
            }),
        ] {
            let mut menu = MenuState::default();
            let (id, effect) = detect_vendor(&mut menu, &data, &templates, current);
            assert!(matches!(effect, MenuEffect::None));
            assert!(menu.open.is_none());
            assert!(!menu.complete_capture(
                id,
                0,
                exile_app::capture_worker::CaptureResult::NoMatch
            ));
            assert!(menu.take_notices().is_empty());
        }
    }
}

#[test]
fn unchanged_context_applies_detected_result_only_once() {
    let (mut data, templates) = calibrated();
    data.lists[0].entries.truncate(1);
    let mut menu = MenuState::default();
    let (id, effect) = detect_vendor(&mut menu, &data, &templates, Ok(context()));
    assert!(matches!(
        effect,
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    assert!(!menu.complete_capture(id, 0, exile_app::capture_worker::CaptureResult::NoMatch));
    assert!(menu.take_notices().is_empty());
}

#[test]
fn capture_first_then_context_change_never_pastes_or_opens_a_detected_list() {
    use exile_app::capture_worker::CaptureResult;
    use std::cell::RefCell;
    for (profile, single) in [
        (OmniProfile::Immediate, true),
        (OmniProfile::ShortLong, false),
    ] {
        let (mut data, templates) = calibrated();
        if single {
            data.lists[0].entries.truncate(1);
        }
        let live = RefCell::new(context());
        let mut menu = MenuState::default();
        let id = begin_search(&mut menu, 0, profile, 100);
        assert!(
            menu.prepare_detection(Ok(context()), &data, &templates)
                .is_some()
        );
        assert!(menu.complete_capture(
            id,
            0,
            CaptureResult::Detected {
                list_id: "vendor".into()
            },
        ));
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &data,
                || panic!("복사 대기 중에는 맥락을 읽지 않는다"),
                &templates
            ),
            MenuEffect::None
        ));
        if profile == OmniProfile::ShortLong {
            assert!(menu.omni_copy(id, 0, None));
            assert!(matches!(
                menu.omni_effect(
                    OmniContext::new(&Default::default()),
                    0,
                    |_| Err(NotParsed::NotItem),
                    &data,
                    || panic!("Short 대기 중에는 맥락을 읽지 않는다"),
                    &templates
                ),
                MenuEffect::None
            ));
        }
        live.borrow_mut().hdr = true;
        if profile == OmniProfile::Immediate {
            assert!(menu.omni_copy(id, 0, None));
        } else {
            assert!(menu.omni_hold(0, ActionPhase::Short, 200, 200));
        }
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &data,
                || Ok(live.borrow().clone()),
                &templates
            ),
            MenuEffect::None
        ));
        assert!(menu.open.is_none());
        assert!(menu.take_notices().is_empty());
    }
}

#[test]
fn many_patterns_step_without_reading_search_lists() {
    let mut paste = PasteState::default();
    let id = {
        let mut data = search(&["before"]);
        data.lists[0].entries[0].body =
            EntryBody::Strings(vec!["before".into(), "next".into(), "last".into()]);
        let first = paste
            .pick(Default::default(), &data, "universal", 0)
            .unwrap()
            .unwrap();
        assert_eq!(first.text, "before");
        first.id
    };
    let done = |id| PasteOutcome::Done { id, restored: true };
    assert_eq!(paste.outcome(done(id)).unwrap().text, "항목 0 1/3");
    let next = paste.step(false).unwrap().unwrap();
    assert_eq!(next.text, "next");
    assert_eq!(paste.outcome(done(next.id)).unwrap().text, "항목 0 2/3");
    assert_eq!(paste.step(false).unwrap().unwrap().text, "last");
    assert_eq!(paste.step(false).unwrap().unwrap().text, "before");
}

#[test]
fn long_requests_purchase_after_copy_and_screen_exclude_gem_and_tree() {
    use exile_app::capture_worker::CaptureResult;
    let mut state = MenuState::default();
    let (search, templates) = calibrated();
    let old = pending_detection(&mut state);
    let id = begin_search(&mut state, 0, OmniProfile::ShortLong, 0);
    assert!(
        state
            .prepare_detection(Ok(context()), &search, &templates)
            .is_some()
    );
    assert!(state.omni_hold(0, ActionPhase::Long, 200, 200));
    assert!(state.omni_copy(id, 0, None));
    assert!(matches!(
        state.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &search,
            || panic!("캡처 대기 중에는 맥락을 읽지 않는다"),
            &templates
        ),
        MenuEffect::None
    ));
    assert!(!state.complete_capture(old, 0, CaptureResult::NoMatch));
    assert!(state.complete_capture(id, 0, CaptureResult::NoMatch,));
    assert!(matches!(
        state.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &search,
            || Ok(context()),
            &templates
        ),
        MenuEffect::Purchase
    ));
    assert!(state.open.is_none());
    assert!(!state.complete_capture(id, 0, CaptureResult::NoMatch));
}

#[test]
fn short_omni_still_detects() {
    let (search, templates) = calibrated();
    let mut menu = MenuState::default();
    let id = begin_search(&mut menu, 0, OmniProfile::ShortLong, 0);
    assert!(
        menu.prepare_detection(Ok(context()), &search, &templates)
            .is_some()
    );
    assert!(menu.omni_hold(0, ActionPhase::Short, 100, 200));
    assert!(menu.omni_copy(id, 0, None));
    assert!(menu.complete_capture(
        id,
        0,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into()
        },
    ));
    assert!(
        matches!(menu.omni_effect(OmniContext::new(&Default::default()),0, |_| Err(NotParsed::NotItem), &search, || Ok(context()), &templates), MenuEffect::Open(MenuRequest::Detected(id)) if id == "vendor")
    );
}

fn universal_with(values: &[&str]) -> SearchStrings {
    search(values)
}

#[test]
fn hidden_entries_keep_their_original_indices() {
    let data = universal_with(&["", "b", "", "d"]);
    for request in [MenuRequest::Universal, MenuRequest::All] {
        let items: Vec<_> = rows_for(Default::default(), &request, &data, true, &|_| false)
            .into_iter()
            .filter_map(|row| match row {
                MenuRow::Item {
                    entry_index, name, ..
                } => Some((entry_index, name)),
                MenuRow::Header(_)
                | MenuRow::Separator
                | MenuRow::GuideSelect
                | MenuRow::Calibrate
                | MenuRow::Target { .. } => None,
            })
            .collect();
        assert_eq!(
            items,
            [(1, "항목 1".to_string()), (3, "항목 3".to_string())]
        );
    }
}

#[test]
fn lists_with_nothing_to_show_lose_their_header_and_the_separator() {
    let mut data = search(&["", ""]);
    data.lists.insert(
        0,
        List {
            enabled: true,
            id: "vendor".into(),
            name: "상인".into(),
            entries: vec![],
        },
    );
    assert_eq!(
        rows_for(Default::default(), &MenuRequest::All, &data, true, &|_| {
            false
        }),
        [MenuRow::GuideSelect, MenuRow::Calibrate]
    );
    assert!(
        rows_for(
            Default::default(),
            &MenuRequest::Universal,
            &data,
            true,
            &|_| false
        )
        .is_empty()
    );
}

#[test]
fn detected_menu_hides_empty_entries_but_empty_list_still_notifies() {
    use exile_app::capture_worker::CaptureResult;
    let (mut data, _) = calibrated();
    data.lists[0].entries.push(Entry {
        when: Vec::new(),
        name: "항목 2".into(),
        body: EntryBody::Strings(vec!["c".into()]),
    });
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["".into()]);
    let rows = rows_for(
        Default::default(),
        &MenuRequest::Detected("vendor".into()),
        &data,
        true,
        &|_| false,
    );
    assert_eq!(
        rows.iter()
            .map(|row| match row {
                MenuRow::Item { entry_index, .. } => *entry_index,
                other @ (MenuRow::Header(_)
                | MenuRow::Separator
                | MenuRow::GuideSelect
                | MenuRow::Calibrate
                | MenuRow::Target { .. }) => panic!("{other:?}"),
            })
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let mut menu = MenuState::default();
    assert!(matches!(
        omni::capture_result(
            Default::default(),
            &mut menu,
            CaptureResult::Detected {
                list_id: "vendor".into()
            },
            &data
        ),
        MenuEffect::Open(MenuRequest::Detected(_))
    ));
    for entry in &mut data.lists[0].entries {
        entry.body = EntryBody::Strings(vec!["".into()]);
    }
    let mut menu = MenuState::default();
    let MenuEffect::Notice(notice) = omni::capture_result(
        Default::default(),
        &mut menu,
        CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        &data,
    ) else {
        panic!("빈 목록은 알림")
    };
    assert_eq!(notice.text, "상인에 항목이 없습니다");
    assert!(menu.open.is_none());
}

#[test]
fn menu_width_scales_up_to_the_client_width() {
    assert_eq!(menu_width(14, 1000), 360);
    assert_eq!(menu_width(15, 1000), 386);
    assert_eq!(menu_width(28, 1000), 720);
    assert_eq!(menu_width(28, 500), 500);
}

#[test]
fn window_height_follows_rows_and_scales_its_cap() {
    let item = |i: usize| MenuRow::Item {
        category: "범용".into(),
        list_id: "universal".into(),
        entry_index: i,
        name: "항목".into(),
    };
    assert_eq!(
        window_height(&[item(0), item(1)], 14),
        32 + 60 + 34 * 2 + 34 + 14 + 2
    );
    assert_eq!(
        window_height(
            &[
                item(0),
                MenuRow::Separator,
                MenuRow::GuideSelect,
                MenuRow::Calibrate
            ],
            14
        ),
        32 + 60 + 34 * 3 + 9 + 34 + 14 + 2
    );
    assert_eq!(
        window_height(&[item(0), item(1)], 28),
        (32 + 60 + 34 * 2 + 34 + 14) * 2 + 2
    );
    let many: Vec<_> = (0..40).map(item).collect();
    assert_eq!(window_height(&many, 14), 480);
    assert_eq!(
        window_height(&many[..9], 14),
        32 + 60 + 34 * 9 + 34 + 14 + 2
    );
    assert_eq!(window_height(&many[..10], 14), 480);
    assert_eq!(window_height(&many, 15), 515);
    assert_eq!(window_height(&many, 28), 960);
}

fn target_ids(rows: &[MenuRow]) -> Vec<(&str, bool)> {
    rows.iter()
        .map(|row| match row {
            MenuRow::Target { id, needed, .. } => (id.as_str(), *needed),
            other @ (MenuRow::Header(_)
            | MenuRow::Item { .. }
            | MenuRow::Separator
            | MenuRow::GuideSelect
            | MenuRow::Calibrate) => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn calibration_targets_include_the_passive_tree_only_for_poe1() {
    let (mut data, _) = calibrated();
    data.lists.extend(search(&["x"]).lists);
    let mut second = data.lists[0].clone();
    second.id = "stash".into();
    second.name = "보관함".into();
    data.lists.insert(1, second);
    let rows = rows_for(
        Default::default(),
        &MenuRequest::CalibrationTargets(Game::Poe1),
        &data,
        true,
        &|id| id == "stash",
    );
    assert_eq!(
        target_ids(&rows),
        [
            ("vendor", false),
            ("stash", true),
            ("passive_tree", false),
            ("betrayal_board", false)
        ]
    );
    assert!(matches!(
        &rows[2],
        MenuRow::Target { name, .. } if name == "패시브 트리"
    ));
    let poe2 = rows_for(
        Default::default(),
        &MenuRequest::CalibrationTargets(Game::Poe2),
        &data,
        true,
        &|id| id == "stash",
    );
    assert_eq!(
        target_ids(&poe2),
        [
            ("vendor", false),
            ("stash", true),
            (exile_core::rune_ninja::RUNESHAPING_ID, false),
            (exile_core::rune_ninja::RUNESHAPING_CONTROLLER_ID, false)
        ]
    );
}

#[test]
fn need_distinguishes_missing_mismatched_and_unreadable_calibration() {
    use omni::CalibrationNeed::*;
    let (data, cache) = calibrated();
    assert_eq!(cache.calibration_need("vendor", &context()), Ready);
    assert_eq!(
        cache.calibration_need("passive_tree", &context()),
        NotCalibrated
    );
    assert_eq!(
        cache.calibration_need(
            "vendor",
            &exile_core::detect::CaptureContext {
                scale: 1.0,
                ..context()
            }
        ),
        ContextMismatch
    );
    let unreadable = omni::TemplateCache([("vendor".into(), vec![Err(missing_png())])].into());
    assert_eq!(
        unreadable.calibration_need("vendor", &context()),
        FileMissing
    );
    let empty = omni::TemplateCache([("vendor".into(), vec![])].into());
    assert_eq!(empty.calibration_need("vendor", &context()), NotCalibrated);
    let mut menu = exile_app::ui::search_menu::SearchMenu::default();
    menu.rows = rows_for(
        Default::default(),
        &MenuRequest::CalibrationTargets(Game::Poe1),
        &data,
        true,
        &|_| false,
    );
    assert!(menu.refresh_calibration(&cache, None));
    assert!(target_ids(&menu.rows).contains(&("passive_tree", true)));
    assert!(target_ids(&menu.rows).contains(&("vendor", false)));
    assert!(menu.refresh_calibration(&empty, Some(&context())));
    assert!(target_ids(&menu.rows).contains(&("vendor", true)));
    assert!(menu.refresh_calibration(&cache, Some(&context())));
    assert!(target_ids(&menu.rows).contains(&("vendor", false)));
}

#[test]
fn opening_targets_cancels_a_waiting_capture_and_resets_the_cursor_exit() {
    use exile_core::geometry::{PhysicalPoint, PhysicalRect};
    let mut menu = MenuState::default();
    let id = pending_detection(&mut menu);
    let window = PhysicalRect {
        x: 100,
        y: 100,
        width: 360,
        height: 100,
    };
    let inside = Some(PhysicalPoint { x: 120, y: 120 });
    assert!(!menu.exit.left(inside, window));
    assert!(matches!(
        omni::open_calibration_targets(&mut menu, &search(&["a"])),
        MenuEffect::Open(MenuRequest::CalibrationTargets(Game::Poe1))
    ));
    assert_eq!(menu.open, Some(MenuRequest::CalibrationTargets(Game::Poe1)));
    assert!(!menu.complete_capture(id, 0, exile_app::capture_worker::CaptureResult::NoMatch));
    assert!(!menu.exit.left(Some(PhysicalPoint { x: 0, y: 0 }), window));
}

#[test]
fn universal_only_search_keeps_game_specific_calibration_targets() {
    let data = search(&["a"]);
    let mut poe2 = MenuState::new(Game::Poe2);
    poe2.open = Some(MenuRequest::All);
    let id = pending_detection(&mut poe2);
    let MenuEffect::Open(request) = omni::open_calibration_targets(&mut poe2, &data) else {
        panic!("PoE2 룬형성 보정 목록")
    };
    assert_eq!(request, MenuRequest::CalibrationTargets(Game::Poe2));
    assert_eq!(poe2.open.as_ref(), Some(&request));
    assert_eq!(
        target_ids(&rows_for(
            Default::default(),
            &request,
            &data,
            true,
            &|_| false
        )),
        [
            (exile_core::rune_ninja::RUNESHAPING_ID, false),
            (exile_core::rune_ninja::RUNESHAPING_CONTROLLER_ID, false)
        ]
    );
    assert!(!poe2.complete_capture(id, 0, exile_app::capture_worker::CaptureResult::NoMatch));

    let mut poe1 = MenuState::new(Game::Poe1);
    let MenuEffect::Open(request) = omni::open_calibration_targets(&mut poe1, &data) else {
        panic!("PoE1에는 패시브 트리 보정 대상이 있다");
    };
    assert_eq!(request, MenuRequest::CalibrationTargets(Game::Poe1));
    assert_eq!(poe1.open.as_ref(), Some(&request));
    assert_eq!(
        target_ids(&rows_for(
            Default::default(),
            &request,
            &data,
            true,
            &|_| false
        )),
        [("passive_tree", false), ("betrayal_board", false)]
    );
}

#[test]
fn cursor_exit_needs_an_entry_and_uses_the_whole_window_rectangle() {
    use exile_core::geometry::{PhysicalPoint, PhysicalRect};
    let window = PhysicalRect {
        x: 100,
        y: 50,
        width: 360,
        height: 200,
    };
    let at = |x, y| Some(PhysicalPoint { x, y });
    let mut exit = omni::CursorExit::default();
    assert!(!exit.left(at(0, 0), window));
    assert!(!exit.left(at(100, 50), window));
    assert!(!exit.left(None, window));
    assert!(exit.left(at(460, 100), window));
    assert!(!exit.left(at(459, 249), window));
    assert!(exit.left(at(459, 250), window));
    assert!(!exit.left(at(0, 0), window));
    assert!(!exit.left(at(100, 50), window));
    exit.reset();
    assert!(!exit.left(at(0, 0), window));
}

mod view {
    use std::{cell::RefCell, rc::Rc};

    use exile_app::ui::{
        search_menu::{MenuRow, SearchMenu, SearchMenuEvent, rows_for},
        theme::Theme,
    };
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};

    use super::*;

    fn row(index: usize) -> &'static str {
        Box::leak(format!("search-row-{index}").into_boxed_str())
    }

    fn needed(index: usize) -> &'static str {
        Box::leak(format!("search-row-needed-{index}").into_boxed_str())
    }

    fn describe(event: &SearchMenuEvent) -> String {
        match event {
            SearchMenuEvent::Close { .. } => "close".into(),
            SearchMenuEvent::Pick {
                list_id,
                entry_index,
                ..
            } => format!("pick {list_id} {entry_index}"),
            SearchMenuEvent::GuideSelect { .. } => "guide".into(),
            SearchMenuEvent::Calibrate { .. } => "calibrate".into(),
            SearchMenuEvent::CalibrateTarget { id, .. } => format!("target {id}"),
        }
    }

    fn open(
        app: &mut TestAppContext,
        rows: Vec<MenuRow>,
    ) -> (
        gpui::VisualTestContext,
        Rc<RefCell<Vec<String>>>,
        gpui::Subscription,
    ) {
        app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
        let (view, mut cx) = app.add_window_view(|_, _| SearchMenu::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &SearchMenuEvent, _| {
                received.borrow_mut().push(describe(event))
            })
        });
        view.update_in(&mut cx, |view, _, cx| view.set_rows(rows, cx));
        cx.run_until_parked_with_frame();
        (cx, events, subscription)
    }

    #[test]
    fn long_labels_fit_their_fixed_height_rows() {
        let long = "아주 긴 검색 메뉴 라벨 ".repeat(40);
        let rows = vec![
            MenuRow::Header(long.clone()),
            MenuRow::Item {
                category: "범용".into(),
                list_id: "test".into(),
                entry_index: 0,
                name: long.clone(),
            },
            MenuRow::Target {
                id: "long".into(),
                name: long,
                needed: true,
            },
            MenuRow::Target {
                id: "short".into(),
                name: "짧은 이름".into(),
                needed: true,
            },
        ];
        let mut app = TestAppContext::single();
        let (mut cx, _, _subscription) = open(&mut app, rows);
        cx.simulate_resize(gpui::size(gpui::px(160.), gpui::px(180.)));
        cx.run_until_parked_with_frame();
        for (row, label) in [
            ("search-header-0", "search-row-label-0"),
            ("search-row-1", "search-row-label-1"),
            ("search-row-2", "search-row-label-2"),
        ] {
            let row = cx.debug_bounds(row).unwrap();
            let label = cx.debug_bounds(label).unwrap();
            assert!(label.top() >= row.top() && label.bottom() <= row.bottom());
            assert!(label.left() >= row.left() && label.right() <= row.right());
        }
        let label = cx.debug_bounds("search-row-label-2").unwrap();
        let badge = cx.debug_bounds("search-row-needed-2").unwrap();
        let short_badge = cx.debug_bounds("search-row-needed-3").unwrap();
        assert!(label.right() <= badge.left());
        assert_eq!(badge.size, short_badge.size);
        // 보정이 필요한 것은 오류가 아니라 주의다.
        let background = cx.update(|window, _| {
            let bounds = badge.scale(window.scale_factor());
            window
                .painted_quads()
                .iter()
                .find(|quad| quad.bounds == bounds)
                .map(|quad| quad.background)
        });
        assert_eq!(
            background,
            Some(gpui::Background::from(
                exile_app::ui::theme::Palette::of(Default::default()).warning_bg
            ))
        );
    }

    #[test]
    fn explicit_newlines_in_labels_fit_one_line() {
        let rows = vec![
            MenuRow::Header("첫째\n둘째".into()),
            MenuRow::Item {
                category: "범용".into(),
                list_id: "test".into(),
                entry_index: 0,
                name: "첫째\r\n둘째".into(),
            },
        ];
        let mut app = TestAppContext::single();
        let (mut cx, _, _subscription) = open(&mut app, rows);
        for (row, label) in [
            ("search-header-0", "search-row-label-0"),
            ("search-row-1", "search-row-label-1"),
        ] {
            let row = cx.debug_bounds(row).unwrap();
            let label = cx.debug_bounds(label).unwrap();
            assert!(label.top() >= row.top() && label.bottom() <= row.bottom());
        }
    }

    fn click_row_without_keycap(
        cx: &mut gpui::VisualTestContext,
        index: usize,
        category: &'static str,
        label: &'static str,
    ) {
        let bounds = cx.debug_bounds(row(index)).unwrap();
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_frame();
        let category = cx.debug_bounds(category).unwrap();
        let label = cx.debug_bounds(label).unwrap();
        assert!(bounds.contains(&category.center()));
        // Enter 키캡이 남아 있으면 오른쪽 여백에 키캡과 간격이 더해진다.
        assert_eq!(
            bounds.right() - label.right(),
            category.left() - bounds.left()
        );
        cx.simulate_click(bounds.center(), Modifiers::default());
    }

    #[test]
    fn rows_display_categories_and_click_their_original_entry() {
        let mut data = search(&["", "b", "", "d"]);
        data.lists.insert(
            0,
            List {
                enabled: true,
                id: "vendor".into(),
                name: "상인".into(),
                entries: vec![Entry {
                    when: Vec::new(),
                    name: "상인 항목".into(),
                    body: EntryBody::Strings(vec!["v".into()]),
                }],
            },
        );
        let rows = rows_for(Default::default(), &MenuRequest::All, &data, true, &|_| {
            false
        });
        assert_eq!(rows.len(), 6);
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, rows);
        let context = cx.debug_bounds("search-context").unwrap();
        // 도구 줄까지 고를 수 있어 결과 수는 보이지 않는다.
        assert!(cx.debug_bounds("search-context-count").is_none());
        assert!(cx.debug_bounds("3개").is_none());
        cx.simulate_click(context.center(), Modifiers::default());
        assert!(events.borrow().is_empty());
        for (index, category, label) in [
            (0, "search-row-category-0", "search-row-label-0"),
            (1, "search-row-category-1", "search-row-label-1"),
            (2, "search-row-category-2", "search-row-label-2"),
            (4, "search-row-category-4", "search-row-label-4"),
            (5, "search-row-category-5", "search-row-label-5"),
        ] {
            click_row_without_keycap(&mut cx, index, category, label);
        }
        assert!(cx.debug_bounds(row(3)).is_none());
        assert_eq!(
            *events.borrow(),
            [
                "pick vendor 0",
                "pick universal 1",
                "pick universal 3",
                "guide",
                "calibrate"
            ]
        );
    }

    #[test]
    fn target_rows_emit_their_id_and_mark_needed_ones() {
        let (data, _) = calibrated();
        let rows = rows_for(
            Default::default(),
            &MenuRequest::CalibrationTargets(Game::Poe1),
            &data,
            true,
            &|id| id == "passive_tree",
        );
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, rows);
        assert!(cx.debug_bounds(needed(0)).is_none());
        let marker = cx.debug_bounds(needed(1)).unwrap();
        let target_row = cx.debug_bounds(row(1)).unwrap();
        assert!(target_row.contains(&marker.center()));
        assert!(marker.center().x > target_row.center().x);
        cx.simulate_click(target_row.center(), Modifiers::default());
        click_row_without_keycap(&mut cx, 0, "search-row-category-0", "search-row-label-0");
        assert_eq!(*events.borrow(), ["target passive_tree", "target vendor"]);
    }

    #[test]
    fn search_pick_requires_left_down_and_left_up() {
        let mut app = TestAppContext::single();
        let rows = rows_for(
            Default::default(),
            &MenuRequest::Universal,
            &search(&["a"]),
            true,
            &|_| false,
        );
        let (mut cx, events, _subscription) = open(&mut app, rows);
        let center = cx.debug_bounds(row(0)).unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        assert!(events.borrow().is_empty());

        cx.simulate_click(center, modifiers);
        assert_eq!(*events.borrow(), ["pick universal 0"]);
    }

    #[test]
    fn replacing_rows_cancels_a_held_click_before_and_after_repaint() {
        let item = |list_id: &str| MenuRow::Item {
            category: "범용".into(),
            list_id: list_id.into(),
            entry_index: 0,
            name: list_id.into(),
        };
        let rows = |title: &str| {
            let mut data = search(&["a"]);
            data.lists[0].name = title.into();
            rows_for(Default::default(), &MenuRequest::All, &data, true, &|_| {
                false
            })
        };
        for repaint in [false, true] {
            for (old, new, index, expected) in [
                (
                    vec![item("A")],
                    vec![item("B"), MenuRow::Header("교체됨".into())],
                    0,
                    "pick B 0",
                ),
                (rows("첫 목록"), rows("새 목록"), 2, "guide"),
                (rows("첫 목록"), rows("새 목록"), 3, "calibrate"),
            ] {
                let mut app = TestAppContext::single();
                let (mut cx, events, _subscription) = open(&mut app, old);
                let view = cx.update(|window, _| window.root::<SearchMenu>().flatten().unwrap());
                let center = cx.debug_bounds(row(index)).unwrap().center();
                let modifiers = Modifiers::default();
                cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
                if repaint {
                    view.update_in(&mut cx, |view, _, cx| view.set_rows(new, cx));
                    cx.run_until_parked_with_frame();
                    if index == 0 {
                        assert!(cx.debug_bounds("search-header-1").is_some());
                    } else {
                        assert_eq!(cx.debug_bounds(row(index)).unwrap().center(), center);
                    }
                    cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
                } else {
                    cx.update(|window, cx| {
                        view.update(cx, |view, cx| view.set_rows(new, cx));
                        window.dispatch_event(
                            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                button: MouseButton::Left,
                                position: center,
                                modifiers,
                                click_count: 1,
                            }),
                            cx,
                        );
                    });
                }
                assert!(events.borrow().is_empty(), "{expected}: repaint={repaint}");
                cx.run_until_parked_with_frame();
                let next = cx.debug_bounds(row(index)).unwrap().center();
                if index != 0 {
                    assert_eq!(next, center);
                }
                cx.simulate_click(next, modifiers);
                assert_eq!(*events.borrow(), [expected]);
            }
        }
    }

    #[test]
    fn long_list_scrolls_inside_the_480_window() {
        let rows: Vec<_> = (0..40)
            .map(|i| MenuRow::Item {
                category: "범용".into(),
                list_id: "universal".into(),
                entry_index: i,
                name: format!("항목 {i}"),
            })
            .collect();
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, rows);
        let scale = cx.update(|window, _| window.scale_factor());
        cx.simulate_resize(size(px(360. / scale), px(480. / scale)));
        cx.run_until_parked_with_frame();
        let list = cx.debug_bounds("search-menu-rows").unwrap();
        assert!(list.size.height <= px(480. / scale));
        let before = cx.debug_bounds("search-row-39").unwrap();
        assert!(before.origin.y > list.origin.y + list.size.height);
        let first = cx.debug_bounds("search-row-0").unwrap();
        let track = cx.debug_bounds("search-menu-scrollbar").unwrap();
        assert_eq!(track.top(), list.top());
        assert_eq!(track.bottom(), list.bottom());
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1. / scale)),
            Modifiers::default(),
        );
        cx.run_frame();
        let last = cx.debug_bounds("search-row-39").unwrap();
        assert!(last.top() >= list.top() && last.bottom() <= list.bottom() + px(1.));
        cx.simulate_click(last.center(), Modifiers::default());
        assert_eq!(*events.borrow(), ["pick universal 39"]);
        cx.simulate_click(
            point(track.center().x, track.top() + px(1. / scale)),
            Modifiers::default(),
        );
        cx.run_frame();
        assert_eq!(cx.debug_bounds("search-row-0").unwrap(), first);

        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            ..Default::default()
        });
        cx.run_until_parked_with_frame();
        let last = cx.debug_bounds("search-row-39").unwrap();
        assert!(last.origin.y + last.size.height <= list.origin.y + list.size.height + px(1.));
    }

    #[test]
    fn all_menu_footer_stays_visible_and_clickable_while_scrolling_at_narrow_width() {
        let rows = rows_for(
            Default::default(),
            &MenuRequest::All,
            &search(&["a"; 40]),
            true,
            &|_| false,
        );
        let height = window_height(&rows, 14) as f32;
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, rows);
        let scale = cx.update(|window, _| window.scale_factor());
        let viewport = size(px(120. / scale), px(height / scale));
        cx.simulate_resize(viewport);
        cx.run_until_parked_with_frame();

        let list = cx.debug_bounds("search-menu-rows").unwrap();
        let footer = cx.debug_bounds("search-menu-footer").unwrap();
        let guide = cx.debug_bounds("search-row-41").unwrap();
        let calibrate = cx.debug_bounds("search-row-42").unwrap();
        let track = cx.debug_bounds("search-menu-scrollbar").unwrap();
        assert_eq!(track.top(), list.top());
        assert_eq!(track.bottom(), list.bottom());
        let first = cx.debug_bounds("search-row-0").unwrap();
        assert!(track.bottom() <= footer.top());
        assert!(footer.left() >= px(0.) && footer.right() <= viewport.width);
        assert!(footer.bottom() <= viewport.height);
        assert!(guide.bottom() <= calibrate.top());
        assert!(cx.debug_bounds("search-row-39").unwrap().top() > list.bottom());
        for (button, label) in [
            (guide, "search-row-label-41"),
            (calibrate, "search-row-label-42"),
        ] {
            let label = cx.debug_bounds(label).unwrap();
            assert!(button.left() >= footer.left() && button.right() <= footer.right());
            assert!(button.top() >= footer.top() && button.bottom() <= footer.bottom());
            assert!(label.size.width >= px(75. / scale));
            assert!(label.left() >= button.left() && label.right() <= button.right());
            cx.simulate_click(button.center(), Modifiers::default());
        }
        assert_eq!(*events.borrow(), ["guide", "calibrate"]);

        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1. / scale)),
            Modifiers::default(),
        );
        cx.run_frame();
        let last = cx.debug_bounds("search-row-39").unwrap();
        assert!(last.top() >= list.top() && last.bottom() <= list.bottom() + px(1.));
        assert_eq!(cx.debug_bounds("search-menu-footer"), Some(footer));
        assert_eq!(cx.debug_bounds("search-row-41"), Some(guide));
        assert_eq!(cx.debug_bounds("search-row-42"), Some(calibrate));
        for bounds in [last, guide, calibrate] {
            cx.simulate_click(bounds.center(), Modifiers::default());
        }
        assert_eq!(
            *events.borrow(),
            [
                "guide",
                "calibrate",
                "pick universal 39",
                "guide",
                "calibrate"
            ]
        );

        cx.simulate_click(
            point(track.center().x, track.top() + px(1. / scale)),
            Modifiers::default(),
        );
        cx.run_frame();
        assert_eq!(cx.debug_bounds("search-row-0"), Some(first));
        assert_eq!(cx.debug_bounds("search-menu-footer"), Some(footer));
    }

    #[test]
    fn header_close_emits_close_only_for_a_left_click() {
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, vec![MenuRow::GuideSelect]);
        let center = cx.debug_bounds("search-menu-close").unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        assert!(events.borrow().is_empty());
        cx.simulate_click(center, modifiers);
        assert_eq!(*events.borrow(), ["close"]);
    }

    #[test]
    fn disabled_guide_keeps_calibration_in_the_fixed_footer() {
        for count in [0, 40] {
            let rows = rows_for(
                Default::default(),
                &MenuRequest::All,
                &search(&vec!["a"; count]),
                false,
                &|_| false,
            );
            let index = if count == 0 { 0 } else { count + 1 };
            let mut app = TestAppContext::single();
            let (mut cx, events, _subscription) = open(&mut app, rows);
            let footer = cx.debug_bounds("search-menu-footer").unwrap();
            let button = cx.debug_bounds(row(index)).unwrap();
            assert!(button.top() >= footer.top() && button.bottom() <= footer.bottom());
            cx.simulate_click(button.center(), Modifiers::default());
            assert_eq!(*events.borrow(), ["calibrate"]);
        }
    }

    #[test]
    fn all_menu_footer_requires_left_down_and_left_up() {
        let rows = rows_for(
            Default::default(),
            &MenuRequest::All,
            &search(&[]),
            true,
            &|_| false,
        );
        let mut app = TestAppContext::single();
        let (mut cx, events, _subscription) = open(&mut app, rows);
        let modifiers = Modifiers::default();
        for (index, expected) in [(0, "guide"), (1, "calibrate")] {
            let center = cx.debug_bounds(row(index)).unwrap().center();
            for (down, up) in [
                (MouseButton::Right, MouseButton::Right),
                (MouseButton::Right, MouseButton::Left),
                (MouseButton::Left, MouseButton::Right),
            ] {
                cx.simulate_mouse_down(center, down, modifiers);
                cx.simulate_mouse_up(center, up, modifiers);
                assert!(events.borrow().is_empty(), "{expected}: {down:?}/{up:?}");
            }
            cx.simulate_click(center, modifiers);
            assert_eq!(*events.borrow(), [expected]);
            events.borrow_mut().clear();
        }
    }

    #[test]
    fn detected_and_universal_views_show_context_and_only_item_rows() {
        let (mut data, _) = calibrated();
        data.lists.extend(search(&["c", "d"]).lists);
        for (request, expected) in [
            (MenuRequest::Detected("vendor".into()), "pick vendor 1"),
            (MenuRequest::Universal, "pick universal 1"),
        ] {
            let rows = rows_for(Default::default(), &request, &data, true, &|_| false);
            let height = window_height(&rows, 14);
            assert_eq!(height, 210);
            let mut app = TestAppContext::single();
            let (mut cx, events, _subscription) = open(&mut app, rows);
            let scale = cx.update(|window, _| window.scale_factor());
            cx.simulate_resize(size(px(120. / scale), px(height as f32 / scale)));
            cx.run_until_parked_with_frame();
            assert!(cx.debug_bounds("search-context").is_some());
            for absent in ["search-menu-footer", "search-header-0", "search-row-2"] {
                assert!(cx.debug_bounds(absent).is_none());
            }
            let list = cx.debug_bounds("search-menu-rows").unwrap();
            let first = cx.debug_bounds("search-row-0").unwrap();
            let last = cx.debug_bounds("search-row-1").unwrap();
            assert!((f32::from(first.top() - list.top())).abs() < 1. / scale);
            assert!((f32::from(last.bottom() - list.bottom())).abs() < 1. / scale);
            cx.simulate_click(last.center(), Modifiers::default());
            assert_eq!(*events.borrow(), [expected]);
        }
    }

    #[test]
    fn window_height_includes_the_fixed_footer() {
        let mut data = search(&["a", "b"]);
        data.lists[0].name = "범용".into();
        let rows = rows_for(Default::default(), &MenuRequest::All, &data, true, &|_| {
            false
        });
        let height = window_height(&rows, 14);
        let mut app = TestAppContext::single();
        let (mut cx, _events, _subscription) = open(&mut app, rows.clone());
        let scale = cx.update(|window, _| window.scale_factor());
        cx.simulate_resize(size(px(360. / scale), px(height as f32 / scale)));
        cx.run_until_parked_with_frame();
        let list = cx.debug_bounds("search-menu-rows").unwrap();
        let footer = cx.debug_bounds("search-menu-footer").unwrap();
        let last = cx.debug_bounds(row(1)).unwrap();
        let track = cx.debug_bounds("search-menu-scrollbar").unwrap();
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1. / scale)),
            Modifiers::default(),
        );
        cx.run_frame();
        assert_eq!(cx.debug_bounds(row(1)), Some(last));
        let needed = (34. * 2.) / scale;
        let list_height = f32::from(list.size.height);
        assert!(
            (list_height - needed).abs() < 1. / scale,
            "list={list:?} needed={needed} height={height}"
        );
        let bottom = f32::from(list.origin.y + list.size.height);
        assert!((f32::from(last.origin.y + last.size.height) - bottom).abs() < 1. / scale);
        assert!((f32::from(footer.top() - list.bottom())).abs() < 1. / scale);
        assert!((f32::from(footer.size.height) - (9. + 34. * 2.) / scale).abs() < 1. / scale);
        assert!(footer.bottom() <= px(height as f32 / scale));
    }
}

#[test]
fn disabled_lists_are_excluded_from_every_search_menu_and_calibration() {
    let mut data = search(&["value"]);
    let mut vendor = data.lists[0].clone();
    vendor.id = "vendor".into();
    data.lists.push(vendor);
    for list in &mut data.lists {
        list.enabled = false;
    }
    for mode in [
        MenuRequest::All,
        MenuRequest::Detected("vendor".into()),
        MenuRequest::Universal,
    ] {
        assert!(
            !rows_for(Default::default(), &mode, &data, true, &|_| false)
                .iter()
                .any(|row| matches!(row, MenuRow::Item { .. }))
        );
    }
    let targets = omni::calibration_targets(&data, Game::Poe2);
    assert_eq!(
        targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["룬형성", "룬형성 (컨트롤러)"]
    );
}

#[test]
fn search_menu_window_shows_the_last_row_without_scrolling() {
    use exile_app::ui::search_menu::SearchMenu;
    use gpui::{TestAppContext, px, size};

    let item = |entry_index| MenuRow::Item {
        category: "범용".into(),
        list_id: "universal".into(),
        entry_index,
        name: "항목".into(),
    };
    let target = |id: &str| MenuRow::Target {
        id: id.into(),
        name: "대상".into(),
        needed: true,
    };
    // 두 목록 모두 높이 상한(기준 480px)에 닿지 않는다.
    let cases = [
        (
            vec![
                MenuRow::Header("범용".into()),
                item(0),
                item(1),
                item(2),
                MenuRow::Separator,
                MenuRow::GuideSelect,
                MenuRow::Calibrate,
            ],
            "search-row-3",
            "search-row-6",
            true,
        ),
        (
            vec![
                MenuRow::Header("대상".into()),
                target("a"),
                target("b"),
                target("c"),
            ],
            "search-row-3",
            "search-row-3",
            false,
        ),
    ];
    let mut failures = Vec::new();
    for (font_size, scale) in crate::font_scale_sweep() {
        for (rows, last_listed, last, show_hints) in &cases {
            let mut app = TestAppContext::single();
            app.update(|cx| {
                cx.set_global(exile_app::ui::theme::Theme::new(
                    "Malgun Gothic".into(),
                    &exile_core::settings::DisplaySettings {
                        font_size,
                        ..Default::default()
                    },
                ))
            });
            let width = menu_width(font_size, 1920) as f32;
            let height = window_height(rows, font_size) as f32;
            let (view, mut cx) = app.add_window_view(|_, _| SearchMenu::default());
            view.update_in(&mut cx, |view, _, cx| view.set_rows(rows.clone(), cx));
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(size(px(width / scale), px(height / scale)));
            cx.run_until_parked_with_frame();
            assert_eq!(cx.debug_bounds("search-menu-hint").is_some(), *show_hints);
            let view = cx.debug_bounds("search-menu-scrollbar").unwrap();
            let listed = cx.debug_bounds(last_listed).unwrap();
            let last = cx.debug_bounds(last).unwrap();
            let over = f32::from(listed.bottom() - view.bottom()) * scale;
            let outside = f32::from(last.bottom()) * scale - height;
            if over.abs() > 0.01 || outside > 0.01 {
                failures.push(format!(
                    "font {font_size} scale {scale} rows {}: list {over}px over, window {outside}",
                    rows.len()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}: {failures:#?}", failures.len());
}
