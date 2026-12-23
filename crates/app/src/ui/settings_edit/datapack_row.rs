use gpui::{Context, Div, div, prelude::*};

use super::{super::SettingsWindow, issue, rows::edit_button};
use crate::{
    copy::{action, notice},
    datapack_update::UpdateState,
    ui::{
        theme::{self, Theme},
        widgets::{self, is_left_click},
    },
};

const LABEL: &str = "데이터 팩 갱신";
const CONFIGURED_PACK_HINT: &str = "지정한 폴더의 팩을 사용하므로 받아 둔 팩은 적용되지 않습니다";
const AUTO_RESTART_HELP: &str = "새 데이터 팩이 준비되면 설정 창이 닫히고 진행 중인 작업이 끝난 뒤 자동으로 재시작합니다. 끄면 알림이나 이 화면에서 직접 재시작할 수 있습니다.";

impl SettingsWindow {
    pub(super) fn datapack_auto_restart_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let toggle = widgets::settings_control_hover(
            widgets::settings_toggle(self.live(cx).app.datapack_auto_restart, theme, scale),
            false,
        )
        .id("settings-datapack-auto-restart")
        .debug_selector(|| "settings-datapack-auto-restart".into())
        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
        .on_click(cx.listener(|this, click, _, cx| {
            if is_left_click(click) && !this.any_composing(cx) {
                this.toggle_datapack_auto_restart(cx);
            }
        }));
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label(
                    "새 데이터 팩 자동 재시작",
                    Some(AUTO_RESTART_HELP),
                    theme,
                    scale,
                ))
                .child(toggle),
        )
    }

    pub(super) fn datapack_update_row(&self, scale: f32, cx: &Context<Self>) -> Option<Div> {
        let pending = self.edits.pending.pending();
        let configured = !pending.paths.datapack_dir.is_empty();
        let help = if configured {
            CONFIGURED_PACK_HINT
        } else if self.live(cx).app.datapack_auto_restart {
            "새 데이터 팩을 백그라운드에서 받아 준비되면 자동으로 재시작해 적용합니다."
        } else {
            "새 데이터 팩을 백그라운드에서 받아 두고 다음 시작 때 적용합니다."
        };
        let model = self.settings.read(cx);
        let state = model.datapack_state()?;
        let theme = cx.global::<Theme>();
        let failed = matches!(state, UpdateState::Failed(_) | UpdateState::CheckFailed(_));
        let ready = matches!(state, UpdateState::Ready { .. });
        let unsaved = ready && (self.has_unsaved_edits(cx) || model.is_search_saving());
        let progress = match state {
            UpdateState::Downloading { received, total } if *total > 0 => {
                Some((*received).min(*total) as f32 / *total as f32)
            }
            UpdateState::Checking
            | UpdateState::Downloading { .. }
            | UpdateState::Installing
            | UpdateState::UpToDate
            | UpdateState::Ready { .. }
            | UpdateState::NeedsNewerApp
            | UpdateState::Cancelled
            | UpdateState::CheckFailed(_)
            | UpdateState::Failed(_) => None,
        };
        let status_text = if configured && let UpdateState::Ready { patch } = state {
            format!("패치 {patch} 준비됨 | 적용하려면 폴더 경로를 비우세요")
        } else {
            state.text()
        };
        let status = div()
            .min_w_0()
            .debug_selector(|| "settings-datapack-update-status".into())
            .when(failed, |status| status.text_color(theme::SETTINGS_ERROR))
            .child(status_text);
        let button = if state.is_running() {
            Some(edit_button(
                action::CANCEL,
                "settings-datapack-update-cancel".into(),
                true,
                theme,
                scale,
                cx,
                |this, cx| this.settings.read(cx).cancel_datapack_update(),
            ))
        } else if ready {
            Some(edit_button(
                action::RESTART_NOW,
                "settings-datapack-update-restart".into(),
                !self.blocks_external_restart(cx),
                theme,
                scale,
                cx,
                |this, cx| {
                    if this.blocks_external_restart(cx) {
                        return;
                    }
                    let section = this.section.get();
                    this.settings
                        .update(cx, |model, cx| model.restart_for_datapack(section, cx));
                },
            ))
        } else {
            None
        };
        Some(
            widgets::settings_card_row(theme, scale)
                .gap(theme.px(3., scale))
                .child(
                    widgets::settings_single_row(theme, scale)
                        .child(self.setting_label(LABEL, Some(help), theme, scale))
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
                    let hint = if model.is_search_saving() {
                        "검색 목록을 저장한 뒤 재시작할 수 있습니다"
                    } else if self.map_notes.has_unsaved_changes(cx) {
                        notice::FINISH_MAP_NOTE
                    } else if !self.note_drafts.is_empty() {
                        "편의 도구에서 메모를 저장한 뒤 재시작하세요"
                    } else if self.character.read(cx).has_unsaved_guide_name(cx) {
                        notice::FINISH_SLOT_NAME
                    } else if configured {
                        CONFIGURED_PACK_HINT
                    } else if model.running().needs_restart(pending) {
                        "바뀐 설정을 저장하면 재시작하면서 함께 적용됩니다"
                    } else {
                        "바뀐 설정을 저장한 뒤 재시작하세요"
                    };
                    row.child(
                        widgets::settings_secondary(theme, scale)
                            .debug_selector(move || {
                                format!("settings-datapack-update-unsaved:{hint}")
                            })
                            .child(hint),
                    )
                })
                .when(model.datapack_restart_failed(), |row| {
                    row.child(
                        issue("재시작하지 못했습니다. 직접 재시작하세요".into(), false)
                            .debug_selector(|| "settings-datapack-update-restart-error".into()),
                    )
                }),
        )
    }
}
