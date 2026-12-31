use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    cheatsheets::SheetTab,
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize},
    input::{
        Mode,
        scene::{Escape, Scene, Surface, SurfaceKind, TextTarget, Wheel},
    },
    settings::{Feature, OverlayKind},
};
use exile_platform::{
    Hwnd, game,
    hook::{PrimaryButtons, tick_ms},
    window::{self, WindowMode},
};
use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, WindowId};

use super::{
    Coordinator,
    overlays::{TransientOverlays, overlay_open_failed},
    stash_ninja::StashState,
};
use crate::{
    app::{
        MenuInput, OverlayInput, hook_inbox_drained,
        item_menu::ItemMenuPlacement,
        windows::{
            ALARM_IN_CLIENT, CHEATSHEET_IN_CLIENT, GUIDE_IN_CLIENT, NOTEPAD_IN_CLIENT, Panel,
            PanelMap, PanelVisibilityInput, notepad_page_rects, notes_limits, panel_visibility,
            saved_in_client,
        },
    },
    copy::feature,
    omni::UnpublishedPurchase,
    session::UiNotice,
    ui::{
        acquire_popup::{ACQUIRE_ON_SCREEN, AcquireWindow, PopupPosition},
        cheatsheets::{CheatSheetView, CheatSheetWindow},
        drag_handle::HandleEvent,
        map_info::MapInfoPlacement,
        notepad::{AlarmWindow, QuickPanel},
    },
    window_mover::{Drag, WindowMover},
};

/// 평소 클릭이 게임으로 통과하는 창이 클릭을 받을지 바꾼다. 바꾸지 못하면 false.
fn take_clicks(hwnd: Hwnd, on: bool) -> bool {
    let mode = if on {
        WindowMode::Interactive
    } else {
        WindowMode::Passive
    };
    if let Err(error) = window::set_mode(hwnd, mode) {
        log::warn!("창 입력 모드를 바꾸지 못했습니다: {error}");
        return false;
    }
    true
}

fn repaint(cx: &mut AsyncApp, window: AnyWindowHandle) {
    let _ = cx.update_window(window, |_, window, _| window.refresh());
}

/// 창들을 놓은 결과.
struct Placed {
    /// 새로 보인 창이 있어 알림 창을 그 위로 올려야 한다.
    raised: bool,
    /// 훅이 준비되기를 기다리는 창이 있다.
    waiting: bool,
}

impl Coordinator {
    fn drag_snapshot(&self) -> Option<(PhysicalRect, PrimaryButtons)> {
        let current = self.attached.as_ref()?;
        Some((
            current.rect,
            current.hook.as_ref()?.shared_stats().primary_buttons(),
        ))
    }

    pub(super) fn close_movable_overlays(&mut self, cx: &mut AsyncApp) {
        self.close_cheatsheet(cx);
        self.close_current_alarm(cx);
        if let Some((client, buttons)) = self.drag_snapshot() {
            self.finish_movers_at(cx, client, buttons);
        }
        self.close_acquire(cx);
    }

