use exile_app::{
    omni::{self, MenuEffect, MenuRequest, MenuState, PasteState},
    paste::PasteOutcome,
    ui::search_menu::{MenuRow, rows_for},
};
use exile_core::{
    datapack::DataPack,
    ids::AreaId,
    input::{Action, ActionKey, ActionPhase, OmniProfile},
    search_strings::{Entry, EntryBody, List, SearchStrings},
};

fn profile_test_pack() -> DataPack {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    DataPack::load(&fixtures.join("datapack-mini")).unwrap()
}

#[test]
fn town_hideout_library_use_short_long() {
    let pack = profile_test_pack();
    for id in ["1_1_town", "SyntheticHideoutVariant", "1_3_17_1"] {
        assert_eq!(
            omni::omni_profile(Some(&AreaId(id.into())), &pack.names),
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
            omni::omni_profile(Some(&AreaId(id.into())), &pack.names),
            OmniProfile::Immediate,
            "{id}",
        );
    }
    assert_eq!(
        omni::omni_profile(None, &pack.names),
        OmniProfile::Immediate
    );
}

#[test]
fn last_logged_area_not_displayed_act_controls_profile() {
    use std::sync::Arc;

    use exile_app::{session::Session, slots::SlotBank};
    use exile_core::{
        guide::{guide_files_in, read_guide_files},
        ids::StepId,
        log::LogEvent,
        progress::StepPos,
        settings::Settings,
        state::{Loaded, SlotProgress, SlotState},
    };

    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(profile_test_pack());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let second_act_town = StepPos {
        step: StepId("a2-001".into()),
        act: 2,
    };
    let loaded = Loaded {
        value: SlotState {
            progress: Some(SlotProgress {
                max: second_act_town.clone(),
                display: second_act_town,
                last_area: None,
            }),
            ..SlotState::default()
        },
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::clone(&pack), guide, bank, &Settings::default()).unwrap();
    let shown = session.displayed();
    assert_eq!(shown.act, 2);
    assert_eq!(shown.step_id, "a2-001");
    assert!(shown.target_area.is_some());
    assert_eq!(
        omni::omni_profile(Some(&AreaId("1_2_town".into())), &pack.names),
        OmniProfile::ShortLong,
    );

    for (time, id, expected) in [
        (1000, "1_1_9a", OmniProfile::Immediate),
        (1001, "1_3_17_1", OmniProfile::ShortLong),
    ] {
        let area = AreaId(id.into());
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 1,
                area: area.clone(),
            },
            time,
        );
        assert_eq!(session.last_area(), Some(&area));
        assert_eq!(session.displayed().step_id, "a2-001");
        exile_app::app::restore_omni_profile(&session, |profile| assert_eq!(profile, expected));
    }
}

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
        || Ok(context()),
        &Default::default(),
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
    let mut state = MenuState::default();
    state.open = Some(MenuRequest::Universal);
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
            },
            MenuRow::Calibrate
        ]
    );
    assert_eq!(rows_for(&MenuRequest::Universal, &data).len(), 2);
}
#[test]
fn omni_with_only_empty_lists_still_offers_calibration() {
    assert!(matches!(
        press(&mut MenuState::default(), ActionKey::Omni, &search(&[""])),
        MenuEffect::Open(MenuRequest::All)
    ));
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
    assert!(matches!(
        omni::on_action(
            &mut state,
            Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Release
            },
            &search(&["a"]),
            || Ok(context()),
            &Default::default(),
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
    assert!(state.step(false).is_none());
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
            .outcome(PasteOutcome::ModifiersHeld { id: req.id })
            .unwrap()
            .text,
        "수정키가 눌려 있어 붙여넣지 않았습니다"
    );
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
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
    let req = state.pick(&data, "universal", 0).unwrap().unwrap();
    assert!(
        state
            .outcome(PasteOutcome::Cancelled { id: req.id })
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
                let effect = if epoch.accepts(generation) {
                    omni::on_action(
                        &mut menu,
                        action,
                        &data,
                        || Ok(context()),
                        &Default::default(),
                    )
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
        omni::on_action(
            &mut menu,
            action,
            &search(&["a"]),
            || Ok(context()),
            &Default::default()
        ),
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    assert!(matches!(
        omni::on_action(
            &mut menu,
            action,
            &search(&["a", "b"]),
            || Ok(context()),
            &Default::default()
        ),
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
fn calibrated() -> (SearchStrings, omni::TemplateCache) {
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
        image: Image::new(1, 1, vec![7, 7, 7, 255]).unwrap(),
    };
    (
        data,
        omni::cache_templates([("vendor".into(), Ok(template))].into()),
    )
}
#[test]
fn omni_with_no_valid_calibration_opens_failure_menu() {
    let mut menu = MenuState::default();
    assert!(matches!(
        press(&mut menu, ActionKey::Omni, &search(&["a"])),
        MenuEffect::Open(MenuRequest::All)
    ));
    assert_eq!(
        menu.take_notices()
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>(),
        ["감지 실패"]
    );
    assert_eq!(menu.open, Some(MenuRequest::All));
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
        let effect = omni::on_action(
            &mut menu,
            Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Press,
            },
            &data,
            || Ok(current),
            &cache,
        );
        assert!(matches!(effect, MenuEffect::Open(MenuRequest::All)));
        assert!(
            menu.take_notices()
                .iter()
                .any(|n| n.text == "다시 보정 필요: 상인")
        );
    }
    let bad = omni::cache_templates([("vendor".into(), Err("PNG 없음".into()))].into());
    let mut menu = MenuState::default();
    let effect = omni::on_action(
        &mut menu,
        Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        },
        &data,
        || Ok(context()),
        &bad,
    );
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
        omni::on_action(
            &mut menu,
            Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Press
            },
            &data,
            || Err("HDR 오류".into()),
            &cache
        ),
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
fn omni_again_closes_open_menu() {
    for request in [
        MenuRequest::All,
        MenuRequest::Universal,
        MenuRequest::Detected("vendor".into()),
    ] {
        let mut menu = MenuState::default();
        menu.open = Some(request);
        assert!(matches!(
            omni::on_action(
                &mut menu,
                Action {
                    key: ActionKey::Omni,
                    phase: ActionPhase::Press
                },
                &search(&["a"]),
                || panic!("닫을 때 HDR 조회 금지"),
                &Default::default()
            ),
            MenuEffect::Close
        ));
        assert!(menu.open.is_none());
    }
}
#[test]
fn detected_single_entry_pastes_now() {
    use exile_app::capture_worker::CaptureResult;
    let (mut data, _) = calibrated();
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["".into()]);
    let mut menu = MenuState::default();
    assert!(
        matches!(omni::capture_result(&mut menu, CaptureResult::Detected { list_id: "vendor".into() }, &data), MenuEffect::PasteNow { list_id, entry_index: 1 } if list_id == "vendor")
    );
    assert!(menu.open.is_none());
}
#[test]
fn stale_capture_result_ignored() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    let (data, templates) = calibrated();
    let mut menu = MenuState::default();
    let first = menu.capture.begin(CaptureKind::Detect(context()), 4);
    // 실제 두 번째 omni 판정이 첫 요청을 무효화해야 한다.
    let effect = omni::on_action(
        &mut menu,
        Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        },
        &data,
        || Ok(context()),
        &templates,
    );
    assert!(matches!(effect, MenuEffect::Detect { .. }));
    assert_eq!(menu.capture.pending_id(), None);
    let latest = menu.capture.begin(CaptureKind::Detect(context()), 4);
    if menu.capture.finish(first, 4).is_some() {
        omni::capture_result(
            &mut menu,
            CaptureResult::Detected {
                list_id: "vendor".into(),
            },
            &data,
        );
    }
    assert!(menu.open.is_none());
    assert!(menu.take_notices().is_empty());
    assert_eq!(menu.capture.pending_id(), Some(latest));
    assert_eq!(
        menu.capture.finish(latest, 4),
        Some(CaptureKind::Detect(context()))
    );
    assert_eq!(menu.capture.finish(latest, 4), None);
    let lost = menu.capture.begin(CaptureKind::FullClient, 4);
    assert_eq!(menu.capture.finish(lost, 5), None);
    assert_eq!(menu.capture.pending_id(), None);
}
#[test]
fn omni_in_wheel_mode_does_not_detect() {
    use exile_core::input::Mode;
    use exile_platform::hook::HookEvent;
    // 훅의 wheel_exit_keys_block_repeat_and_release_without_actions가 실제 handle_key에서
    // omni 누름·반복·뗌을 이 이벤트 하나로 바꾸는 절반을 검사한다.
    let mut data = search(&["a"]);
    data.lists[0].entries[0].body = EntryBody::Strings(vec!["a".into(), "b".into()]);
    let mut paste = PasteState::default();
    let pending = paste.pick(&data, "universal", 0).unwrap().unwrap();
    paste
        .outcome(PasteOutcome::Done {
            id: pending.id,
            restored: true,
        })
        .unwrap();
    let mut menu = MenuState::default();
    let effect = omni::on_hook_event(
        &mut menu,
        &mut paste,
        HookEvent::ModeEnded(Mode::Wheel),
        &data,
        || panic!("휠 종료에서 맥락 조회 금지"),
        &Default::default(),
        false,
    );
    // Detect가 아니므로 app 배선에 제출할 CaptureJob도 없다.
    assert!(matches!(effect, MenuEffect::None));
    assert!(paste.wheel.is_none());
    assert!(menu.open.is_none());
    assert_eq!(menu.capture.pending_id(), None);
}
#[test]
fn valid_targets_keep_file_order_and_passive_tree_is_not_detected() {
    let (mut data, mut cache) = calibrated();
    let mut second = data.lists[0].clone();
    second.id = "second".into();
    data.lists.push(second);
    cache.insert("second".into(), cache["vendor"].clone());
    let mut passive = data.lists[0].clone();
    passive.id = "passive_tree".into();
    data.lists.insert(0, passive);
    cache.insert("passive_tree".into(), cache["vendor"].clone());
    let effect = omni::on_action(
        &mut MenuState::default(),
        Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        },
        &data,
        || Ok(context()),
        &cache,
    );
    assert!(
        matches!(effect, MenuEffect::Detect { targets, invalid } if targets.iter().map(|t| t.list_id.as_str()).collect::<Vec<_>>() == ["vendor", "second"] && invalid.is_empty())
    );
}
#[test]
fn detected_menu_has_only_its_items_and_no_header_or_calibrate() {
    let (mut data, _) = calibrated();
    data.lists.extend(search(&["x"]).lists);
    let rows = rows_for(&MenuRequest::Detected("vendor".into()), &data);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| matches!(r, MenuRow::Item { list_id, .. } if list_id == "vendor"))
    );
}

