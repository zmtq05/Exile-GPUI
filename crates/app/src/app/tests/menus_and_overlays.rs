use super::*;

#[test]
fn commands_arriving_between_turns_do_not_starve_ready_workers() {
    use futures::FutureExt as _;

    let (send, commands) = async_channel::unbounded();
    let (capture, captures) = async_channel::unbounded();
    let (paste, outcomes) = async_channel::unbounded();
    let mut inbox = Inbox::new(commands);
    send.try_send(MenuInput::Apply(ApplyResult::Applied))
        .unwrap();
    capture.try_send((7, CaptureResult::NoMatch)).unwrap();
    paste.try_send(PasteOutcome::Cancelled { id: 9 }).unwrap();
    let poll = |inbox: &mut Inbox| {
        inbox
            .wait(Some(&captures), &outcomes, std::future::ready(()))
            .now_or_never()
            .unwrap()
    };
    assert!(poll(&mut inbox).is_none());
    assert!(poll(&mut inbox).is_none());
    drop(capture);
    for turn in 0..2 {
        assert!(matches!(
            inbox.next(None, || false),
            Some(MenuInput::Apply(ApplyResult::Applied))
        ));
        assert!(inbox.next(None, || false).is_none());
        let selected = poll(&mut inbox);
        send.try_send(MenuInput::Apply(ApplyResult::Applied))
            .unwrap();
        let result = selected.or_else(|| {
            inbox
                .wait(Some(&captures), &outcomes, std::future::pending())
                .now_or_never()
                .unwrap()
        });
        match turn {
            0 => assert!(matches!(result, Some(WorkerResult::Capture { id: 7, .. }))),
            _ => assert!(matches!(
                result,
                Some(WorkerResult::Paste(PasteOutcome::Cancelled { id: 9 }))
            )),
        }
    }
    assert!(matches!(
        inbox.next(None, || false),
        Some(MenuInput::Apply(ApplyResult::Applied))
    ));
    assert!(inbox.next(None, || false).is_none());
}

#[test]
fn worker_results_do_not_reenter_the_command_queue() {
    use futures::FutureExt as _;
    let (commands, rx) = async_channel::unbounded();
    let (captures, captured) = async_channel::unbounded();
    let (paste, outcomes) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    commands
        .try_send(MenuInput::Apply(ApplyResult::Applied))
        .unwrap();
    captures.try_send((7, CaptureResult::NoMatch)).unwrap();
    paste.try_send(PasteOutcome::Cancelled { id: 9 }).unwrap();
    let wait = |inbox: &mut Inbox| {
        inbox
            .wait(Some(&captured), &outcomes, std::future::pending())
            .now_or_never()
            .unwrap()
    };

    assert!(wait(&mut inbox).is_none());
    assert!(wait(&mut inbox).is_none());
    assert!(matches!(
        inbox.next(None, || false),
        Some(MenuInput::Apply(ApplyResult::Applied))
    ));
    assert!(matches!(
        wait(&mut inbox),
        Some(WorkerResult::Capture {
            id: 7,
            result: CaptureResult::NoMatch
        })
    ));
    drop(captures);
    assert!(matches!(
        wait(&mut inbox),
        Some(WorkerResult::Paste(PasteOutcome::Cancelled { id: 9 }))
    ));
    assert!(inbox.next(None, || false).is_none());
    drop(paste);
    assert!(
        inbox
            .wait(None, &outcomes, std::future::pending())
            .now_or_never()
            .is_none()
    );
    assert!(matches!(
        inbox
            .wait(None, &outcomes, std::future::ready(()))
            .now_or_never(),
        Some(None)
    ));
}

#[test]
fn blocked_omni_in_the_same_foreground_cannot_change_the_pending_essence_action() {
    let mut menu = MenuState::new(Game::Poe1);
    let search = SearchStrings { lists: vec![] };
    let templates = TemplateCache::default();
    let mut settings = Settings::default();
    settings.stash_ninja.enabled = true;
    let mut copy = None;
    for (calibrating, alt) in [(false, true), (true, false)] {
        let action = Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Pending,
        };
        let input = OmniInput::from_action(action, 100, alt, 7);
        if let Some(profile) = input.press_profile(calibrating, false) {
            let id = menu.begin_omni(
                input.generation,
                profile,
                input.at,
                omni::Fallback::Search,
                None,
                omni::OmniModifiers::new(&settings, input.alt),
            );
            input.submit(
                &mut menu,
                id,
                (&search, &templates),
                Some(|id| assert!(copy.replace(id).is_none())),
                || Err("no capture".into()),
                |_, _, _| unreachable!(),
            );
        }
    }
    let pack = empty_session().pack().clone();
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of Misery\n--------";
    assert!(menu.omni_hold(7, ActionPhase::Long, 400, 200));
    assert!(menu.omni_copy(copy.unwrap(), 7, Some(clip.into())));
    let effect = menu.omni_effect(
        omni::OmniContext::new(&settings),
        7,
        |clip| item_text::parse(clip, &pack).map(|item| (item, pack.as_ref())),
        &search,
        || unreachable!(),
        &templates,
    );
    assert!(
        matches!(effect, MenuEffect::EssenceTable { .. }),
        "첫 Alt+Omni의 정수 표가 사라짐. 보관함으로 바뀌었는가? {}",
        matches!(effect, MenuEffect::StashNinja { .. })
    );
}

#[test]
fn pending_omni_routes_ritual_thread_to_stash() {
    use exile_core::datapack::{BaseEntry, NameEntry};
    let mut pack = empty_session().pack().as_ref().clone();
    let class = exile_core::ids::ItemClassId::from("MapFragment");
    pack.names.item_classes.insert(
        class.clone(),
        NameEntry {
            en: "Map Fragments".into(),
            ko: "지도 조각".into(),
        },
    );
    pack.items.bases.insert(
        "thread".into(),
        BaseEntry {
            en: "Ritual Thread".into(),
            ko: "의식 실낱".into(),
            class,
            armour: false,
            evasion: false,
            energy_shield: false,
        },
    );
    let search = SearchStrings { lists: vec![] };
    let templates = TemplateCache::default();
    let mut menu = MenuState::new(Game::Poe1);
    let input = OmniInput {
        phase: ActionPhase::Pending,
        at: 100,
        alt: false,
        generation: 1,
        debug_chord: false,
    };
    let copy = menu.begin_omni(
        input.generation,
        input.press_profile(false, false).unwrap(),
        input.at,
        omni::Fallback::Search,
        None,
        Default::default(),
    );
    assert!(menu.omni_hold(1, ActionPhase::Long, 400, 200));
    assert!(menu.omni_copy(copy,1,Some("아이템 종류: 지도 조각\n아이템 희귀도: 일반\n의식 실낱\n--------\n중첩 개수: 1/100\n--------\n지역에 실낱을 꿰어 의식 제단을 등장시킵니다.\n--------\n전용 지도 장치에서 지도에 콘텐츠를 추가할 수 있습니다.".into())));
    let mut settings = Settings::default();
    settings.stash_ninja.enabled = true;
    let effect = menu.omni_effect(
        omni::OmniContext::new(&settings),
        1,
        |clip| item_text::parse(clip, &pack).map(|item| (item, &pack)),
        &search,
        || unreachable!(),
        &templates,
    );
    assert!(matches!(effect,MenuEffect::StashNinja{name,..} if name=="Ritual Thread"));
}

