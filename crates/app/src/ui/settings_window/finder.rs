use exile_core::{
    game::Game,
    settings::{Hotkey, KeyName, Modifiers, SettingKey},
    typed_text::contains_composed,
};
use gpui::{
    App, Context, Div, Entity, Focusable, ScrollHandle, Subscription, Window, div, point,
    prelude::*, px,
};

use super::{
    SettingsSection, SettingsWindow,
    finder_routes::{FinderHome, destination},
};
use crate::{
    copy::{display, feature},
    ui::{
        text_input::TextInput,
        theme::{self, Theme},
        widgets::{self, Pressable as _},
    },
};

pub(super) struct Finder {
    pub(super) input: Entity<TextInput>,
    scroll: ScrollHandle,
    _updates: Subscription,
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
        Self {
            input,
            scroll: ScrollHandle::new(),
            _updates: updates,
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
    Home(FinderHome),
    Key(SettingKey),
}

struct ResultRow {
    hit: Hit,
    section: SettingsSection,
    label: &'static str,
}

fn matches(game: Game, query: &str) -> Vec<ResultRow> {
    let query = query.to_lowercase();
    let mut hits = Vec::new();
    let mut consider = |hit, section: SettingsSection, label: &'static str| {
        let label_lower = label.to_lowercase();
        let rank = if query == label_lower {
            0
        } else if contains_composed(&label_lower, &query) {
            1
        } else if let Hit::Key(key) = hit {
            let path = if key.section().is_empty() {
                key.name().to_owned()
            } else {
                format!("{}.{}", key.section(), key.name())
            };
            if path == query {
                0
            } else if path.contains(&query)
                || (key.section() == "hotkeys" && contains_composed("단축키", &query))
                || contains_composed(&section.label(game).to_lowercase(), &query)
            {
                2
            } else {
                return;
            }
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

    for (home, label) in [
        (FinderHome::Theme, display::THEME),
        (FinderHome::Font, "글꼴"),
        (FinderHome::Size, "글자 크기"),
        (FinderHome::Opacity, display::OPACITY),
        (FinderHome::AutoClose, "게임 종료 후 자동 종료"),
        (FinderHome::Windows, "창별 설정"),
        (FinderHome::Hold, feature::HOLD_VIEW),
    ] {
        consider(Hit::Home(home), SettingsSection::General, label);
    }
    for (_, sections) in SettingsSection::GROUPS {
        for &section in sections {
            if section.shown_in(game) {
                consider(Hit::Section(section), section, section.label(game));
            }
        }
    }
    for key in SettingKey::ALL {
        if let Some(dest) = destination(game, key) {
            consider(Hit::Key(key), dest.section, key.label(game));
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
                    Hit::Home(home) => (("finder-home", home as usize), section.label(game)),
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
                    Hit::Home(home) => format!("settings-finder-home:{home:?}"),
                    Hit::Key(key) => format!("settings-finder-result:{key:?}"),
                })
                .pressable(
                    id,
                    true,
                    cx.listener(move |this, _, window, cx| match hit {
                        Hit::Section(section) => this.select_section(section, window, cx),
                        Hit::Home(home) => this.open_finder_home(home, window, cx),
                        Hit::Key(key) => this.open_finder_key(key, window, cx),
                    }),
                )
            }));
        widgets::scroll_area(list, &self.finder.scroll, "settings-finder", scale)
            .flex_1()
            .min_h_0()
            .min_w_0()
    }
}
