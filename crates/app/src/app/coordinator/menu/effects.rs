use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_core::{
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect},
    settings::OverlayKind,
};
use exile_platform::{hook::HookHandle, mouse_pos::cursor_physical, send, window};
use gpui::AsyncApp;

use super::super::overlays::{MapInfoOrigin, overlay_open_failed};
use super::Coordinator;
use crate::{
    app::{
        MenuInput, OverlayInput,
        item_menu::OpenItemMenu,
        windows::{attached_context, finish_map_info_open, menu_rect, reset_wheel},
    },
    copy::{feature, notice},
    omni::{self, MenuEffect},
    overlay::request_place,
    paste::PasteOutcome,
    session::{NoticeLevel, UiNotice},
    ui::{
        essence_table::{EssenceTableView, EssenceTableWindow},
        gem_cut::{GemCutView, GemCutWindow},
        gem_links::{GemLinksView, GemLinksWindow},
        map_info::{MapInfoView, MapInfoWindow, MapRollThresholds},
        search_menu::{MenuRow, SearchContext, menu_width, rows_for, window_height},
        theme,
    },
};

impl Coordinator {
    pub(in crate::app::coordinator) async fn show_map_info(
        &mut self,
        cx: &mut AsyncApp,
        origin: MapInfoOrigin,
    ) {
        let Some((raw, links)) = &self.overlays.last_map_info else {
            self.windows.notices.push(UiNotice::new(
                "map-info-recall",
                notice::no_map_info(self.app_state.game),
                NoticeLevel::Info,
            ));
            return;
        };
        let (chips, revision, report) = self.presets.map_info(cx, raw);
        let view = MapInfoView::new(report, !links.entries.is_empty())
            .with_presets(chips, revision)
            .with_thresholds(MapRollThresholds::from_settings(&self.settings.map_info))
            .with_ignores_outside_clicks(
                origin.ignores_outside_clicks(self.settings.map_info.recall_hold),
            );
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_item_menu(cx, hook);
        self.close_gem_links_for_replacement(cx);
        self.overlays.close_map_info(cx);
        let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
            return;
        };
        // 함께 보기는 왼쪽 맵핑 트래커와 위쪽 알람을 피해 오른쪽 가장자리에 둔다.
        let anchor = match origin {
            MapInfoOrigin::Omni | MapInfoOrigin::Recall => cursor_physical(),
            MapInfoOrigin::Hold => Some(PhysicalPoint {
                x: current.rect.x.saturating_add_unsigned(current.rect.width),
                y: current
                    .rect
                    .y
                    .saturating_add_unsigned(current.rect.height / 4),
            }),
        };
        let tx = self.menu_tx.clone();
        let generation = self.foreground_epoch.current();
        let opened = MapInfoWindow::open(
            cx,
            view,
            current.rect,
            current.scale,
            anchor,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::MapInfo(
                    window_id, generation, event,
                )));
            },
        )
        .await;
        match finish_map_info_open(
            opened,
            &mut self.menu_state,
            &mut self.paste_state,
            current.hook.clone(),
            &self.worker,
            matches!(origin, MapInfoOrigin::Recall),
        ) {
            Ok(popup) => self.overlays.map_info = Some((popup, origin)),
            Err(_) => {
                log::warn!("맵 정보 창 열기 실패");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::MAP_INFO));
            }
        }
    }

    pub(super) async fn apply_menu_effect(
        &mut self,
        cx: &mut AsyncApp,
        mut effect: MenuEffect,
        mut menu_anchor: Option<PhysicalRect>,
        refresh_targets: &mut bool,
    ) {
        if matches!(effect, MenuEffect::Purchase | MenuEffect::PasteNow { .. })
            && self.foreground_game(cx).is_none()
        {
            effect = MenuEffect::None;
        }
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if matches!(effect, MenuEffect::Tree)
            && (self.model.read_with(cx, |model, _| model.session.game()) == Game::Poe2
                || self.omni_target.mode_ticket != hook.map(HookHandle::mode_ticket))
        {
            return;
        }
        if effect.closes_tree() {
            // 여기서 트리를 닫아 바뀌는 모드 번호는 사용자가 취소한 것이 아니다.
            let current = self.omni_target.mode_ticket == hook.map(HookHandle::mode_ticket);
            self.overlays.tree.close(cx, hook);
            if current {
                self.omni_target.mode_ticket = hook.map(HookHandle::mode_ticket);
            }
        }
        if matches!(
            effect,
            MenuEffect::Open(_) | MenuEffect::GuideSelect | MenuEffect::PasteNow { .. }
        ) && let Some(popup) = self.overlays.gem_cut.take()
        {
            popup.close(cx, hook);
        }
        if matches!(
            effect,
            MenuEffect::Open(_)
                | MenuEffect::Tree
                | MenuEffect::RuneNinja { .. }
                | MenuEffect::StashNinja { .. }
                | MenuEffect::GuideSelect
                | MenuEffect::OpenAnoints
                | MenuEffect::BetrayalSheet
                | MenuEffect::AnointsStock { .. }
                | MenuEffect::ItemMenu(_)
                | MenuEffect::GemCut { .. }
                | MenuEffect::EssenceTable { .. }
                | MenuEffect::Purchase
                | MenuEffect::PasteNow { .. }
        ) {
            self.overlays.close_item_menu(cx, hook);
        }
        let replaces_search = matches!(
            effect,
            MenuEffect::RuneNinja { .. } | MenuEffect::StashNinja { .. } | MenuEffect::Tree
        );
        if replaces_search
            || matches!(
                effect,
                MenuEffect::OpenAnoints
                    | MenuEffect::BetrayalSheet
                    | MenuEffect::AnointsStock { .. }
                    | MenuEffect::ItemMenu(_)
            )
        {
            self.menu_state.close_search();
        }
        if replaces_search {
            self.paste_state.clear();
            self.paste_state.popup = None;
            if matches!(effect, MenuEffect::Tree) {
                reset_wheel(hook);
            }
            if std::mem::take(&mut self.shown.search) {
                window::hide(self.menu_hwnd);
            }
        }
        match effect {
            MenuEffect::Open(request) => {
                self.overlays.close_map_info(cx);
                self.menu_state.exit.reset();
                let Some(current) = self.attached.as_ref() else {
                    return;
                };
                let context = if matches!(request, omni::MenuRequest::CalibrationTargets(_)) {
                    *refresh_targets = false;
                    attached_context(current).ok()
                } else {
                    None
                };
                let (rows, wheel_hint) = self.model.read_with(cx, |model, _| {
                    let entries = model.session.search_context();
                    let rows = rows_for(
                        entries,
                        &request,
                        &self.search,
                        self.settings.guide.enabled,
                        &|id| self.templates.cache.needs_calibration(id, context.as_ref()),
                    );
                    let wheel_hint = rows.iter().any(|row| {
                        let MenuRow::Item {
                            list_id,
                            entry_index,
                            ..
                        } = row
                        else {
                            return false;
                        };
                        self.search.lists.iter().any(|list| {
                            &list.id == list_id
                                && list.wheel_position(*entry_index, entries).is_some()
                        })
                    });
                    (rows, wheel_hint)
                });
                if context.is_some() {
                    self.menu_state.last_context = context;
                }
                let font_size = cx.update(|cx| {
                    cx.global::<theme::Theme>()
                        .font_sizes()
                        .of(OverlayKind::Search)
                });
                let width = menu_width(font_size, current.rect.width);
                let height = window_height(&rows, font_size);
                self.windows.menu_rect = menu_rect(current.rect, menu_anchor.take(), width, height);
                if self.shown.search {
                    cx.update(|cx| request_place(cx, self.menu_hwnd, self.windows.menu_rect));
                }
                let title = match &request {
                    omni::MenuRequest::All => "전체 목록",
                    omni::MenuRequest::Universal => feature::UNIVERSAL_REGEX,
                    omni::MenuRequest::Detected(id) => self
                        .search
                        .lists
                        .iter()
                        .find(|list| &list.id == id)
                        .map_or(id.as_str(), |list| list.name.as_str()),
                    omni::MenuRequest::CalibrationTargets(_) => "화면 보정 대상",
                };
                let hotkeys = &self.settings.hotkeys;
                let hotkey = match request {
                    omni::MenuRequest::Universal => {
                        hotkeys.universal.as_ref().map(|key| key.label())
                    }
                    omni::MenuRequest::All
                    | omni::MenuRequest::Detected(_)
                    | omni::MenuRequest::CalibrationTargets(_) => Some(hotkeys.omni.label()),
                };
                let context = SearchContext {
                    title: title.into(),
                    hotkey,
                    wheel_hint,
                };
                static NEXT_SEARCH_OPENING: AtomicU64 = AtomicU64::new(1 << 63);
                let id = NEXT_SEARCH_OPENING.fetch_add(1, Ordering::Relaxed);
                self.menu_state.set_search_opening(id);
                self.menu.update(cx, |view, cx| {
                    let hook = current.hook.as_ref().map(Rc::downgrade).unwrap_or_default();
                    view.set_mode_ticket(move || hook.upgrade().map(|hook| hook.mode_ticket()));
                    view.set_opening_id(id);
                    view.set_context(context, cx);
                    view.set_rows(rows, cx);
                });
                if let Some(hook) = &current.hook {
                    hook.prepare_item_menu(id);
                    let hook = Rc::downgrade(hook);
                    self.menu_state.prepare_search_dismissal(id, move || {
                        if let Some(hook) = hook.upgrade() {
                            hook.clear_item_menu(id);
                        }
                    });
                }
            }
            MenuEffect::Purchase => {
                let (Some(hook), Some(ticket)) = (hook, self.omni_target.mode_ticket) else {
                    return;
                };
                let request = self
                    .model
                    .read_with(cx, |model, _| self.paste_state.purchase(&model.session));
                match request {
                    Ok(request) => {
                        self.paste_state.set_mode_ticket(&request, ticket);
                        self.worker
                            .submit_omni(request, true, hook.mode_guard(ticket))
                    }
                    Err(Some(notice)) => self.windows.notices.push(notice),
                    Err(None) => {}
                }
            }
            MenuEffect::PasteNow {
                list_id,
                entry_index,
            } => {
                let (Some(hook), Some(ticket)) = (hook, self.omni_target.mode_ticket) else {
                    return;
                };
                let request = self.model.read_with(cx, |model, _| {
                    self.paste_state.pick(
                        model.session.search_context(),
                        &self.search,
                        &list_id,
                        entry_index,
                    )
                });
                match request {
                    Some(Ok(request)) => {
                        self.paste_state.set_mode_ticket(&request, ticket);
                        self.worker
                            .submit_omni(request, false, hook.mode_guard(ticket))
                    }
                    Some(Err(notice)) => self.windows.notices.push(notice),
                    None => {}
                }
            }
            MenuEffect::GemLinks { target, cursor } => {
                let seen = &self.overlays.gem_links_seen;
                let view = self.model.read_with(cx, |model, _| {
                    let session = &model.session;
                    let pack = session.pack();
                    let pob = session.active_pob();
                    let sets = omni::gem_link_groups(pob, &target, pack, session.guide_enabled())?;
                    let slot = session.active_slot();
                    let fingerprint = pob.map_or(0, omni::skill_set_fingerprint);
                    let level = session.search_context().level;
                    let selected = pob.map_or(0, |pob| {
                        omni::initial_link_set(
                            &sets,
                            pob,
                            &session.active_state().skill_set_selection,
                            seen.get(slot, fingerprint),
                            level,
                        )
                    });
                    let view = GemLinksView::new(pack, &target, sets)
                        .with_selected(selected)
                        .with_level(level);
                    Ok::<_, UiNotice>((slot, fingerprint, view))
                });
                match view {
                    Ok((slot, fingerprint, view)) => {
                        let Some(current) = self.attached.as_ref() else {
                            return;
                        };
                        let close_tx = self.menu_tx.clone();
                        let opened = self.overlays.gem_links_seen.record_open(
                            slot,
                            fingerprint,
                            view.seen(),
                            GemLinksWindow::open(
                                cx,
                                view,
                                &self.model,
                                current.rect,
                                current.scale,
                                cursor,
                                move |window| {
                                    let _ = close_tx.try_send(MenuInput::Overlay(
                                        OverlayInput::GemLinksClose(window),
                                    ));
                                },
                            )
                            .await,
                        );
                        match opened {
                            Ok(popup) => self.overlays.gem_links = Some(popup),
                            Err(_) => {
                                log::warn!("젬 링크 창 열기 실패");
                                self.windows
                                    .notices
                                    .push(overlay_open_failed(feature::GEM_LINKS));
                            }
                        }
                    }
                    Err(notice) => self.windows.notices.push(notice),
                }
            }
            MenuEffect::EssenceTable { table, cursor } => {
                self.overlays.close_essence_table(cx);
                // 떼기가 판정보다 먼저 왔으면(복사가 늦은 경우) 열지 않는다.
                if self.overlays.omni_down.is_none() {
                    return;
                }
                let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
                    return;
                };
                // 상류처럼 표를 띄우는 순간의 커서 옆에 둔다.
                let Some(cursor) = cursor_physical().or(cursor) else {
                    return;
                };
                let view = EssenceTableView::new(table);
                let tx = self.menu_tx.clone();
                match EssenceTableWindow::open(
                    cx,
                    view,
                    current.rect,
                    current.scale,
                    cursor,
                    current.game.pid,
                    move || {
                        let _ = tx.try_send(MenuInput::Overlay(OverlayInput::EssenceResized));
                    },
                )
                .await
                {
                    Ok(popup) => self.overlays.essence_table = Some(popup),
                    Err(error) => {
                        log::warn!("에센스 표 열기 실패: {error}");
                        self.windows
                            .notices
                            .push(overlay_open_failed(feature::ESSENCE_TABLE));
                    }
                }
            }
            MenuEffect::GemCut {
                kind,
                level,
                cursor,
            } => {
                let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
                    return;
                };
                let Some(hook) = &current.hook else { return };
                let notice = |text| UiNotice::new("gem-cut", text, NoticeLevel::Info);
                match cursor.map(|point| send::right_click_at(current.game.pid, point)) {
                    Some(send::TapOutcome::Complete) => {}
                    Some(send::TapOutcome::NotSent { blocked: true }) => {
                        self.windows.notices.push(PasteOutcome::elevation_notice());
                        return;
                    }
                    Some(send::TapOutcome::NotSent { blocked: false }) | None => {
                        self.windows
                            .notices
                            .push(notice("미가공 젬에 커서를 두고 다시 누르세요"));
                        return;
                    }
                    Some(send::TapOutcome::ReleaseUnconfirmed { blocked }) => {
                        let target = || {
                            (
                                self.foreground_epoch.current(),
                                hook.mode_ticket(),
                                self.model
                                    .read_with(cx, |model, _| model.session.view_generation()),
                            )
                        };
                        self.publish_scene(cx);
                        let before = target();
                        let released = cx
                            .background_executor()
                            .spawn(async move { send::retry_right_release(blocked) })
                            .await;
                        if !released {
                            self.windows.notices.push(UiNotice::new(
                                "gem-cut",
                                "마우스 오른쪽 버튼을 떼는 입력을 확인하지 못했습니다",
                                NoticeLevel::Error,
                            ));
                            return;
                        }
                        if target() != before || !current.in_foreground() {
                            return;
                        }
                    }
                }
                let tx = self.menu_tx.clone();
                let view = self.model.read_with(cx, |model, _| {
                    let session = &model.session;
                    let pob = session
                        .active_pob()
                        .ok_or_else(|| UiNotice::missing_gem_pob(session.guide_enabled()))?;
                    GemCutView::new(
                        pob,
                        session.active_state(),
                        session.gem_cut_character(),
                        kind,
                        session.pack(),
                        level,
                        move |window, pattern| {
                            let _ = tx.try_send(MenuInput::Overlay(OverlayInput::GemCut(
                                window, pattern,
                            )));
                        },
                    )
                    .map(|mut view| {
                        view.bind(self.model.clone(), session.view_generation());
                        view
                    })
                    .map_err(|error| {
                        UiNotice::new("gem-cut-regex", error.to_string(), NoticeLevel::Error)
                    })
                });
                let close_tx = self.menu_tx.clone();
                match view {
                    Ok(view) => match GemCutWindow::open(
                        cx,
                        view,
                        current.rect,
                        current.scale,
                        hook,
                        self.foreground_epoch.current(),
                        move |window| {
                            let _ = close_tx
                                .try_send(MenuInput::Overlay(OverlayInput::GemCutClose(window)));
                        },
                    )
                    .await
                    {
                        Ok(popup) => self.overlays.gem_cut = Some(popup),
                        Err(_) => {
                            log::warn!("젬 세공 패널 열기 실패");
                            self.windows
                                .notices
                                .push(overlay_open_failed(feature::GEM_CUT));
                        }
                    },
                    Err(notice) => self.windows.notices.push(notice),
                }
            }
            MenuEffect::OpenAnoints => {
                self.overlays.close_map_info(cx);
                self.open_anoints(cx).await;
            }
            MenuEffect::AnointsStock { tier, count } => {
                self.overlays.close_map_info(cx);
                self.open_anoints(cx).await;
                if let Some(popup) = self.overlays.anoints.as_ref() {
                    match popup.set_stock(cx, tier, count) {
                        Some(Ok(stock)) => {
                            self.qol.anoints_stock = stock;
                        }
                        Some(Err(message)) => {
                            self.windows.notices.push(UiNotice::new(
                                "anoints-stock",
                                message,
                                NoticeLevel::Error,
                            ));
                        }
                        None => {}
                    }
                }
            }
            MenuEffect::ItemMenu(menu) => {
                self.overlays.close_map_info(cx);
                let Some(current) = self.attached.as_ref() else {
                    return;
                };
                match OpenItemMenu::open_links(
                    cx,
                    menu,
                    current,
                    self.foreground_epoch.current(),
                    self.menu_tx.clone(),
                )
                .await
                {
                    Ok(popup) => self.overlays.item_menu = Some(popup),
                    Err(_) => {
                        log::warn!("아이템 링크 열기 실패");
                        self.windows
                            .notices
                            .push(overlay_open_failed(feature::ITEM_LINK));
                    }
                }
            }
            MenuEffect::MapInfo { report, links } => {
                self.overlays.last_map_info = Some((report, links));
                self.show_map_info(cx, MapInfoOrigin::Omni).await;
            }
            MenuEffect::GuideSelect => self
                .slots
                .borrow_mut()
                .open(&mut self.menu_state, &mut self.paste_state),
            MenuEffect::StashNinja { name, cursor } => {
                self.open_stash(cx, &name, cursor).await;
            }
            MenuEffect::RuneNinja { id, capture } => {
                if self.omni_target.mode_ticket == hook.map(HookHandle::mode_ticket)
                    && let Some(target) = self.rune_target()
                {
                    let tx = self.menu_tx.clone();
                    self.rune_ninja.start(
                        cx,
                        target,
                        id,
                        capture,
                        &self.settings,
                        move |id, result| {
                            let _ = tx.try_send(MenuInput::Rune(
                                id,
                                crate::app::RuneInput::Scanned(result),
                            ));
                        },
                    );
                }
            }
            MenuEffect::Tree => {
                self.close_gem_links_for_replacement(cx);
                self.close_acquire(cx);
                if let Some(target) = self
                    .attached
                    .as_ref()
                    .and_then(|a| self.tree_target(cx, a, self.foreground_epoch.current()))
                    && let Some(ticket) = self.omni_target.mode_ticket.take()
                {
                    let result = self
                        .overlays
                        .tree
                        .open(cx, &self.model, &target, ticket)
                        .await;
                    self.finish_tree_request(cx, result);
                }
            }
            MenuEffect::BetrayalSheet => self.toggle_betrayal_sheet(cx).await,
            MenuEffect::Notice(notice) => self.windows.notices.push(notice),
            MenuEffect::Close | MenuEffect::None => {}
        }
        for notice in self.menu_state.take_notices() {
            self.windows.notices.push(notice);
        }
        let outcome = self.menu_state.take_detect_outcome();
        let context = self.menu_state.last_context.take();
        if context.is_some() || outcome.is_some() {
            let at_ms_of_day = outcome
                .as_ref()
                .map_or(0, |_| exile_platform::keys::local_ms_of_day());
            self.model.update(cx, |model, cx| {
                if model.debug.record_detect(context, outcome, at_ms_of_day) {
                    cx.notify();
                }
            });
        }
    }
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn tree_and_price_views_hide_search_and_clear_pending_or_completed_purchases(
    app: &mut gpui::TestAppContext,
) {
    use crate::app::tests::{reconnect_session, slot_with_gem_to_buy};
    use crate::capture_worker::RuneCapture;
    use exile_core::detect::Image;

    let mut c = super::super::user_window_tests::coordinator(app);
    let mut cx = app.to_async();
    let session = reconnect_session(slot_with_gem_to_buy("1_2_town"));
    let menu = crate::overlay::TestHwnd::hidden();
    c.menu_hwnd = menu.hwnd();
    for completed in [false, true] {
        let stash = MenuEffect::StashNinja {
            name: "Ritual Thread".into(),
            cursor: None,
        };
        let rune = MenuEffect::RuneNinja {
            id: 1,
            capture: RuneCapture {
                image: Image::new(1, 1, vec![0; 4]).unwrap(),
                controller_mode: false,
            },
        };
        for (effect, clears) in [
            (MenuEffect::OpenAnoints, false),
            (MenuEffect::Tree, true),
            (stash, true),
            (rune, true),
        ] {
            let id = c.paste_state.purchase(&session).unwrap().id;
            if completed {
                assert!(
                    c.paste_state
                        .complete(PasteOutcome::Done { id, restored: true }, &session, true)
                        .is_none()
                );
                assert!(c.paste_state.popup.is_some());
            }
            c.menu_state.open = Some(omni::MenuRequest::All);
            c.menu_state.set_search_opening(id);
            window::try_show(c.menu_hwnd).unwrap();
            c.shown.search = true;
            c.apply_menu_effect(&mut cx, effect, None, &mut false).await;
            assert!(c.menu_state.open.is_none());
            assert!(c.menu_state.search_opening().is_none());
            assert_eq!(c.shown.search, !clears);
            assert_eq!(menu.is_visible(), !clears);
            assert_eq!(
                c.paste_state.pending_id(),
                (!completed && !clears).then_some(id)
            );
            assert_eq!(c.paste_state.popup.is_some(), completed && !clears);
        }
    }
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn a_dead_window_after_omni_copy_blocks_new_pastes_and_keeps_the_item_menu(
    app: &mut gpui::TestAppContext,
) {
    use crate::app::{
        OmniTarget,
        tests::{reconnect_session, slot_with_gem_to_buy},
    };
    use exile_core::{
        detect::{CaptureContext, CaptureMethod},
        input::{ActionPhase, OmniProfile},
    };

    let mut c = super::coordinator_with_dead_window(app);
    let mut cx = app.to_async();
    c.omni_target = c.model.update(app, |model, _| {
        model.session = reconnect_session(slot_with_gem_to_buy("1_2_town"));
        OmniTarget::capture(&model.session, None)
    });
    let generation = c.foreground_epoch.current();
    let id = c.menu_state.begin_omni(
        generation,
        OmniProfile::ShortLong,
        0,
        omni::Fallback::Search,
        None,
        Default::default(),
    );
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1280, 720),
        scale: 1.,
    };
    assert!(
        c.menu_state
            .prepare_detection(Ok(context.clone()), &c.search, &c.templates.cache)
            .is_none()
    );
    assert!(c.menu_state.omni_copy(id, generation, None));
    assert!(matches!(
        c.resolve_omni(&mut cx, generation),
        MenuEffect::None
    ));
    assert!(
        c.menu_state
            .omni_hold(generation, ActionPhase::Long, 1000, 500)
    );
    let purchase = c.resolve_omni(&mut cx, generation);
    assert!(matches!(purchase, MenuEffect::Purchase));
    c.overlays.item_menu = Some(OpenItemMenu::test_open(app));
    let paste = MenuEffect::PasteNow {
        list_id: "vendor".into(),
        entry_index: 0,
    };
    for effect in [purchase, paste] {
        c.apply_menu_effect(&mut cx, effect, None, &mut false).await;
        assert!(c.paste_state.pending_id().is_none());
        assert!(c.overlays.item_menu.is_some());
    }
    assert_eq!(
        c.model
            .read_with(app, |m, _| m.debug.capture_context.clone()),
        Some(context)
    );
    c.overlays.item_menu.take().unwrap().close(&mut cx, None);
}