#[test]
fn calibration_ignores_universal() {
    use exile_core::input::{Action, ActionKey, ActionPhase};

    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let search = SearchStrings { lists: vec![] };
    for editor_open in [true, false] {
        let effect = omni::on_hook_event(
            &mut menu,
            &mut paste,
            HookEvent::Action {
                action: Action {
                    key: ActionKey::Universal,
                    phase: ActionPhase::Press,
                },
                at: 0,
                mode_ticket: 0,
                alt: false,
            },
            &search,
            editor_open,
        );
        assert_eq!(matches!(effect, MenuEffect::None), editor_open);
    }
}

#[test]
fn next_omni_closes_menu_and_processes_press() {
    for phase in [ActionPhase::Press, ActionPhase::Pending] {
        let action = Action {
            key: ActionKey::Omni,
            phase,
        };
        let input = OmniInput::from_action(action, 13, false, 5);
        let mut open = Some("old menu");
        assert_eq!(
            take_dismissed_item_menu(
                &mut open,
                HookEvent::Action {
                    action,
                    at: input.at,
                    mode_ticket: 0,
                    alt: input.alt,
                },
                |_| None
            ),
            Some("old menu")
        );
        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        paste
            .pick_generated("상인".into(), vec!["a".into()])
            .unwrap()
            .unwrap();
        let profile = input.press_profile(false, false).unwrap();
        assert!(!menu.close_for_omni(&mut paste, || false));
        assert_eq!(paste.pending_id(), None);
        let id = menu.begin_omni(
            input.generation,
            profile,
            input.at,
            omni::Fallback::Search,
            None,
            Default::default(),
        );
        let mut copy = None;
        input.submit(
            &mut menu,
            id,
            (&SearchStrings { lists: vec![] }, &TemplateCache::default()),
            Some(|id| copy = Some(id)),
            || Err("no capture".into()),
            |_, _, _| unreachable!(),
        );
        assert_eq!(copy, Some(id));
        assert!(menu.omni_copy(id, input.generation, None));
        assert!(open.is_none());
    }
}

#[test]
fn foreground_loss_closes_menu() {
    let mut open = Some(42);
    let event = HookEvent::Foreground;
    assert_eq!(
        take_dismissed_item_menu(&mut open, event(true), |_| None),
        None
    );
    assert_eq!(
        take_dismissed_item_menu(&mut open, event(false), |_| None),
        Some(42)
    );
    assert!(open.is_none());
}

#[test]
fn outside_click_closes_menu() {
    let mut open = Some(41);
    let dismiss = HookEvent::DismissItemMenu { id: 41 };
    assert_eq!(
        take_dismissed_item_menu(&mut open, dismiss, |id| Some(*id)),
        Some(41)
    );
    assert!(open.is_none());
}

#[test]
fn delayed_dismissal_cannot_close_replacement_menu() {
    let mut open = Some(42);
    let stale = HookEvent::DismissItemMenu { id: 41 };
    assert_eq!(
        take_dismissed_item_menu(&mut open, stale, |id| Some(*id)),
        None
    );
    assert_eq!(open, Some(42));
}

#[test]
fn item_menu_stays_hidden_until_mouse_hook_prepares_then_arms_before_show() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    let mut placed = None;
    let prepared = std::cell::Cell::new(None);
    let calls = std::cell::RefCell::new(Vec::new());
    let mut sync = || {
        sync_item_menu_placement(
            &mut placed,
            rect,
            || panic!("숨은 창의 위치를 조회하지 않는다"),
            || prepared.get(),
            || {
                calls.borrow_mut().push("place");
                Some(rect)
            },
            || calls.borrow_mut().push("arm"),
            || {
                calls.borrow_mut().push("show");
                true
            },
        )
    };
    assert_eq!(sync(), ItemMenuPlacement::Waiting);
    assert!(calls.borrow().is_empty());
    prepared.set(Some(true));
    assert_eq!(sync(), ItemMenuPlacement::Shown);
    assert_eq!(*calls.borrow(), ["place", "arm", "show"]);
    assert_eq!(placed, Some(rect));
}

#[test]
fn failed_menu_preparation_or_show_never_records_a_visible_window() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    for ready in [false, true] {
        let mut placed = None;
        let armed = std::cell::Cell::new(false);
        let result = sync_item_menu_placement(
            &mut placed,
            rect,
            || unreachable!(),
            || Some(ready),
            || {
                assert!(ready);
                Some(rect)
            },
            || armed.set(true),
            || {
                assert!(armed.get());
                false
            },
        );
        assert_eq!(result, ItemMenuPlacement::Close);
        assert_eq!(armed.get(), ready);
        assert_eq!(placed, None);
    }
}

#[test]
fn item_menu_not_armed_or_shown_unless_placed_at_requested_rect() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    for actual in [None, Some(PhysicalRect { x: 0, ..rect })] {
        let mut placed = None;
        assert_eq!(
            sync_item_menu_placement(
                &mut placed,
                rect,
                || panic!("숨은 창의 위치를 조회하지 않는다"),
                || Some(true),
                || actual,
                || panic!("요청과 다른 사각형을 게시하지 않는다"),
                || panic!("배치되지 않은 창을 표시하지 않는다"),
            ),
            ItemMenuPlacement::Close
        );
        assert_eq!(placed, None);
    }
}

#[test]
fn changed_visible_item_menu_rect_requests_close_instead_of_moving() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    let mut placed = Some(rect);
    for changed in [
        PhysicalRect { x: -199, ..rect },
        PhysicalRect { height: 41, ..rect },
    ] {
        assert_eq!(
            sync_item_menu_placement(
                &mut placed,
                changed,
                || Some(changed),
                || panic!("보인 창을 다시 준비하지 않는다"),
                || panic!("보인 창을 옮기지 않는다"),
                || panic!("다른 사각형을 게시하지 않는다"),
                || panic!("다른 사각형에 표시하지 않는다"),
            ),
            ItemMenuPlacement::Close
        );
    }
    assert_eq!(placed, Some(rect));
}

