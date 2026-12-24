use std::{cell::OnceCell, collections::HashSet, path::PathBuf, rc::Rc};

use exile_core::{
    input::{ActionKey, ActionPhase},
    layouts,
    map_tracker::classify_area,
    settings::HoldViewSettings,
};
use gpui::{AsyncApp, Task, WindowId};

use super::{
    Coordinator, lab::in_lab, overlays::MapInfoOrigin, tray::map_tracker_hidden_for_pause,
};

/// `guide_hint` 키를 누르는 동안의 상태. 이 키로 연 창만 기억해 뗄 때 그 창만 닫는다.
/// 지도 정보 창은 [`MapInfoOrigin::Hold`]로 가른다.
pub(super) struct HoldView {
    generation: u64,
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

    /// 아직 읽는 중이면 있다고 본다. 누른 키를 잠깐 막을 뿐 배치도를 놓치지 않는다.
    fn contains(&self, zone: &str) -> bool {
        self.zones
            .get()
            .is_none_or(|zones| zones.contains(&zone.to_ascii_lowercase()))
    }
}

impl Coordinator {
    pub(super) fn hold_view_key(&mut self, cx: &mut AsyncApp, phase: ActionPhase, generation: u64) {
        match phase {
            ActionPhase::Long => {
                self.end_hold_view(cx);
                self.begin_hold_view(cx, generation);
            }
            ActionPhase::Release => self.end_hold_view(cx),
            ActionPhase::Press | ActionPhase::Pending | ActionPhase::Short => {}
        }
    }

    fn begin_hold_view(&mut self, cx: &mut AsyncApp, generation: u64) {
        let views = self.ready_hold_views(cx);
        let mut hold = HoldView {
            generation,
            notepad: views.notepad,
            alarm: None,
            map_tracker: None,
        };
        if views.map_tracker {
            self.open_map_tracker(cx);
            hold.map_tracker = self.overlays.map_tracker.as_ref().map(|popup| popup.id());
        }
        if views.alarm {
            self.overlays.alarm.queue();
            self.sync_alarm_foreground(cx);
            // 그사이 전경을 잃었으면 나중에 저절로 열리지 않게 한다.
            self.overlays.alarm.cancel_queued();
            hold.alarm = self.overlays.alarm.as_ref().map(|popup| popup.id());
        }
        if views.map_info {
            self.show_map_info(cx, MapInfoOrigin::Hold);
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
            self.close_map_info(cx);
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
        let (mapping, paused) = self.model.read_with(cx, |model, _| {
            let session = &model.session;
            let mapping = session.last_area_for_omni().is_some_and(|area| {
                classify_area(
                    self.settings.game,
                    area,
                    &session.pack().names,
                    self.map.tracker.has_active(),
                )
                .is_mapping()
            });
            (mapping, session.log_paused())
        });
        let (pinned, alarms) = self.qol.model.read_with(cx, |model, _| {
            (
                model.notes.has_pinned_tab(),
                !model.clock.active().is_empty(),
            )
        });
        self.settings.hold_views().and(HoldViewSettings {
            notepad: pinned && !self.app_state.saved.value.notepad_visible,
            alarm: alarms && !self.overlays.alarm.is_open(),
            map_info: mapping
                && self.overlays.last_map_info.is_some()
                && self.overlays.map_info.is_none(),
            map_tracker: mapping
                && !self.map.tracker.is_empty()
                && !self.overlays.map_tracker.is_open()
                && !map_tracker_hidden_for_pause(&self.settings.map_tracker, paused),
        })
    }

    /// 길게 눌러도 띄울 것이 없는 키를 훅에 알려, 다음 누름을 게임이 그대로 받게 한다.
    /// 누르는 동안에는 연 창 때문에 판단이 뒤집히므로 떼고 나서 다시 알린다.
    pub(super) fn publish_empty_holds(&self, cx: &AsyncApp) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            return;
        };
        if self.overlays.hold_view.is_some() {
            return;
        }
        let (guide, layout) = self.guide_hold_content(cx);
        let with_layout = layout && self.settings.hotkeys.shared_guide_key();
        let hint = guide || with_layout || self.ready_hold_views(cx).any();
        hook.set_empty_holds(!hint, !layout);
    }

    /// 가이드(그림 힌트나 자동으로 숨은 가이드)와 지역 배치도에 띄울 것이 있는지.
    fn guide_hold_content(&self, cx: &AsyncApp) -> (bool, bool) {
        if !self.settings.guide.enabled {
            return (false, false);
        }
        let layouts_on = self
            .settings_store
            .read_with(cx, |settings, _| settings.live().guide.zone_layouts);
        self.model.read_with(cx, |model, _| {
            let session = &model.session;
            if session.guide_paused() {
                return (false, false);
            }
            let guide = self.app_state.guide_visible(session)
                && (!self.shown.guide || session.displayed_hint().is_some());
            let layout = session.last_area_for_omni().is_some_and(|area| {
                (self.lab.enabled && in_lab(Some(area.as_str())))
                    || (layouts_on
                        && !session.in_town()
                        && self.layout_zones.contains(area.as_str()))
            });
            (guide, layout)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_zones_claim_the_key_only_until_the_folder_is_read() {
        let app = gpui::TestAppContext::single();
        app.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("1_1_2 1.jpg"), b"").unwrap();
        let zones = LayoutZones::load(&app.to_async(), dir.path().to_path_buf());
        assert!(zones.contains("MapWorldsStrand"));
        app.run_until_parked();
        assert!(zones.contains("1_1_2"));
        assert!(!zones.contains("MapWorldsStrand"));
    }
}
