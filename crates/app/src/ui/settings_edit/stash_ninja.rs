use super::{SettingsWindow, rows::edit_button};
use crate::ui::{
    icon_set::IconSet,
    pending_settings::PendingValue,
    settings_window::{ButtonPress, InputPress, SettingsEvent},
    text_input::TextInput,
    theme::{self, Theme},
    widgets,
};
use exile_core::{
    game::Game,
    rune_ninja::parse_hex_rgb,
    settings::{SettingKey::*, StashNinjaSettings},
    stash_ninja::{
        Profile, Unit,
        config::{Config, Edit, Field, ProfileText, Scope},
    },
};
use gpui::{Context, Div, Entity, SharedString, Subscription, div, prelude::*};

/// 프로필 줄에서 입력란의 순서. `하한 ~ 상한`으로 읽힌다.
const FIELDS: [Field; 2] = [Field::Bot, Field::Top];

/// 탭별 설정과 공통 프로필의 사본. 고친 내용은 `SettingsEvent::StashNinja`로 보내고,
/// 앱이 반영한 값을 `set_stash_config`로 다시 받는다.
pub(in crate::ui::settings_window) struct StashPage {
    /// 앱이 아직 설정 파일을 읽지 않았거나 읽지 못했으면 `None`이고 고칠 수 없다.
    config: Option<Config>,
    /// 설정 파일을 읽지 못한 까닭.
    error: Option<String>,
    /// 열린 탭과 지금 칸 간격.
    tab: Option<(String, i32)>,
    /// 입력란이 보이는 프로필. 바뀔 때만 입력란을 다시 채워 쓰는 중인 글을 덮지 않는다.
    scope: Option<Scope>,
    /// 칸마다 고른 단위. 상한과 하한이 맞지 않는 동안에도 고른 것을 보여 준다.
    units: [Option<Unit>; 5],
    inputs: Vec<ProfileInput>,
    /// 칸마다 앱이 아직 반영을 알리지 않은 마지막으로 보낸 값. 빠르게 되돌린 입력도 보내려고
    /// 저장값 대신 이것과 견준다. 앱의 반영 응답이 오면 비우고 입력과 다시 맞춘다.
    sent: [Option<Profile>; 5],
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
            .flat_map(|index| FIELDS.map(|field| (index, field)))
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
            units: [None; 5],
            inputs,
            sent: [None; 5],
        }
    }

    pub(in crate::ui::settings_window) fn inputs(
        &self,
    ) -> impl Iterator<Item = &Entity<TextInput>> {
        self.inputs.iter().map(|input| &input.entity)
    }

    fn scope(&self) -> Option<Scope> {
        let config = self.config.as_ref()?;
        if config.use_global {
            Some(Scope::Global)
        } else {
            self.tab.as_ref().map(|(id, _)| Scope::Tab(id.clone()))
        }
    }

    /// 한 프로필 칸의 단위와 두 입력란 글.
    fn text(&self, index: usize, cx: &gpui::App) -> ProfileText {
        let mut text = ProfileText {
            unit: self.units[index],
            ..ProfileText::default()
        };
        for input in self.inputs.iter().filter(|i| i.index == index) {
            text.set(input.field, input.entity.read(cx).text().to_owned());
        }
        text
    }

    /// 고를 수 있는 단위가 게임마다 다르다(PoE1은 엑잘이 없다).
    fn game(&self) -> Game {
        self.config.as_ref().map_or(Game::Poe2, |c| c.game)
    }

    fn profiles(&self, scope: &Scope) -> Option<[Profile; 5]> {
        let config = self.config.as_ref()?;
        Some(match scope {
            Scope::Global => config.global,
            Scope::Tab(id) => config.tab(id).profiles,
        })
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

    /// 앱이 반영한 탭 설정. `Ok(None)`은 아직 읽지 않았고 `Err`는 읽지 못했다.
    /// `tab`은 열렸거나 게임 창이 뒤로 가서 접힌 탭과 지금 간격이다.
    pub fn set_stash_config(
        &mut self,
        config: Result<Option<Config>, String>,
        tab: Option<(String, i32)>,
        cx: &mut Context<Self>,
    ) {
        let (config, error) = match config {
            Ok(config) => (config, None),
            Err(e) => (None, Some(e)),
        };
        let page = &mut self.stash;
        if page.config == config && page.error == error && page.tab == tab {
            return;
        }
        let config_changed = page.config != config;
        let bookmarks_hidden = page.config.as_ref().is_some_and(Config::any_bookmarking)
            && !config.as_ref().is_some_and(Config::any_bookmarking);
        page.config = config;
        page.error = error;
        page.tab = tab;
        page.sent = [None; 5];
        let scope = page.scope();
        if scope == page.scope {
            // 보낸 뒤 더 고친 입력이 반영과 다르면 다시 보낸다.
            if config_changed {
                for index in 0..5 {
                    self.stash_profile_typed(index, cx);
                }
            }
        } else {
            page.scope = scope.clone();
            let profiles = scope.as_ref().and_then(|s| page.profiles(s));
            page.units = profiles.map_or([None; 5], |p| p.map(|profile| profile.unit));
            for input in &page.inputs {
                let text = profiles
                    .map(|p| ProfileText::of(&p[input.index]).get(input.field).to_owned())
                    .unwrap_or_default();
                input
                    .entity
                    .update(cx, |entity, cx| entity.set_text(text, cx));
            }
        }
        if bookmarks_hidden {
            self.edits.reset_stash_bookmark_colors(cx);
        }
        cx.notify();
    }

    /// 상류처럼 받을 수 있는 입력이면 바로 보낸다. 하한과 상한은 함께 검사해, 한쪽만 고쳐
    /// 범위가 맞지 않으면 둘 다 빨간 테두리로 두고 맞춰지면 단위와 함께 보낸다.
    /// 입력과 반영 응답 모두 여기서 보낸다. 그 칸의 입력란 중 하나라도 입력기 조합 중이면
    /// 확정되지 않은 글을 보내지 않고, 조합이 끝나 입력란이 다시 알릴 때 보낸다.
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
            // 조합 중인 글 위에 빈칸 안내가 겹치지 않게 다시 그린다.
            cx.notify();
            return;
        }
        let text = page.text(index, cx);
        let last = page.sent[index].or_else(|| page.profiles(&scope).map(|p| p[index]));
        if let Some(profile) = text.parse()
            && last != Some(profile)
        {
            self.stash.sent[index] = Some(profile);
            cx.emit(SettingsEvent::StashNinja(Edit::Profile {
                scope,
                index,
                text,
            }));
        }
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
            move |_, cx| cx.emit(SettingsEvent::StashNinja(edit.clone())),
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
            move |_, cx| cx.emit(SettingsEvent::StashNinja(edit.clone())),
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

    /// 단위 하나를 고르는 단추. `None`은 프로필을 끈다. 화폐는 그림으로, 그림이 없는 옛 데이터
    /// 팩에서는 이름으로 보인다.
    fn stash_unit_choice(
        &self,
        index: usize,
        unit: Option<Unit>,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let icon = unit
            .zip(cx.try_global::<IconSet>())
            .and_then(|(unit, icons)| icons.currency(unit, theme.px(18., scale)));
        let (name, label) = match unit {
            None => ("Off", "끔"),
            Some(Unit::Chaos) => ("Chaos", "카오스"),
            Some(Unit::Exalted) => ("Exalted", "엑잘티드"),
            Some(Unit::Divine) => ("Divine", "디바인"),
            Some(Unit::Trend) => ("Trend", "7일 변동률"),
        };
        let selected = self.stash.units[index] == unit;
        let id = format!("stash-unit-{}-{name}", index + 1);
        let selector = format!("{id}:{selected}");
        let text = if icon.is_some() { "" } else { label };
        Self::bind_button(
            widgets::settings_gem_choice(text.into(), selected, true, theme, scale)
                .children(icon.map(|icon| icon.opacity(if selected { 1. } else { 0.45 })))
                .id(SharedString::from(id))
                .debug_selector(move || selector),
            true,
            ButtonPress::Left,
            cx,
            move |view, cx| {
                view.stash.units[index] = unit;
                view.stash_profile_typed(index, cx);
            },
        )
    }

    /// 상류 `Settings_stash_profiles`: 프로필마다 한 줄에서 단위 하나를 고르고 하한과 상한을 적는다.
    fn stash_profiles(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let page = &self.stash;
        let number_width = theme.px(48., scale);
        let input_width = theme.px(80., scale);
        let tilde_width = theme.px(14., scale);
        let gap = theme.px(6., scale);
        let row = || div().flex().items_center().gap(gap);
        let input =
            |input: &ProfileInput, valid: bool| {
                let name = format!("stash-profile-{}-{:?}", input.index + 1, input.field);
                let state = format!("{name}-{}", if valid { "valid" } else { "invalid" });
                let empty = input.entity.read(cx).text().is_empty();
                // 입력란 이름은 늘 같고, 검사 결과는 안쪽 테두리에 따로 붙인다.
                div()
                    .w(input_width)
                    .flex()
                    .debug_selector(move || name)
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .border_1()
                            .border_color(if valid {
                                gpui::transparent_black()
                            } else {
                                theme::DANGER.into()
                            })
                            .debug_selector(move || state)
                            .child(
                                widgets::input_with_placeholder(
                                    input.entity.clone(),
                                    empty.then_some("제한 없음"),
                                    theme,
                                    scale,
                                )
                                .capture_any_mouse_down(
                                    Self::input_press(&input.entity, InputPress::Left, cx),
                                ),
                            ),
                    )
            };
        let header = widgets::settings_secondary(theme, scale).child(
            row()
                .child(div().w(number_width).child("프로필"))
                .child(div().flex_1().child("시세 단위"))
                .child(
                    div()
                        .w(input_width * 2. + tilde_width + gap * 2.)
                        .child("표시할 시세"),
                ),
        );
        let rows = (0..5).map(|index| {
            let text = page.text(index, cx);
            let units = std::iter::once(None)
                .chain(Unit::choices(page.game()).iter().copied().map(Some))
                .map(|unit| self.stash_unit_choice(index, unit, scale, cx));
            let [low, high] = FIELDS.map(|field| {
                page.inputs
                    .iter()
                    .find(|i| i.index == index && i.field == field)
                    .map(|i| input(i, !text.invalid(field)))
            });
            row()
                .child(div().w(number_width).child((index + 1).to_string()))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_wrap()
                        .gap(theme.px(4., scale))
                        .children(units),
                )
                .child(
                    row()
                        // 꺼진 프로필의 범위는 쓰이지 않는다.
                        .when(page.units[index].is_none(), |range| range.opacity(0.45))
                        .children(low)
                        .child(div().w(tilde_width).flex().justify_center().child("~"))
                        .children(high),
                )
        });
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_col()
                .gap(gap)
                .child(header)
                .children(rows)
                .child(
                    widgets::settings_secondary(theme, scale)
                        .child("오버레이에서 숫자키 1~5로 프로필을 고릅니다."),
                ),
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
                let gap = *gap;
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
        let mut toggles = vec![StashNinjaControllerMode, StashNinjaHistory];
        // 상류 PoE1은 엑잘 환산을 보이지 않는다.
        if !self.poe1 {
            toggles.push(StashNinjaShowExalt);
        }
        rows.extend(
            toggles
                .into_iter()
                .map(|key| self.toggle_row_enabled(key, key.label(), enabled, scale, cx)),
        );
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
                        ready
                            && self
                                .edit_input(StashNinjaFontSize)
                                .is_some_and(|input| input.read(cx).text() != "0"),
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
        if self
            .stash
            .config
            .as_ref()
            .is_some_and(Config::any_bookmarking)
        {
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
                    StashNinjaOpenBreachTab,
                    StashNinjaOpenDeliriumTab,
                    StashNinjaOpenRitualTab,
                    StashNinjaOpenAbyssTab,
                ]
                .into_iter()
                .map(|key| {
                    self.toggle_row_enabled(key, key.label(), enabled, scale, cx)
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
            .child(self.module_switch(StashNinjaEnabled, scale, cx))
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