#[test]
fn visible_menus_close_when_native_bounds_drift_or_cannot_be_read() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    for (measured, expected) in [
        (Some(rect), ItemMenuPlacement::Unchanged),
        (
            Some(PhysicalRect { x: -199, ..rect }),
            ItemMenuPlacement::Close,
        ),
        (None, ItemMenuPlacement::Close),
    ] {
        let mut placed = Some(rect);
        assert_eq!(
            sync_item_menu_placement(
                &mut placed,
                rect,
                || measured,
                || panic!("보인 창을 다시 준비하지 않는다"),
                || panic!("보인 창을 옮기지 않는다"),
                || panic!("보인 창의 영역을 다시 등록하지 않는다"),
                || panic!("보인 창을 다시 표시하지 않는다"),
            ),
            expected
        );
        assert_eq!(placed, Some(rect));
    }
}

#[test]
fn menu_placement_clamped_to_client() {
    let client = PhysicalRect {
        x: -950,
        y: 40,
        width: 900,
        height: 600,
    };
    let place = |x, y| cursor_menu_rect(client, Some(PhysicalPoint { x, y }), 240, 200);
    assert_eq!(
        place(-900, 100),
        PhysicalRect {
            x: -888,
            y: 112,
            width: 240,
            height: 200
        }
    );
    assert_eq!(
        place(-51, 639),
        PhysicalRect {
            x: -290,
            y: 440,
            width: 240,
            height: 200
        }
    );
    assert_eq!(cursor_menu_rect(client, None, 1000, 800), client);
}