#[test]
fn invalid_target_does_not_block_other_valid_targets() {
    let (mut data, mut templates) = calibrated();
    let mut broken = data.lists[0].clone();
    broken.id = "broken".into();
    broken.name = "깨진 목록".into();
    data.lists.insert(0, broken);
    templates.insert("broken".into(), Err("PNG 없음".into()));
    let effect = omni::on_action(
        &mut MenuState::default(),
        Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        },
        &data,
        || Ok(context()),
        &templates,
    );
    assert!(
        matches!(effect, MenuEffect::Detect { targets, invalid } if targets.len() == 1 && targets[0].list_id == "vendor" && invalid == ["깨진 목록"])
    );
}
#[test]
fn detected_empty_list_notifies_without_opening() {
    let (mut data, _) = calibrated();
    for entry in &mut data.lists[0].entries {
        entry.body = EntryBody::Strings(vec!["".into()]);
    }
    let mut menu = MenuState::default();
    let effect = omni::capture_result(
        &mut menu,
        exile_app::capture_worker::CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        &data,
    );
    assert!(
        matches!(effect, MenuEffect::Notice(notice) if notice.text == "상인에 항목이 없습니다")
    );
    assert!(menu.open.is_none());
}
#[test]
fn detected_multiple_entries_open_only_detected_list() {
    let (data, _) = calibrated();
    let mut menu = MenuState::default();
    let effect = omni::capture_result(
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
    let id = menu.capture.begin(omni::CaptureKind::Detect(context()), 0);
    let effect = omni::on_hook_event(
        &mut menu,
        &mut PasteState::default(),
        exile_platform::hook::HookEvent::Foreground(false),
        &search(&["a"]),
        || panic!("전경 상실에서 캡처 금지"),
        &Default::default(),
        false,
    );
    assert!(matches!(effect, MenuEffect::None));
    assert!(menu.open.is_none());
    assert_eq!(menu.capture.finish(id, 0), None);
}

#[test]
fn hdr_changed_after_request_discards_detected_result() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    for single in [true, false] {
        let (mut data, templates) = calibrated();
        if single {
            data.lists[0].entries.truncate(1);
        }
        let mut menu = MenuState::default();
        let id = menu.capture.begin(CaptureKind::Detect(context()), 0);
        let request = menu.capture.finish(id, 0).unwrap();
        let effect = omni::complete_capture(
            &mut menu,
            request,
            CaptureResult::Detected {
                list_id: "vendor".into(),
            },
            Ok(exile_core::detect::CaptureContext {
                hdr: true,
                ..context()
            }),
            &data,
            &templates,
        );
        assert!(matches!(effect, MenuEffect::None));
        assert!(menu.open.is_none());
        assert_eq!(menu.capture.pending_id(), None);
        assert_eq!(
            menu.take_notices()
                .into_iter()
                .map(|n| n.text)
                .collect::<Vec<_>>(),
            ["다시 보정 필요: 상인"]
        );
    }
}

