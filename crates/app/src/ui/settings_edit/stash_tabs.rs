use super::{super::SettingsStore, SettingHint, hint_label};
use crate::copy::hotkey::{
    self,
    HintPart::{Keys, Text},
    HoldKind,
};
use crate::ui::{
    icon_set::IconSet,
    settings_window::SettingsEvent,
    text_input::TextInput,
    theme::Theme,
    widgets::{self, ButtonKind, Pressable as _},
};
use exile_core::{
    game::Game,
    stash_ninja::{
        Profile, Tab, Unit,
        config::{Config, Edit, Field, ProfileText, Scope},
    },
};
use gpui::{
    Context, Div, Entity, EventEmitter, SharedString, Stateful, Subscription, Window, div,
    prelude::*,
};

/// 프로필 줄에서 입력란의 순서. `하한 ~ 상한`으로 읽힌다.
const FIELDS: [Field; 2] = [Field::Bot, Field::Top];

/// 설정 `보관함 시세`의 탭 설정. 앱이 가진 탭별 설정과 공통 프로필의 사본을 보인다. 고친 내용은 `SettingsEvent::StashNinja`로 보내고,
/// 앱이 반영한 값을 `set_stash_config`로 다시 받는다.
pub(in crate::ui::settings_window) struct StashTabs {
    /// 앱이 아직 설정 파일을 읽지 않았거나 읽지 못했으면 `None`이고 고칠 수 없다.
    config: Option<Config>,
    /// 설정 파일을 읽지 못한 까닭.
    error: Option<String>,
    /// 열린 탭과 지금 칸 간격.
    tab: Option<(Tab, i32)>,
    /// 입력란이 보이는 프로필. 바뀔 때만 입력란을 다시 채워 쓰는 중인 글을 덮지 않는다.
    scope: Option<Scope>,
    /// 칸마다 고른 단위. 상한과 하한이 맞지 않는 동안에도 고른 것을 보여 준다.
    units: [Option<Unit>; 5],
    inputs: Vec<ProfileInput>,
    /// 칸마다 앱이 아직 반영을 알리지 않은 마지막으로 보낸 값. 빠르게 되돌린 입력도 보내려고
    /// 저장값 대신 이것과 견준다. 앱의 반영 응답이 오면 비우고 입력과 다시 맞춘다.
    sent: [Option<Profile>; 5],
    settings: Entity<SettingsStore>,
}

impl EventEmitter<SettingsEvent> for StashTabs {}

struct ProfileInput {
    index: usize,
    field: Field,
    entity: Entity<TextInput>,
    _observer: Subscription,
}