#[test]
fn opens_urls_in_order_and_releases_level_only_after_success() {
    for (failure, level) in [
        (None, Some("83")),
        (None, None),
        (Some("second"), Some("83")),
    ] {
        let links = ItemLinks {
            urls: ["first", "second", "third"].map(String::from).into(),
            clipboard_after: level.map(String::from),
        };
        let mut opened = Vec::new();
        let result = links.open(|url| {
            opened.push(url.to_owned());
            if Some(url) == failure {
                Err("shell".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(opened, ["first", "second", "third"]);
        if failure.is_some() {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap().as_deref(), level);
        }
    }
}

fn vendor_detection() -> (CaptureContext, SearchStrings, TemplateCache) {
    use crate::calibration_store::Template;
    use exile_core::{detect::Image, search_strings::List};
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.0,
    };
    let templates = omni::TemplateCache(
        [(
            "vendor".into(),
            vec![Ok(Template {
                entry: CalibrationEntry {
                    id: "vendor".into(),
                    rect: PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 8,
                        height: 8,
                    }
                    .into(),
                    context: context.clone(),
                    saved_at: String::new(),
                },
                image: Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap().into(),
            })],
        )]
        .into(),
    );
    let search = SearchStrings {
        lists: vec![List {
            enabled: true,
            id: "vendor".into(),
            name: "상인".into(),
            entries: Vec::new(),
        }],
    };
    (context, search, templates)
}

#[test]
fn startup_recognizes_saved_calibration_before_game_connection() {
    let (pack, _) = app_fixtures();
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let (context, search, templates) = vendor_detection();
    let mut lists = search.to_toml();
    lists.push_str("\n[[list]]\nid = \"stash\"\nname = \"보관함\"\n");
    std::fs::write(&dirs.search_strings_file, lists).unwrap();
    let vendor = templates.get_for("vendor", &context).unwrap();
    crate::calibration_store::save_template(&dirs.state, vendor.entry.clone(), &vendor.image)
        .unwrap();

    let (startup, _) = load_startup_files(&dirs, &pack, None, false, Vec::new());
    let ids = startup.search.detect_lists().map(|list| list.id.as_str());
    assert!(ids.eq(["vendor", "stash"]));
    assert!(!startup.templates.needs_calibration("vendor", None));
    assert!(startup.templates.needs_calibration("stash", None));
}

fn held_omni(
    session: &mut Session,
    profile: OmniProfile,
    clip: Option<&str>,
    phase: ActionPhase,
    ticket: u64,
    areas_while_held: &[&str],
) -> MenuEffect {
    use exile_core::search_strings::{Entry, EntryBody};

    let (ctx, mut search, calibrated) = vendor_detection();
    search.lists[0].entries.push(Entry {
        name: "장화".into(),
        body: EntryBody::Strings(vec!["장화".into()]),
        when: vec![],
    });
    let templates = if phase == ActionPhase::Short {
        calibrated
    } else {
        TemplateCache::default()
    };
    let settings = Settings::default();
    let mut menu = MenuState::new(session.game());
    let id = menu.begin_omni(
        7,
        profile,
        100,
        omni_fallback(session),
        Some(PhysicalPoint { x: 50, y: 60 }),
        Default::default(),
    );
    let target = OmniTarget::capture(session, Some(0x100));
    let detection = menu.prepare_detection(Ok(ctx.clone()), &search, &templates);
    assert_eq!(detection.is_some(), phase == ActionPhase::Short);
    if detection.is_some() {
        let result = CaptureResult::Detected {
            list_id: "vendor".into(),
        };
        assert!(menu.complete_capture(id, 7, result));
    }
    assert!(menu.omni_copy(id, 7, clip.map(str::to_owned)));
    let resolve = |menu: &mut MenuState, session: &Session| {
        let pack = session.pack().as_ref();
        menu.omni_effect(
            omni::OmniContext::new(&settings),
            7,
            |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
            &search,
            || Ok(ctx.clone()),
            &templates,
        )
    };
    assert!(matches!(resolve(&mut menu, session), MenuEffect::None));
    for area in areas_while_held {
        sample_area(session, area, 3);
    }
    let (at, threshold) = if phase == ActionPhase::Long {
        (5100, 5000)
    } else {
        (500, 2000)
    };
    assert!(menu.omni_hold(7, phase, at, threshold));
    target.validate(resolve(&mut menu, session), session, Some(ticket))
}

#[test]
fn late_paste_after_escape_does_not_restore_wheel() {
    for current in [0x200, 0x100] {
        let mut paste = PasteState::default();
        let request = paste
            .pick_generated("검색".into(), vec!["a".into(), "b".into()])
            .unwrap()
            .unwrap();
        let ticket = 0x100;
        paste.set_mode_ticket(&request, ticket);
        let done = PasteOutcome::Done {
            id: request.id,
            restored: true,
        };
        let submitted = paste.wheel_ticket(&done);
        assert!(paste.outcome(done).is_some());
        let armed = paste.start_wheel(submitted, |expected| (current == expected).then_some(7));
        assert_eq!(paste.pending_id(), None);
        assert_eq!(paste.wheel.is_some(), current == ticket);
        assert_eq!(armed, current == ticket);
        if armed {
            let next = paste
                .step_for_epoch(false, 7, Default::default())
                .unwrap()
                .unwrap();
            assert_eq!(next.text, "b");
        }
    }
}

#[test]
fn short_escape_invalidates_pending_omni_game_input() {
    use ActionPhase::{Long, Release, Short};
    use OmniProfile::{Immediate, ShortLong};

    let (pack, gem) = omni::join_tests::uncut_spirit_gem();
    let (_, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut poe2 = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    let mut town = reconnect_session(slot_with_gem_to_buy("1_2_town"));
    // Esc는 휠 세대(상위 32비트)를 그대로 두고 기본 모드의 번호만 바꾼다.
    for ticket in [0x100, 0x200] {
        let cut = held_omni(&mut poe2, Immediate, Some(&gem), Release, ticket, &[]);
        let paste = held_omni(&mut town, ShortLong, None, Short, ticket, &[]);
        let buy = held_omni(&mut town, ShortLong, None, Long, ticket, &[]);
        if ticket == 0x100 {
            assert!(matches!(cut, MenuEffect::GemCut { .. }));
            assert!(matches!(paste, MenuEffect::PasteNow { .. }));
            assert!(matches!(buy, MenuEffect::Purchase));
        } else {
            assert!(matches!(cut, MenuEffect::None));
            assert!(matches!(paste, MenuEffect::None));
            assert!(matches!(buy, MenuEffect::None));
        }
    }
    let gem = include_str!("../../../../core/tests/fixtures/item_text/gem_active.txt");
    let links = held_omni(&mut town, ShortLong, Some(gem), Long, 0x200, &[]);
    assert!(matches!(links, MenuEffect::GemLinks { .. }));
}

#[test]
fn uncut_gem_right_click_expires_on_area_change() {
    let (pack, gem) = omni::join_tests::uncut_spirit_gem();
    let (_, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.disable_guide();
    let mut release = |areas: &[&str]| {
        held_omni(
            &mut session,
            OmniProfile::Immediate,
            Some(&gem),
            ActionPhase::Release,
            0x100,
            areas,
        )
    };
    assert!(matches!(release(&[]), MenuEffect::GemCut { .. }));
    assert!(matches!(release(&["G1_1"]), MenuEffect::None));
}

#[test]
fn detected_vendor_search_expires_on_leaving_and_returning_to_town() {
    for route in [&["1_2_1"][..], &["1_2_1", "1_2_town"][..]] {
        let mut session = reconnect_session(slot_with_gem_to_buy("1_2_town"));
        sample_area(&mut session, "1_2_town", 2);
        let effect = held_omni(
            &mut session,
            OmniProfile::ShortLong,
            None,
            ActionPhase::Short,
            0x100,
            route,
        );
        assert!(matches!(effect, MenuEffect::None));
    }
}

#[test]
fn area_change_cancels_omni_before_purchase_submission() {
    for (log_first, route) in [
        (false, &[][..]),
        (false, &["1_2_1"][..]),
        (false, &["1_2_1", "1_2_town"][..]),
        (true, &[][..]),
    ] {
        let mut session = reconnect_session(slot_with_gem_to_buy("1_2_town"));
        sample_area(&mut session, "1_2_1", 1);
        sample_area(&mut session, "1_2_town", 2);
        let view = session.view_generation();
        let targets = session.purchase_targets();
        let profile = hook_profile(&session);
        assert_eq!(profile, OmniProfile::ShortLong);
        if log_first {
            sample_area(&mut session, "1_2_1", 3);
        }
        let effect = held_omni(&mut session, profile, None, ActionPhase::Long, 0x100, route);
        assert_eq!(session.view_generation(), view);
        assert_eq!(session.purchase_targets(), targets);
        if log_first || !route.is_empty() {
            assert!(
                matches!(effect, MenuEffect::None),
                "{log_first:?} {route:?}"
            );
            assert!(session.active_state().acquired.is_empty());
            continue;
        }
        assert!(matches!(effect, MenuEffect::Purchase));
        let mut paste = PasteState::default();
        let id = paste.purchase(&session).unwrap().id;
        let _ = paste.complete(PasteOutcome::Done { id, restored: true }, &session, true);
        let shown = omni::ShownPurchase::present(id, || true, |_| true).unwrap();
        assert!(paste.popup_shown(&mut session, shown).unwrap());
        assert_eq!(session.active_state().acquired, targets);
    }
}

#[test]
fn omni_press_router_submits_only_when_no_overlay_blocks_it() {
    let (context, search, templates) = vendor_detection();
    for phase in [ActionPhase::Press, ActionPhase::Pending] {
        for (request, links_open, calibrating, selector_open) in [
            (Some(omni::MenuRequest::All), false, false, false),
            (Some(omni::MenuRequest::Universal), false, false, false),
            (
                Some(omni::MenuRequest::Detected("vendor".into())),
                false,
                false,
                false,
            ),
            (None, true, false, false),
            (None, false, true, false),
            (None, false, false, true),
            (None, false, false, false),
        ] {
            let allowed = request.is_none() && !links_open && !calibrating && !selector_open;
            let mut menu = MenuState::default();
            menu.open = request;
            let calibration = calibrating.then(|| menu.reserve_capture_id());
            let input = OmniInput {
                phase,
                debug_chord: false,
                at: 100,
                alt: false,
                generation: 0,
            };
            let mut paste = PasteState::default();
            let pending = paste
                .pick_generated("상인".into(), vec!["a".into()])
                .unwrap()
                .unwrap();
            let mut links = links_open.then_some(());
            let copy = Cell::new(None);
            let mut detection = None;
            if let Some(profile) = input.press_profile(calibrating, selector_open)
                && !menu.close_for_omni(&mut paste, || links.take().is_some())
            {
                let id = menu.begin_omni(
                    input.generation,
                    profile,
                    input.at,
                    omni::Fallback::Search,
                    None,
                    Default::default(),
                );
                input.submit(
                    &mut menu,
                    id,
                    (&search, &templates),
                    Some(|id| assert_eq!(copy.replace(Some(id)), None)),
                    || {
                        assert!(allowed);
                        assert_eq!(copy.get(), Some(id));
                        Ok(context.clone())
                    },
                    |id, targets, size| {
                        assert_eq!(size, context.client_size);
                        assert_eq!(targets.len(), 1);
                        assert_eq!(targets[0].list_id, "vendor");
                        detection = Some(id);
                    },
                );
            }
            assert!(menu.open.is_none());
            assert!(links.is_none());
            assert_eq!(
                paste.pending_id(),
                (calibrating || selector_open).then_some(pending.id)
            );
            assert_eq!(copy.get(), detection);
            assert_eq!(detection.is_some(), allowed);
            if let Some(id) = detection {
                assert!(menu.omni_copy(id, 0, None));
                assert!(menu.complete_capture(id, 0, CaptureResult::NoMatch));
            } else {
                if let Some(id) = calibration {
                    assert!(!menu.complete_capture(id, 0, CaptureResult::NoMatch));
                    assert_eq!(menu.reserve_capture_id(), id + 1);
                }
                assert!(!menu.omni_hold(0, ActionPhase::Release, 300, 200));
            }
        }
    }
}

#[test]
fn disconnect_reports_live_detection_once_but_not_after_foreground_loss() {
    let mut state = MenuState::default();
    let mut paste = PasteState::default();
    let (ctx, search, templates) = vendor_detection();
    let detect = |state: &mut MenuState| {
        let id = state.begin_omni(
            9,
            OmniProfile::Immediate,
            0,
            omni::Fallback::Search,
            None,
            Default::default(),
        );
        assert!(
            state
                .prepare_detection(Ok(ctx.clone()), &search, &templates)
                .is_some()
        );
        id
    };
    detect(&mut state);
    assert!(state.disconnect(&mut paste, 9, false).is_some());
    assert!(state.disconnect(&mut paste, 9, false).is_none());
    detect(&mut state);
    assert!(state.disconnect(&mut paste, 10, false).is_none());
    let id = detect(&mut state);
    assert!(state.complete_capture(id, 9, CaptureResult::NoMatch));
    assert!(state.disconnect(&mut paste, 9, false).is_some());
    let id = detect(&mut state);
    assert!(state.complete_capture(id, 9, CaptureResult::Error("실패".into())));
    assert!(state.disconnect(&mut paste, 9, false).is_none());
}

#[test]
fn queued_digits_cannot_cross_a_foreground_change() {
    let mut app = gpui::TestAppContext::single();
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (_task, epoch) = pump_hooks(&mut app, hook_rx, menus);
    use exile_core::input::scene::DigitTarget::*;
    let digit = |target| HookEvent::Digit { row: 1, target };
    for id in [
        Layout(19, exile_core::input::ActionKey::ZoneLayout),
        Stash(19),
        CheatSheet(19),
        Rank(19),
        Purchase(19),
    ] {
        hooks.try_send(digit(id)).unwrap();
    }
    hooks.try_send(HookEvent::Foreground(false)).unwrap();
    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    hooks.try_send(digit(Purchase(24))).unwrap();
    app.run_until_parked();
    for _ in 0..5 {
        let MenuInput::Hook {
            event: HookEvent::Digit { .. },
            generation,
        } = menu_rx.try_recv().unwrap()
        else {
            panic!("숫자키 입력 누락")
        };
        assert!(!epoch.accepts(generation));
    }
    let next = || menu_rx.try_recv().ok();
    for on in [false, true] {
        assert!(
            matches!(next(), Some(MenuInput::Tracking(TrackingInput::Foreground { on: seen, generation: 1, .. })) if on == seen)
        );
    }
    assert!(matches!(
        next(),
        Some(MenuInput::Hook {
            event: HookEvent::Digit {
                target: Purchase(24),
                row: 1
            },
            generation: 1
        })
    ));
    assert!(next().is_none());
}

#[test]
fn omni_hook_times_survive_batch_and_queued_release_precedes_deadline() {
    let mut cx = gpui::TestAppContext::single();
    let session = empty_session();
    let pack = Arc::clone(session.pack());
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (worker, _) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _pump = cx.update(|cx| {
        hook_pump(
            cx,
            model,
            hook_rx.clone(),
            menus,
            Rc::new(worker),
            epoch,
            unused_hook_feedback(),
        )
    });
    let input = |phase, at| HookEvent::Action {
        action: Action {
            key: ActionKey::Omni,
            phase,
        },
        at,
        mode_ticket: 0,
        alt: false,
    };
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let gem = |clip: &str| item_text::parse(clip, &pack).map(|item| (item, pack.as_ref()));
    let effect = |state: &mut MenuState| {
        state.omni_effect(
            omni::OmniContext::new(&Default::default()),
            0,
            gem,
            &search,
            || panic!("감지 작업을 보내지 않은 누름"),
            &templates,
        )
    };
    let start = |state: &mut MenuState, press: OmniInput| {
        let id = state.begin_omni(
            press.generation,
            press.press_profile(false, false).unwrap(),
            press.at,
            omni::Fallback::GuideSelect,
            None,
            Default::default(),
        );
        let mut copy = None;
        press.submit(
            state,
            id,
            (&search, &templates),
            Some(|id| copy = Some(id)),
            || Err("HDR".into()),
            |_, _, _| unreachable!(),
        );
        let clip = include_str!("../../../../core/tests/fixtures/item_text/gem_active.txt");
        assert!(state.omni_copy(copy.unwrap(), 0, Some(clip.into())));
        assert!(matches!(effect(state), MenuEffect::None));
    };
    let mut inbox = Inbox::new(menu_rx);
    let mut take = |state: &MenuState, now| {
        let input = inbox.next(Some(&hook_rx), || state.omni_delay(0, now, 200) == Some(0))?;
        let MenuInput::Hook {
            event: HookEvent::Action {
                action, at, alt, ..
            },
            generation,
        } = input
        else {
            panic!("Omni 입력보다 먼저 도착한 이벤트")
        };
        assert_eq!(action.key, ActionKey::Omni);
        Some(OmniInput::from_action(action, at, alt, generation))
    };
    let mut state = MenuState::default();
    hooks.try_send(input(ActionPhase::Press, 100)).unwrap();
    hooks.try_send(input(ActionPhase::Release, 350)).unwrap();
    cx.run_until_parked();
    let press = take(&state, 400).expect("누름이 전달되지 않았다");
    start(&mut state, press);
    let release = take(&state, 400).expect("뗌이 기한보다 먼저여야 한다");
    assert!(state.omni_hold(0, release.phase, release.at, 200));
    assert!(matches!(effect(&mut state), MenuEffect::GemLinks { .. }));

    hooks.try_send(input(ActionPhase::Press, 1000)).unwrap();
    cx.run_until_parked();
    let press = take(&state, 1000).expect("다음 누름이 전달되지 않았다");
    start(&mut state, press);
    hooks.try_send(input(ActionPhase::Release, 1150)).unwrap();
    assert_eq!(state.omni_delay(0, 1250, 200), Some(0));
    assert!(
        take(&state, 1250).is_none(),
        "훅 큐의 뗌을 타이머가 앞서지 않는다"
    );
    cx.run_until_parked();
    let release = take(&state, 1250).expect("이미 받은 뗌이 기한보다 먼저여야 한다");
    assert!(state.omni_hold(0, release.phase, release.at, 200));
    assert!(matches!(effect(&mut state), MenuEffect::ItemMenu(_)));
    assert!(take(&state, 1250).is_none(), "뗌이 기한을 취소한다");
}

#[test]
fn calibration_without_attachment_cancels_detection_and_notifies() {
    let mut menu = MenuState::default();
    let (ctx, search, templates) = vendor_detection();
    let id = menu.begin_omni(
        0,
        OmniProfile::Immediate,
        0,
        omni::Fallback::Search,
        None,
        Default::default(),
    );
    assert!(
        menu.prepare_detection(Ok(ctx), &search, &templates)
            .is_some()
    );
    let target = omni::CalibrationTarget {
        id: "vendor".into(),
        name: "상인".into(),
    };
    let notice = start_calibration(None, &mut menu, 0, target).err().unwrap();
    assert_eq!(notice.text, "게임에 연결된 뒤 보정할 수 있습니다");
    assert!(!menu.complete_capture(id, 0, CaptureResult::NoMatch));
    assert!(menu.open.is_none());
}

#[test]
fn gem_links_keep_the_first_omni_press_cursor() {
    let session = empty_session();
    let pack = session.pack();
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let resolve = |menu: &mut MenuState| {
        menu.omni_effect(
            omni::OmniContext::new(&Default::default()),
            0,
            |clip| item_text::parse(clip, pack).map(|item| (item, pack.as_ref())),
            &search,
            || unreachable!("감지 작업을 보내지 않은 누름"),
            &templates,
        )
    };
    for (first, later) in [
        (ActionPhase::Press, ActionPhase::Release),
        (ActionPhase::Pending, ActionPhase::Long),
    ] {
        let mut menu = MenuState::default();
        let first_cursor = PhysicalPoint { x: -380, y: 70 };
        let press = OmniInput {
            debug_chord: false,
            phase: first,
            at: 100,
            alt: false,
            generation: 0,
        };
        let id = menu.begin_omni(
            press.generation,
            press.press_profile(false, false).unwrap(),
            press.at,
            omni::Fallback::Search,
            Some(first_cursor),
            Default::default(),
        );
        let mut copy = None;
        press.submit(
            &mut menu,
            id,
            (&search, &templates),
            Some(|id| copy = Some(id)),
            || Err("HDR".into()),
            |_, _, _| unreachable!(),
        );
        let clip = include_str!("../../../../core/tests/fixtures/item_text/gem_active.txt");
        assert!(menu.omni_copy(copy.unwrap(), 0, Some(clip.into())));
        assert!(matches!(resolve(&mut menu), MenuEffect::None));

        let hold = OmniInput {
            phase: later,
            at: 350,
            ..press
        };
        assert!(hold.press_profile(false, false).is_none());
        assert!(menu.omni_hold(hold.generation, hold.phase, hold.at, 200));
        assert!(matches!(
            resolve(&mut menu),
            MenuEffect::GemLinks { cursor: Some(cursor), .. } if cursor == first_cursor
        ));
    }
}

#[test]
fn list_window_changes_height_in_place_and_stays_inside_the_client() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1000,
        height: 600,
    };
    let anchor = menu_rect_at(client, 100, 150, 360, 100);
    assert_eq!((anchor.x, anchor.y), (100, 150));
    let taller = menu_rect(client, Some(anchor), 720, 480);
    assert_eq!((taller.x, taller.y, taller.width), (100, 120, 720));
    assert_eq!(taller.y + taller.height as i32, 600);
    let shorter = menu_rect(client, Some(anchor), 360, 60);
    assert_eq!((shorter.x, shorter.y, shorter.height), (100, 150, 60));
}

#[test]
fn calibration_timestamp_is_utc_rfc3339() {
    assert_eq!(saved_at(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    assert_eq!(
        saved_at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
        "2024-02-29T23:59:59Z"
    );
}

#[test]
fn panel_visibility_requires_attachment_and_game_foreground() {
    let guide = PanelVisibility {
        guide: true,
        ..Default::default()
    };
    let debug_guide = PanelVisibility {
        debug: true,
        ..guide
    };
    for (debug, menu_open, calibrating, shown) in [
        (false, false, false, guide),
        (true, false, false, debug_guide),
        (
            false,
            true,
            false,
            PanelVisibility {
                search: true,
                ..guide
            },
        ),
        (
            true,
            true,
            false,
            PanelVisibility {
                search: true,
                ..debug_guide
            },
        ),
        (
            false,
            false,
            true,
            PanelVisibility {
                calibrate: true,
                ..guide
            },
        ),
    ] {
        let hidden = PanelVisibility::default();
        for (attached, foreground, expected) in [
            (true, true, shown),
            (false, true, hidden),
            (true, false, hidden),
            (false, false, hidden),
        ] {
            let input = PanelVisibilityInput {
                attached,
                foreground,
                guide_open: true,
                debug,
                menu_open,
                calibrating,
                ..Default::default()
            };
            assert_eq!(panel_visibility(input), expected, "{input:?}");
        }
    }
}

#[test]
fn default_panels_are_client_relative_and_clamped() {
    let client = PhysicalRect {
        x: 100,
        y: 200,
        width: 1200,
        height: 800,
    };
    let rects = [
        guide_rect(
            &AppState::default(),
            client,
            None,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            14,
        ),
        debug_rect(&AppState::default(), client, 360, 14),
    ];
    assert_eq!(
        rects[0],
        PhysicalRect {
            x: 480,
            y: 744,
            width: 440,
            height: 240
        }
    );
    assert_eq!(
        rects[1],
        PhysicalRect {
            x: 636,
            y: 224,
            width: 640,
            height: 360
        }
    );
    let selector = guide_select_rect(client, (250, 120));
    assert_eq!(
        selector,
        PhysicalRect {
            x: 575,
            y: 540,
            width: 250,
            height: 120
        }
    );
    let narrow = guide_select_rect(
        PhysicalRect {
            x: 0,
            y: 0,
            width: 180,
            height: 90,
        },
        (250, 120),
    );
    assert_eq!((narrow.width, narrow.height), (180, 90));
    let tiny = PhysicalRect {
        x: -800,
        y: 0,
        width: 320,
        height: 200,
    };
    for rect in [
        guide_rect(
            &AppState::default(),
            tiny,
            None,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            14,
        ),
        debug_rect(&AppState::default(), tiny, 360, 14),
    ] {
        assert!(rect.x >= tiny.x && rect.y >= tiny.y);
        assert!(rect.x + rect.width as i32 <= tiny.x + tiny.width as i32);
        assert!(rect.y + rect.height as i32 <= tiny.y + tiny.height as i32);
    }
}

#[test]
fn saved_rectangles_are_clamped_without_mutating_state() {
    let mut state = AppState::default();
    state.window_rects.insert(
        "guide".into(),
        RectJson {
            x: 50,
            y: 60,
            width: 900,
            height: 700,
        },
    );
    let client = PhysicalRect {
        x: 100,
        y: 200,
        width: 500,
        height: 400,
    };
    assert_eq!(
        guide_rect(
            &state,
            client,
            None,
            PhysicalSize {
                width: 900,
                height: 1000
            },
            14
        ),
        client
    );
    assert_eq!(state.window_rects["guide"].x, 50);
}

#[test]
fn overlay_positions_survive_restart_and_follow_the_game_window() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("state/app.json");
    let restore = || {
        let (pack, guide) = app_fixtures();
        restore_startup_session(home.path(), &path, pack, guide, &Settings::default()).unwrap()
    };
    let (mut state, session) = restore();
    let (done, results) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    let positions = [
        (GUIDE_IN_CLIENT, 50, 10),
        (NOTEPAD_IN_CLIENT, 90, 60),
        (ALARM_IN_CLIENT, 20, 30),
        (CHEATSHEET_IN_CLIENT, 400, 100),
    ];
    for (key, x, y) in positions {
        let rect = PhysicalRect {
            x,
            y,
            width: 380,
            height: 270,
        };
        assert!(state.set_window_rect(key, Some(rect)));
        state.save_placement(session.active_slot(), &path, Some(&queue));
    }
    queue.shutdown();
    while let Ok(done) = results.try_recv() {
        done.result.unwrap();
    }

    let (restored, _) = restore();
    let client = PhysicalRect {
        x: -1280,
        y: 60,
        width: 1280,
        height: 720,
    };
    for (key, x, y) in positions {
        let rect = saved_in_client(&restored.saved.value, key, client).unwrap();
        assert_eq!((rect.x, rect.y), (client.x + x, client.y + y), "{key}");
    }
}

#[test]
fn dragging_or_resetting_the_guide_drops_its_old_screen_position() {
    let old = RectJson {
        x: 2660,
        y: 860,
        width: 440,
        height: 200,
    };
    let dragged = PhysicalRect {
        x: 100,
        y: 50,
        width: 440,
        height: 200,
    };
    for rect in [Some(dragged), None] {
        let mut value = AppState::default();
        value.window_rects.insert("guide".into(), old.clone());
        let mut state = RuntimeAppState {
            game: Game::Poe1,
            saved: Loaded {
                value,
                writable: false,
                notices: Vec::new(),
            },
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
        };
        assert_eq!(
            state.set_window_rect(NOTEPAD_IN_CLIENT, rect),
            rect.is_some()
        );
        assert_eq!(state.saved.value.window_rects["guide"], old);
        assert_eq!(
            state.set_window_rect(NOTEPAD_IN_CLIENT, None),
            rect.is_some()
        );
        assert!(state.set_window_rect(GUIDE_IN_CLIENT, rect));
        let saved: Vec<_> = state.saved.value.window_rects.into_iter().collect();
        let expected: Vec<_> = rect
            .map(|rect| (GUIDE_IN_CLIENT.to_owned(), rect.into()))
            .into_iter()
            .collect();
        assert_eq!(saved, expected);
    }
}

#[test]
fn debug_panel_height_follows_its_content_even_with_a_saved_rectangle() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    };
    let default = debug_rect(&AppState::default(), client, 310, 14);
    assert_eq!(
        (default.x, default.y, default.width, default.height),
        (536, 24, 640, 310)
    );
    let large_font = debug_rect(&AppState::default(), client, 310, 21);
    assert_eq!(
        (
            large_font.x,
            large_font.y,
            large_font.width,
            large_font.height
        ),
        (216, 24, 960, 310)
    );
    let mut state = AppState::default();
    state.window_rects.insert(
        "debug".into(),
        RectJson {
            x: 100,
            y: 50,
            width: 500,
            height: 360,
        },
    );
    assert_eq!(
        debug_rect(&state, client, 520, 14),
        PhysicalRect {
            x: 100,
            y: 50,
            width: 500,
            height: 520
        }
    );
    let tall = debug_rect(&state, client, 2000, 14);
    assert_eq!((tall.y, tall.height), (0, 800));
}

