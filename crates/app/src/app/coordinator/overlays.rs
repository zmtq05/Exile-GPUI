use exile_platform::hook::HookHandle;
use gpui::AsyncApp;

use super::super::{item_menu::OpenItemMenu, windows::reset_wheel};
use crate::ui::{acquire_popup::AcquireWindow, gem_links::GemLinksWindow, tree_view::TreeOverlay};

/// 게임 위에 잠깐 뜨는 창들.
pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) tree: TreeOverlay,
}

impl TransientOverlays {
    /// 트리(휠 모드 포함)·젬 링크·아이템 메뉴를 닫는다. 획득함은 남긴다.
    pub(super) fn close_transient(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        let Self {
            tree,
            gem_links,
            item_menu,
            ..
        } = self;
        tree.close(cx, hook);
        reset_wheel(hook);
        if let Some(popup) = gem_links.take() {
            popup.close(cx);
        }
        if let Some(popup) = item_menu.take() {
            popup.close(cx, hook);
        }
    }
}