impl StashTabs {
    pub(in crate::ui::settings_window) fn new(
        settings: Entity<SettingsStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let inputs = (0..5)
            .flat_map(|index| FIELDS.map(|field| (index, field)))
            .map(|(index, field)| {
                let entity = cx.new(|cx| TextInput::new("", cx));
                let observer = cx.observe(&entity, move |view, _, cx| {
                    view.profile_typed(index, cx);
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
            settings,
        }
    }

    pub(in crate::ui::settings_window) fn inputs(
        &self,
    ) -> impl Iterator<Item = &Entity<TextInput>> {
        self.inputs.iter().map(|input| &input.entity)
    }

    pub(in crate::ui::settings_window) fn has_invalid_range(&self, cx: &gpui::App) -> bool {
        (0..self.units.len()).any(|index| self.text(index, cx).parse().is_none())
    }

    fn scope(&self) -> Option<Scope> {
        let config = self.config.as_ref()?;
        if config.use_global {
            Some(Scope::Global)
        } else {
            self.tab.map(|(id, _)| Scope::Tab(id))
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
            Scope::Tab(id) => config.tab(*id).profiles,
        })
    }

    fn last_profile(&self, index: usize) -> Option<Profile> {
        self.sent[index].or_else(|| self.profiles(self.scope.as_ref()?).map(|p| p[index]))
    }

    pub(super) fn input(&self, index: usize, field: Field) -> Option<&Entity<TextInput>> {
        self.inputs
            .iter()
            .find(|i| i.index == index && i.field == field)
            .map(|i| &i.entity)
    }

    pub(in crate::ui::settings_window) fn any_bookmarking(&self) -> bool {
        self.config.as_ref().is_some_and(Config::any_bookmarking)
    }

    pub(super) fn set_config(
        &mut self,
        config: Result<Option<Config>, String>,
        tab: Option<(Tab, i32)>,
        cx: &mut Context<Self>,
    ) {
        let (config, error) = match config {
            Ok(config) => (config, None),
            Err(e) => (None, Some(e)),
        };
        if self.config == config && self.error == error && self.tab == tab {
            return;
        }
        let config_changed = self.config != config;
        self.config = config;
        self.error = error;
        self.tab = tab;
        self.sent = [None; 5];
        let scope = self.scope();
        if scope == self.scope {
            // 보낸 뒤 더 고친 입력이 반영과 다르면 다시 보낸다.
            if config_changed {
                for index in 0..5 {
                    self.profile_typed(index, cx);
                }
            }
        } else {
            self.scope = scope;
            let profiles = scope.as_ref().and_then(|s| self.profiles(s));
            self.units = profiles.map_or([None; 5], |p| p.map(|profile| profile.unit));
            for input in &self.inputs {
                let text = profiles
                    .map(|p| ProfileText::of(&p[input.index]).get(input.field).to_owned())
                    .unwrap_or_default();
                input
                    .entity
                    .update(cx, |entity, cx| entity.set_text(text, cx));
            }
        }
        cx.notify();
    }

    /// 상류처럼 받을 수 있는 입력이면 바로 보낸다. 하한과 상한은 함께 검사해, 한쪽만 고쳐
    /// 범위가 맞지 않으면 둘 다 빨간 테두리로 두고 맞춰지면 단위와 함께 보낸다.
    fn profile_typed(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(scope) = self.scope else {
            return;
        };
        let text = self.text(index, cx);
        if let Some(profile) = text.parse()
            && self.last_profile(index) != Some(profile)
        {
            self.sent[index] = Some(profile);
            cx.emit(SettingsEvent::StashNinja(Edit::Profile {
                scope,
                index,
                text,
            }));
        }
        cx.notify();
    }

    /// 설정을 적용하는 동안에는 누름을 받지 않는다.
    fn edit(base: Div, id: &'static str, edit: Edit, cx: &Context<Self>) -> Stateful<Div> {
        base.debug_selector(move || id.into()).pressable(
            id,
            true,
            cx.listener(move |this, _, _, cx| {
                if !this.settings.read(cx).is_applying() {
                    cx.emit(SettingsEvent::StashNinja(edit.clone()));
                }
            }),
        )
    }

    fn toggle(
        id: &'static str,
        label: &'static str,
        checked: bool,
        edit: Edit,
        cx: &Context<Self>,
        scale: f32,
    ) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let toggle = widgets::settings_toggle(checked, theme, scale)
            .debug_selector(move || format!("{id}:{checked}"))
            .pressable(
                id,
                true,
                cx.listener(move |_, _, _, cx| {
                    cx.emit(SettingsEvent::StashNinja(edit.clone()));
                }),
            );
        widgets::switch_stop(toggle, label, checked, true, scale, cx)
    }

    fn row(
        label: &'static str,
        help: Option<SettingHint>,
        control: impl IntoElement,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(hint_label(label, label, help, theme, scale))
                .child(control),
        )
    }

