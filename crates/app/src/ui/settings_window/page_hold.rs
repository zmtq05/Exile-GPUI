//! 화면에 놓인, 길게 눌러야 실행하는 단추(R6).

use gpui::{
    Context, Div, MouseButton, Pixels, ScrollEvent, ScrollHandle, SharedString, Window, div,
    prelude::*,
};

use super::{
    SettingsSection, SettingsWindow,
    editing::{SearchAction, SearchEdit},
};
use crate::ui::{
    theme::Theme,
    widgets::{self, ButtonKind, HoldButton, HoldConfirm, HoldOwner},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageHold {
    Hotkeys,
    RuneRules,
    /// 저장하지 않은 정규식 편집을 버리고 파일을 다시 읽는다.
    ReloadSearch,
    /// 저장하지 않은 정규식 편집까지 버리고 파일을 읽었을 때의 목록으로 돌아간다.
    RevertSearch,
    DeleteCondition(usize),
}

pub(super) fn scroll_y(handle: &ScrollHandle) -> Pixels {
    // GPUI가 그리기 전에 쌓은 휠 입력 중 경계를 넘은 만큼은 화면이 움직이지 않는다.
    // https://github.com/zed-industries/zed/pull/64594
    handle
        .offset()
        .y
        .clamp(-handle.max_offset().y, Pixels::ZERO)
}

impl SettingsWindow {
    pub(super) fn page_scroll_y(&self) -> Pixels {
        let page = scroll_y(&self.content_scroll);
        if self.section.get() == SettingsSection::SearchStrings {
            // 조건 삭제 단추는 본문 안에서 따로 스크롤되는 편집기에 있다.
            page + scroll_y(&self.search.editor_scroll)
        } else {
            page
        }
    }

    fn page_hold_moved(&self) -> bool {
        match self.page_hold.target() {
            // 다시 읽기와 되돌리기는 고정된 바닥줄에 있다.
            Some(PageHold::ReloadSearch | PageHold::RevertSearch) | None => false,
            Some(PageHold::Hotkeys | PageHold::RuneRules | PageHold::DeleteCondition(_)) => {
                self.page_hold_scroll_y != self.page_scroll_y()
            }
        }
    }

    pub(super) fn cancel_scrolled_page_hold(&mut self) -> bool {
        self.page_hold_moved() && self.page_hold.clear()
    }

    pub(super) fn on_page_scroll(
        &mut self,
        _: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cancel_scrolled_page_hold() {
            cx.notify();
        }
    }

    const PAGE_HOLD: HoldOwner<Self, PageHold> = HoldOwner {
        hold: |view| &mut view.page_hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |view, window, _| window.is_window_active() && !view.page_hold_moved(),
        confirmed: |view, target, window, cx| match target {
            PageHold::Hotkeys => view.restore_default_hotkeys(cx),
            PageHold::RuneRules => view.restore_default_rune_rules(cx),
            PageHold::ReloadSearch => view.search_action(SearchAction::Reload, window, cx),
            PageHold::RevertSearch => view.search_action(SearchEdit::Revert, window, cx),
            PageHold::DeleteCondition(group) => {
                view.search_action(SearchEdit::DeleteCondition(group), window, cx);
            }
        },
    };

    pub(super) fn page_hold_button(
        &self,
        target: PageHold,
        label: &'static str,
        id: impl Into<SharedString>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        hold_button(
            &self.page_hold,
            PageHoldButton {
                target,
                label,
                id: id.into(),
                enabled,
            },
            Self::PAGE_HOLD,
            scale,
            cx,
        )
    }
}

pub(super) struct PageHoldButton<T> {
    pub(super) target: T,
    pub(super) label: &'static str,
    pub(super) id: SharedString,
    pub(super) enabled: bool,
}

/// 길게 눌러야 실행하는 빨간 단추.
pub(super) fn hold_button<V: 'static, T: Copy + PartialEq>(
    hold: &HoldConfirm<T>,
    button: PageHoldButton<T>,
    owner: HoldOwner<V, T>,
    scale: f32,
    cx: &Context<V>,
) -> Div {
    let PageHoldButton {
        target,
        label,
        id,
        enabled,
    } = button;
    let kind = ButtonKind::Danger.enabled(enabled);
    let theme = cx.global::<Theme>();
    let control = widgets::settings_control("", kind, theme, scale);
    div()
        .flex_shrink_0()
        .child(hold.button(
            control,
            HoldButton {
                target,
                label: label.into(),
                selector: if enabled {
                    id.to_string()
                } else {
                    format!("{id}-disabled")
                },
                fill_selector: format!("{id}-fill"),
                id: id.into(),
                generation: 0,
                enabled,
            },
            owner,
            theme,
            scale,
            cx,
        ))
        .child(widgets::hold_tracker(owner, cx))
}
