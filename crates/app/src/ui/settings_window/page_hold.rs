//! 화면 전체를 기본값으로 되돌리는 단추(R6). 길게 눌러야 실행한다.

use gpui::{Context, Div, MouseButton, div, prelude::*};

use super::SettingsWindow;
use crate::ui::{
    theme::Theme,
    widgets::{self, ButtonKind, HoldButton, HoldOwner},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageHold {
    Timers,
    Hotkeys,
    RuneRules,
}

impl SettingsWindow {
    const PAGE_HOLD: HoldOwner<Self, PageHold> = HoldOwner {
        hold: |view| &mut view.page_hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |_, window, _| window.is_window_active(),
        confirmed: |view, target, _, cx| match target {
            PageHold::Timers => view.restore_default_timers(cx),
            PageHold::Hotkeys => view.restore_default_hotkeys(cx),
            PageHold::RuneRules => view.restore_default_rune_rules(cx),
        },
    };

    pub(super) fn page_hold_button(
        &self,
        target: PageHold,
        label: &'static str,
        id: &'static str,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let kind = ButtonKind::Danger.enabled(enabled);
        let button = widgets::settings_control("", kind, cx.global::<Theme>(), scale);
        div()
            .flex_shrink_0()
            .child(self.page_hold.button(
                button,
                HoldButton {
                    target,
                    label: label.into(),
                    id: id.into(),
                    selector: if enabled {
                        id.into()
                    } else {
                        format!("{id}-disabled")
                    },
                    fill_selector: format!("{id}-fill"),
                    generation: 0,
                    enabled,
                },
                Self::PAGE_HOLD,
                scale,
                cx,
            ))
            .child(widgets::hold_tracker(Self::PAGE_HOLD, cx))
    }
}
