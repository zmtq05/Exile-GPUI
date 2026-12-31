use std::{cell::OnceCell, collections::HashSet, path::PathBuf, rc::Rc};

use exile_core::{
    input::{ActionKey, ActionPhase},
    layouts,
    map_tracker::{MapTracker, classify_area},
    settings::HoldViewSettings,
};
use gpui::{AsyncApp, Task, WindowId};

use super::{
    Coordinator, lab::in_lab, overlays::MapInfoOrigin, tray::map_tracker_hidden_for_pause,
};
use crate::session::Session;

fn in_mapping_area(session: &Session, tracker: &MapTracker) -> bool {
    session.last_area_for_omni().is_some_and(|area| {
        classify_area(
            session.game(),
            area,
            &session.pack().names,
            tracker.is_ticking(),
        )
        .is_mapping()
    })
}

/// `guide_hint` 키를 누르는 동안의 상태. 이 키로 연 창만 기억해 뗄 때 그 창만 닫는다.
/// 지도 정보 창은 [`MapInfoOrigin::Hold`]로 가른다.
pub(super) struct HoldView {
    generation: u64,
    /// 자동으로 숨은 가이드를 누르는 동안 다시 보인다.
    pub(super) faded_guide: bool,
    /// 숨긴 고정 메모를 누르는 동안만 보인다.
    pub(super) notepad: bool,
    alarm: Option<WindowId>,
    map_tracker: Option<WindowId>,
}

/// 배치도가 있는 지역. 데이터 팩은 실행 중에 바뀌지 않으므로 한 번만 읽는다.
pub(super) struct LayoutZones {
    zones: Rc<OnceCell<HashSet<String>>>,
    _task: Task<()>,
}

impl LayoutZones {
    pub(super) fn load(cx: &AsyncApp, dir: PathBuf) -> Self {
        let zones = Rc::new(OnceCell::new());
        let read = cx
            .background_executor()
            .spawn(async move { layouts::zones(&dir) });
        let loaded = Rc::clone(&zones);
        Self {
            zones,
            _task: cx.spawn(async move |_| {
                let _ = loaded.set(read.await);
            }),
        }
    }

    fn has_loaded_zone(&self, zone: &str) -> bool {
        self.zones.get().is_some() && self.contains(zone)
    }

    /// 아직 읽는 중이면 있다고 본다. 누른 키를 잠깐 막을 뿐 배치도를 놓치지 않는다.
    fn contains(&self, zone: &str) -> bool {
        self.zones
            .get()
            .is_none_or(|zones| zones.contains(&zone.to_ascii_lowercase()))
    }
}

impl Coordinator {
    pub(super) fn zone_layout_hint_enabled(&self, cx: &AsyncApp) -> bool {
        self.settings.hold_views().zone_layout
            && self.settings.hotkeys.guide_hint.is_some()
            && self
                .settings_store
                .read_with(cx, |s, _| s.live().guide.zone_layouts)
            && self.model.read_with(cx, |m, _| !m.session.guide_paused())
    }

    pub(super) fn zone_layout_hint_area_ready(&self, cx: &AsyncApp) -> bool {
        self.model.read_with(cx, |m, _| {
            let session = &m.session;
            !session.in_town()
                && session
                    .entered_area()
                    .is_some_and(|area| self.layout_zones.has_loaded_zone(area.as_str()))
        })
    }

    pub(super) async fn hold_view_key(
        &mut self,
        cx: &mut AsyncApp,
        phase: ActionPhase,
        generation: u64,
    ) {
        match phase {
            ActionPhase::Long => {
                self.note_key_used(cx, super::attachment::OnceNotice::QuickView);
                self.end_hold_view(cx);
                self.begin_hold_view(cx, generation).await;
            }
            ActionPhase::Release => self.end_hold_view(cx),
            ActionPhase::Press | ActionPhase::Pending | ActionPhase::Short => {}
        }
    }

    async fn begin_hold_view(&mut self, cx: &mut AsyncApp, generation: u64) {
        let views = self.ready_hold_views(cx);
        let mut hold = HoldView {
            generation,
            faded_guide: self.settings.hold_views().faded_guide,
            notepad: views.notepad,
            alarm: None,
            map_tracker: None,
        };
        if views.map_tracker {
            self.open_map_tracker(cx).await;
            hold.map_tracker = self.overlays.map_tracker.as_ref().map(|popup| popup.id());
        }
        if views.alarm {
            self.open_alarm(cx).await;
            hold.alarm = self.overlays.alarm.as_ref().map(|popup| popup.id());
        }
        if views.map_info {
            self.show_map_info(cx, MapInfoOrigin::Hold).await;
        }
        self.overlays.hold_view = Some(hold);
    }

    fn end_hold_view(&mut self, cx: &mut AsyncApp) {
        let Some(hold) = self.overlays.hold_view.take() else {
            return;
        };
        if let Some(id) = hold.alarm {
            self.close_alarm(cx, id);
        }
        if hold.map_tracker.is_some()
            && self.overlays.map_tracker.as_ref().map(|popup| popup.id()) == hold.map_tracker
        {
            self.close_map_tracker(cx);
        }
        if matches!(self.overlays.map_info, Some((_, MapInfoOrigin::Hold))) {
            self.overlays.close_map_info(cx);
        }
    }

