use gpui::{Context, Div, div, prelude::*};

use super::{super::SettingsWindow, issue, rows::edit_button};
use crate::{
    datapack_update::UpdateState,
    ui::theme::{self, Theme},
};

const LABEL: &str = "데이터 팩 갱신";
const HELP: &str = "새 데이터 팩을 백그라운드에서 받아 두고 다음 시작 때 적용합니다.";

impl SettingsWindow {
    /// The background update's progress, or `None` when this run checks no managed pack.
    pub(super) fn datapack_update_row(&self, scale: f32, cx: &Context<Self>) -> Option<Div> {
        let model = self.settings.read(cx);
        let state = model.datapack_state()?;
        let theme = cx.global::<Theme>();
        let failed = matches!(state, UpdateState::Failed(_) | UpdateState::CheckFailed(_));
        let ready = matches!(state, UpdateState::Ready { .. });
        let unsaved = ready && self.has_unsaved_edits(cx);
        let progress = match state {
            UpdateState::Downloading { received, total } if *total > 0 => {
                Some((*received).min(*total) as f32 / *total as f32)
            }
            _ => None,
        };
        let status = div()
            .min_w_0()
            .debug_selector(|| "settings-datapack-update-status".into())
            .when(failed, |status| status.text_color(theme::SETTINGS_ERROR))
            .child(state.text());
        let button = if state.is_running() {
            Some(edit_button(
                "취소",
                "settings-datapack-update-cancel".into(),
                true,
                theme,
                scale,
                cx,
                |this, cx| this.settings.read(cx).cancel_datapack_update(),
            ))
        } else if ready {
            Some(edit_button(
                "지금 다시 시작",
                "settings-datapack-update-restart".into(),
                !unsaved,
                theme,
                scale,
                cx,
                |this, cx| {
                    let section = this.section.get();
                    this.settings
                        .update(cx, |model, cx| model.restart_for_datapack(section, cx));
                },
            ))
        } else {
            None
        };
        Some(
            theme::settings_card_row(theme, scale)
                .gap(theme.px(3., scale))
                .child(
                    theme::settings_single_row(theme, scale)
                        .child(self.setting_label(LABEL, Some(HELP), theme, scale))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.px(8., scale))
                                .min_w_0()
                                .child(status)
                                .children(button),
                        ),
                )
                .when_some(progress, |row, progress| {
                    row.child(
                        div()
                            .w_full()
                            .h(theme.px(4., scale))
                            .overflow_hidden()
                            .rounded_full()
                            .bg(theme::SETTINGS_CONTROL)
                            .debug_selector(|| "settings-datapack-update-progress".into())
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(progress))
                                    .bg(theme::POSITIVE),
                            ),
                    )
                })
                .when(unsaved, |row| {
                    let hint = if self.note_drafts.is_empty() {
                        "바뀐 설정을 저장하면 다시 시작하면서 함께 적용됩니다"
                    } else {
                        "편의 도구에서 메모를 저장한 뒤 다시 시작하세요"
                    };
                    row.child(
                        theme::settings_secondary(theme, scale)
                            .debug_selector(move || {
                                format!("settings-datapack-update-unsaved:{hint}")
                            })
                            .child(hint),
                    )
                })
                .when(model.datapack_restart_failed(), |row| {
                    row.child(
                        issue(
                            "다시 시작하지 못했습니다. 직접 다시 시작하세요".into(),
                            false,
                        )
                        .debug_selector(|| "settings-datapack-update-restart-error".into()),
                    )
                }),
        )
    }
}
