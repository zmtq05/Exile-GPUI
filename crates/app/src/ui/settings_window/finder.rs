use exile_core::{
    game::Game,
    settings::{Hotkey, KeyName, Modifiers, OverlayFontSizes, OverlayOpacities, SettingKey},
    typed_text::contains_composed,
};
use gpui::{
    App, Context, Div, Entity, Focusable, ScrollHandle, Subscription, Window, div, point,
    prelude::*, px,
};

use super::{
    SettingsSection, SettingsWindow,
    finder_routes::{FinderLive, destination},
};
use crate::{
    copy::{display, feature},
    ui::{
        text_input::{TextInput, TextInputEvent},
        theme::{self, Theme},
        widgets::{self, Pressable as _},
    },
};

pub(super) struct Finder {
    pub(super) input: Entity<TextInput>,
    scroll: ScrollHandle,
    _updates: Subscription,
    _submit: Subscription,
}

impl Finder {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx).frameless());
        let mut last = String::new();
        // 검색만으로 설정 저장을 예약하지 않도록 창만 다시 그린다.
        let updates = cx.observe_in(&input, window, move |this, input, window, cx| {
            let query = input.read(cx).text();
            if query != last {
                query.clone_into(&mut last);
                this.finder.scroll.set_offset(point(px(0.), px(0.)));
            }
            window.refresh();
        });
        let submit = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Submit => {
                    if this.finder.is_focused(window, cx)
                        && this.is_finding(cx)
                        && let Some(first) = matches(this.game(), this.finder.query(cx)).first()
                    {
                        this.open_hit(first.hit, window, cx);
                    }
                }
            },
        );
        Self {
            input,
            scroll: ScrollHandle::new(),
            _updates: updates,
            _submit: submit,
        }
    }

    pub(super) fn query<'a>(&self, cx: &'a App) -> &'a str {
        self.input.read(cx).text().trim()
    }

    pub(super) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.read(cx).focus_handle(cx), cx);
        self.input.update(cx, |input, cx| input.select_all(cx));
    }

    pub(super) fn clear(&self, cx: &mut App) {
        if !self.input.read(cx).text().is_empty() {
            self.input.update(cx, |input, cx| input.set_text("", cx));
        }
    }
}

#[derive(Clone, Copy)]
enum Hit {
    Section(SettingsSection),
    Live(FinderLive),
    Key(SettingKey),
}

struct ResultRow {
    hit: Hit,
    section: SettingsSection,
    label: &'static str,
}

fn window_path(query: &str) -> bool {
    let Some((section, key)) = query.rsplit_once('.') else {
        return false;
    };
    let kinds = match section {
        "ui.overlay_font_sizes" => OverlayFontSizes::KINDS,
        "ui.overlay_opacities" => OverlayOpacities::KINDS,
        _ => return false,
    };
    kinds.iter().any(|kind| kind.name() == key)
}

fn matches(game: Game, query: &str) -> Vec<ResultRow> {
    let query = query.to_lowercase();
    let mut hits = Vec::new();
    let mut consider = |hit, section: SettingsSection, label: &'static str, paths: &[&str]| {
        let label_lower = label.to_lowercase();
        let rank = if query == label_lower
            || paths.contains(&query.as_str())
            || (matches!(hit, Hit::Live(FinderLive::Windows)) && window_path(&query))
        {
            0
        } else if contains_composed(&label_lower, &query) {
            1
        } else if paths.iter().any(|path| path.contains(&query))
            || (matches!(hit, Hit::Key(key) if key.section() == "hotkeys")
                && contains_composed("단축키", &query))
            || contains_composed(&section.label(game).to_lowercase(), &query)
        {
            2
        } else {
            return;
        };
        hits.push((
            rank,
            ResultRow {
                hit,
                section,
                label,
            },
        ));
    };

    use FinderLive::*;
    const LIVE: &[(FinderLive, &str, &[&str])] = &[
        (Theme, display::THEME, &["ui.theme_preset"]),
        (Font, "글꼴", &["ui.font_family"]),
        (Size, "글자 크기", &["ui.font_size"]),
        (Opacity, display::OPACITY, &["ui.overlay_opacity"]),
        (
            AutoClose,
            "게임 종료 후 자동 종료",
            &["app.auto_close_minutes"],
        ),
        (
            Windows,
            "창별 설정",
            &["ui.overlay_font_sizes", "ui.overlay_opacities"],
        ),
        (Hold, feature::HOLD_VIEW, &["hold_view"]),
        (GuideFade, "자동 숨김", &["guide.guide_fade_seconds"]),
        (CampaignTimer, "캠페인 타이머", &["guide.campaign_timer"]),
        (XpPenalty, "경험치 패널티", &["guide.guide_xp_penalty"]),
        (ZoneLayouts, feature::ZONE_LAYOUT, &["guide.zone_layouts"]),
        (LabLayout, "미궁 배치 오버레이", &["guide.lab_layout"]),
        (SlotSwitch, "레벨업하면 슬롯 전환", &["guide.slot_switch"]),
        (
            AutoRestart,
            "업데이트 자동 재시작",
            &["app.datapack_auto_restart"],
        ),
    ];
    for &(field, label, paths) in LIVE {
        if let Some(section) = field.section(game) {
            consider(Hit::Live(field), section, label, paths);
        }
    }
    for (_, sections) in SettingsSection::GROUPS {
        for &section in sections {
            if section.shown_in(game) {
                consider(Hit::Section(section), section, section.label(game), &[]);
            }
        }
    }
    for key in SettingKey::ALL {
        if let Some(dest) = destination(game, key) {
            let path = if key.section().is_empty() {
                key.name().to_owned()
            } else {
                format!("{}.{}", key.section(), key.name())
            };
            consider(Hit::Key(key), dest.section, key.label(game), &[&path]);
        }
    }
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, row)| row).collect()
}

