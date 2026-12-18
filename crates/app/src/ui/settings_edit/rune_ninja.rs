use super::{
    RUNE_FONT, SettingsWindow, issue,
    rows::{bind_edit_button, edit_button},
};
use crate::{
    copy::{action, feature},
    omni::CalibrationNeed,
    ui::{
        pending_settings::PendingValue,
        settings_window::SettingsEvent,
        theme::{self, Theme},
        widgets,
    },
};
use exile_core::{
    http_identity,
    rune_ninja::{
        AutocorrectRule, NinjaLeague, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID,
        default_autocorrect_entries, parse_hex_rgb,
    },
    settings::{RuneNinjaSettings, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, div, prelude::*};

#[derive(Default)]
pub(in crate::ui::settings_window) struct RunePage {
    languages: Option<String>,
    leagues: Vec<NinjaLeague>,
    loading: bool,
    failed: bool,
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

    fn load_leagues(&mut self, cx: &mut Context<Self>) {
        self.rune.loading = true;
        self.rune.failed = false;
        cx.notify();
        let task = cx.background_executor().spawn(async {
            let agent = http_identity::user_agent(env!("CARGO_PKG_VERSION")).ok()?;
            crate::rune_ninja::economy::fetch_leagues(exile_core::game::Game::Poe2, &agent)
                .ok()
                .filter(|v| !v.is_empty())
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.rune.loading = false;
                this.rune.failed = result.is_none();
                if let Some(leagues) = result {
                    this.rune.leagues = leagues;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn add_rune_rule(&mut self, cx: &mut Context<Self>) {
        let key = RuneNinjaAutocorrect;
        if self.edits.is_saving()
            || self.any_composing(cx)
            || !self.edits.pending.pending().rune_ninja.enabled
        {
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

    pub(in crate::ui::settings_window) fn rune_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        if self.poe1 {
            return widgets::settings_card_row(theme, scale)
                .debug_selector(|| "rune-poe2-only".into())
                .child("PoE2 전용 기능입니다.");
        }
        let r = &self.edits.pending.pending().rune_ninja;
        let enabled = r.enabled;
        let ready = enabled && !self.edits.is_saving();
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let card = |rows: Vec<Div>| {
            widgets::settings_card_rows(rows, theme, scale)
                .flex_shrink_0()
                .when(!enabled, |card| card.opacity(0.55))
        };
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
        let id = if r.controller_mode {
            RUNESHAPING_CONTROLLER_ID
        } else {
            RUNESHAPING_ID
        };
        let ui = self.search_ui(scale, cx);
        let need = ui.calibration_need(self, id);
        let connected = self.search.game_connected && self.search.calibration_hook_ready;
        let calibration = widgets::settings_card_row(theme, scale)
            .child(
                row()
                    .flex_wrap()
                    .child(widgets::settings_secondary(theme, scale).child(format!(
                        "{} | {}",
                        if r.controller_mode {
                            "컨트롤러"
                        } else {
                            "키보드 / 마우스"
                        },
                        ui.calibration_label(self, id, need)
                    )))
                    .children(
                        [
                            (false, feature::CALIBRATION, "rune-calibrate"),
                            (true, "시험", "rune-test"),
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
                    ),
            )
            .when(!connected, |row| {
                row.child(
                    widgets::settings_secondary(theme, scale)
                        .child("게임에 연결하고 키보드 입력을 확인하세요."),
                )
            })
            .children(
                ui.calibration_test_caption(self, id)
                    .map(|caption| caption.flex_none()),
            );

        let league =
            self.field_row(
                RuneNinjaLeague,
                Some(RuneNinjaLeague.label()),
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(4., scale))
                    .child(
                        row()
                            .child(field(RuneNinjaLeague, Some("비우면 활성 리그 자동 선택")))
                            .child(edit_button(
                                if self.rune.loading {
                                    "불러오는 중…"
                                } else {
                                    "리그 목록 불러오기"
                                },
                                "rune-leagues".into(),
                                ready && !self.rune.loading,
                                theme,
                                scale,
                                cx,
                                Self::load_leagues,
                            )),
                    )
                    .when(self.rune.failed, |v| {
                        v.child(issue("리그 목록을 불러오지 못했습니다.".into(), false))
                    })
                    .when(!self.rune.leagues.is_empty(), |v| {
                        v.child(row().flex_wrap().children(
                            self.rune.leagues.iter().enumerate().map(|(i, l)| {
                                let name = l.name.clone();
                                bind_edit_button(
                                    widgets::settings_gem_choice(
                                        l.display_name.clone(),
                                        r.league == name,
                                        ready,
                                        theme,
                                        scale,
                                    ),
                                    format!("rune-league-{i}"),
                                    ready,
                                    cx,
                                    move |this, cx| {
                                        this.set_rune_text(RuneNinjaLeague, name.clone(), cx)
                                    },
                                )
                            }),
                        ))
                    }),
                scale,
                cx,
            );
        let ocr = self
            .field_row(
                RuneNinjaOcrLanguage,
                Some(RuneNinjaOcrLanguage.label()),
                row().children([("auto", "자동"), ("ko", "한국어"), ("en", "영어")].map(
                    |(value, label)| {
                        bind_edit_button(
                            widgets::settings_gem_choice(
                                label.into(),
                                r.ocr_language == value,
                                ready,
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
                    },
                )),
                scale,
                cx,
            )
            .child(
                widgets::settings_secondary(theme, scale)
                    .child(self.rune.languages.clone().unwrap_or_default()),
            );
        let mut basic = vec![league];
        basic.extend(
            [
                (RuneNinjaHoldCtrl, r.hold_ctrl),
                (RuneNinjaControllerMode, r.controller_mode),
                (RuneNinjaTroubleshoot, r.troubleshoot),
            ]
            .map(|(key, value)| {
                self.toggle_row_enabled(key, key.label(), value, enabled, scale, cx)
            }),
        );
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
                    Some(key.label()),
                    row()
                        .w(theme.px(215., scale))
                        .child(
                            div()
                                .size(theme.px(18., scale))
                                .flex_shrink_0()
                                .rounded(theme.px(3., scale))
                                .bg(gpui::rgb(parse_hex_rgb(value).unwrap_or_default())),
                        )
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
            self.field_row(
                key,
                Some(key.label()),
                row()
                    .child(field(key, Some("원문1,원문2=>치환문")))
                    .child(edit_button(
                        action::ADD,
                        "rune-add".into(),
                        ready && valid,
                        theme,
                        scale,
                        cx,
                        move |this, cx| this.add_list_draft(key, cx),
                    ))
                    .child(edit_button(
                        action::RESTORE_DEFAULTS,
                        "rune-defaults".into(),
                        ready,
                        theme,
                        scale,
                        cx,
                        move |this, cx| {
                            this.edits.edit_string_list(key, |list| {
                                *list = default_autocorrect_entries()
                            });
                            cx.notify();
                        },
                    )),
                scale,
                cx,
            )
            .when(
                enabled && !draft.is_composing() && !valid && !draft.text().is_empty(),
                |v| v.child(issue("원문=>치환문 형식으로 입력하세요.".into(), false)),
            ),
        ];
        rules.extend(r.autocorrect.iter().enumerate().map(|(index, entry)| {
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(div().min_w_0().child(entry.clone()))
                    .child(edit_button(
                        action::DELETE,
                        format!("rune-delete-{index}"),
                        ready,
                        theme,
                        scale,
                        cx,
                        move |this, cx| {
                            this.edits.remove_list_item(key, index);
                            cx.notify();
                        },
                    )),
            )
        }));
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(RuneNinjaEnabled, enabled, scale, cx))
            .child(card(vec![calibration]))
            .child(card(basic))
            .child(card(display))
            .child(card(rules))
    }
}
