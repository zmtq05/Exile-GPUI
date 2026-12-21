use super::{SettingsWindow, rows::edit_button};
use crate::ui::{
    pending_settings::PendingValue,
    settings_window::{ButtonPress, InputPress},
    text_input::TextInput,
    theme::{self, Theme},
    widgets,
};
use exile_core::{
    game::Game,
    rune_ninja::parse_hex_rgb,
    settings::{SettingKey::*, StashNinjaSettings},
    stash_ninja::config::{Config, Edit, Field, ProfileText, Scope},
};
use gpui::{Context, Div, Entity, Subscription, div, prelude::*};

/// 상류 프로필 입력란의 순서: 단위, 상한, 하한.
const FIELDS: [(Field, &str); 3] = [
    (Field::Unit, "단위 (c, e, d, %)"),
    (Field::Top, "상한"),
    (Field::Bot, "하한"),
];

use std::{cell::RefCell, rc::Rc};

type OnEdit = Box<dyn Fn(&Edit)>;

pub(in crate::ui::settings_window) struct StashPage {
    config: Option<Rc<RefCell<Config>>>,
    error: Option<String>,
    tab: Option<(String, i32)>,
    changed: Option<OnEdit>,
    /// 입력란이 보이는 프로필. 바뀔 때만 입력란을 다시 채워 쓰는 중인 글을 덮지 않는다.
    scope: Option<Scope>,
    inputs: Vec<ProfileInput>,
}

struct ProfileInput {
    index: usize,
    field: Field,
    entity: Entity<TextInput>,
    _observer: Subscription,
}

impl StashPage {
    pub(in crate::ui::settings_window) fn new(cx: &mut Context<SettingsWindow>) -> Self {
        let inputs = (0..5)
            .flat_map(|index| FIELDS.map(|(field, _)| (index, field)))
            .map(|(index, field)| {
                let entity = cx.new(|cx| TextInput::new("", cx));
                let observer = cx.observe(&entity, move |view, _, cx| {
                    view.stash_profile_typed(index, cx);
                });
                ProfileInput {
                    index,
                    field,
                    entity,
                    _observer: observer,
                }
            })
            .collect();
        Self {
            config: None,
            error: None,
            tab: None,
            scope: None,
            inputs,
            changed: None,
        }
    }

    pub(in crate::ui::settings_window) fn inputs(
        &self,
    ) -> impl Iterator<Item = &Entity<TextInput>> {
        self.inputs.iter().map(|input| &input.entity)
    }

    /// 한 프로필 칸의 세 입력란 글.
    fn text(&self, index: usize, cx: &gpui::App) -> ProfileText {
        let mut text = ProfileText::default();
        for input in self.inputs.iter().filter(|i| i.index == index) {
            text.set(input.field, input.entity.read(cx).text().to_owned());
        }
        text
    }

    /// 프로필 단위 검사가 게임마다 다르다(PoE1은 엑잘이 없다).
    fn game(&self) -> Game {
        self.config.as_ref().map_or(Game::Poe2, |c| c.borrow().game)
    }
    fn bookmarks(&self) -> bool {
        self.config
            .as_ref()
            .is_some_and(|c| c.borrow().any_bookmarking())
    }
}

/// 설정 창에 보일 탭 이름. PoE1은 화석과 공명기를 함께 담는 탭을 카카오 리그 이름 `탐광`으로,
/// 나머지는 탭에 든 아이템의 카카오 이름(poedb.tw/kr의 `비범한 환영의 오브`, `연마의 기폭제`,
/// `결전 실낱` 등)으로 부른다.
fn tab_label(game: Game, id: &str) -> &str {
    match (game, id) {
        (Game::Poe1, "currency1") => "화폐 1",
        (Game::Poe1, "currency2") => "화폐 2",
        (Game::Poe1, "currency3") => "화폐 3",
        (Game::Poe1, "threads") => "실낱",
        (Game::Poe1, "delve") => "탐광",
        (Game::Poe1, "blight") => "성유",
        (Game::Poe1, "ultimatum") => "기폭제",
        (_, "currency1") => "화폐",
        (_, "runes1") => "룬 1",
        (_, "runes2") => "룬 2",
        (_, "soulcores") => "영혼핵",
        (_, "idols") => "우상",
        (_, "essences") => "에센스",
        (_, "breach") => "균열",
        (_, "delirium") => "환영",
        (_, "ritual") => "의식",
        (_, "expedition") => "탐험",
        (_, "abyss") => "심연",
        (_, "fragments") => "조각",
        (_, other) => other,
    }
}

