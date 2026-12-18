use super::SettingsWindow;
use crate::ui::{
    theme::{self, Theme},
    widgets,
};
use exile_core::settings::SettingKey::*;
use gpui::{Context, Div, div, prelude::*};

impl SettingsWindow {
    /// 상류 `stash-ninja` 설정의 [settings] 칸. 탭별 간격·프로필은 다음 단계에서 붙인다.
    pub(in crate::ui::settings_window) fn stash_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        if self.poe1 {
            return widgets::settings_card_row(theme, scale)
                .debug_selector(|| "stash-poe2-only".into())
                .child("PoE2 전용 기능입니다.");
        }
        let s = &self.edits.pending.pending().stash_ninja;
        let enabled = s.enabled;
        let league = if enabled {
            self.text_field(
                StashNinjaLeague,
                Some("비우면 활성 리그 자동 선택"),
                scale,
                cx,
            )
        } else {
            div().flex_1().min_w_0().child(widgets::read_only_field(
                self.edit_input(StashNinjaLeague)
                    .expect("리그 입력 칸")
                    .read(cx)
                    .text()
                    .to_owned(),
                theme,
                scale,
            ))
        };
        let mut rows = vec![self.field_row(
            StashNinjaLeague,
            Some(StashNinjaLeague.label()),
            league,
            scale,
            cx,
        )];
        rows.extend(
            [
                (StashNinjaControllerMode, s.controller_mode),
                (StashNinjaHistory, s.history),
                (StashNinjaShowExalt, s.show_exalt),
            ]
            .map(|(key, value)| {
                self.toggle_row_enabled(key, key.label(), value, enabled, scale, cx)
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(StashNinjaEnabled, enabled, scale, cx))
            .child(
                widgets::settings_card_rows(rows, theme, scale)
                    .flex_shrink_0()
                    .when(!enabled, |card| card.opacity(0.55)),
            )
    }
}
