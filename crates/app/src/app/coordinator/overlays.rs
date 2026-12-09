use exile_core::{cheatsheets::SheetTab, input::ActionPhase, item_menu::ItemMenu};
use exile_platform::{hook::HookHandle, window};
use gpui::{AsyncApp, Task, WindowId};

use crate::session::{NoticeLevel, UiNotice};

use super::{
    super::{
        MenuInput,
        item_menu::OpenItemMenu,
        menu_widget::OpenMenuWidget,
        windows::{PANEL_GUIDE, reset_wheel},
    },
    Coordinator,
    lab::in_lab,
};
use crate::ui::{
    acquire_popup::AcquireWindow,
    cheatsheets::CheatSheetWindow,
    gem_cut::GemCutWindow,
    gem_links::GemLinksWindow,
    guide_hint::{GuideHintWindow, HintTarget, LoadedHints},
    lab::LabWindow,
    map_info::MapInfoWindow,
    map_tracker::MapTrackerWindow,
    tree_view::TreeOverlay,
};

pub(super) fn overlay_open_failed(name: &str) -> UiNotice {
    UiNotice::new(
        "overlay-open",
        format!("{name} 창을 열지 못했습니다. 다시 눌러 보세요"),
        NoticeLevel::Error,
    )
}

pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) gem_cut: Option<GemCutWindow>,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) map_info: Option<(MapInfoWindow, ItemMenu)>,
    pub(super) cheatsheet: Option<CheatSheetWindow>,
    pub(super) alarm: Option<crate::ui::notepad::AlarmWindow>,
    pub(super) anoints: Option<crate::ui::anoints::AnointsWindow>,
    pub(super) map_tracker: Option<MapTrackerWindow>,
    pub(super) menu_widget: Option<OpenMenuWidget>,
    pub(super) guide_hint: GuideHint,
    pub(super) tree: TreeOverlay,
}

impl TransientOverlays {
    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) -> Option<ItemMenu> {
        let (popup, links) = self.map_info.take()?;
        popup.close(cx);
        Some(links)
    }

    fn close_cheatsheet(&mut self, cx: &mut AsyncApp) -> Option<SheetTab> {
        let popup = self.cheatsheet.take()?;
        let tab = popup.active_tab(cx);
        popup.close(cx);
        tab
    }

    pub(super) fn close_transient(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(alarm) = self.alarm.take() {
            alarm.close(cx);
        }
        self.close_map_info(cx);
        if let Some(popup) = self.map_tracker.take() {
            popup.close(cx);
        }
        let Self {
            tree,
            gem_cut,
            gem_links,
            item_menu,
            menu_widget,
            ..
        } = self;
        self.guide_hint.close(cx);
        tree.close(cx, hook);
        reset_wheel(hook);
        if let Some(popup) = gem_links.take() {
            popup.close(cx);
        }
        if let Some(popup) = gem_cut.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = item_menu.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = menu_widget.take() {
            popup.close(cx, hook);
        }
    }
}

#[derive(Default)]
pub(super) struct GuideHint {
    request: u64,
    hold: Option<HintHold>,
}

struct HintHold {
    generation: u64,
    session: Option<(u64, u64)>,
    stage: HintStage,
}

enum HintStage {
    Requested,
    Loading { _task: Task<()> },
    Ready(LoadedHints),
    Shown(Vec<GuideHintWindow>),
    Lab(LabWindow),
}

impl HintHold {
    fn close(self, cx: &mut AsyncApp) {
        match self.stage {
            HintStage::Shown(windows) => {
                for window in windows {
                    window.close(cx);
                }
            }
            HintStage::Lab(window) => window.close(cx),
            HintStage::Requested | HintStage::Loading { .. } | HintStage::Ready(_) => {}
        }
    }
}

impl GuideHint {
    pub(super) fn holds_guide(&self, guide_shown: bool) -> bool {
        guide_shown && self.hold.is_some()
    }

    pub(super) fn key(&mut self, cx: &mut AsyncApp, phase: ActionPhase, generation: u64) {
        match phase {
            ActionPhase::Long => {
                self.close(cx);
                self.request = self.request.wrapping_add(1);
                self.hold = Some(HintHold {
                    generation,
                    session: None,
                    stage: HintStage::Requested,
                });
            }
            ActionPhase::Release => self.close(cx),
            _ => {}
        }
    }

    pub(super) fn loaded(&mut self, request: u64, result: Option<LoadedHints>) {
        if request == self.request
            && let Some(hold) = self.hold.as_mut()
            && matches!(hold.stage, HintStage::Loading { .. })
        {
            match result {
                Some(loaded) => hold.stage = HintStage::Ready(loaded),
                None => self.hold = None,
            }
        }
    }

    pub(super) fn close(&mut self, cx: &mut AsyncApp) {
        if let Some(hold) = self.hold.take() {
            hold.close(cx);
        }
    }

    pub(super) fn lab_window(&self) -> Option<WindowId> {
        match &self.hold.as_ref()?.stage {
            HintStage::Lab(window) => Some(window.id()),
            _ => None,
        }
    }
}

