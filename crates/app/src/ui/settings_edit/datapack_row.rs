use crate::ui::widgets::Pressable as _;
use gpui::{Context, Div, div, prelude::*};

use super::{
    super::{SettingsWindow, finder_routes::FinderLive},
    rows::edit_button,
};
use crate::{
    app_update::AppUpdateState,
    copy::{action, notice},
    datapack_update::UpdateState,
    download::UpdateText,
    session::NoticeLevel,
    ui::{
        theme::{self, Theme},
        widgets::{self, HelpText},
    },
};

const CONFIGURED_PACK_HINT: HelpText =
    HelpText::new("지정한 폴더의 팩을 사용하므로 받아 둔 팩은 적용되지 않습니다.");
const AUTO_RESTART_HELP: HelpText = HelpText::new(
    "새 앱 버전이나 데이터 팩이 준비되면 설정 창이 닫히고 진행 중인 작업이 끝난 뒤 자동으로 재시작합니다. 끄면 알림이나 이 화면에서 직접 재시작할 수 있습니다.",
);

/// 앱과 데이터 팩의 진행 상황을 같은 모양으로 보인다.
struct UpdateRow {
    /// 화면 검사가 쓰는 이름의 앞부분.
    id: &'static str,
    label: &'static str,
    help: HelpText,
    status: UpdateText,
    failed: bool,
    cancel: Option<&'static str>,
    /// 이 줄에서 재시작을 안내하는지. 둘 다 준비되면 앱 줄에만 둔다.
    restart: bool,
    configured_pack: bool,
    progress: Option<f32>,
}