    /// 단위 하나를 고르는 단추. `None`은 프로필을 끈다. 화폐는 그림으로, 그림이 없는 옛 데이터
    /// 팩에서는 이름으로 보인다.
    fn unit_choice(
        &self,
        index: usize,
        unit: Option<Unit>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let icon = unit
            .zip(cx.try_global::<IconSet>())
            .and_then(|(unit, icons)| icons.currency_in_cell(unit, theme.px(18., scale)));
        let (name, label) = match unit {
            None => ("Off", "끔"),
            Some(Unit::Chaos) => ("Chaos", "카오스"),
            Some(Unit::Exalted) => ("Exalted", "엑잘티드"),
            Some(Unit::Divine) => ("Divine", "디바인"),
            Some(Unit::Trend) => ("Trend", "7일 변동률"),
        };
        let selected = self.units[index] == unit;
        let id = format!("stash-unit-{}-{name}", index + 1);
        let selector = format!("{id}:{selected}");
        let text = if icon.is_some() { "" } else { label };
        widgets::tab_stop(
            widgets::joined_cell(
                text,
                selected,
                true,
                widgets::Surface::Settings,
                theme,
                scale,
            )
            // 꺼짐이 아니라 고르지 않은 단위라는 표시다.
            .children(icon.map(|icon| icon.opacity(if selected { 1. } else { 0.45 })))
            .debug_selector(move || selector)
            .pressable(
                SharedString::from(id),
                true,
                cx.listener(move |view, _, _, cx| {
                    view.units[index] = unit;
                    // 끄면 범위를 고칠 수 없다. 마지막 값도 잘못된 경우에만 두 칸을 비운다.
                    if unit.is_none() && view.text(index, cx).parse().is_none() {
                        let text = view
                            .last_profile(index)
                            .as_ref()
                            .map(ProfileText::of)
                            .filter(|text| text.parse().is_some())
                            .unwrap_or_default();
                        for input in view.inputs.iter().filter(|i| i.index == index) {
                            input.entity.update(cx, |entity, cx| {
                                entity.set_text(text.get(input.field), cx)
                            });
                        }
                    }
                    view.profile_typed(index, cx);
                }),
            ),
            true,
            cx,
        )
    }