#[test]
fn hdr_query_failure_after_request_opens_manual_menu_without_pasting() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    let (mut data, templates) = calibrated();
    data.lists[0].entries.truncate(1);
    let mut menu = MenuState::default();
    let id = menu.capture.begin(CaptureKind::Detect(context()), 0);
    let request = menu.capture.finish(id, 0).unwrap();
    let effect = omni::complete_capture(
        &mut menu,
        request,
        CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        Err("HDR 조회 실패".into()),
        &data,
        &templates,
    );
    assert!(matches!(effect, MenuEffect::Open(MenuRequest::All)));
    assert_eq!(menu.open, Some(MenuRequest::All));
    assert_eq!(
        menu.take_notices()
            .into_iter()
            .map(|n| n.text)
            .collect::<Vec<_>>(),
        ["HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다"]
    );
}

#[test]
fn unchanged_context_applies_detected_result_only_once() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    let (mut data, templates) = calibrated();
    data.lists[0].entries.truncate(1);
    let mut menu = MenuState::default();
    let id = menu.capture.begin(CaptureKind::Detect(context()), 0);
    let request = menu.capture.finish(id, 0).unwrap();
    let effect = omni::complete_capture(
        &mut menu,
        request,
        CaptureResult::Detected {
            list_id: "vendor".into(),
        },
        Ok(context()),
        &data,
        &templates,
    );
    assert!(matches!(
        effect,
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    assert_eq!(menu.capture.finish(id, 0), None);
    assert!(menu.take_notices().is_empty());
}

#[test]
fn full_client_result_does_not_recheck_context() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    let (data, templates) = calibrated();
    let mut menu = MenuState::default();
    let id = menu.capture.begin(CaptureKind::FullClient, 0);
    let request = menu.capture.finish(id, 0).unwrap();
    let effect = omni::complete_capture(
        &mut menu,
        request,
        CaptureResult::FullClient(
            exile_core::detect::Image::new(1, 1, vec![0, 0, 0, 255]).unwrap(),
        ),
        Err("HDR 조회 실패".into()),
        &data,
        &templates,
    );
    assert!(matches!(effect, MenuEffect::None));
    assert!(menu.open.is_none());
    assert!(menu.take_notices().is_empty());
}