#[test]
fn delayed_search_header_close_leaves_the_replacement_open() {
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    menu.set_search_opening(41);
    let queued_close = 41;

    menu.close_search();
    menu.open = Some(omni::MenuRequest::Universal);
    menu.set_search_opening(42);
    menu.prepare_search_dismissal(42, || {});
    menu.disarm_search_dismissal();

    assert_eq!(menu.search_opening(), Some(42));
    assert!(!menu.close_search_opening(queued_close));
    assert_eq!(menu.open, Some(omni::MenuRequest::Universal));
    assert!(menu.close_search_opening(42));
    assert!(menu.open.is_none());
}

#[test]
fn queued_tools_belong_to_the_menu_that_rendered_them() {
    use crate::ui::{
        search_menu::{MenuRow, SearchMenu},
        theme::install_test_theme,
    };
    use futures::{FutureExt as _, StreamExt as _};
    let mut app = gpui::TestAppContext::single();
    install_test_theme(&app, "Malgun Gothic", 14);
    let (view, ref mut cx) = app.add_window_view(|_, _| SearchMenu::default());
    let mut picks = cx.events(&view);
    for row in [
        MenuRow::Calibrate,
        MenuRow::GuideSelect,
        MenuRow::Target {
            id: "vendor".into(),
            name: "상인".into(),
            needed: true,
        },
    ] {
        view.update_in(cx, |view, _, cx| {
            view.set_opening_id(41);
            view.set_rows(vec![row], cx);
        });
        cx.run_until_parked_with_frame();
        let center = cx.debug_bounds("search-row-0").unwrap().center();
        cx.simulate_click(center, gpui::Modifiers::default());
        let queued = picks.next().now_or_never().flatten().unwrap();
        assert!(!queued.accepts_opening(Some(42)));
        assert!(!queued.accepts_opening(None));
        assert!(queued.accepts_opening(Some(41)));
    }
}