impl SettingsWindow {
    /// 프로필 입력란. `index`는 0부터 센다.
    pub fn stash_profile_input(&self, index: usize, field: Field) -> Option<&Entity<TextInput>> {
        self.stash
            .inputs
            .iter()
            .find(|i| i.index == index && i.field == field)
            .map(|i| &i.entity)
    }

    pub fn set_stash_config(
        &mut self,
        config: Result<Option<Rc<RefCell<Config>>>, String>,
        tab: Option<(String, i32)>,
        attached: bool,
        changed: impl Fn(&Edit) + 'static,
        cx: &mut Context<Self>,
    ) {
        let bookmarks = self.stash.bookmarks();
        let page = &mut self.stash;
        (page.config, page.error) = match config {
            Ok(config) => (config, None),
            Err(e) => (None, Some(e)),
        };
        page.tab = tab;
        page.changed = attached.then(|| Box::new(changed) as _);
        self.refresh_stash_scope(bookmarks, cx);
    }

    fn edit_stash(&mut self, edit: &Edit, cx: &mut Context<Self>) {
        let page = &self.stash;
        let (Some(config), Some(changed)) = (&page.config, &page.changed) else {
            return;
        };
        let bookmarks = page.bookmarks();
        if config
            .borrow_mut()
            .apply(edit, |_| page.tab.as_ref().map_or(0, |(_, gap)| *gap))
        {
            changed(edit);
            self.refresh_stash_scope(bookmarks, cx);
        }
    }

    fn refresh_stash_scope(&mut self, bookmarks: bool, cx: &mut Context<Self>) {
        let page = &mut self.stash;
        let config = page.config.as_ref().map(|c| c.borrow());
        let scope = config.as_ref().and_then(|c| {
            if c.use_global {
                Some(Scope::Global)
            } else {
                page.tab.as_ref().map(|(id, _)| Scope::Tab(id.clone()))
            }
        });
        if scope != page.scope {
            page.scope = scope;
            let profiles = config
                .as_ref()
                .zip(page.scope.as_ref())
                .map(|(c, s)| match s {
                    Scope::Global => c.global,
                    Scope::Tab(id) => c.tab(id).profiles,
                });
            for input in &page.inputs {
                let text = profiles
                    .map(|p| ProfileText::of(&p[input.index]).get(input.field).to_owned())
                    .unwrap_or_default();
                input
                    .entity
                    .update(cx, |entity, cx| entity.set_text(text, cx));
            }
        }
        if bookmarks && !page.bookmarks() {
            self.edits.reset_stash_bookmark_colors(cx);
        }
        cx.notify();
    }

    fn stash_profile_typed(&mut self, index: usize, cx: &mut Context<Self>) {
        let page = &self.stash;
        let Some(scope) = page.scope.clone() else {
            return;
        };
        if page
            .inputs
            .iter()
            .any(|i| i.index == index && i.entity.read(cx).is_composing())
        {
            return;
        }
        let text = page.text(index, cx);
        self.edit_stash(&Edit::Profile { scope, index, text }, cx);
        cx.notify();
    }

    fn stash_edit_button(
        &self,
        label: &'static str,
        id: &'static str,
        edit: Edit,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        edit_button(
            label,
            id.into(),
            true,
            cx.global::<Theme>(),
            scale,
            cx,
            move |view, cx| view.edit_stash(&edit, cx),
        )
    }

    fn stash_toggle(
        &self,
        id: &'static str,
        checked: bool,
        edit: Edit,
        cx: &Context<Self>,
        scale: f32,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        Self::bind_button(
            widgets::settings_control_hover(widgets::settings_toggle(checked, theme, scale), false)
                .id(id)
                .debug_selector(move || format!("{id}:{checked}")),
            true,
            ButtonPress::Left,
            cx,
            move |view, cx| view.edit_stash(&edit, cx),
        )
    }