    /// 전경을 잃거나 키 배정이 꺼지면 뗌이 오지 않으므로 여기서 끝낸다.
    pub(super) fn sync_hold_view(&mut self, cx: &mut AsyncApp) {
        let Some(hold) = &self.overlays.hold_view else {
            return;
        };
        let held = self.foreground_epoch.accepts(hold.generation)
            && ActionKey::GuideHint.enabled(&self.settings)
            && self
                .attached
                .as_ref()
                .is_some_and(|current| current.in_foreground());
        if !held {
            self.end_hold_view(cx);
        }
    }

    /// 켜 둔 창 가운데 지금 새로 띄울 것이 있는 창. 이미 보이는 창은 뺀다.
    fn ready_hold_views(&self, cx: &AsyncApp) -> HoldViewSettings {
        let hold_views = self.settings.hold_views();
        let layouts_on = self
            .settings_store
            .read_with(cx, |settings, _| settings.live().guide.zone_layouts);
        let (guide_hint, zone_layout, faded_guide, mapping, paused) =
            self.model.read_with(cx, |model, _| {
                let session = &model.session;
                let (guide_hint, zone_layout, faded_guide) =
                    if self.settings.guide.enabled && !session.guide_paused() {
                        let visible = self.app_state.guide_visible(session);
                        let faded = visible && !self.shown.guide;
                        let hint = visible
                            && (self.shown.guide || hold_views.faded_guide)
                            && session.displayed_hint().is_some();
                        let layout = session.area_for_layout().is_some_and(|area| {
                            (self.lab.enabled && in_lab(Some(area.as_str())))
                                || (layouts_on
                                    && !session.in_town()
                                    && self.layout_zones.contains(area.as_str()))
                        });
                        (hint, layout, faded)
                    } else {
                        (false, false, false)
                    };
                (
                    guide_hint,
                    zone_layout,
                    faded_guide,
                    in_mapping_area(session, &self.map.tracker),
                    session.log_paused(),
                )
            });
        let (pinned, alarms) = self.qol.model.read_with(cx, |model, _| {
            (
                model.notes.has_pinned_tab(),
                !model.clock.active().is_empty(),
            )
        });
        // 맵 미리보기로 읽던 창을 닫거나 휠 검색을 끊지 않는다.
        let reading = self.overlays.item_menu.is_some()
            || self.overlays.gem_links.is_some()
            || self.paste_state.pending_id().is_some()
            || self.paste_state.wheel.is_some()
            || self.menu_state.open.is_some();
        hold_views.and(HoldViewSettings {
            guide_hint,
            zone_layout,
            faded_guide,
            notepad: pinned && !self.app_state.saved.value.notepad_visible,
            alarm: alarms && self.overlays.alarm.is_none(),
            map_info: mapping
                && !reading
                && self.overlays.last_map_info.is_some()
                && self.overlays.map_info.is_none(),
            map_tracker: mapping
                && !self.map.tracker.is_empty()
                && self.overlays.map_tracker.is_none()
                && !map_tracker_hidden_for_pause(&self.settings.map_tracker, paused),
        })
    }

    /// 길게 눌러도 띄울 것이 없는 키를 훅에 알려, 다음 누름을 게임이 그대로 받게 한다.
    pub(super) fn publish_empty_holds(&self, cx: &AsyncApp) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            return;
        };
        let (hint, layout) = self.empty_holds(cx);
        hook.set_empty_holds(hint, layout);
    }

    /// 퀵뷰 키와 별도 배치도 키가 각각 비었는지.
    fn empty_holds(&self, cx: &AsyncApp) -> (bool, bool) {
        // 퀵뷰로 연 창은 이미 보이는 창이 된다. 별도 배치도 키는 지역을 따라간다.
        let hint = self.overlays.hold_view.is_some() || self.ready_hold_views(cx).any();
        (!hint, !self.layout_hold_available(cx))
    }

    /// 별도 지역 배치도 키로 띄울 배치도나 미궁 창이 있는지.
    fn layout_hold_available(&self, cx: &AsyncApp) -> bool {
        if !self.settings.guide.enabled {
            return false;
        }
        let layouts_on = self
            .settings_store
            .read_with(cx, |settings, _| settings.live().guide.zone_layouts);
        self.model.read_with(cx, |model, _| {
            let session = &model.session;
            if session.guide_paused() {
                return false;
            }
            session.area_for_layout().is_some_and(|area| {
                (self.lab.enabled && in_lab(Some(area.as_str())))
                    || (layouts_on
                        && !session.in_town()
                        && self.layout_zones.contains(area.as_str()))
            })
        })
    }
}

#[cfg(all(test, windows))]
mod hold_tests {
    use super::super::user_window_tests::coordinator;
    use super::*;
    use exile_core::log::LogEvent;