#[test]
fn queued_vendor_pick_preserves_new_menu_and_fresh_pick_keeps_click_ticket() {
    use crate::ui::{
        search_menu::{SearchMenu, rows_for},
        theme::install_test_theme,
    };
    use futures::{FutureExt as _, StreamExt as _};

    let data = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        r#"
[[list]]
id = "vendor"
name = "상인"
entry = [{name = "상인 검색", strings = ["vendor"]}]
[[list]]
id = "universal"
name = "범용"
entry = [{name = "첫째", strings = ["first", "next"]}, {name = "둘째", strings = ["second"]}]
"#,
    )
    .unwrap();
    let mut app = gpui::TestAppContext::single();
    install_test_theme(&app, "Malgun Gothic", 14);
    let (view, ref mut cx) = app.add_window_view(|_, _| SearchMenu::default());
    let mut picks = cx.events(&view);
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let mode = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut click = |menu: &mut MenuState, id| {
        menu.set_search_opening(id);
        let request = menu.open.as_ref().unwrap();
        let rows = rows_for(Default::default(), request, &data, false, &|_| false);
        view.update_in(cx, |view, _, cx| {
            let ticket = mode.clone();
            view.set_mode_ticket(move || Some(ticket.get()));
            view.set_opening_id(id);
            view.set_rows(rows, cx);
        });
        cx.run_until_parked_with_frame();
        let center = cx.debug_bounds("search-row-0").unwrap().center();
        mode.set(mode.get() + 0x80);
        cx.simulate_click(center, gpui::Modifiers::default());
    };
    menu.open = Some(omni::MenuRequest::All);
    click(&mut menu, 41);
    let action = Action {
        key: ActionKey::Universal,
        phase: ActionPhase::Press,
    };
    assert!(matches!(
        omni::on_action(&mut menu, action, &data),
        MenuEffect::Open(omni::MenuRequest::Universal)
    ));
    click(&mut menu, 42);
    mode.set(0x200);

    let mut dispatch = |menu: &mut MenuState, paste: &mut PasteState| {
        let SearchMenuEvent::Pick {
            opening_id,
            mode_ticket,
            list_id,
            entry_index,
        } = picks.next().now_or_never().flatten().unwrap()
        else {
            panic!("검색 항목을 선택해야 합니다");
        };
        menu.pick_search_opening(
            opening_id,
            paste,
            Some(Default::default()),
            &data,
            (&list_id, entry_index),
            mode_ticket,
        )
    };
    assert!(dispatch(&mut menu, &mut paste).is_none());
    assert_eq!(menu.open, Some(omni::MenuRequest::Universal));
    assert_eq!(paste.pending_id(), None);
    let fresh = dispatch(&mut menu, &mut paste).unwrap().unwrap();
    assert_eq!(fresh.text, "first");
    let done = PasteOutcome::Done {
        id: fresh.id,
        restored: true,
    };
    let ticket = paste.wheel_ticket(&done);
    assert_eq!(ticket, Some(0x100));
    assert!(paste.outcome(done).is_some());
    assert!(!paste.start_wheel(ticket, |expected| (mode.get() == expected).then_some(7)));
    assert!(paste.wheel.is_none());
    assert!(menu.open.is_none());
}