    /// 상류 `Settings_stash_profiles`: 프로필마다 한 줄에서 단위 하나를 고르고 하한과 상한을 적는다.
    fn profile_rows(&self, scale: f32, cx: &Context<Self>) -> Div {
        use widgets::Disable;
        let theme = cx.global::<Theme>();
        let number_width = theme.px(48., scale);
        let input_width = theme.px(80., scale);
        let tilde_width = theme.px(14., scale);
        let gap = theme.px(6., scale);
        let row = || div().flex().items_center().gap(gap);
        let input = |input: &ProfileInput, valid: bool| {
            let name = format!("stash-profile-{}-{:?}", input.index + 1, input.field);
            let state = format!("{name}-{}", if valid { "valid" } else { "invalid" });
            let empty = input.entity.read(cx).text().is_empty();
            // 입력란 이름은 늘 같고, 검사 결과는 안쪽 이름에 따로 붙인다.
            div()
                .w(input_width)
                .flex()
                .debug_selector(move || name)
                .child(div().flex_1().flex().debug_selector(move || state).child(
                    widgets::invalid_frame(
                        widgets::input_with_placeholder(
                            input.entity.clone(),
                            empty.then_some("제한 없음"),
                            theme,
                            scale,
                        ),
                        !valid,
                        theme,
                        scale,
                    ),
                ))
        };
        let header = widgets::settings_secondary_box(
            row()
                .child(div().w(number_width).child(hint_label(
                    "프로필",
                    "프로필",
                    Some(SettingHint::Keys(&[&[
                        Text("보관함 오버레이에서 "),
                        Keys("1"),
                        Text("–"),
                        Keys("5"),
                        Text(" 프로필 선택"),
                    ]])),
                    theme,
                    scale,
                )))
                .child(div().flex_1().child("시세 단위"))
                .child(
                    div()
                        .w(input_width * 2. + tilde_width + gap * 2.)
                        .child("표시할 시세"),
                ),
            theme,
            scale,
        );
        let rows = (0..5).map(|index| {
            let text = self.text(index, cx);
            let composing = self
                .inputs
                .iter()
                .any(|input| input.index == index && input.entity.read(cx).is_composing());
            let units = std::iter::once(None)
                .chain(Unit::choices(self.game()).iter().copied().map(Some))
                .map(|unit| self.unit_choice(index, unit, scale, cx));
            let [low, high] = FIELDS.map(|field| {
                self.inputs
                    .iter()
                    .find(|i| i.index == index && i.field == field)
                    .map(|i| input(i, composing || !text.invalid(field)))
            });
            row()
                .child(div().w(number_width).child(widgets::key_combo(
                    &(index + 1).to_string(),
                    theme,
                    scale,
                )))
                .child(div().flex_1().flex().min_w_0().child(
                    widgets::joined_group(widgets::Surface::Settings, theme, scale).children(units),
                ))
                .child(
                    row()
                        .children(low)
                        .child(div().w(tilde_width).flex().justify_center().child("~"))
                        .children(high)
                        .disabled(self.units[index].is_none()),
                )
        });
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_col()
                .gap(gap)
                .child(header)
                .children(rows),
        )
    }

    /// 상류 `Settings_stash`의 아래쪽: 공통 프로필과 열린 탭 설정. 고치는 즉시 반영한다.
    fn card(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let card = |rows: Vec<Div>| widgets::settings_card_section("탭 설정", rows, theme, scale);
        if self.error.is_some() {
            return card(vec![
                widgets::settings_card_row(theme, scale)
                    .debug_selector(|| "stash-config-failed".into())
                    .child(widgets::settings_notice(
                        crate::session::NoticeLevel::Error,
                        "탭 설정 파일을 읽지 못해 고칠 수 없습니다. 원본 파일은 그대로 둡니다. 파일 접근 권한을 확인하세요.",
                        theme,
                        scale,
                    )),
            ]);
        }
        let Some(config) = &self.config else {
            return card(vec![
                widgets::settings_card_row(theme, scale)
                    .child(widgets::settings_secondary(
                        "게임에 연결하면 탭 설정과 프로필을 고칠 수 있습니다.",
                        theme,
                        scale,
                    ))
                    .debug_selector(|| "stash-config-unloaded".into()),
            ]);
        };
        let global = Self::toggle(
            "stash-use-global",
            "모든 탭에 공통 프로필 쓰기",
            config.use_global,
            Edit::UseGlobal(!config.use_global),
            cx,
            scale,
        );
        let mut common = vec![Self::row(
            "모든 탭에 공통 프로필 쓰기",
            None,
            global,
            scale,
            cx,
        )];
        if config.use_global {
            common.push(self.profile_rows(scale, cx));
        }
        let mut tab_rows = Vec::new();
        match self.tab {
            None => {
                let omni = self.settings.read(cx).running().hotkeys.omni.label();
                let mut parts = vec![Text("열린 탭 없음 | 보관함 아이템 위에서 ")];
                parts.extend(hotkey::hold_hint(&omni, "길게", HoldKind::Long));
                tab_rows.push(
                    widgets::settings_card_row(theme, scale)
                        .debug_selector(|| "stash-tab-none".into())
                        .child(widgets::key_hint("stash-open-tab", &parts, theme, scale)),
                );
            }
            Some((id, gap)) => {
                let tab = config.tab(id);
                tab_rows.push(
                    widgets::settings_card_row(theme, scale)
                        .debug_selector(move || format!("stash-tab:{id}"))
                        .child(format!("열린 탭: {}", tab_label(config.game, id))),
                );
                let step = |name: &'static str, wider| {
                    let edit = Edit::Gap { tab: id, wider };
                    let button = Self::edit(
                        widgets::settings_stepper_button(wider, true, theme, scale),
                        name,
                        edit,
                        cx,
                    );
                    widgets::framed_tab_stop(button, true, scale, cx)
                };
                let stepper = widgets::number_stepper(
                    step("stash-gap-minus", false),
                    widgets::settings_stepper_value(theme, scale)
                        .debug_selector(move || format!("stash-gap:{gap}"))
                        .child(gap.to_string()),
                    step("stash-gap-plus", true),
                    theme,
                    scale,
                );
                tab_rows.push(Self::row(
                    "칸 간격 (px)",
                    Some(SettingHint::Text("간격을 바꾸면 게임으로 돌아갔을 때 칸마다 번호가 보입니다. 커서를 칸 위로 옮기면 시세로 돌아갑니다.")),
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(6., scale))
                        .child(stepper)
                        .child(widgets::tab_stop(
                            Self::edit(
                                widgets::settings_control(
                                    "기본값",
                                    ButtonKind::Normal,
                                    theme,
                                    scale,
                                ),
                                "stash-gap-reset",
                                Edit::GapReset(id),
                                cx,
                            ),
                            true,
                            cx,
                        )),
                    scale,
                    cx,
                ));
                let folder = Self::toggle(
                    "stash-in-folder",
                    "폴더 안의 탭",
                    tab.in_folder,
                    Edit::Folder(id),
                    cx,
                    scale,
                );
                tab_rows.push(Self::row("폴더 안의 탭", None, folder, scale, cx));
                let bookmarking = Self::toggle(
                    "stash-bookmarking",
                    "북마크",
                    tab.bookmarking,
                    Edit::Bookmarking(id),
                    cx,
                    scale,
                );
                tab_rows.push(Self::row(
                    "북마크",
                    Some(SettingHint::Keys(&[
                        &[Keys("Space"), Text(" 커서 아래 아이템 1개 추가")],
                        &[Keys("왼쪽 Alt"), Text(" 커서 아래 아이템 1개 빼기")],
                        &[
                            Keys("Shift"),
                            Text(" 또는 "),
                            Keys("Ctrl"),
                            Text(" + "),
                            Keys("1"),
                            Text("–"),
                            Keys("5"),
                            Text(" 묶음 선택"),
                        ],
                        &[Text("목록의 정규식을 누르면 검색어를 복사합니다.")],
                    ])),
                    bookmarking,
                    scale,
                    cx,
                ));
                if !config.use_global {
                    tab_rows.push(self.profile_rows(scale, cx));
                }
            }
        }
        widgets::settings_groups(
            [
                widgets::settings_card_section("프로필", common, theme, scale),
                card(tab_rows),
            ],
            theme,
            scale,
        )
    }
}