#[test]
fn size_scale_and_method_changes_after_request_discard_detected_result() {
    use exile_app::{capture_worker::CaptureResult, omni::CaptureKind};
    use exile_core::detect::{CaptureContext, CaptureMethod};
    let (data, templates) = calibrated();
    for current in [
        CaptureContext {
            client_size: (2560, 1440),
            ..context()
        },
        CaptureContext {
            scale: 1.0,
            ..context()
        },
        CaptureContext {
            method: CaptureMethod::BitBlt,
            ..context()
        },
    ] {
        let mut menu = MenuState::default();
        let id = menu.capture.begin(CaptureKind::Detect(context()), 0);
        let request = menu.capture.finish(id, 0).unwrap();
        let effect = omni::complete_capture(
            &mut menu,
            request,
            CaptureResult::Detected {
                list_id: "vendor".into(),
            },
            Ok(current),
            &data,
            &templates,
        );
        assert!(matches!(effect, MenuEffect::None));
        assert!(menu.open.is_none());
        assert_eq!(
            menu.take_notices()
                .into_iter()
                .map(|n| n.text)
                .collect::<Vec<_>>(),
            ["다시 보정 필요: 상인"]
        );
    }
}

#[test]
fn many_patterns_step_without_reading_search_lists() {
    let mut paste = PasteState::default();
    let id = {
        let mut data = search(&["before"]);
        data.lists[0].entries[0].body =
            EntryBody::Strings(vec!["before".into(), "next".into(), "last".into()]);
        let first = paste.pick(&data, "universal", 0).unwrap().unwrap();
        assert_eq!(first.text, "before");
        first.id
    };
    let done = |id| PasteOutcome::Done { id, restored: true };
    assert_eq!(paste.outcome(done(id)).unwrap().text, "항목 0 1/3");
    assert!(paste.step(true).is_none());
    let next = paste.step(false).unwrap().unwrap();
    assert_eq!(next.text, "next");
    assert_eq!(paste.outcome(done(next.id)).unwrap().text, "항목 0 2/3");
    assert_eq!(paste.step(false).unwrap().unwrap().text, "last");
    assert!(paste.step(false).is_none());
}