impl SettingsWindow {
    pub(super) fn datapack_auto_restart_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let label = "업데이트 자동 재시작";
        let checked = self.live(cx).app.datapack_auto_restart;
        let ready = !self.is_applying(cx);
        let toggle = widgets::settings_toggle(checked, theme, scale)
            .debug_selector(|| "settings-datapack-auto-restart".into())
            .pressable(
                "settings-datapack-auto-restart",
                ready,
                cx.listener(|this, _, _, cx| {
                    this.toggle_datapack_auto_restart(cx);
                }),
            );
        let row = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label(label, Some(AUTO_RESTART_HELP), theme, scale))
                .child(self.option_switch(toggle, label, checked, ready, scale, cx)),
        );
        self.live_row(FinderLive::AutoRestart, row)
    }

    pub(super) fn app_update_row(&self, scale: f32, cx: &Context<Self>) -> Option<Div> {
        let model = self.settings.read(cx);
        let state = model.app_state()?;
        let row = UpdateRow {
            id: "settings-app-update",
            label: "앱 업데이트",
            help: if self.live(cx).app.datapack_auto_restart {
                widgets::help_text!(
                    "새 앱 버전을 백그라운드에서 받아 준비되면 자동으로 재시작해 적용합니다."
                )
            } else {
                widgets::help_text!(
                    "새 앱 버전을 백그라운드에서 받아 두고 다음 시작 때 적용합니다."
                )
            },
            status: state.text(),
            failed: matches!(
                state,
                AppUpdateState::Failed(_) | AppUpdateState::CheckFailed(_)
            ),
            cancel: state.is_running().then_some(
                if matches!(model.datapack_state(), Some(UpdateState::Checking)) {
                    action::CANCEL_ALL
                } else {
                    action::CANCEL
                },
            ),
            restart: matches!(state, AppUpdateState::Ready { .. })
                && !model.datapack_state().is_some_and(UpdateState::is_running),
            configured_pack: false,
            progress: state.fraction(),
        };
        Some(self.update_row(row, scale, cx))
    }

    pub(super) fn datapack_update_row(&self, scale: f32, cx: &Context<Self>) -> Option<Div> {
        let configured = !self.edits.pending.pending().paths.datapack_dir.is_empty();
        let model = self.settings.read(cx);
        let state = model.datapack_state()?;
        let app_ready = matches!(model.app_state(), Some(AppUpdateState::Ready { .. }));
        let mut row = UpdateRow {
            id: "settings-datapack-update",
            label: "데이터 팩 갱신",
            help: if configured {
                CONFIGURED_PACK_HINT
            } else if self.live(cx).app.datapack_auto_restart {
                widgets::help_text!(
                    "새 데이터 팩을 백그라운드에서 받아 준비되면 자동으로 재시작해 적용합니다."
                )
            } else {
                widgets::help_text!(
                    "새 데이터 팩을 백그라운드에서 받아 두고 다음 시작 때 적용합니다."
                )
            },
            status: if configured && let UpdateState::Ready { patch } = state {
                UpdateText::Message(format!(
                    "패치 {patch} 준비됨 | 적용하려면 폴더 경로를 비우세요"
                ))
            } else {
                state.text()
            },
            failed: matches!(state, UpdateState::Failed(_) | UpdateState::CheckFailed(_)),
            cancel: state.is_running().then_some(action::CANCEL),
            restart: matches!(state, UpdateState::Ready { .. }) && !app_ready,
            configured_pack: configured,
            progress: state.fraction(),
        };
        // spawn_updates는 앱을 받기 전에 팩도 Checking으로 알린다.
        if matches!(state, UpdateState::Checking)
            && model.app_state().is_some_and(AppUpdateState::is_running)
        {
            row.status = "대기 중 (앱 업데이트 후 확인)".into();
            row.cancel = None;
        }
        Some(self.update_row(row, scale, cx))
    }

    fn update_row(&self, update: UpdateRow, scale: f32, cx: &Context<Self>) -> Div {
        let UpdateRow { id, .. } = update;
        let model = self.settings.read(cx);
        let theme = cx.global::<Theme>();
        let unsaved = update.restart
            && (self.has_unsaved_edits(cx)
                || self.has_unsaved_notes(cx)
                || self.has_note_input(cx)
                || model.is_search_saving());
        let status = (!update.failed).then(|| {
            widgets::settings_update_message(id, &update.status, theme, scale)
                .text_size(theme.px(theme::FONT_SIZE, scale))
                .line_height(theme.px(19., scale))
                .text_color(theme.colors.text)
                .debug_selector(move || format!("{id}-status"))
        });
        let button = if let Some(cancel) = update.cancel {
            Some(edit_button(
                cancel,
                format!("{id}-cancel"),
                true,
                theme,
                scale,
                cx,
                |this, cx| this.settings.read(cx).cancel_updates(),
            ))
        } else if update.restart {
            Some(edit_button(
                action::RESTART_NOW,
                format!("{id}-restart"),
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
                        .update(cx, |model, cx| model.restart_to_update(section, cx));
                },
            ))
        } else {
            None
        };
        // 실패, 재시작 실패, 재시작할 수 없는 까닭은 급한 순서로 하나만 보인다.
        let message = if update.failed {
            Some((
                NoticeLevel::Error,
                format!("{id}-status"),
                update.status.to_string(),
            ))
        } else if update.restart && model.update_restart_failed() {
            Some((
                NoticeLevel::Error,
                format!("{id}-restart-error"),
                "재시작하지 못했습니다. 직접 재시작하세요.".to_owned(),
            ))
        } else if unsaved {
            let hint = if model.is_search_saving() {
                "정규식을 저장한 뒤 재시작할 수 있습니다."
            } else if self.map_notes.read(cx).has_unsaved_changes(cx) {
                notice::FINISH_MAP_NOTE
            } else if self.has_note_input(cx) {
                "메모나 알람에서 입력을 마친 뒤 재시작하세요."
            } else if self.has_unsaved_notes(cx) {
                "메모를 저장한 뒤 재시작하세요."
            } else if update.configured_pack {
                CONFIGURED_PACK_HINT.text()
            } else if model.running().needs_restart(self.edits.pending.pending()) {
                "아래 ‘재시작해서 적용’을 누르면 함께 적용됩니다."
            } else {
                "저장하지 못한 설정을 고친 뒤 재시작하세요."
            };
            Some((
                NoticeLevel::Warning,
                format!("{id}-unsaved:{hint}"),
                hint.to_owned(),
            ))
        } else {
            None
        };
        let message = message.map(|(level, selector, text)| {
            widgets::settings_field_message(
                gpui::SharedString::from(format!("{id}-message")),
                level,
                text,
                theme,
                scale,
            )
            .debug_selector(move || selector)
        });
        widgets::settings_card_row(theme, scale)
            .relative()
            .child(
                widgets::settings_single_row(theme, scale)
                    .child(
                        self.setting_label(update.label, Some(update.help), theme, scale)
                            .flex_shrink_0(),
                    )
                    .children(message)
                    .children(status)
                    .children(button),
            )
            .when_some(update.progress, |row, progress| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(theme.px(3., scale))
                        .overflow_hidden()
                        .rounded_full()
                        .bg(theme.colors.settings_control)
                        .debug_selector(move || format!("{id}-progress"))
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(progress))
                                .bg(theme.colors.positive),
                        ),
                )
            })
    }
}