    pub(super) fn close_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if self.overlays.cheatsheet.is_some() {
            self.close_cheatsheet_at(cx, self.drag_snapshot());
        }
    }

    fn close_cheatsheet_at(
        &mut self,
        cx: &mut AsyncApp,
        input: Option<(PhysicalRect, PrimaryButtons)>,
    ) {
        let released = input.and_then(|(client, buttons)| {
            self.overlays
                .cheatsheet
                .as_mut()?
                .poll_drag(Some(client), None, buttons)
        });
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.qol.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
        self.save_drag_release(cx, CHEATSHEET_IN_CLIENT, released);
    }

    pub(super) fn close_current_alarm(&mut self, cx: &mut AsyncApp) {
        if let Some(mut alarm) = self.overlays.alarm.take() {
            let released = self
                .drag_snapshot()
                .and_then(|(client, buttons)| alarm.poll_drag(cx, Some(client), None, buttons));
            self.save_drag_release(cx, ALARM_IN_CLIENT, released);
            alarm.close(cx);
        }
    }

    pub(super) fn save_acquire_drag(&mut self, cx: &AsyncApp, popup: &mut AcquireWindow) {
        let released = self
            .drag_snapshot()
            .and_then(|(client, buttons)| popup.poll_release(client, buttons));
        self.save_drag_release(cx, ACQUIRE_ON_SCREEN, released);
    }

    pub(super) fn sync_presets(&mut self, cx: &mut AsyncApp) {
        if let (Some((popup, _)), Some((raw, _))) =
            (&mut self.overlays.map_info, &self.overlays.last_map_info)
        {
            let (chips, revision, report) = self.presets.map_info(cx, raw);
            popup.set_presets(cx, chips, revision, report);
        }
        if let Some(popup) = self.overlays.cheatsheet.as_mut() {
            let (chips, revision, ranks) = self.presets.model.read_with(cx, |model, _| {
                (
                    model.betrayal_chips(),
                    model.betrayal_revision(),
                    model.active_betrayal_ranks().cloned(),
                )
            });
            popup.set_betrayal_presets(cx, chips, revision, ranks);
        }
    }

    pub(super) async fn toggle_anoints(&mut self, cx: &mut AsyncApp) {
        if !self.settings.anoints.enabled {
            return;
        }
        if self.overlays.anoints.is_some() {
            self.close_anoints(cx);
        } else {
            self.open_anoints(cx).await;
        }
    }

    pub(super) async fn open_anoints(&mut self, cx: &mut AsyncApp) {
        if !self.settings.anoints.enabled || self.overlays.anoints.is_some() {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|game| game.in_foreground()) else {
            return;
        };
        let (game, recipes, pack) = self.model.read_with(cx, |model, _| {
            let session = &model.session;
            (
                session.game(),
                session.anoints.clone(),
                session.pack().clone(),
            )
        });
        let path = self.dirs.state.join(exile_core::anoints::STOCK_FILE);
        let mut view =
            crate::ui::anoints::AnointsView::new(game, recipes, self.qol.anoints_stock.clone())
                .with_search(self.qol.anoints_search.clone())
                .with_inventory(pack, path, self.qol.anoints_stock_status.clone())
                .with_save_queue(Rc::clone(&self.saves.queue));
        view.set_save_failed(self.qol.anoints_stock_failed);
        let tx = self.menu_tx.clone();
        let generation = self.foreground_epoch.current();
        match crate::ui::anoints::AnointsWindow::open(
            cx,
            view,
            current.rect,
            current.scale,
            generation,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::Anoints(
                    window_id, generation, event,
                )));
            },
        )
        .await
        {
            Ok(popup) => {
                self.overlays.anoints = Some(popup);
            }
            Err(error) => {
                log::warn!("조합 창 열기 실패: {error}");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::anoints(self.settings.game)));
            }
        }
    }

    pub(super) fn close_anoints(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.overlays.anoints.take()
            && let Some((stock, search)) = popup.close(cx)
        {
            self.qol.anoints_stock = stock;
            self.qol.anoints_search = search;
        }
    }

    /// 배신 화면에서 누른 Omni. 배신 탭이 이미 보이면 닫는다.
    pub(super) async fn toggle_betrayal_sheet(&mut self, cx: &mut AsyncApp) {
        let Some(popup) = self.overlays.cheatsheet.as_ref() else {
            self.qol.last_cheatsheet_tab = SheetTab::Betrayal;
            self.open_cheatsheet(cx).await;
            return;
        };
        if !popup.show_tab(cx, SheetTab::Betrayal) {
            self.close_cheatsheet(cx);
        }
    }

    pub(super) async fn open_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if !self.settings.cheatsheets.enabled {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|game| game.in_foreground()) else {
            return;
        };
        let tx = self.menu_tx.clone();
        let generation = self.foreground_epoch.current();
        let game = self.model.read_with(cx, |model, _| model.session.game());
        let (chips, revision, ranks) = self.presets.model.read_with(cx, |model, _| {
            (
                model.betrayal_chips(),
                model.betrayal_revision(),
                model.active_betrayal_ranks().cloned(),
            )
        });
        let sheet_dir = self.dirs.game_home.join("cheatsheets");
        match CheatSheetWindow::open(
            cx,
            CheatSheetView::new(game, self.qol.last_cheatsheet_tab)
                .with_game_in_front(current.hold_foreground(&self.model))
                .with_user_dir(sheet_dir)
                .with_presets(chips, revision)
                .with_betrayal_ranks(ranks),
            current.rect,
            saved_in_client(
                &self.app_state.saved.value,
                CHEATSHEET_IN_CLIENT,
                current.rect,
            ),
            current.scale,
            generation,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::CheatSheet(
                    window_id, generation, event,
                )));
            },
        )
        .await
        {
            Ok(popup) => self.overlays.cheatsheet = Some(popup),
            Err(_) => {
                log::warn!("치트시트 창 열기 실패");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::CHEAT_SHEETS));
            }
        }
    }

    /// 끌어 옮길 수 있는 창의 손잡이를 확인한다. 가이드 창을 다시 놓아야 하면 true.
    pub(super) fn poll_movers(&mut self, cx: &mut AsyncApp) -> bool {
        let shown = self.shown.guide
            || self.shown.notepad
            || self.overlays.alarm.is_some()
            || self
                .overlays
                .cheatsheet
                .as_ref()
                .is_some_and(CheatSheetWindow::dragging);
        if let Some(current) = self.attached.as_ref().filter(|_| shown) {
            if current.in_foreground() {
                let (cursor, buttons) = Drag::input(current.hook.as_deref());
                return self.poll_movers_at(cx, Some(current.rect), cursor, buttons);
            }
            if let Some((client, buttons)) = self.drag_snapshot() {
                return self.finish_movers_at(cx, client, buttons);
            }
        }
        self.poll_movers_at(cx, None, None, PrimaryButtons::default())
    }

    fn finish_movers_at(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        mut buttons: PrimaryButtons,
    ) -> bool {
        buttons.held = None;
        self.poll_movers_at(cx, Some(client), None, buttons)
    }

    fn poll_movers_at(
        &mut self,
        cx: &mut AsyncApp,
        client: Option<PhysicalRect>,
        cursor: Option<PhysicalPoint>,
        buttons: PrimaryButtons,
    ) -> bool {
        let guide = self
            .windows
            .guide_placement
            .filter(|_| self.shown.guide)
            .zip(client);
        let notepad = self.notepad_placement().zip(client);

        let before = self.guide_mover.guide_paint_state();
        // 위에 놓인 메모 본문은 클릭을 통과시킨다. 가려진 타이머는 누름을 취소한다.
        let guide_cursor = cursor.filter(|&at| {
            self.guide_mover.dragging()
                || guide.is_none()
                || notepad.is_none()
                || !window::surface(self.windows.hwnds[Panel::Notepad])
                    .filter(|note| note.rect.contains(at))
                    .is_some_and(|note| {
                        window::surface(self.windows.hwnds[Panel::Guide])
                            .is_some_and(|guide| note.raised > guide.raised)
                    })
        });
        let step = self.guide_mover.poll(guide, guide_cursor, buttons, |on| {
            take_clicks(self.windows.hwnds[Panel::Guide], on)
        });
        let (guide_moved, guide_saved) =
            step.settle(self.guide_mover.dragging(), &mut self.windows.guide_preview);
        if self.guide_mover.guide_paint_state() != before {
            repaint(cx, self.guide_window);
        }

        let before = self.notepad_mover.handle_state();
        let step = self.notepad_mover.poll(notepad, cursor, buttons, |on| {
            take_clicks(self.windows.hwnds[Panel::Notepad], on)
        });
        let (_, notepad_saved) = step.settle(
            self.notepad_mover.dragging(),
            &mut self.windows.notepad_preview,
        );
        if self.notepad_mover.handle_state() != before {
            repaint(cx, self.notepad_window);
        }

        let alarm_saved = self
            .overlays
            .alarm
            .as_mut()
            .and_then(|alarm| alarm.poll_drag(cx, client, cursor, buttons));

        let cheatsheet_saved = self
            .overlays
            .cheatsheet
            .as_mut()
            .and_then(|sheet| sheet.poll_drag(client, cursor, buttons));

        for (key, rect) in [
            (GUIDE_IN_CLIENT, guide_saved),
            (NOTEPAD_IN_CLIENT, notepad_saved),
            (ALARM_IN_CLIENT, alarm_saved),
            (CHEATSHEET_IN_CLIENT, cheatsheet_saved),
        ] {
            self.save_drag_release(cx, key, rect);
        }
        guide_moved
    }

    fn notepad_placement(&self) -> Option<PhysicalRect> {
        let current = self.attached.as_ref().filter(|_| self.shown.notepad)?;
        Some(self.windows.rect(
            &self.app_state.saved.value,
            current.rect,
            Panel::Notepad,
            self.shown.guide,
        ))
    }

    fn save_drag_release(&mut self, cx: &AsyncApp, key: &str, released: Option<PhysicalRect>) {
        if let Some(rect) = released {
            self.save_window_rect(cx, key, Some(rect));
        }
    }

    fn save_window_rect(&mut self, cx: &AsyncApp, key: &str, rect: Option<PhysicalRect>) -> bool {
        if !self.app_state.set_window_rect(key, rect) {
            return false;
        }
        let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
        self.saves.placement_save = self.app_state.save_placement(
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        );
        true
    }

    /// 가이드 창을 다시 놓아야 하면 true.
    pub(super) fn guide_handle(&mut self, cx: &AsyncApp, event: HandleEvent) -> bool {
        match event {
            HandleEvent::DragStart(press) => {
                let placed = self.windows.guide_placement.filter(|_| self.shown.guide);
                self.guide_mover.start(press, placed);
                false
            }
            HandleEvent::ResetPosition => {
                self.guide_mover.cancel();
                let previewed = self.windows.guide_preview.take().is_some();
                self.save_window_rect(cx, GUIDE_IN_CLIENT, None) || previewed
            }
        }
    }

    pub(super) fn notepad_handle(&mut self, cx: &AsyncApp, event: HandleEvent) {
        match event {
            HandleEvent::DragStart(press) => {
                let placed = self.notepad_placement();
                self.notepad_mover.start(press, placed);
            }
            HandleEvent::ResetPosition => {
                self.notepad_mover.cancel();
                self.windows.notepad_preview = None;
                self.save_window_rect(cx, NOTEPAD_IN_CLIENT, None);
            }
        }
    }

    pub(super) fn alarm_handle(&mut self, cx: &AsyncApp, window: WindowId, event: HandleEvent) {
        let Some(alarm) = self
            .overlays
            .alarm
            .as_mut()
            .filter(|alarm| alarm.id() == window)
        else {
            return;
        };
        match event {
            HandleEvent::DragStart(press) => alarm.start_drag(press),
            HandleEvent::ResetPosition => {
                alarm.cancel_drag();
                self.save_window_rect(cx, ALARM_IN_CLIENT, None);
            }
        }
    }

    pub(super) fn any_user_window(&self, cx: &AsyncApp, include_pictures: bool) -> bool {
        use SurfaceKind::*;
        let overlays = &self.overlays;
        let qol = &self.qol.model;
        let attached = self.attached.is_some();
        let user_opened = |kind| match kind {
            Guide | StickyNote | Notice => false,
            MapTracker => overlays.map_tracker.is_some(),
            // 전경을 잃어도 펼친 노트가 가이드와 함께 돌아와야 한다.
            PobNotes => {
                attached
                    && self.settings.guide.enabled
                    && self.pob_notes.read_with(cx, |v, _| v.expanded())
                    && self
                        .model
                        .read_with(cx, |m, _| self.app_state.guide_visible(&m.session))
            }
            Acquire => overlays.acquire.is_some(),
            GemLinks => overlays.gem_links.is_some(),
            Essence => overlays.essence_table.is_some(),
            Layout => include_pictures && overlays.guide_hint.displayed(),
            Search => self.menu_state.open.is_some(),
            QuickNote => attached && qol.read_with(cx, |q, _| q.has_quick_draft()),
            Calibration => self.calibration.phase.editor_id().is_some(),
            MenuWidget => overlays.menu_widget.is_some(),
            ItemMenu => overlays.item_menu.is_some(),
            GemCut => overlays.gem_cut.is_some(),
            MapInfo => overlays.map_info.is_some(),
            Alarm => overlays.alarm.is_some(),
            Stash => self.stash_settings_tab().is_some(),
            GuideSelect => self.slots.borrow().is_open(),
            CheatSheet => overlays.cheatsheet.is_some(),
            Anoints => overlays.anoints.is_some(),
        };
        self.settings_door.open.is_some()
            || (attached && self.app_state.debug_open)
            || overlays.tree.displayed()
            || self.rune_ninja.is_open()
            || SurfaceKind::ALL.into_iter().any(user_opened)
    }

    pub(super) fn guide_fade(&mut self, cx: &AsyncApp, now: Instant) -> (bool, Option<Instant>) {
        let fade_timeout = if self.settings.guide.enabled
            && self.attached.is_some()
            && self.app_state.saved.value.guide_open
        {
            self.settings_store.read_with(cx, |settings, _| {
                let guide = &settings.live().guide;
                (guide.guide_fade_seconds != 0)
                    .then(|| Duration::from_secs(u64::from(guide.guide_fade_seconds)))
            })
        } else {
            None
        };
        let tab = self.overlays.hold_view.as_ref();
        // 퀵뷰나 전용 키로 띄운 그림은 보이는 가이드만 붙잡는다.
        let user_window_open = fade_timeout.is_some()
            && (self.shown.guide || tab.is_none())
            && self.any_user_window(cx, self.shown.guide);
        self.model.read_with(cx, |model, _| {
            let placement = self.windows.guide_placement;
            let hold = model.session.guide_paused()
                || model.session.guide_hidden_by_area()
                || user_window_open
                || self.guide_mover.dragging()
                || tab.is_some_and(|hold| hold.faded_guide)
                || (placement.is_none() && !model.debug.game_foreground);
            let (visible, next) = self.app_state.guide_fade.update(
                now,
                fade_timeout,
                &model.session,
                placement,
                hold,
            );
            (
                visible && self.app_state.guide_visible(&model.session),
                next,
            )
        })
    }

    async fn sync_lab_import_banner(&mut self, cx: &mut AsyncApp, foreground: bool) {
        use crate::ui::lab_import_banner::LabImportBannerWindow;

        let Some((current, stage)) = self.attached.as_ref().zip(self.lab.guide()) else {
            self.overlays.close_lab_import_banner(cx);
            return;
        };
        if foreground || current.in_foreground() {
            self.lab.clear_saved_guide();
            self.overlays.close_lab_import_banner(cx);
            return;
        }
        #[cfg(windows)]
        let active = exile_platform::diag::foreground_window();
        #[cfg(not(windows))]
        let active = None;
        let monitor = active
            .and_then(|hwnd| window::monitor_rect(hwnd).ok())
            .or_else(|| window::monitor_rect(current.game.hwnd).ok())
            .unwrap_or(current.rect);
        if let Some(banner) = &mut self.overlays.lab_import_banner {
            if !banner.sync(cx, monitor, stage) {
                self.overlays.close_lab_import_banner(cx);
            }
            return;
        }
        let tx = self.menu_tx.clone();
        match LabImportBannerWindow::open(
            cx,
            monitor,
            active.map_or(current.scale, game::dpi_scale),
            stage,
            || !current.in_foreground(),
            move |id| {
                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::DismissLabImportBanner(id)));
            },
        )
        .await
        {
            Ok(banner) => self.overlays.lab_import_banner = banner,
            Err(error) => log::warn!("미궁 가져오기 안내를 열지 못했습니다: {error:#}"),
        }
    }

    pub(super) async fn sync_panels(
        &mut self,
        cx: &mut AsyncApp,
        prev_select_size: (u32, u32),
        prev_guide_size: PhysicalSize,
        prev_debug_height: u32,
        guide_client_changed: bool,
    ) -> (Option<Instant>, bool) {
        self.sync_hold_view(cx);
        let old_quick_note = std::mem::take(&mut self.windows.quick_note);
        let (has_pins, rows, quick_note) = self.qol.model.read_with(cx, |data, _| {
            (
                data.notes.has_pinned_tab(),
                data.pinned_pages().iter().map(|tab| tab.rows()).sum(),
                data.quick_panel(),
            )
        });
        self.windows.notepad_rows = rows;
        self.windows.quick_note = quick_note;
        let (fade_visible, next_fade_check) = self.guide_fade(cx, Instant::now());
        let (foreground, active_slot, gem_pob_help_available) =
            self.model.read_with(cx, |model, _| {
                (
                    model.debug.game_foreground,
                    model.session.active_slot(),
                    model.session.gem_pob_help_available(),
                )
            });
        self.sync_lab_import_banner(cx, foreground).await;
        let mut held = crate::ui::widgets::KeyHolds::default();
        if foreground && let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            held.menu = hook.escape_pressed_at();
            if let Some(press) = self.overlays.omni_down
                && press.generation == self.foreground_epoch.current()
                && !press.debug_chord
            {
                held.omni = Some((
                    self.settings.hotkeys.omni,
                    press.at,
                    self.settings.timing.omni_long_press_ms,
                ));
            }
        }
        cx.update(|cx| held.publish(cx, tick_ms()));
        let desired = panel_visibility(PanelVisibilityInput {
            attached: self.attached.is_some(),
            foreground,
            guide_open: self.settings.guide.enabled && fade_visible,
            debug: self.app_state.debug_open,
            calibrating: self.calibration.phase.editor_id().is_some(),
            acquire_open: self.paste_state.popup.is_some()
                && self.attached.as_ref().is_some_and(|a| a.in_foreground()),
            menu_open: self.menu_state.open.is_some(),
            slots_open: self.slots.borrow().is_open(),
            has_pob_notes: self.windows.notes_size.is_some(),
            notepad_pinned: self.app_state.notepad_visible(
                &self.settings.qol,
                self.overlays
                    .hold_view
                    .as_ref()
                    .is_some_and(|hold| hold.notepad),
            ) && has_pins
                && self
                    .attached
                    .as_ref()
                    .is_some_and(|current| current.in_foreground()),
            quick_note: Feature::Notepad.is_on(&self.settings)
                && self.windows.quick_note != QuickPanel::Hidden,
        });
        let acquire_raised = self.place_acquire(cx, desired.acquire, active_slot);
        if self.paste_state.popup.is_none() {
            self.close_acquire(cx);
        }
        if desired.pob_notes
            && let Some(current) = &self.attached
        {
            let guide = self.windows.rect(
                &self.app_state.saved.value,
                current.rect,
                Panel::Guide,
                true,
            );
            let limits = notes_limits(
                current.rect,
                guide,
                self.windows.font_sizes.of(OverlayKind::PobNotes),
            );
            self.pob_notes
                .update(cx, |view, cx| view.set_limits(limits, cx));
        }
        let previous = self.shown;
        let hwnds = self.windows.hwnds;
        let mut search_repositioned = false;
        let mut raise_notices;
        (self.shown, raise_notices) = desired.sync_fixed_windows(
            previous,
            |panel, was_shown| {
                let current = self
                    .attached
                    .as_ref()
                    .expect("visible panels require attachment");
                let rect = self.windows.rect(
                    &self.app_state.saved.value,
                    current.rect,
                    panel,
                    desired.guide,
                );
                if panel == Panel::Notepad && (rect.width == 0 || rect.height == 0) {
                    return false;
                }
                if was_shown {
                    let moved = match panel {
                        Panel::Guide => {
                            guide_client_changed || prev_guide_size != self.windows.guide_size
                        }
                        Panel::Debug => {
                            guide_client_changed || prev_debug_height != self.windows.debug_height
                        }
                        Panel::Calibrate => guide_client_changed,
                        Panel::GuideSelect => {
                            guide_client_changed || prev_select_size != self.windows.select_size
                        }
                        Panel::QuickNote => {
                            guide_client_changed || old_quick_note != self.windows.quick_note
                        }
                        // 메모 높이는 창이 놓인 모니터의 배율을 따르므로 옮긴 뒤 다시 맞춘다.
                        Panel::Search | Panel::Notepad | Panel::PobNotes => {
                            window::outer_rect(hwnds[panel]) != Some(rect)
                        }
                    };
                    let placed = !moved || self.windows.place_panel(panel, rect);
                    if panel == Panel::Search {
                        search_repositioned = moved && placed;
                    }
                    return placed;
                }
                if panel == Panel::GuideSelect {
                    let _ = self.windows.picker.update(cx, |view, cx| {
                        view.reset_scroll();
                        cx.notify();
                    });
                }
                self.windows
                    .show_panel(panel, rect, || current.in_foreground())
            },
            |panel| window::hide(hwnds[panel]),
        );
        self.shown.acquire = self
            .overlays
            .acquire
            .as_ref()
            .is_some_and(AcquireWindow::visible);
        raise_notices |= acquire_raised;

        if let Some(current) = &self.attached
            && let Some(alarm) = self.overlays.alarm.as_mut()
        {
            raise_notices |= alarm.place(
                current.rect,
                saved_in_client(&self.app_state.saved.value, ALARM_IN_CLIENT, current.rect),
                self.windows.font_sizes.of(OverlayKind::Notepad),
                || current.in_foreground(),
            );
        }
        let mut item_menu_waiting = self.arm_search_dismissal(desired.search, search_repositioned);
        let placed = self.place_info_popups(cx, foreground);
        raise_notices |= placed.raised;
        item_menu_waiting |= placed.waiting;
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_ref()) {
            let hold_ms = self
                .settings_door
                .open
                .as_ref()
                .and_then(|(_, open)| {
                    open.handle()
                        .read_with(cx, |view, _| view.guide_hint_hold_ms())
                        .ok()
                })
                .filter(|ms| exile_core::settings::LONG_PRESS_MS_RANGE.contains(ms))
                .unwrap_or_else(|| {
                    self.settings_store
                        .read_with(cx, |settings, _| settings.running_guide_hint_hold_ms())
                });
            hook.set_guide_hint_hold_ms(hold_ms);
        }
        let placed = self.place_menus(cx, foreground);
        raise_notices |= placed.raised;
        item_menu_waiting |= placed.waiting;
        raise_notices |= self.sync_guide_hint(cx, previous.guide).await;
        self.publish_empty_holds(cx);
        let notice_target = self
            .attached
            .as_ref()
            .filter(|_| foreground)
            .map(|current| (current.rect, current.scale, current.game.pid));
        self.windows
            .notices
            .sync(
                cx,
                notice_target,
                gem_pob_help_available,
                self.windows.font_sizes.of(OverlayKind::Notices),
                raise_notices,
                &self.notices.on_choice,
            )
            .await;
        self.qol.model.update(cx, |model, _| {
            super::qol::acknowledge_shown_alarms(model, &self.windows.notices);
        });
        self.publish_scene(cx);
        (next_fade_check, item_menu_waiting)
    }

    pub(super) fn publish_scene(&self, cx: &AsyncApp) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_ref()) else {
            return;
        };
        hook.set_scene(Arc::new(self.scene(cx)));
    }

    pub(super) fn scene(&self, cx: &AsyncApp) -> Scene {
        shown_scene(
            &self.windows.hwnds,
            &self.windows.notices,
            |surface| {
                self.qol.model.read_with(cx, |data, _| {
                    surface.id = data.note_wheel_id(surface.id);
                    data.pinned_pages()
                        .iter()
                        .map(|tab| (tab.rows(), tab.pages > 1))
                        .collect()
                })
            },
            self.windows.font_sizes.of(OverlayKind::Notepad),
            &self.overlays,
            &self.stash,
            |surface| {
                // 고정 창은 HWND를 숨기지 않고 다른 회차를 열 수 있다.
                if surface.id.kind == SurfaceKind::GuideSelect {
                    if let Some(id) = self.slots.borrow().open_id() {
                        surface.id.opening = id;
                    } else {
                        surface.escape = Escape::Never;
                    }
                } else if surface.id.kind == SurfaceKind::Search {
                    if let Some(id) = self.menu_state.search_opening() {
                        surface.id.opening = id;
                    } else {
                        surface.escape = Escape::Never;
                    }
                } else if surface.id.kind == SurfaceKind::PobNotes
                    && !self.pob_notes.read_with(cx, |view, _| view.expanded())
                {
                    surface.wheel = Wheel::Covers;
                } else if surface.id.kind == SurfaceKind::QuickNote {
                    surface.text = self
                        .qol
                        .model
                        .read_with(cx, |data, _| data.quick_draft_id())
                        .map(TextTarget::QuickNote);
                }
            },
        )
    }

    fn place_acquire(&mut self, cx: &mut AsyncApp, show: bool, active_slot: u8) -> bool {
        if !show {
            self.hide_acquire(cx);
            return false;
        }
        let Some(popup) = &mut self.overlays.acquire else {
            return false;
        };
        let current = self.attached.as_ref().expect("visible purchase");
        let placed = popup.place(
            cx,
            current.rect,
            current.hook.as_deref(),
            PopupPosition {
                saved: &mut self.app_state.saved,
                file: &self.app_file,
                queue: &self.saves.queue,
                active_slot,
                latest: &mut self.saves.placement_save,
            },
            || current.in_foreground(),
        );
        self.finish_acquire_placement(cx, placed)
    }

    fn finish_acquire_placement(
        &mut self,
        cx: &mut AsyncApp,
        placed: anyhow::Result<Option<UnpublishedPurchase>>,
    ) -> bool {
        let raised = matches!(placed, Ok(Some(_)));
        let placed = placed.map_err(|error| {
            UiNotice::failure(
                "purchase-popup",
                "젬 획득 팝업을 요청한 위치에 배치하지 못했습니다",
                error,
            )
        });
        let acquired = placed.and_then(|shown| {
            let Some(shown) = shown.map(|shown| shown.publish(|| self.publish_scene(cx))) else {
                return Ok(());
            };
            self.model.update(cx, |model, cx| {
                if self.paste_state.popup_shown(&mut model.session, shown)? {
                    cx.notify();
                }
                Ok(())
            })
        });
        if let Err(error) = acquired {
            self.windows.notices.push(error);
            self.paste_state.popup = None;
        }
        raised
    }

    fn arm_search_dismissal(&mut self, requested: bool, repositioned: bool) -> bool {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            self.menu_state.disarm_search_dismissal();
            return false;
        };
        let rect = self.windows.menu_rect;
        if repositioned && let Some((id, true)) = self.menu_state.search_dismissal() {
            hook.update_item_menu_rect(id, rect);
        }
        self.menu_state.sync_search_dismissal(
            requested,
            self.shown.search,
            |id| hook.item_menu_mouse_prepared(id),
            |id, active| {
                if active {
                    hook.activate_item_menu(id, rect);
                } else {
                    hook.deactivate_item_menu(id);
                }
            },
        )
    }

    /// 게임 옆에 띄워 두고 보는 창들을 놓는다. 게임이 앞에 없으면 닫는다.
    fn place_info_popups(&mut self, cx: &mut AsyncApp, foreground: bool) -> Placed {
        let mut raise_notices = false;
        let mut item_menu_waiting = false;
        if let Some(current) = self
            .attached
            .as_ref()
            .filter(|a| foreground && a.in_foreground())
        {
            if let Some((popup, _)) = &mut self.overlays.map_info {
                match popup.place(cx, current.rect, || current.in_foreground()) {
                    MapInfoPlacement::Waiting => item_menu_waiting = true,
                    MapInfoPlacement::Shown => raise_notices = true,
                    MapInfoPlacement::Unchanged => {}
                }
            }
            let quick_note = self.shown.quick_note
                && self
                    .qol
                    .model
                    .read_with(cx, |qol, _| qol.quick_draft_id().is_some());
            if let Some(popup) = self.overlays.anoints.as_mut() {
                raise_notices |= popup.place(
                    cx,
                    current.hook.as_ref().map(|hook| hook.mode()),
                    quick_note,
                    current.rect,
                    self.windows.font_sizes.of(OverlayKind::Anoints),
                    || current.in_foreground(),
                );
            }
            if let Some(popup) = self.overlays.cheatsheet.as_mut() {
                popup.sync_input(cx, current.hook.as_deref(), quick_note);
                raise_notices |= popup.place(
                    current.rect,
                    saved_in_client(
                        &self.app_state.saved.value,
                        CHEATSHEET_IN_CLIENT,
                        current.rect,
                    ),
                    self.windows.font_sizes.of(OverlayKind::CheatSheet),
                    || current.in_foreground(),
                );
            }
        } else {
            self.overlays.close_map_info(cx);
            self.close_cheatsheet(cx);
            self.close_anoints(cx);
        }
        if let Some(popup) = self.overlays.map_tracker.as_mut() {
            if let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) {
                raise_notices |= popup.place(
                    cx,
                    current.rect,
                    self.windows.font_sizes.of(OverlayKind::MapTracker),
                    || current.in_foreground(),
                );
            } else {
                self.close_map_tracker(cx);
            }
        }
        let show_gems = foreground
            && self
                .model
                .read_with(cx, |model, _| model.session.can_use_slot_for_omni());
        if let Some(popup) = &mut self.overlays.gem_links {
            if let Some(current) = self
                .attached
                .as_ref()
                .filter(|a| show_gems && a.in_foreground())
            {
                raise_notices |= popup.place(cx, current.rect, || current.in_foreground());
            }
            if !self
                .attached
                .as_ref()
                .is_some_and(|a| show_gems && a.in_foreground())
            {
                self.overlays
                    .gem_links
                    .take()
                    .expect("열린 젬 링크 창")
                    .close(cx);
            }
        }
        if let Some(popup) = &mut self.overlays.gem_cut {
            let current = self.attached.as_ref().filter(|current| {
                show_gems
                    && self.foreground_epoch.accepts(popup.generation)
                    && current.in_foreground()
            });
            if let Some(current) = current {
                raise_notices |= popup.place(current.rect, || current.in_foreground());
            } else if let Some(popup) = self.overlays.gem_cut.take() {
                popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
            }
        }
        Placed {
            raised: raise_notices,
            waiting: item_menu_waiting,
        }
    }

    /// 한 번 고르고 닫는 메뉴와 패시브 트리를 놓는다. 게임이 앞에 없으면 닫는다.
    fn place_menus(&mut self, cx: &mut AsyncApp, foreground: bool) -> Placed {
        let mut raise_notices = false;
        let mut item_menu_waiting = false;
        if self.overlays.essence_table.is_some()
            && !self
                .attached
                .as_ref()
                .is_some_and(|a| foreground && a.in_foreground())
        {
            self.overlays.close_essence_table(cx);
        }
        if let Some(popup) = &mut self.overlays.item_menu {
            let placement = self
                .attached
                .as_ref()
                .filter(|a| {
                    foreground
                        && self.foreground_epoch.accepts(popup.generation)
                        && a.in_foreground()
                })
                .map_or(ItemMenuPlacement::Close, |a| popup.place(cx, a));
            match placement {
                ItemMenuPlacement::Shown => raise_notices = true,
                ItemMenuPlacement::Waiting => item_menu_waiting = true,
                ItemMenuPlacement::Unchanged => {}
                ItemMenuPlacement::Close => self
                    .overlays
                    .item_menu
                    .take()
                    .expect("열린 아이템 링크")
                    .close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref())),
            }
        }
        if let Some(popup) = &mut self.overlays.menu_widget {
            let placement = self
                .attached
                .as_ref()
                .filter(|current| {
                    foreground
                        && self.foreground_epoch.accepts(popup.generation)
                        && current.in_foreground()
                })
                .map_or(ItemMenuPlacement::Close, |current| popup.place(cx, current));
            match placement {
                ItemMenuPlacement::Shown => raise_notices = true,
                ItemMenuPlacement::Close => self
                    .overlays
                    .menu_widget
                    .take()
                    .expect("열린 퀵메뉴")
                    .close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref())),
                ItemMenuPlacement::Waiting | ItemMenuPlacement::Unchanged => {}
            }
        }
        if self.overlays.tree.active() {
            let font_size = self
                .settings_store
                .read_with(cx, |s, _| s.live().ui.font_size);
            if let Some(shown) = self
                .attached
                .as_ref()
                .filter(|a| {
                    foreground
                        && (!self.overlays.tree.displayed()
                            || a.hook.as_ref().is_some_and(|h| h.mode() == Mode::Tree))
                })
                .and_then(|a| {
                    a.tree_target(
                        &self.app_state.saved.value,
                        font_size,
                        self.foreground_epoch.current(),
                    )
                })
                .and_then(|target| {
                    self.overlays
                        .tree
                        .sync(cx, &target)
                        .inspect_err(|error| log::warn!("{error}"))
                        .ok()
                })
            {
                raise_notices |= shown;
            } else {
                self.overlays
                    .tree
                    .close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
            }
        }
        Placed {
            raised: raise_notices,
            waiting: item_menu_waiting,
        }
    }

    pub(super) fn poll_debug_stats(&mut self, cx: &mut AsyncApp, now: Instant) {
        if self.app_state.debug_open && now >= self.schedule.next_stats {
            self.schedule.next_stats = now + Duration::from_millis(500);
            if let Some(current) = &self.attached
                && let Some(hook) = &current.hook
            {
                self.model.update(cx, |model, cx| {
                    model.debug.stats = Some(hook.stats());
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn next_wait_delay(
        &self,
        next_fade_check: Option<Instant>,
        item_menu_waiting: bool,
    ) -> Duration {
        let deadline = if self.attached.is_some() {
            Some(self.schedule.next_check)
        } else {
            (!self.health.hook_reconnect_blocked).then_some(self.schedule.next_search)
        };
        let mut delay = Duration::from_millis(100);
        if let Some(deadline) = deadline {
            delay = delay.min(deadline.saturating_duration_since(Instant::now()));
        }
        if item_menu_waiting
            || self.overlays.menu_widget.is_some()
            || self
                .overlays
                .cheatsheet
                .as_ref()
                .is_some_and(CheatSheetWindow::dragging)
            || self
                .overlays
                .acquire
                .as_ref()
                .is_some_and(AcquireWindow::dragging)
        {
            delay = delay.min(Duration::from_millis(12));
        }
        let movers = [&self.guide_mover, &self.notepad_mover]
            .into_iter()
            .chain(self.overlays.alarm.as_ref().map(AlarmWindow::mover));
        if movers.clone().any(WindowMover::dragging) {
            delay = delay.min(Duration::from_millis(12));
        } else if movers.clone().any(WindowMover::wants_fast_poll) {
            delay = delay.min(Duration::from_millis(30));
        }
        if let Some(drag_delay) = self.overlays.tree.drag_delay() {
            delay = delay.min(drag_delay);
        }
        if self.app_state.debug_open && self.attached.is_some() {
            delay = delay.min(
                self.schedule
                    .next_stats
                    .saturating_duration_since(Instant::now()),
            );
        }
        if let Some(deadline) = self.windows.notices.deadline() {
            delay = delay.min(deadline.saturating_duration_since(Instant::now()));
        }
        if let Some(deadline) = next_fade_check {
            delay = delay.min(deadline.saturating_duration_since(Instant::now()));
        }
        if hook_inbox_drained(self.attached.as_ref().and_then(|a| a.hook_rx.as_ref()))
            && let Some(remaining) = self.menu_state.omni_delay(
                self.foreground_epoch.current(),
                tick_ms(),
                self.settings.timing.omni_long_press_ms,
            )
        {
            delay = delay.min(Duration::from_millis(u64::from(remaining)));
        }
        delay
    }
}

/// 지금 보이는 모든 창. `note_rows`는 고정 메모마다 (제목 포함 줄 수, 페이지가 여럿인지)다.
fn shown_scene(
    hwnds: &PanelMap<Hwnd>,
    notices: &crate::ui::toast::NoticeWindows,
    note_rows: impl Fn(&mut Surface) -> Vec<(usize, bool)>,
    note_font: u8,
    overlays: &TransientOverlays,
    stash: &StashState,
    fixed_keys: impl Fn(&mut Surface),
) -> Scene {
    let mut surfaces = Vec::new();
    for &hwnd in hwnds.values() {
        let Some(mut surface) = window::surface(hwnd) else {
            continue;
        };
        if surface.id.kind == SurfaceKind::StickyNote {
            let scale = game::dpi_scale(hwnd);
            let rows = note_rows(&mut surface);
            surfaces.extend(note_surfaces(surface, &rows, note_font, scale));
        } else {
            fixed_keys(&mut surface);
            surfaces.push(surface);
        }
    }
    overlays.surfaces(&mut surfaces);
    surfaces.extend(notices.surfaces());
    stash.surfaces(&mut surfaces);
    Scene::new(surfaces)
}

fn note_surfaces(
    panel: Surface,
    rows: &[(usize, bool)],
    font: u8,
    scale: f32,
) -> impl Iterator<Item = Surface> + use<> {
    notepad_page_rects(panel.rect, rows, font, scale)
        .into_iter()
        .enumerate()
        .filter(|(_, rect)| rect.height != 0)
        .map(move |(index, rect)| Surface {
            rect,
            wheel: Wheel::Note { index },
            interactive: false,
            ..panel
        })
        .chain(panel.interactive.then_some(panel))
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/pinned_notes.rs"]
mod race_stress;

#[cfg(windows)]
#[test]
fn acquire_raises_notices_on_successful_retry_and_reshow_only() {
    use super::user_window_tests::coordinator;
    use crate::{
        app::tests::{reconnect_session, slot_with_gem_to_buy},
        omni::ShownPurchase,
        paste::PasteOutcome,
    };
    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    let id = c.model.update(&mut app, |model, _| {
        model.session = reconnect_session(slot_with_gem_to_buy("1_2_town"));
        let id = c.paste_state.purchase(&model.session).unwrap().id;
        let outcome = PasteOutcome::Done { id, restored: true };
        let _ = c.paste_state.complete(outcome, &model.session, true);
        id
    });
    let present = |success| ShownPurchase::present(id, || true, |_| success).map(Into::into);
    assert!(!c.finish_acquire_placement(&mut cx, Ok(present(false))));
    assert!(
        c.model
            .read_with(&cx, |m, _| m.session.active_state().acquired.is_empty())
    );
    assert!(c.finish_acquire_placement(&mut cx, Ok(present(true))));
    assert!(
        c.model
            .read_with(&cx, |m, _| !m.session.active_state().acquired.is_empty())
    );
    assert!(!c.finish_acquire_placement(&mut cx, Ok(None)));
    assert!(c.finish_acquire_placement(&mut cx, Ok(present(true))));
}

#[test]
fn single_page_note_drag_ends_purchase_wheel() {
    use exile_core::input::scene::{SurfaceId, SurfaceKind::*};
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 300,
        height: 100,
    };
    let popup = Surface::new(
        SurfaceId {
            kind: Acquire,
            opening: 1,
        },
        rect,
        1,
        true,
    );
    for interactive in [false, true] {
        let panel = Surface::new(
            SurfaceId {
                kind: StickyNote,
                opening: 2,
            },
            rect,
            2,
            interactive,
        );
        let mut surfaces = vec![popup];
        surfaces.extend(note_surfaces(panel, &[(3, false)], 14, 1.));
        let scene = Scene::new(surfaces);
        assert_eq!(scene.acquire_passes(rect.center(), true), !interactive);
        assert!(scene.needs_mouse());
    }
}

#[test]
fn front_windows_keep_wheel_over_paged_note() {
    use exile_core::input::scene::{SurfaceId, SurfaceKind::*, WheelTo};
    let rect = PhysicalRect {
        x: -310,
        y: 20,
        width: 200,
        height: 100,
    };
    let panel = Surface::new(
        SurfaceId {
            kind: StickyNote,
            opening: 1,
        },
        rect,
        1,
        false,
    );
    let note = note_surfaces(panel, &[(4, true)], 14, 1.25).next().unwrap();
    let at = note.rect.center();
    let turn = WheelTo::Note {
        id: panel.id,
        index: 0,
    };
    assert_eq!(Scene::new(vec![note]).wheel(at), turn);
    let leaks = [
        CheatSheet,
        ItemMenu,
        MapInfo,
        Anoints,
        Alarm,
        GuideSelect,
        Search,
    ]
    .into_iter()
    .filter(|&kind| {
        let front = Surface::new(SurfaceId { kind, opening: 2 }, rect, 2, true);
        let raised_note = Surface { raised: 3, ..note };
        assert_eq!(Scene::new(vec![front, raised_note]).wheel(at), turn);
        Scene::new(vec![front, note]).wheel(at) != WheelTo::Pass
    })
    .collect::<Vec<_>>();
    assert_eq!(leaks, vec![]);
}

#[cfg(windows)]
#[test]
fn cheatsheet_restores_a_release_between_polls_after_reopening() {
    use super::user_window_tests::coordinator;
    use crate::overlay::TestHwnd;
    use exile_platform::hook::PrimaryPress;

    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    let client = PhysicalRect {
        x: 40,
        y: 30,
        width: 1200,
        height: 800,
    };
    let open = |app: &mut gpui::TestAppContext, c: &mut Coordinator, client| {
        let native = TestHwnd::hidden();
        window::adopt(
            native.hwnd(),
            WindowMode::Passive,
            Some(SurfaceKind::CheatSheet),
        )
        .unwrap();
        let mut sheet = CheatSheetWindow::test_open(app, native.hwnd());
        let saved = saved_in_client(&c.app_state.saved.value, CHEATSHEET_IN_CLIENT, client);
        assert!(sheet.place(client, saved, 14, || true));
        c.overlays.cheatsheet = Some(sheet);
        native
    };
    let first = open(&mut app, &mut c, client);
    let initial = window::outer_rect(first.hwnd()).unwrap();
    let press = PrimaryPress {
        point: PhysicalPoint {
            x: initial.x + 20,
            y: initial.y + 10,
        },
        time: 1,
    };
    c.overlays.cheatsheet.as_mut().unwrap().start_drag(press);
    let mut buttons = PrimaryButtons::default();
    buttons.held = Some(press);
    buttons.release(PhysicalPoint {
        x: client.x + 120,
        y: client.y + 60,
    });
    c.close_cheatsheet_at(&mut cx, Some((client, buttons)));

    let moved = PhysicalRect {
        x: 100,
        y: 80,
        ..client
    };
    let mut current = open(&mut app, &mut c, moved);
    let restored = window::outer_rect(current.hwnd()).unwrap();
    assert_eq!((restored.x, restored.y), (moved.x + 100, moved.y + 50));

    let press = PrimaryPress {
        point: restored.center(),
        time: 2,
    };
    let drop = PhysicalPoint {
        x: press.point.x + 25,
        ..press.point
    };
    for cancelled in [false, true] {
        c.overlays.cheatsheet.as_mut().unwrap().start_drag(press);
        buttons.held = Some(press);
        c.poll_movers_at(&mut cx, Some(moved), Some(drop), buttons);
        if cancelled {
            buttons = PrimaryButtons::default();
        }
        c.close_cheatsheet_at(&mut cx, Some((moved, buttons)));
        current = open(&mut app, &mut c, moved);
        assert_eq!(window::outer_rect(current.hwnd()).unwrap(), restored);
    }

    for time in [3, 4] {
        let press = PrimaryPress { time, ..press };
        c.overlays.cheatsheet.as_mut().unwrap().start_drag(press);
        buttons.held = Some(press);
        buttons.release(drop);
    }
    c.close_cheatsheet_at(&mut cx, Some((moved, buttons)));
    current = open(&mut app, &mut c, moved);
    assert_eq!(
        window::outer_rect(current.hwnd()).unwrap().x,
        restored.x + 50
    );

    let press = PrimaryPress { time: 5, ..press };
    c.overlays.cheatsheet.as_mut().unwrap().start_drag(press);
    buttons.held = Some(press);
    buttons.release(drop);
    c.poll_movers_at(&mut cx, Some(moved), Some(press.point), buttons);
    c.close_cheatsheet(&mut cx);
    current = open(&mut app, &mut c, moved);
    assert_eq!(
        window::outer_rect(current.hwnd()).unwrap().x,
        restored.x + 75
    );
    c.close_cheatsheet(&mut cx);
}

#[cfg(windows)]
#[test]
fn resetting_the_guide_clears_both_position_keys_and_keeps_unrelated_saves() {
    use crate::app::windows::GUIDE_ON_SCREEN;
    let mut app = gpui::TestAppContext::single();
    let mut c = super::user_window_tests::coordinator(&mut app);
    let cx = app.to_async();
    let rect = c.windows.guide_placement.unwrap();
    for (legacy, current) in [(false, false), (true, false), (false, true), (true, true)] {
        let rects = &mut c.app_state.saved.value.window_rects;
        if legacy {
            rects.insert(GUIDE_ON_SCREEN.into(), rect.into());
        }
        if current {
            rects.insert(GUIDE_IN_CLIENT.into(), rect.into());
        }
        rects.insert(NOTEPAD_IN_CLIENT.into(), rect.into());
        assert_eq!(
            c.guide_handle(&cx, HandleEvent::ResetPosition),
            legacy || current
        );
        let rects = &c.app_state.saved.value.window_rects;
        assert!(!rects.contains_key(GUIDE_ON_SCREEN));
        assert!(!rects.contains_key(GUIDE_IN_CLIENT));
        assert!(rects.contains_key(NOTEPAD_IN_CLIENT));
        c.saves.placement_save = Some(7);
        assert!(!c.guide_handle(&cx, HandleEvent::ResetPosition));
        assert_eq!(c.saves.placement_save, Some(7));
    }
    c.windows.guide_preview = Some(rect);
    assert!(c.guide_handle(&cx, HandleEvent::ResetPosition));
}

#[cfg(windows)]
#[test]
fn losing_focus_keeps_completed_moves_but_cancels_the_held_press() {
    use super::user_window_tests::coordinator;
    use exile_platform::hook::PrimaryPress;

    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let client = PhysicalRect {
        x: -1200,
        y: 30,
        width: 1200,
        height: 800,
    };
    let rect = PhysicalRect {
        x: -1100,
        y: 80,
        width: 320,
        height: 200,
    };
    c.guide_mover = WindowMover::always_clickable(Rc::default());
    c.windows.guide_placement = Some(rect);
    c.shown.guide = true;
    let mut buttons = PrimaryButtons::default();
    for time in 1..=3 {
        let press = PrimaryPress {
            point: rect.center(),
            time,
        };
        c.guide_mover.start(press, Some(rect));
        buttons.held = Some(press);
        if time < 3 {
            buttons.release(PhysicalPoint {
                x: press.point.x + 20,
                ..press.point
            });
        }
    }
    assert!(c.finish_movers_at(&mut app.to_async(), client, buttons));
    assert!(!c.guide_mover.dragging());
    let saved = saved_in_client(&c.app_state.saved.value, GUIDE_IN_CLIENT, client).unwrap();
    assert_eq!(
        saved,
        PhysicalRect {
            x: rect.x + 40,
            ..rect
        }
    );
}

#[cfg(windows)]
#[test]
fn covering_the_timer_with_a_note_cancels_the_hold() {
    use super::user_window_tests::{attached, coordinator};
    use crate::{overlay::TestHwnd, ui::drag_handle::HitAreas};
    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    c.attached = Some(attached());
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 400,
        height: 300,
    };
    let (guide, note) = (TestHwnd::hidden(), TestHwnd::hidden());
    c.windows.hwnds = PanelMap::new(|panel| match panel {
        Panel::Guide => guide.hwnd(),
        Panel::Notepad => note.hwnd(),
        Panel::Debug
        | Panel::Search
        | Panel::Calibrate
        | Panel::GuideSelect
        | Panel::PobNotes
        | Panel::QuickNote => Hwnd(0),
    });
    for (hwnd, kind) in [
        (guide.hwnd(), SurfaceKind::Guide),
        (note.hwnd(), SurfaceKind::StickyNote),
    ] {
        window::adopt(hwnd, WindowMode::Passive, Some(kind)).unwrap();
        window::place_now(hwnd, rect).unwrap();
    }
    let areas = Rc::new(HitAreas::default());
    areas.timer.set(Some(rect));
    c.guide_mover = WindowMover::new(areas.clone());
    c.windows.guide_placement = Some(rect);
    c.shown.guide = true;
    window::try_show(guide.hwnd()).unwrap();
    let buttons = PrimaryButtons::default();
    c.poll_movers_at(&mut cx, Some(rect), Some(rect.center()), buttons);
    c.shown.notepad = true;
    window::try_show(note.hwnd()).unwrap();
    for _ in 0..2 {
        c.poll_movers_at(&mut cx, Some(rect), Some(rect.center()), buttons);
        assert_eq!(areas.timer_exits.get(), 1);
    }
    window::try_show(guide.hwnd()).unwrap();
    c.poll_movers_at(&mut cx, Some(rect), Some(rect.center()), buttons);
    c.poll_movers_at(&mut cx, Some(rect), None, buttons);
    assert_eq!(areas.timer_exits.get(), 2);
}

#[cfg(windows)]
#[test]
fn opening_hiding_and_closing_a_real_window_moves_the_wheel() {
    use crate::{
        overlay::TestHwnd, ui::gem_cut::tests::native_cut_window, ui::tree_view::TreeOverlay,
    };
    use exile_core::{game::Game, input::scene::WheelTo};

    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1000,
        height: 700,
    };
    let (note, native_cut) = (TestHwnd::hidden(), TestHwnd::hidden());
    let hwnds = PanelMap::new(|panel| match panel {
        Panel::Notepad => note.hwnd(),
        Panel::Guide
        | Panel::Debug
        | Panel::Search
        | Panel::Calibrate
        | Panel::GuideSelect
        | Panel::PobNotes
        | Panel::QuickNote => Hwnd(0),
    });
    let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
    let stash = StashState::new(Game::Poe1);
    let wheel = |overlays: &TransientOverlays, at| match shown_scene(
        &hwnds,
        &Default::default(),
        |_| vec![(100, true)],
        14,
        overlays,
        &stash,
        |_| {},
    )
    .wheel(at)
    {
        WheelTo::Note { index, .. } => Some(index),
        WheelTo::Pass => None,
        WheelTo::Sets(id) => panic!("{id:?}"),
    };
    let bare = client.center();
    assert_eq!(wheel(&overlays, bare), None, "메모가 아직 숨어 있다");
    window::adopt(
        note.hwnd(),
        WindowMode::Passive,
        Some(SurfaceKind::StickyNote),
    )
    .unwrap();
    window::place_now(note.hwnd(), client).unwrap();
    window::try_show(note.hwnd()).unwrap();
    assert_eq!(wheel(&overlays, bare), Some(0));

    let (app, mut cut) = native_cut_window(native_cut.hwnd());
    assert!(cut.place(client, || true));
    let first = cut.surface().unwrap();
    let covered = first.rect.center();
    overlays.gem_cut = Some(cut);
    let keys = |overlays: &TransientOverlays| {
        let mut surfaces = Vec::new();
        overlays.surfaces(&mut surfaces);
        Scene::new(surfaces)
    };
    assert_eq!(keys(&overlays).escape(false), Some(first.id));
    assert_eq!(wheel(&overlays, covered), None, "앞의 세공 창이 받는다");
    assert_eq!(wheel(&overlays, bare), Some(0), "드러난 메모는 넘어간다");

    let cut = overlays.gem_cut.as_mut().unwrap();
    cut.alt_held = true;
    cut.place(client, || true);
    assert_eq!(wheel(&overlays, covered), Some(0), "Alt로 숨긴 창");
    assert_eq!(keys(&overlays).escape(false), None);
    let cut = overlays.gem_cut.as_mut().unwrap();
    assert!(cut.place(client, || true));
    assert_eq!(wheel(&overlays, covered), None, "다시 보인 창");
    assert!(!keys(&overlays).contains(first.id));
    assert_eq!(
        keys(&overlays).escape(false).unwrap().kind,
        SurfaceKind::GemCut
    );
    let cut = overlays.gem_cut.take().unwrap();
    cut.close(&mut app.to_async(), None);
    assert_eq!(wheel(&overlays, covered), Some(0), "닫힌 창");
    assert_eq!(keys(&overlays).escape(false), None);
}