impl Render for StashTabs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.card(window.scale_factor(), cx)
    }
}

/// 설정 창에 보일 탭 이름. PoE1은 화석과 공명기를 함께 담는 탭을 카카오 리그 이름 `탐광`으로,
/// 나머지는 탭에 든 아이템의 카카오 이름(poedb.tw/kr의 `비범한 환영의 오브`, `연마의 기폭제`,
/// `결전 실낱` 등)으로 부른다.
fn tab_label(game: Game, tab: Tab) -> &'static str {
    match tab {
        Tab::Abyss => "심연",
        Tab::Blight => "성유",
        Tab::Breach => "균열",
        Tab::Currency1 => match game {
            Game::Poe1 => "화폐 1",
            Game::Poe2 => "화폐",
        },
        Tab::Currency2 => "화폐 2",
        Tab::Currency3 => "화폐 3",
        Tab::Delirium => "환영",
        Tab::Delve => "탐광",
        Tab::Essences => "에센스",
        Tab::Expedition => "탐험",
        Tab::Fragments => "조각",
        Tab::Idols => "우상",
        Tab::Ritual => "의식",
        Tab::Runes1 => "룬 1",
        Tab::Runes2 => "룬 2",
        Tab::SoulCores => "영혼핵",
        Tab::Threads => "실낱",
        Tab::Ultimatum => "기폭제",
    }
}

#[cfg(test)]
mod tests {
    use super::tab_label;
    use exile_core::{game::Game, stash_ninja::Tab};

    #[test]
    fn poe1_tabs_use_kakao_item_names_instead_of_ids() {
        for (tab, label) in [
            (Tab::Currency1, "화폐 1"),
            (Tab::Currency2, "화폐 2"),
            (Tab::Currency3, "화폐 3"),
            (Tab::Fragments, "조각"),
            (Tab::Threads, "실낱"),
            (Tab::Essences, "에센스"),
            (Tab::Delve, "탐광"),
            (Tab::Blight, "성유"),
            (Tab::Delirium, "환영"),
            (Tab::Ultimatum, "기폭제"),
        ] {
            assert_eq!(tab_label(Game::Poe1, tab), label, "{tab}");
        }
        assert_eq!(tab_label(Game::Poe2, Tab::Currency1), "화폐");
    }
}
