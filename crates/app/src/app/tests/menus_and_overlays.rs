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
        let input = OmniInput {
            phase: ActionPhase::Pending,
            at: 100,
            generation: 7,
            debug_chord: false,
        };
        if let Some(profile) = input.press_profile(calibrating, false) {
            let id = menu.begin_omni(
                input.generation,
                profile,
                input.at,
                omni::Fallback::Search,
                None,
                omni::OmniModifiers::new(&settings, alt),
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
fn calibrate_requires_attachment_and_foreground() {
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: false,
            foreground: true,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: false,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            calibrate: true,
            ..Default::default()
        }
    );
    assert!(
        !panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            ..Default::default()
        })
        .calibrate
    );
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
        let input = OmniInput::from_action(action, 13, 5);
        let mut open = Some("old menu");
        assert_eq!(
            take_dismissed_item_menu(
                &mut open,
                HookEvent::Action {
                    action,
                    at: input.at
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
    let model = app.new(|_| SessionModel {
        session: empty_session(),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _task = app.update(|cx| {
        hook_pump(
            cx,
            model,
            hook_rx,
            menus,
            Rc::new(worker),
            epoch.clone(),
            unused_hook_feedback(),
        )
    });
    use exile_platform::hook::DigitTarget::*;
    let digit = |target| HookEvent::Digit { row: 1, target };
    for id in [
        Layout(19),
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
            event: HookEvent::Action { action, at },
            generation,
        } = input
        else {
            panic!("Omni 입력보다 먼저 도착한 이벤트")
        };
        assert_eq!(action.key, ActionKey::Omni);
        Some(OmniInput::from_action(action, at, generation))
    };
    let mut state = MenuState::default();
    hooks.try_send(input(ActionPhase::Press, 100)).unwrap();
    hooks.try_send(input(ActionPhase::Release, 350)).unwrap();
    cx.run_until_parked();
    let Some(press) = take(&state, 400) else {
        panic!("누름이 전달되지 않았다")
    };
    start(&mut state, press);
    let Some(release) = take(&state, 400) else {
        panic!("뗌이 기한보다 먼저여야 한다")
    };
    assert!(state.omni_hold(0, release.phase, release.at, 200));
    assert!(matches!(effect(&mut state), MenuEffect::GemLinks { .. }));

    hooks.try_send(input(ActionPhase::Press, 1000)).unwrap();
    cx.run_until_parked();
    let Some(press) = take(&state, 1000) else {
        panic!("다음 누름이 전달되지 않았다")
    };
    start(&mut state, press);
    hooks.try_send(input(ActionPhase::Release, 1150)).unwrap();
    assert_eq!(state.omni_delay(0, 1250, 200), Some(0));
    assert!(
        take(&state, 1250).is_none(),
        "훅 큐의 뗌을 타이머가 앞서지 않는다"
    );
    cx.run_until_parked();
    let Some(release) = take(&state, 1250) else {
        panic!("이미 받은 뗌이 기한보다 먼저여야 한다")
    };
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
fn menu_requires_attachment_and_foreground() {
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: false,
            foreground: true,
            guide_open: true,
            debug: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: false,
            guide_open: true,
            debug: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            search: true,
            ..Default::default()
        }
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            ..Default::default()
        }
    );
}

#[test]
fn panel_visibility_requires_attachment_and_game_foreground() {
    for (attached, foreground, debug, expected) in [
        (false, false, true, PanelVisibility::default()),
        (false, true, true, PanelVisibility::default()),
        (true, false, true, PanelVisibility::default()),
        (
            true,
            true,
            false,
            PanelVisibility {
                guide: true,
                ..Default::default()
            },
        ),
        (
            true,
            true,
            true,
            PanelVisibility {
                guide: true,
                debug: true,
                ..Default::default()
            },
        ),
    ] {
        assert_eq!(
            panel_visibility(PanelVisibilityInput {
                attached,
                foreground,
                guide_open: true,
                debug,
                ..Default::default()
            }),
            expected,
            "attached={attached} foreground={foreground} debug={debug}"
        );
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
    let rects = [0, 1].map(|i| {
        panel_rect(
            &AppState::default(),
            client,
            i,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            360,
            14,
        )
    });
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
    for rect in [0, 1].map(|i| {
        panel_rect(
            &AppState::default(),
            tiny,
            i,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            360,
            14,
        )
    }) {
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
        panel_rect(
            &state,
            client,
            0,
            PhysicalSize {
                width: 900,
                height: 1000
            },
            360,
            14
        ),
        client
    );
    assert_eq!(state.window_rects["guide"].x, 50);
}

#[test]
fn debug_panel_height_follows_its_content_even_with_a_saved_rectangle() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    };
    let default = panel_rect(
        &AppState::default(),
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        310,
        14,
    );
    assert_eq!(
        (default.x, default.y, default.width, default.height),
        (536, 24, 640, 310)
    );
    let large_font = panel_rect(
        &AppState::default(),
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        310,
        21,
    );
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
        panel_rect(
            &state,
            client,
            1,
            PhysicalSize {
                width: 0,
                height: 240
            },
            520,
            14
        ),
        PhysicalRect {
            x: 100,
            y: 50,
            width: 500,
            height: 520
        }
    );
    let tall = panel_rect(
        &state,
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        2000,
        14,
    );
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

    assert!(!menu.close_search_opening(queued_close));
    assert_eq!(menu.open, Some(omni::MenuRequest::Universal));
    assert!(menu.close_search_opening(42));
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
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    menu.open = Some(omni::MenuRequest::All);
    let calls = disarmed.clone();
    menu.prepare_search_dismissal(77, move || calls.set(calls.get() + 1));

    assert_eq!(menu.search_dismissal(), Some((77, false)));
    assert!(!menu.dismiss_search(77));
    assert_eq!(disarmed.get(), 0);

    menu.disarm_search_dismissal();
    assert_eq!(menu.search_dismissal(), None);
    assert_eq!(disarmed.get(), 1);

    let calls = disarmed.clone();
    menu.prepare_search_dismissal(78, move || calls.set(calls.get() + 1));
    menu.activate_search_dismissal(78);
    assert_eq!(menu.search_dismissal(), Some((78, true)));
    assert!(menu.dismiss_search(78));
    assert_eq!(disarmed.get(), 2);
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
