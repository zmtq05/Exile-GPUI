use super::{
    super::{page_hold::PageHold, undo::TextList},
    RUNE_FONT, SettingsSection, SettingsWindow,
    rows::{bind_edit_button, edit_button},
    state::ListDraft,
};
use crate::{
    copy::{action, feature},
    omni::CalibrationNeed,
    ui::{pending_settings::PendingValue, settings_window::SettingsEvent, theme::Theme, widgets},
};
use exile_core::{
    rune_ninja::{
        AutocorrectRule, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID, default_autocorrect_entries,
        parse_hex_rgb,
    },
    settings::{Feature, RuneNinjaSettings, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, div, prelude::*};

#[derive(Default)]
pub(in crate::ui::settings_window) struct RunePage {
    languages: Option<String>,
}

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn load_ocr_languages(&mut self, cx: &mut Context<Self>) {
        if self.poe1 || self.rune.languages.is_some() {
            return;
        }
        self.rune.languages = Some("Windows OCR 언어 확인 중…".into());
        let task = cx
            .background_executor()
            .spawn(async { exile_platform::ocr::available_languages() });
        cx.spawn(async move |view, cx| {
            let languages = task.await;
            let _ = view.update(cx, |this, cx| {
                this.rune.languages = Some(if languages.is_empty() {
                    "Windows에서 게임 언어의 OCR 언어 팩을 설치하세요.".into()
                } else {
                    format!("Windows OCR 언어  {}", languages.join(", "))
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui::settings_window) fn restore_default_rune_rules(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        self.edits.edit_string_list(RuneNinjaAutocorrect, |rules| {
            *rules = default_autocorrect_entries()
        });
        self.deleted_row = None;
        cx.notify();
    }

    pub(super) fn add_rune_rule(&mut self, cx: &mut Context<Self>) {
        let key = RuneNinjaAutocorrect;
        if self.is_applying(cx) || !self.feature_on(Feature::RuneNinja) {
            return;
        }
        let Some(rule) = AutocorrectRule::parse(self.edit_input(key).unwrap().read(cx).text())
        else {
            return;
        };
        self.edits
            .edit_string_list(key, |list| list.push(rule.to_string()));
        self.edits.field_mut(key).reset(String::new(), cx);
        cx.notify();
    }

    fn set_rune_text(&mut self, key: SettingKey, value: String, cx: &mut Context<Self>) {
        self.edits.field_mut(key).reset(value.clone(), cx);
        self.edits.set(key, PendingValue::Text(value));
        cx.notify();
    }

    /// 진단을 켜면 실제로 Alt 조합을 받을 수 있는지 다른 단축키까지 함께 확인한다.
    fn rune_debug_available(&self, cx: &Context<Self>) -> bool {
        use exile_core::{
            input::{ActionKey, build_tables_with_game_key_fallback},
            settings::Modifiers,
        };
        let mut settings = self.settings.read(cx).running().as_ref().clone();
        settings.game = self.game();
        settings.rune_ninja.enabled = true;
        settings.rune_ninja.troubleshoot = true;
        let resolve = exile_platform::keys::resolve;
        let Ok(omni) = resolve(&settings.hotkeys.omni) else {
            return false;
        };
        let keys = self
            .game_ini
            .as_ref()
            .map(|ini| ini.keys)
            .unwrap_or_default();
        build_tables_with_game_key_fallback(&settings, keys, resolve, |_| {}).is_ok_and(
            |(_, tables)| {
                tables[0]
                    .get(omni.index(), omni.modifiers | Modifiers::ALT)
                    .is_some_and(|binding| binding.action == ActionKey::RuneNinjaDebug)
            },
        )
    }

    pub(super) fn rune_key_label(&self, key: SettingKey, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let omni = self.settings.read(cx).running().hotkeys.omni.label();
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.px(5., scale));
        if key == RuneNinjaHoldCtrl {
            return row
                .child(
                    widgets::key_combo(&omni, theme, scale)
                        .flex_wrap()
                        .max_w_full(),
                )
                .child("누르는 동안")
                .child(widgets::key_combo("Ctrl", theme, scale))
                .child("유지");
        }
        if !self.rune_debug_available(cx) {
            return self.setting_label(
                "문제 해결 모드",
                Some("현재 만능 키로는 진단을 열 수 없습니다. 만능 키를 변경하세요."),
                theme,
                scale,
            );
        }
        let title = "문제 해결 모드";
        super::hint_label(
            key.label(self.game()),
            title,
            super::rows::value_help(key, self.game()).map(super::SettingHint::Text),
            theme,
            scale,
        )
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme.px(6., scale))
        .child(
            widgets::key_combo(&format!("Alt+{omni}"), theme, scale)
                .flex_wrap()
                .max_w_full(),
        )
    }

    pub(in crate::ui::settings_window) fn rune_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        if !super::super::finder_routes::shown_in_game(self.game(), RuneNinjaEnabled) {
            return widgets::settings_card_row(theme, scale)
                .debug_selector(|| "rune-poe2-only".into())
                .child("PoE2 전용 기능입니다.");
        }
        let r = &self.edits.pending.pending().rune_ninja;
        let enabled = self.feature_on(Feature::RuneNinja);
        let ready = enabled && !self.is_applying(cx);
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let card =
            |title, rows: Vec<Div>| widgets::settings_card_section(title, rows, theme, scale);
        let field = |key, placeholder| {
            if enabled {
                self.text_field(key, placeholder, scale, cx)
            } else {
                div().flex_1().min_w_0().child(widgets::read_only_field(
                    self.edit_input(key).unwrap().read(cx).text().to_owned(),
                    theme,
                    scale,
                ))
            }
        };
        let controller = self.edits.pending.pending().prices.controller_mode;
        let id = if controller {
            RUNESHAPING_CONTROLLER_ID
        } else {
            RUNESHAPING_ID
        };
        let ui = self.search_ui(scale, cx);
        let need = ui.calibration_need(self, id);
        let connected = self.search.game_connected && self.search.calibration_hook_ready;
        let calibration = widgets::settings_card_row(theme, scale).child(
            row()
                .child(widgets::settings_secondary(
                    format!(
                        "{} | {}",
                        if controller {
                            "컨트롤러"
                        } else {
                            "키보드 / 마우스"
                        },
                        ui.calibration_label(self, id, need)
                    ),
                    theme,
                    scale,
                ))
                .children(
                    [
                        (false, feature::CALIBRATION, "rune-calibrate"),
                        (true, "테스트", "rune-test"),
                    ]
                    .map(|(test, label, selector)| {
                        edit_button(
                            label,
                            selector.into(),
                            ready && connected && (!test || need == CalibrationNeed::Ready),
                            theme,
                            scale,
                            cx,
                            move |_, cx| {
                                cx.emit(SettingsEvent::Calibrate {
                                    list_id: id.into(),
                                    test,
                                })
                            },
                        )
                    }),
                )
                // 상태 글은 단추 옆 빈 자리에 둔다. 아랫줄로 넣으면 아래 설정이 밀린다.
                .children(if connected {
                    ui.calibration_test_caption(self, id)
                } else {
                    Some(
                        widgets::settings_field_message(
                            "rune-disconnected",
                            crate::session::NoticeLevel::Info,
                            "게임에 연결하고 키보드 입력을 확인하세요.",
                            theme,
                            scale,
                        )
                        .debug_selector(|| "rune-disconnected".into()),
                    )
                }),
        );

        let ocr = self
            .field_row(
                RuneNinjaOcrLanguage,
                Some(RuneNinjaOcrLanguage.label(self.game())),
                widgets::joined_group(widgets::Surface::Settings, theme, scale).children(
                    [("auto", "자동"), ("ko", "한국어"), ("en", "영어")].map(|(value, label)| {
                        bind_edit_button(
                            widgets::joined_cell(
                                label,
                                r.ocr_language == value,
                                ready,
                                widgets::Surface::Settings,
                                theme,
                                scale,
                            ),
                            format!("rune-ocr-{value}"),
                            ready,
                            cx,
                            move |this, cx| {
                                this.edits
                                    .set(RuneNinjaOcrLanguage, PendingValue::Text(value.into()));
                                cx.notify();
                            },
                        )
                    }),
                ),
                scale,
                cx,
            )
            .child(widgets::settings_secondary(
                self.rune.languages.as_deref().unwrap_or_default(),
                theme,
                scale,
            ));
        let mut basic: Vec<_> = [RuneNinjaHoldCtrl, RuneNinjaTroubleshoot]
            .map(|key| self.toggle_row_enabled(key, key.label(self.game()), enabled, scale, cx))
            .into();
        basic.push(ocr);

        let defaults = RuneNinjaSettings::default();
        let mut display = vec![self.field_row(
            RuneNinjaFontSize,
            Some(RUNE_FONT.label),
            self.number_control(&RUNE_FONT, enabled, scale, cx),
            scale,
            cx,
        )];
        for (key, value, default) in [
            (RuneNinjaColorHigh, &r.color_high, defaults.color_high),
            (RuneNinjaColorStack, &r.color_stack, defaults.color_stack),
            (
                RuneNinjaColorUnknown,
                &r.color_unknown,
                defaults.color_unknown,
            ),
        ] {
            display.push(
                self.field_row(
                    key,
                    Some(key.label(self.game())),
                    row()
                        .w(theme.px(215., scale))
                        .child(widgets::color_swatch(
                            parse_hex_rgb(value).unwrap_or_default(),
                            theme,
                            scale,
                        ))
                        .child(field(key, Some("RRGGBB")))
                        .child(edit_button(
                            "기본값",
                            format!("rune-reset-{}", key.name()),
                            ready,
                            theme,
                            scale,
                            cx,
                            move |this, cx| this.set_rune_text(key, default.clone(), cx),
                        )),
                    scale,
                    cx,
                ),
            );
        }
        let key = RuneNinjaAutocorrect;
        let draft = self.edit_input(key).unwrap().read(cx);
        let valid = AutocorrectRule::parse(draft.text()).is_some();
        let mut rules = vec![
            self.field_row_with_message(
                key,
                None,
                row()
                    .child(field(key, Some("원문1,원문2=>치환문")))
                    .child(edit_button(
                        action::ADD,
                        "rune-add".into(),
                        ready && valid,
                        theme,
                        scale,
                        cx,
                        |this, cx| this.add_list_draft(ListDraft::RuneRules, cx),
                    ))
                    .child(self.page_hold_button(
                        PageHold::RuneRules,
                        action::RESTORE_DEFAULTS,
                        "rune-defaults",
                        ready && r.autocorrect != default_autocorrect_entries(),
                        scale,
                        cx,
                    )),
                (enabled && !draft.is_composing() && !valid && !draft.text().is_empty()).then(
                    || {
                        widgets::settings_field_message(
                            "rune-autocorrect-error",
                            crate::session::NoticeLevel::Error,
                            "원문=>치환문 형식으로 입력하세요.",
                            theme,
                            scale,
                        )
                    },
                ),
                scale,
                cx,
            ),
        ];
        let list = TextList::RuneRules;
        let mut entries: Vec<Div> = r
            .autocorrect
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                widgets::settings_card_row(theme, scale).child(
                    widgets::settings_single_row(theme, scale)
                        .child(div().min_w_0().child(entry.clone()))
                        .child(bind_edit_button(
                            widgets::trash_button(ready, theme, scale),
                            format!("rune-delete-{index}"),
                            ready,
                            cx,
                            self.delete_text_row(list, index),
                        )),
                )
            })
            .collect();
        if let Some((index, undo)) = self.undo_text_row(list, scale, cx) {
            let undo = widgets::settings_card_row(theme, scale).child(undo);
            entries.insert(index.min(entries.len()), undo);
        }
        rules.extend(entries);
        self.feature_page(
            SettingsSection::RuneNinja,
            [
                card(feature::CALIBRATION, vec![calibration]),
                card("시세", basic),
                card("표시", display),
                card(key.label(self.game()), rules),
            ],
            scale,
            cx,
        )
    }
}
