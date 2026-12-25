//! 화면에 놓인, 길게 눌러야 실행하는 단추(R6).

use gpui::{Context, Div, MouseButton, SharedString, div, prelude::*};

use super::{
    SettingsWindow,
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

impl SettingsWindow {
    const PAGE_HOLD: HoldOwner<Self, PageHold> = HoldOwner {
        hold: |view| &mut view.page_hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |_, window, _| window.is_window_active(),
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
    let control = widgets::settings_control("", kind, cx.global::<Theme>(), scale);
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
            scale,
            cx,
        ))
        .child(widgets::hold_tracker(owner, cx))
}
