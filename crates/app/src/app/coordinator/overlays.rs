use exile_core::input::ActionPhase;
use exile_platform::{hook::HookHandle, window};
use gpui::{AsyncApp, Task};

use super::{
    super::{
        MenuInput,
        item_menu::OpenItemMenu,
        menu_widget::OpenMenuWidget,
        windows::{PANEL_GUIDE, reset_wheel},
    },
    Coordinator,
};
use crate::ui::{
    acquire_popup::AcquireWindow,
    gem_cut::GemCutWindow,
    gem_links::GemLinksWindow,
    guide_hint::{GuideHintPicture, GuideHintWindow},
    tree_view::TreeOverlay,
};

/// 게임 위에 잠깐 뜨는 창들.
pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) gem_cut: Option<GemCutWindow>,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) menu_widget: Option<OpenMenuWidget>,
    pub(super) guide_hint: GuideHint,
    pub(super) tree: TreeOverlay,
}

impl TransientOverlays {
    /// 트리(휠 모드 포함)와 임시 패널을 닫는다. 획득함은 남긴다.
    pub(super) fn close_transient(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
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
    page: Option<u64>,
    stage: HintStage,
}

enum HintStage {
    Requested,
    Loading { _task: Task<()> },
    Ready(GuideHintPicture),
    Shown(GuideHintWindow),
}

impl HintHold {
    fn close(self, cx: &mut AsyncApp) {
        if let HintStage::Shown(window) = self.stage {
            window.close(cx);
        }
    }
}

impl GuideHint {
    pub(super) fn key(&mut self, cx: &mut AsyncApp, phase: ActionPhase, generation: u64) {
        match phase {
            ActionPhase::Long => {
                self.close(cx);
                self.request = self.request.wrapping_add(1);
                self.hold = Some(HintHold {
                    generation,
                    page: None,
                    stage: HintStage::Requested,
                });
            }
            ActionPhase::Release => self.close(cx),
            _ => {}
        }
    }

    pub(super) fn loaded(&mut self, request: u64, result: anyhow::Result<GuideHintPicture>) {
        if request == self.request
            && let Some(hold) = self.hold.as_mut()
            && matches!(hold.stage, HintStage::Loading { .. })
        {
            match result {
                Ok(picture) => hold.stage = HintStage::Ready(picture),
                Err(error) => {
                    self.hold = None;
                    log::warn!("{error:#}");
                }
            }
        }
    }

    pub(super) fn close(&mut self, cx: &mut AsyncApp) {
        if let Some(hold) = self.hold.take() {
            hold.close(cx);
        }
    }
}

impl Coordinator {
    pub(super) fn sync_guide_hint(&mut self, cx: &mut AsyncApp, guide_was_shown: bool) -> bool {
        let Some(mut hold) = self.overlays.guide_hint.hold.take() else {
            return false;
        };
        let Some(current) = self.attached.as_ref().filter(|current| {
            guide_was_shown
                && self.shown[PANEL_GUIDE]
                && self.foreground_epoch.accepts(hold.generation)
                && current.in_foreground()
                // 기존 패널 조정 주기로 훅이 놓친 뗌도 정리한다.
                && self.settings.hotkeys.guide_hint.is_some_and(|hotkey| {
                    exile_platform::keys::key_is_down(hotkey.key)
                })
        }) else {
            hold.close(cx);
            return false;
        };
        let page = self
            .model
            .read_with(cx, |model, _| model.session.guide_page_generation());
        if hold.page.is_some_and(|previous| previous != page) {
            hold.close(cx);
            return false;
        }
        let target = || {
            let hwnd = self.windows.hwnds[PANEL_GUIDE];
            window::flush_deferred();
            window::monitor_rect(hwnd)
                .ok()
                .zip(window::outer_rect(hwnd))
        };
        let mut raised = false;
        hold.stage = match hold.stage {
            HintStage::Requested => {
                let Some(path) = self
                    .model
                    .read_with(cx, |model, _| model.session.displayed_hint())
                else {
                    return false;
                };
                hold.page = Some(page);
                let request = self.overlays.guide_hint.request;
                let tx = self.menu_tx.clone();
                HintStage::Loading {
                    _task: cx.background_executor().spawn(async move {
                        let result = GuideHintPicture::load(&path);
                        let _ = tx.try_send(MenuInput::GuideHintLoaded { request, result });
                    }),
                }
            }
            stage @ HintStage::Loading { .. } => stage,
            HintStage::Ready(picture) => {
                let Some((screen, guide)) = target() else {
                    return false;
                };
                match GuideHintWindow::open(cx, picture, screen, guide, current.scale, || {
                    current.in_foreground()
                }) {
                    Ok(Some(window)) => {
                        raised = true;
                        HintStage::Shown(window)
                    }
                    Ok(None) => return false,
                    Err(error) => {
                        log::warn!("그림 힌트 창을 열지 못했습니다: {error:#}");
                        return false;
                    }
                }
            }
            HintStage::Shown(mut window) => {
                if !target().is_some_and(|(screen, guide)| window.place(screen, guide)) {
                    window.close(cx);
                    return false;
                }
                HintStage::Shown(window)
            }
        };
        self.overlays.guide_hint.hold = Some(hold);
        raised
    }
}