#[test]
fn search_menu_dismissal_disarms_and_unmatched_ids_fall_through() {
    let mut menu = MenuState::default();
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    menu.open = Some(omni::MenuRequest::All);
    let calls = disarmed.clone();
    menu.arm_search_dismissal(42, move || calls.set(calls.get() + 1));

    assert!(!menu.dismiss_search(41));
    assert_eq!(menu.open, Some(omni::MenuRequest::All));
    assert_eq!(disarmed.get(), 0);
    assert!(menu.dismiss_search(42));
    assert!(menu.open.is_none());
    assert_eq!(disarmed.get(), 1);
    assert!(!menu.dismiss_search(42));
}

#[test]
fn prepared_search_dismissal_stays_inactive_until_activated_and_disarms_on_hide() {
    let mut menu = MenuState::default();
    let disarmed = Rc::new(Cell::new(0));
    menu.open = Some(omni::MenuRequest::All);
    let calls = disarmed.clone();
    menu.prepare_search_dismissal(77, move || calls.set(calls.get() + 1));

    assert!(!menu.sync_search_dismissal(true, false, |_| None, |_, _| unreachable!()));
    assert_eq!(menu.search_dismissal(), Some((77, false)));
    assert!(!menu.dismiss_search(77));
    assert_eq!(disarmed.get(), 0);

    menu.sync_search_dismissal(false, false, |_| unreachable!(), |_, _| unreachable!());
    assert_eq!(menu.search_dismissal(), None);
    assert_eq!(disarmed.get(), 1);

    let calls = disarmed.clone();
    menu.prepare_search_dismissal(78, move || calls.set(calls.get() + 1));
    assert!(menu.sync_search_dismissal(true, true, |_| None, |_, _| unreachable!()));
    assert!(!menu.dismiss_search(78));
    assert!(!menu.sync_search_dismissal(true, true, |_| Some(false), |_, _| unreachable!()));
    assert_eq!(menu.search_dismissal(), None);
    let calls = disarmed.clone();
    menu.prepare_search_dismissal(79, move || calls.set(calls.get() + 1));
    assert!(!menu.sync_search_dismissal(true, true, |_| Some(true), |_, _| {}));
    assert_eq!(menu.search_dismissal(), Some((79, true)));
    assert!(menu.dismiss_search(79));
    assert_eq!(disarmed.get(), 3);
}

