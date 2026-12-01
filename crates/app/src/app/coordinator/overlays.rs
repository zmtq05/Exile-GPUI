use exile_platform::hook::HookHandle;
use gpui::AsyncApp;

use super::super::{item_menu::OpenItemMenu, menu_widget::OpenMenuWidget, windows::reset_wheel};
use crate::ui::{
    acquire_popup::AcquireWindow, gem_cut::GemCutWindow, gem_links::GemLinksWindow,
    tree_view::TreeOverlay,
};

/// 게임 위에 잠깐 뜨는 창들.
pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) gem_cut: Option<GemCutWindow>,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) menu_widget: Option<OpenMenuWidget>,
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