    fn enter(c: &mut Coordinator, cx: &mut AsyncApp, area: &str) {
        let event = LogEvent::AreaGenerated {
            area: area.into(),
            seed: Some(7),
            level: 33,
        };
        c.lab.on_log(&event);
        c.model
            .update(cx, |model, _| model.session.apply_log(&event, 0));
    }

    #[test]
    fn holding_tab_skips_map_preview_while_cycling_searches() {
        let mut app = gpui::TestAppContext::single();
        let mut c = coordinator(&mut app);
        let mut cx = app.to_async();
        enter(&mut c, &mut cx, "HideoutBaths");
        let report = crate::app::tests::map_report();
        c.overlays.last_map_info = Some((report, Default::default()));
        assert!(c.ready_hold_views(&cx).map_info);
        let request = c
            .paste_state
            .pick_generated("검색".into(), vec!["a".into(), "b".into()])
            .unwrap()
            .unwrap();
        assert!(c.paste_state.wheel.is_none());
        assert!(!c.ready_hold_views(&cx).map_info);
        c.paste_state.outcome(crate::paste::PasteOutcome::Done {
            id: request.id,
            restored: true,
        });
        assert!(c.paste_state.wheel.is_some());
        assert!(!c.ready_hold_views(&cx).map_info);
        c.paste_state.clear();
        assert!(c.ready_hold_views(&cx).map_info);
    }

    #[test]
    fn combined_hold_refreshes_separate_layout_on_area_change() {
        let mut app = gpui::TestAppContext::single();
        let mut c = coordinator(&mut app);
        let mut cx = app.to_async();
        c.lab.enabled = true;
        c.layout_zones.zones.set(HashSet::new()).unwrap();
        enter(&mut c, &mut cx, "Labyrinth_Airlock");
        assert!(!c.empty_holds(&cx).1);
        app.foreground_executor()
            .block_on(c.begin_hold_view(&mut cx, 1));
        enter(&mut c, &mut cx, "1_1_town");
        assert_eq!(c.empty_holds(&cx), (false, true));
        enter(&mut c, &mut cx, "Labyrinth_Airlock");
        assert_eq!(c.empty_holds(&cx), (false, false));
    }

    #[gpui::test]
    async fn resuming_log_requires_fresh_campaign_layout(app: &mut gpui::TestAppContext) {
        check_log_gap(app, "1_1_1").await;
    }

    #[gpui::test]
    async fn resuming_log_requires_fresh_lab_area_before_claiming_tab(
        app: &mut gpui::TestAppContext,
    ) {
        check_log_gap(app, "Labyrinth_Airlock").await;
    }

    async fn check_log_gap(app: &mut gpui::TestAppContext, area: &str) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        c.lab.enabled = true;
        std::sync::Arc::make_mut(&mut c.settings)
            .hold_view
            .zone_layout = true;
        c.layout_zones
            .zones
            .set(HashSet::from(["1_1_1".into()]))
            .unwrap();
        enter(&mut c, &mut cx, area);
        assert!(c.ready_hold_views(&cx).zone_layout && c.layout_hold_available(&cx));
        for _ in 0..2 {
            c.model.update(&mut cx, |model, _| {
                model.session.toggle_log_pause(c.schedule.next_check, None)
            });
            c.sync_log_pause(&mut cx).await;
        }
        assert!(!c.ready_hold_views(&cx).zone_layout && !c.layout_hold_available(&cx));
        assert_eq!(c.lab.area_seed(area), None);
        enter(&mut c, &mut cx, area);
        assert!(c.ready_hold_views(&cx).zone_layout && c.layout_hold_available(&cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfinished_map_does_not_claim_the_hold_key_in_campaign_areas() {
        use exile_core::log::LogEvent;
        use gpui::scheduler::{TestRuntime, TestSchedulerConfig};

        let mut session = crate::app::tests::empty_session();
        let mut tracker = MapTracker::for_game(session.game());
        tracker.set_track_side_areas(false);
        let now = TestRuntime::new(TestSchedulerConfig::with_seed(0))
            .scheduler()
            .background()
            .now();
        for (id, mapping) in [
            ("MapWorldsBeach", true),
            ("MapSideAreaTest", true),
            ("MapWorldsBeach", true),
            ("HideoutBaths", true),
            ("1_1_2", false),
        ] {
            let event = LogEvent::AreaGenerated {
                level: 80,
                area: id.into(),
                seed: Some(1),
            };
            tracker.on_log(&event, &session.pack().names, now, true, None, String::new);
            session.apply_log(&event, 0);
            assert!(tracker.has_active());
            assert_eq!(in_mapping_area(&session, &tracker), mapping, "{id}");
        }
    }

    #[test]
    fn layout_zones_claim_the_key_only_until_the_folder_is_read() {
        let app = gpui::TestAppContext::single();
        app.scheduler().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("1_1_2 1.jpg"), b"").unwrap();
        let zones = LayoutZones::load(&app.to_async(), dir.path().to_path_buf());
        assert!(zones.contains("MapWorldsStrand"));
        app.run_until_parked();
        assert!(zones.contains("1_1_2"));
        assert!(!zones.contains("MapWorldsStrand"));
    }
}