#[test]
fn search_dismissal_survives_failed_first_placement() {
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    let disarmed = Rc::new(Cell::new(0));
    let calls = disarmed.clone();
    menu.prepare_search_dismissal(77, move || calls.set(calls.get() + 1));
    let mut changes = Vec::new();
    // 첫 배치 실패, 재시도, 위치 유지, 이동 실패, 재시도.
    for shown in [false, true, true, false, true] {
        assert!(!menu.sync_search_dismissal(
            true,
            shown,
            |id| (id == 77).then_some(true),
            |id, on| changes.push((id, on)),
        ));
        if !shown {
            assert!(!menu.dismiss_search(77));
        }
        assert_eq!(disarmed.get(), 0);
    }
    assert_eq!(changes, [(77, true), (77, false), (77, true)]);
    assert!(menu.dismiss_search(77));
    assert!(menu.open.is_none());
    assert_eq!(disarmed.get(), 1);
}

#[test]
fn search_menu_pick_cursor_exit_foreground_and_invalidation_disarm() {
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 360,
        height: 240,
    };
    let inside = PhysicalPoint { x: 1, y: 1 };
    let outside = PhysicalPoint { x: 361, y: 1 };
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut paste = PasteState::default();
    for path in [
        "pick",
        "cursor exit",
        "foreground loss",
        "invalidate",
        "omni",
    ] {
        let mut menu = MenuState::default();
        menu.open = Some(omni::MenuRequest::All);
        let calls = disarmed.clone();
        menu.arm_search_dismissal(42, move || calls.set(calls.get() + 1));
        let before = disarmed.get();
        match path {
            "pick" => assert!(menu.close_search()),
            "cursor exit" => {
                assert!(!menu.exit.left(Some(inside), rect));
                assert!(menu.exit.left(Some(outside), rect));
                menu.open = None;
            }
            "foreground loss" => {
                omni::on_hook_event(
                    &mut menu,
                    &mut paste,
                    HookEvent::Foreground(false),
                    &SearchStrings { lists: vec![] },
                    false,
                );
            }
            "invalidate" => menu.invalidate(&mut paste),
            "omni" => assert!(menu.close_for_omni(&mut PasteState::default(), || false)),
            _ => unreachable!(),
        }
        assert!(menu.open.is_none(), "{path}");
        assert_eq!(disarmed.get(), before + 1, "{path}");
    }
}