#[test]
fn long_opens_regex_without_capture() {
    let mut state = MenuState::default();
    let mut paste = PasteState::default();
    let (search, templates) = calibrated();
    let old = state.capture.begin(omni::CaptureKind::Detect(context()), 0);
    let effect = omni::on_hook_event(
        &mut state,
        &mut paste,
        exile_platform::hook::HookEvent::Action(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Long,
        }),
        &search,
        || panic!("Long must not query capture context"),
        &templates,
        false,
    );
    assert!(matches!(effect, MenuEffect::OpenRegex));
    assert!(state.open.is_none());
    assert!(state.capture.finish(old, 0).is_none());
    assert!(paste.pending_id().is_none());
}

#[test]
fn short_omni_still_detects() {
    let (search, templates) = calibrated();
    assert!(matches!(
        omni::on_action(
            &mut MenuState::default(),
            Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Short,
            },
            &search,
            || Ok(context()),
            &templates,
        ),
        MenuEffect::Detect { .. }
    ));
}

#[test]
fn calibration_and_slots_block_omni() {
    use exile_app::{app::SlotOverlay, tray::TrayCommand};
    use exile_platform::hook::HookEvent;

    let (search, templates) = calibrated();
    let mut slots = SlotOverlay::default();
    let mut state = MenuState::default();
    let mut paste = PasteState::default();
    for calibrating in [true, false] {
        if !calibrating {
            assert!(slots.handle_tray(TrayCommand::OpenSlots, &mut state, &mut paste));
        }
        let capture = calibrating.then(|| state.capture.begin(omni::CaptureKind::FullClient, 0));
        for phase in [ActionPhase::Press, ActionPhase::Short, ActionPhase::Long] {
            let effect = omni::on_hook_event(
                &mut state,
                &mut paste,
                HookEvent::Action(Action {
                    key: ActionKey::Omni,
                    phase,
                }),
                &search,
                || panic!("editors must block capture"),
                &templates,
                calibrating || slots.is_open(),
            );
            assert!(matches!(effect, MenuEffect::None));
            assert!(state.open.is_none());
            assert!(state.regex.is_none());
            assert_eq!(state.capture.pending_id(), capture);
            assert!(paste.pending_id().is_none());
        }
    }
}