    fn stash_row(
        &self,
        label: &'static str,
        control: impl IntoElement,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label(label, None, theme, scale))
                .child(control),
        )
    }

    fn stash_note(text: &'static str, theme: &Theme, scale: f32) -> Div {
        widgets::settings_card_row(theme, scale)
            .child(widgets::settings_secondary(theme, scale).child(text))
    }

    /// 상류 `Settings_stash_profiles`: 다섯 칸마다 단위, 상한, 하한.
    fn stash_profiles(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let page = &self.stash;
        let texts: Vec<_> = (0..5).map(|i| page.text(i, cx)).collect();
        let width = theme.px(64., scale);
        let label_width = theme.px(110., scale);
        let cell = |input: &ProfileInput| {
            let valid = !texts[input.index].invalid(input.field, page.game());
            let name = format!("stash-profile-{}-{:?}", input.index + 1, input.field);
            let state = format!("{name}-{}", if valid { "valid" } else { "invalid" });
            // 입력란 이름은 늘 같고, 검사 결과는 안쪽 테두리에 따로 붙인다.
            div().w(width).flex().debug_selector(move || name).child(
                div()
                    .flex_1()
                    .flex()
                    .border_1()
                    .border_color(if valid {
                        theme::SETTINGS_CONTROL_BORDER
                    } else {
                        theme::DANGER
                    })
                    .debug_selector(move || state)
                    .child(
                        widgets::input_with_placeholder(input.entity.clone(), None, theme, scale)
                            .capture_any_mouse_down(Self::input_press(
                                &input.entity,
                                InputPress::Left,
                                cx,
                            )),
                    ),
            )
        };
        let header = div()
            .flex()
            .gap(theme.px(6., scale))
            .child(div().w(label_width).child("프로필"))
            .children((1..=5).map(|n| div().w(width).flex().justify_center().child(n.to_string())));
        let game = page.game();
        let rows = FIELDS.map(|(field, label)| {
            // 상류 PoE1 프로필은 엑잘 단위를 받지 않는다.
            let label = match (field, game) {
                (Field::Unit, Game::Poe1) => "단위 (c, d, %)",
                _ => label,
            };
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(div().w(label_width).child(label))
                .children(page.inputs.iter().filter(|i| i.field == field).map(cell))
        });
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_col()
                .gap(theme.px(4., scale))
                .child(header)
                .children(rows)
                .child(widgets::settings_secondary(theme, scale).child(
                    "단위를 비우면 그 프로필은 꺼집니다. 오버레이에서 숫자키 1~5로 프로필을 고릅니다.",
                )),
        )
    }

    /// 상류 `Settings_stash`의 아래쪽: 공통 프로필과 열린 탭 설정. 고치는 즉시 반영한다.
    fn stash_tab_settings(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let card = |rows: Vec<Div>| widgets::settings_card_rows(rows, theme, scale).flex_shrink_0();
        let page = &self.stash;
        if let Some(error) = &page.error {
            return card(vec![
                widgets::settings_card_row(theme, scale)
                    .debug_selector(|| "stash-config-failed".into())
                    .child(widgets::settings_secondary(theme, scale).child(format!(
                        "탭 설정 파일을 읽지 못해 고칠 수 없습니다. 원본 파일은 그대로 둡니다. ({error})"
                    ))),
            ]);
        }
        let Some(config) = &page.config else {
            return card(vec![
                Self::stash_note(
                    "게임에 연결하면 탭 설정과 프로필을 고칠 수 있습니다.",
                    theme,
                    scale,
                )
                .debug_selector(|| "stash-config-unloaded".into()),
            ]);
        };
        let config = config.borrow();
        let global = self.stash_toggle(
            "stash-use-global",
            config.use_global,
            Edit::UseGlobal(!config.use_global),
            cx,
            scale,
        );
        let mut common = vec![self.stash_row("모든 탭에 공통 프로필 쓰기", global, scale, cx)];
        if config.use_global {
            common.push(self.stash_profiles(scale, cx));
        }
        let mut tab_rows = Vec::new();
        match &page.tab {
            None => tab_rows.push(
                Self::stash_note(
                    "열린 탭: 없음. 창고 탭의 아이템 위에서 Omni 키를 길게 누르면 그 탭 설정이 여기 나옵니다.",
                    theme,
                    scale,
                )
                .debug_selector(|| "stash-tab-none".into()),
            ),
            Some((id, gap)) => {
                let tab = config.tab(id);
                tab_rows.push(
                    widgets::settings_card_row(theme, scale)
                        .debug_selector({
                            let id = id.clone();
                            move || format!("stash-tab:{id}")
                        })
                        .child(format!("열린 탭: {}", tab_label(config.game, id))),
                );
                let gap = tab.gap.unwrap_or(*gap);
                let step = |label, name, wider| {
                    self.stash_edit_button(
                        label,
                        name,
                        Edit::Gap {
                            tab: id.clone(),
                            wider,
                        },
                        scale,
                        cx,
                    )
                };
                let stepper = widgets::number_stepper(
                    step("-", "stash-gap-minus", false),
                    widgets::settings_stepper_value(theme, scale)
                        .debug_selector(move || format!("stash-gap:{gap}"))
                        .child(gap.to_string()),
                    step("+", "stash-gap-plus", true),
                    theme,
                    scale,
                );
                tab_rows.push(self.stash_row(
                    "칸 간격 (px)",
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(6., scale))
                        .child(stepper)
                        .child(self.stash_edit_button(
                            "기본값",
                            "stash-gap-reset",
                            Edit::GapReset(id.clone()),
                            scale,
                            cx,
                        )),
                    scale,
                    cx,
                ));
                tab_rows.push(Self::stash_note(
                    "간격을 바꾸면 게임으로 돌아갔을 때 칸마다 번호가 보입니다. 커서를 칸 위로 옮기면 시세로 돌아갑니다.",
                    theme,
                    scale,
                ));
                let folder = self.stash_toggle(
                    "stash-in-folder",
                    tab.in_folder,
                    Edit::Folder(id.clone()),
                    cx,
                    scale,
                );
                tab_rows.push(self.stash_row("폴더 안의 탭", folder, scale, cx));
                let bookmarking = self.stash_toggle(
                    "stash-bookmarking",
                    tab.bookmarking,
                    Edit::Bookmarking(id.clone()),
                    cx,
                    scale,
                );
                tab_rows.push(self.stash_row("북마크", bookmarking, scale, cx));
                if tab.bookmarking {
                    tab_rows.push(Self::stash_note(
                        "칸 위에서 Space로 더하고 왼쪽 Alt로 뺍니다. Shift나 Ctrl과 1~5로 묶음을 고르고, 목록의 정규식 칸을 누르면 검색어를 복사합니다.",
                        theme,
                        scale,
                    ));
                }
                if !config.use_global {
                    tab_rows.push(self.stash_profiles(scale, cx));
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(card(common))
            .child(card(tab_rows))
    }

    /// 상류 `stash-ninja` 설정. 위쪽은 저장해야 반영되는 설정이고, 아래쪽 탭 설정은 즉시 반영한다.
    pub(in crate::ui::settings_window) fn stash_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let s = &self.edits.pending.pending().stash_ninja;
        let enabled = s.enabled;
        let ready = enabled && !self.is_applying(cx);
        let field = |key, placeholder| {
            if enabled {
                self.text_field(key, placeholder, scale, cx)
            } else {
                div().flex_1().min_w_0().child(widgets::read_only_field(
                    self.edit_input(key)
                        .expect("입력 칸")
                        .read(cx)
                        .text()
                        .to_owned(),
                    theme,
                    scale,
                ))
            }
        };
        // 설정 파일은 두 게임이 함께 쓰므로 리그는 게임마다 따로 고른다.
        let league = if self.poe1 {
            StashNinjaLeaguePoe1
        } else {
            StashNinjaLeague
        };
        let mut rows = vec![self.field_row(
            league,
            Some(league.label()),
            field(league, Some("비우면 활성 리그 자동 선택")),
            scale,
            cx,
        )];
        let mut toggles = vec![
            (StashNinjaControllerMode, s.controller_mode),
            (StashNinjaHistory, s.history),
        ];
        // 상류 PoE1은 엑잘 환산을 보이지 않는다.
        if !self.poe1 {
            toggles.push((StashNinjaShowExalt, s.show_exalt));
        }
        rows.extend(toggles.into_iter().map(|(key, value)| {
            self.toggle_row_enabled(key, key.label(), value, enabled, scale, cx)
        }));
        let mut display = vec![
            self.field_row(
                StashNinjaFontSize,
                Some(super::STASH_FONT.label),
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(self.number_control(&super::STASH_FONT, enabled, scale, cx))
                    .child(edit_button(
                        "앱 글자 크기",
                        "stash-font-reset".into(),
                        ready && s.font_size != 0,
                        theme,
                        scale,
                        cx,
                        |this, cx| {
                            this.edits.set(StashNinjaFontSize, PendingValue::Number(0));
                            this.edits
                                .field_mut(StashNinjaFontSize)
                                .reset("0".into(), cx);
                            cx.notify();
                        },
                    )),
                scale,
                cx,
            ),
        ];
        let defaults = StashNinjaSettings::default();
        let mut colors = vec![
            (StashNinjaTextColor, &s.text_color, defaults.text_color),
            (
                StashNinjaBackgroundColor,
                &s.background_color,
                defaults.background_color,
            ),
        ];
        // 상류처럼 북마크를 켠 탭이 있을 때만 북마크 색을 보인다.
        if self.stash.bookmarks() {
            colors.extend([
                (
                    StashNinjaBookmarkTextColor,
                    &s.bookmark_text_color,
                    defaults.bookmark_text_color,
                ),
                (
                    StashNinjaBookmarkBackgroundColor,
                    &s.bookmark_background_color,
                    defaults.bookmark_background_color,
                ),
            ]);
        }
        for (key, value, default) in colors {
            display.push(
                self.field_row(
                    key,
                    Some(key.label()),
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(6., scale))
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
                            format!("stash-reset-{}", key.name()),
                            ready,
                            theme,
                            scale,
                            cx,
                            move |this, cx| {
                                this.edits.field_mut(key).reset(default.clone(), cx);
                                this.edits.set(key, PendingValue::Text(default.clone()));
                                cx.notify();
                            },
                        )),
                    scale,
                    cx,
                ),
            );
        }
        // PoE2만 조각 탭과 전용 탭에 함께 있는 아이템이 있다. 꺼 두면 게임처럼 조각 탭을 연다.
        let dedicated = (!self.poe1).then(|| {
            let mut rows = vec![
                widgets::settings_card_row(theme, scale).child("겹치는 아이템을 전용 탭으로 열기"),
                Self::stash_note(
                    "조각 탭에도 있는 아이템을 Omni 키로 길게 누를 때 엽니다. 끄면 조각 탭을 엽니다.",
                    theme,
                    scale,
                ),
            ];
            rows.extend(
                [
                    (StashNinjaOpenBreachTab, s.open_breach_tab),
                    (StashNinjaOpenDeliriumTab, s.open_delirium_tab),
                    (StashNinjaOpenRitualTab, s.open_ritual_tab),
                    (StashNinjaOpenAbyssTab, s.open_abyss_tab),
                ]
                .into_iter()
                .map(|(key, value)| {
                    self.toggle_row_enabled(key, key.label(), value, enabled, scale, cx)
                }),
            );
            rows
        });
        let dim = |card: Div| {
            card.flex_shrink_0()
                .when(!enabled, |card| card.opacity(0.55))
        };
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(StashNinjaEnabled, enabled, scale, cx))
            .child(dim(widgets::settings_card_rows(rows, theme, scale)))
            .child(dim(widgets::settings_card_rows(display, theme, scale)))
            .when_some(dedicated, |section, rows| {
                section.child(dim(widgets::settings_card_rows(rows, theme, scale)))
            })
            .when(self.edits.pending.base().stash_ninja.enabled, |section| {
                section.child(self.stash_tab_settings(scale, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::tab_label;
    use exile_core::game::Game;

    #[test]
    fn poe1_tabs_use_kakao_item_names_instead_of_ids() {
        for (id, label) in [
            ("currency1", "화폐 1"),
            ("currency2", "화폐 2"),
            ("currency3", "화폐 3"),
            ("fragments", "조각"),
            ("threads", "실낱"),
            ("essences", "에센스"),
            ("delve", "탐광"),
            ("blight", "성유"),
            ("delirium", "환영"),
            ("ultimatum", "기폭제"),
        ] {
            assert_eq!(tab_label(Game::Poe1, id), label, "{id}");
        }
        assert_eq!(tab_label(Game::Poe2, "currency1"), "화폐");
    }
}