impl Coordinator {
    pub(super) fn close_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
    }

    pub(super) fn sync_guide_hint(&mut self, cx: &mut AsyncApp, guide_was_shown: bool) -> bool {
        if !self.settings.guide.enabled {
            self.overlays.guide_hint.close(cx);
            return false;
        }
        let Some(mut hold) = self.overlays.guide_hint.hold.take() else {
            return false;
        };
        let Some(current) = self.attached.as_ref().filter(|current| {
            self.foreground_epoch.accepts(hold.generation) && current.in_foreground()
        }) else {
            hold.close(cx);
            return false;
        };
        let lab_area = self.lab.enabled
            && self.model.read_with(cx, |model, _| {
                in_lab(model.session.last_area_for_omni().map(|area| area.as_str()))
            });
        let session = self.model.read_with(cx, |model, _| {
            (
                model.session.guide_page_generation(),
                model.session.area_generation(),
            )
        });
        if hold.session.is_some_and(|previous| previous != session) {
            hold.close(cx);
            return false;
        }
        let guide_visible = guide_was_shown && self.shown.guide;
        let target = || {
            let hwnd = self.windows.hwnds[PANEL_GUIDE];
            let (monitor, guide) = if guide_visible {
                window::flush_deferred();
                (window::monitor_rect(hwnd).ok(), window::outer_rect(hwnd))
            } else {
                (None, None)
            };
            HintTarget {
                client: current.rect,
                monitor,
                guide,
            }
        };
        let mut raised = false;
        hold.stage = match hold.stage {
            HintStage::Requested if lab_area => {
                let tx = self.menu_tx.clone();
                match LabWindow::open(
                    cx,
                    current.rect,
                    current.scale,
                    self.lab.stamp(),
                    self.lab.snapshot(),
                    || current.in_foreground(),
                    move |window, action| {
                        let _ = tx.try_send(MenuInput::LabAction { window, action });
                    },
                ) {
                    Ok(Some(window)) => {
                        raised = true;
                        HintStage::Lab(window)
                    }
                    Ok(None) => return false,
                    Err(_) => {
                        log::warn!("미궁 배치 오버레이를 열지 못했습니다");
                        self.windows.notices.push(overlay_open_failed("미궁 배치"));
                        return false;
                    }
                }
            }
            HintStage::Lab(mut window) => {
                if lab_area
                    && window.sync(cx, current.rect, self.lab.stamp(), || self.lab.snapshot())
                {
                    HintStage::Lab(window)
                } else {
                    window.close(cx);
                    return false;
                }
            }
            HintStage::Requested => {
                let layouts_on = self
                    .settings_wiring
                    .settings
                    .read_with(cx, |settings, _| settings.ui().zone_layouts);
                let (zone, layouts_dir, hint) = self.model.read_with(cx, |model, _| {
                    let session = &model.session;
                    let zone = (layouts_on && !session.in_town())
                        .then(|| session.last_area_for_omni())
                        .flatten()
                        .map(|area| area.as_str().to_owned());
                    (
                        zone,
                        session.pack().dir.join(exile_core::layouts::DIR),
                        guide_visible.then(|| session.displayed_hint()).flatten(),
                    )
                });
                if zone.is_none() && hint.is_none() {
                    return false;
                }
                hold.session = Some(session);
                let request = self.overlays.guide_hint.request;
                let tx = self.menu_tx.clone();
                HintStage::Loading {
                    _task: cx.background_executor().spawn(async move {
                        let pictures = zone
                            .map(|zone| exile_core::layouts::zone_pictures(&layouts_dir, &zone))
                            .unwrap_or_default();
                        let result = LoadedHints::load(&pictures, hint.as_deref());
                        let _ = tx.try_send(MenuInput::GuideHintLoaded { request, result });
                    }),
                }
            }
            stage @ HintStage::Loading { .. } => stage,
            HintStage::Ready(loaded) => {
                let target = target();
                let mut windows = Vec::new();
                for pictures in [loaded.layouts, loaded.hint].into_iter().flatten() {
                    match GuideHintWindow::open(cx, pictures, target, current.scale, || {
                        current.in_foreground()
                    }) {
                        Ok(Some(window)) => windows.push(window),
                        Ok(None) => {}
                        Err(_) => {
                            log::warn!("그림 창을 열지 못했습니다");
                            self.windows.notices.push(overlay_open_failed("그림"));
                        }
                    }
                }
                if windows.is_empty() {
                    return false;
                }
                raised = true;
                HintStage::Shown(windows)
            }
            HintStage::Shown(windows) => {
                let target = target();
                let mut kept = Vec::new();
                for mut window in windows {
                    if window.place(cx, target) {
                        kept.push(window);
                    } else {
                        window.close(cx);
                    }
                }
                if kept.is_empty() {
                    return false;
                }
                HintStage::Shown(kept)
            }
        };
        self.overlays.guide_hint.hold = Some(hold);
        raised
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlay_open_failure_prompts_the_user_to_retry() {
        let notice = super::overlay_open_failed("치트시트");
        assert_eq!(notice.key, "overlay-open");
        assert_eq!(notice.level, super::NoticeLevel::Error);
        assert_eq!(
            notice.text,
            "치트시트 창을 열지 못했습니다. 다시 눌러 보세요"
        );
    }
    use std::time::{Duration, Instant};

    use exile_core::guide_fade::GuideFade;

    use super::*;

    #[test]
    fn held_hint_keeps_the_visible_guide_until_a_full_idle_period_after_release() {
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut hint = GuideHint::default();
        let mut fade = GuideFade::default();
        let start = Instant::now();
        let timeout = Duration::from_secs(5);
        let expired = start + timeout;
        assert!(fade.update(start, Some(timeout), false, false).0);

        hint.key(&mut cx, ActionPhase::Long, 0);
        assert!(!hint.holds_guide(false));
        assert_eq!(
            fade.update(expired, Some(timeout), hint.holds_guide(true), false),
            (true, None)
        );

        hint.key(&mut cx, ActionPhase::Release, 0);
        assert_eq!(
            fade.update(expired, Some(timeout), hint.holds_guide(true), false),
            (true, Some(expired + timeout))
        );
        assert!(
            !fade
                .update(
                    expired + timeout,
                    Some(timeout),
                    hint.holds_guide(true),
                    false
                )
                .0
        );
    }
}