impl SettingsWindow {
    pub(super) fn is_finding(&self, cx: &App) -> bool {
        !self.finder.query(cx).is_empty()
    }

    pub(super) fn finder_bar(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let empty = self.finder.input.read(cx).text().is_empty();
        let closes_window = self.settings.read(cx).running().hotkeys.toggle_settings
            == Some(Hotkey {
                modifiers: Modifiers(Modifiers::CTRL),
                key: KeyName::Letter(b'F'),
            });
        widgets::settings_field(theme, scale)
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .pr(theme.px(5., scale))
            .when(self.finder.is_focused(window, cx), |row| {
                row.border_color(theme.colors.focus_border)
            })
            .child(
                widgets::icon(widgets::Icon::Search, theme.px(16., scale))
                    .text_color(theme.colors.muted_text)
                    .pressable(
                        "finder-search",
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.finder.focus(window, cx);
                        }),
                    ),
            )
            .child(
                widgets::input_with_placeholder(
                    self.finder.input.clone(),
                    empty.then_some("설정 찾기"),
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-finder-input".into()),
            )
            .when_else(
                empty,
                |row| {
                    row.when(!closes_window, |row| {
                        row.child(
                            widgets::key_combo("Ctrl+F", true, theme, scale)
                                .debug_selector(|| "settings-finder-shortcut".into())
                                .pressable(
                                    "finder-focus",
                                    true,
                                    cx.listener(|this, _, window, cx| {
                                        this.finder.focus(window, cx);
                                    }),
                                ),
                        )
                    })
                },
                |row| {
                    row.child(
                        widgets::settings_control_hover(
                            widgets::settings_choice(false, theme, scale),
                            false,
                            theme,
                        )
                        .child(widgets::icon(widgets::Icon::Close, theme.px(14., scale)))
                        .debug_selector(|| "settings-finder-clear".into())
                        .pressable(
                            "finder-clear",
                            true,
                            cx.listener(|this, _, window, cx| {
                                this.finder.clear(cx);
                                this.finder.focus(window, cx);
                            }),
                        ),
                    )
                },
            )
    }

    fn open_hit(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        match hit {
            Hit::Section(section) => self.select_section(section, window, cx),
            Hit::Live(field) => self.open_finder_live(field, window, cx),
            Hit::Key(key) => self.open_finder_key(key, window, cx),
        }
    }

    pub(super) fn finder_results(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let game = self.game();
        let rows = matches(game, self.finder.query(cx));
        let list = div()
            .id("finder-list")
            .debug_selector(|| "settings-finder-results".into())
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .p(theme.px(12., scale))
            .when(rows.is_empty(), |list| {
                list.child(widgets::empty_state("맞는 설정이 없습니다", theme, scale))
            })
            .children(rows.into_iter().map(|row| {
                let ResultRow {
                    hit,
                    section,
                    label,
                } = row;
                let (id, location) = match hit {
                    Hit::Section(section) => (("finder-section", section as usize), "화면 열기"),
                    Hit::Live(field) => (("finder-live", field as usize), section.label(game)),
                    Hit::Key(key) => {
                        let role = if key.section() == "hotkeys" {
                            "단축키"
                        } else if self.main_switch(section) == Some(key) {
                            "사용 여부"
                        } else {
                            section.label(game)
                        };
                        (("finder-field", key as usize), role)
                    }
                };
                widgets::settings_control_hover(
                    widgets::settings_choice(false, theme, scale),
                    false,
                    theme,
                )
                .flex_shrink_0()
                .min_h(theme.px(38., scale))
                .gap(theme.px(10., scale))
                .child(widgets::section_icon(section, theme.px(16., scale)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .child(location),
                )
                .debug_selector(move || match hit {
                    Hit::Section(section) => {
                        format!("settings-finder-section:{}", section.token())
                    }
                    Hit::Live(field) if section == SettingsSection::General => {
                        format!("settings-finder-home:{field:?}")
                    }
                    Hit::Live(field) => format!("settings-finder-live:{field:?}"),
                    Hit::Key(key) => format!("settings-finder-result:{key:?}"),
                })
                .pressable(
                    id,
                    true,
                    cx.listener(move |this, _, window, cx| this.open_hit(hit, window, cx)),
                )
            }));
        widgets::scroll_area(list, &self.finder.scroll, "settings-finder", scale)
            .flex_1()
            .min_h_0()
            .min_w_0()
    }
}
