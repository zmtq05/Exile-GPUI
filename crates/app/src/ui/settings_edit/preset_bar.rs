use exile_core::state::MAX_PRESET_NAME_CHARS;
use gpui::{Context, Div, MouseButton, SharedString, div, prelude::*};

use super::super::context_menu::MenuTarget;
use super::{
    super::{ButtonPress, SettingsWindow},
    SettingsSection,
};
use crate::copy::preset;
use crate::presets::{PresetModel, PresetView};
use crate::session::UiNotice;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Disable as _},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum PresetKind {
    MapMods,
    Betrayal,
}

/// 탭 안에서 고치는 중인 이름. 다른 곳을 누르면 저장하고, 비웠으면 있던 이름이 남는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) struct PresetDraft {
    pub(in crate::ui::settings_window) kind: PresetKind,
    id: String,
}

impl PresetKind {
    pub(in crate::ui::settings_window) fn slug(self) -> &'static str {
        match self {
            Self::MapMods => "map",
            Self::Betrayal => "betrayal",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::MapMods => preset::MAP_MODS_TITLE,
            Self::Betrayal => preset::BETRAYAL_TITLE,
        }
    }

    pub(in crate::ui::settings_window) fn view(self, model: &PresetModel) -> PresetView {
        match self {
            Self::MapMods => model.map_mods.view(),
            Self::Betrayal => model.betrayal.view(),
        }
    }

    fn select(self, model: &mut PresetModel, id: &str) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.map_mods.select(id),
            Self::Betrayal => model.betrayal.select(id),
        }
    }

    pub(in crate::ui::settings_window) fn delete(
        self,
        model: &mut PresetModel,
        id: &str,
    ) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.map_mods.delete(id),
            Self::Betrayal => model.betrayal.delete(id),
        }
    }

    pub(in crate::ui::settings_window) fn can_reset(self, model: &PresetModel, id: &str) -> bool {
        match self {
            Self::MapMods => model.map_mods.can_reset(id),
            Self::Betrayal => model.betrayal.can_reset(id),
        }
    }

    pub(in crate::ui::settings_window) fn reset(
        self,
        model: &mut PresetModel,
        id: &str,
    ) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.map_mods.reset(id),
            Self::Betrayal => model.betrayal.reset(id),
        }
    }

    /// `source`가 있으면 복제한다. 새 프리셋의 id를 돌려준다.
    fn create(
        self,
        model: &mut PresetModel,
        source: Option<&str>,
        name: &str,
    ) -> Result<String, UiNotice> {
        match (self, source) {
            (Self::MapMods, None) => model.map_mods.add(name),
            (Self::MapMods, Some(id)) => model.map_mods.duplicate(id, name),
            (Self::Betrayal, None) => model.betrayal.add(name),
            (Self::Betrayal, Some(id)) => model.betrayal.duplicate(id, name),
        }
    }

    fn rename(self, model: &mut PresetModel, id: &str, name: &str) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.map_mods.rename(id, name),
            Self::Betrayal => model.betrayal.rename(id, name),
        }
    }
}

impl SettingsWindow {
    /// 프리셋을 고치고 `PresetError`는 프리셋 카드에 남긴다. 성공했는지 돌려준다.
    pub(in crate::ui::settings_window) fn edit_preset(
        &mut self,
        kind: PresetKind,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PresetModel) -> Result<bool, UiNotice>,
    ) -> bool {
        let result = self.presets.update(cx, |model, cx| {
            let changed = edit(model)?;
            if changed {
                cx.notify();
            }
            Ok::<_, UiNotice>(changed)
        });
        let ok = result.is_ok();
        self.preset_error = result.err().map(|error| (kind, error.text));
        cx.notify();
        ok
    }

    /// 새 프리셋이나 `source`의 복사본을 바로 만들고, 그 탭에서 이름을 고치게 한다.
    pub(in crate::ui::settings_window) fn create_preset(
        &mut self,
        kind: PresetKind,
        source: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        let chips = kind.view(self.presets.read(cx)).chips;
        let named = |name: &str| chips.iter().any(|chip| chip.name == name);
        let name = match source {
            Some(id) => {
                let suffix = " 복사";
                let source = chips.iter().find(|chip| chip.id == id);
                source
                    .map_or("", |chip| chip.name.as_str())
                    .chars()
                    .take(MAX_PRESET_NAME_CHARS - suffix.chars().count())
                    .chain(suffix.chars())
                    .collect()
            }
            None => {
                let Some(name) = std::iter::once(preset::NEW.to_owned())
                    .chain(
                        (2..=chips.len().saturating_add(1))
                            .map(|number| format!("{} {number}", preset::NEW)),
                    )
                    .find(|name| !named(name))
                else {
                    return;
                };
                name
            }
        };
        let mut created = None;
        self.edit_preset(kind, cx, |model| {
            created = Some(kind.create(model, source, &name)?);
            Ok(true)
        });
        if let Some(id) = created {
            self.start_preset_rename(kind, id, cx);
        }
    }

    pub(in crate::ui::settings_window) fn start_preset_rename(
        &mut self,
        kind: PresetKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        let chips = kind.view(self.presets.read(cx)).chips;
        let Some(chip) = chips.into_iter().find(|chip| chip.id == id) else {
            return;
        };
        self.preset_name.update(cx, |input, cx| {
            input.set_text(chip.name, cx);
            input.select_all(cx);
        });
        self.preset_draft = Some(PresetDraft { kind, id });
        self.focus_preset_name = true;
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn cancel_preset_rename(&mut self, cx: &mut Context<Self>) {
        if self.preset_draft.take().is_some() {
            cx.notify();
        }
    }

    pub(in crate::ui::settings_window) fn finish_preset_rename(&mut self, cx: &mut Context<Self>) {
        let Some(PresetDraft { kind, id }) = self.preset_draft.take() else {
            return;
        };
        let name = self.preset_name.read(cx).text().trim().to_owned();
        if !name.is_empty() {
            self.edit_preset(kind, cx, |model| kind.rename(model, &id, &name));
        }
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn active_preset_to_reset(
        &self,
        kind: PresetKind,
        cx: &gpui::App,
    ) -> Option<String> {
        let model = self.presets.read(cx);
        let view = kind.view(model);
        let active = view.chips.into_iter().find(|chip| chip.active)?.id;
        (view.writable && kind.can_reset(model, &active)).then_some(active)
    }

    pub(in crate::ui::settings_window) fn reset_active_preset(
        &mut self,
        kind: PresetKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.active_preset_to_reset(kind, cx) {
            self.edit_preset(kind, cx, |model| kind.reset(model, &id));
        }
    }

    pub(in crate::ui::settings_window) fn active_preset_error(
        &self,
        cx: &gpui::App,
    ) -> Option<(PresetKind, String)> {
        let kind = match self.section.get() {
            SettingsSection::MapInfo => PresetKind::MapMods,
            SettingsSection::CheatSheets if self.game() == exile_core::game::Game::Poe1 => {
                PresetKind::Betrayal
            }
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Windows
            | SettingsSection::Guide
            | SettingsSection::MapTracker
            | SettingsSection::MapEvents
            | SettingsSection::CheatSheets
            | SettingsSection::Anoints
            | SettingsSection::RuneNinja
            | SettingsSection::StashNinja
            | SettingsSection::Memo
            | SettingsSection::Alarm
            | SettingsSection::ChatMacros
            | SettingsSection::SearchStrings => return None,
        };
        let model = self.presets.read(cx);
        let text = self
            .preset_error
            .as_ref()
            .filter(|(error_kind, _)| *error_kind == kind)
            .map(|(_, text)| text.clone())
            .or_else(|| kind.view(model).save_error)?;
        Some((kind, text))
    }

    /// 지도 모드와 배신 순위가 함께 쓰는 프리셋 탭. 바뀐 내용은 바로 저장된다.
    fn preset_tabs(&self, kind: PresetKind, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let view = kind.view(self.presets.read(cx));
        let slug = kind.slug();
        let writable = view.writable;
        let renaming = self
            .preset_draft
            .as_ref()
            .filter(|draft| draft.kind == kind)
            .map(|draft| draft.id.as_str());
        let height = theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale);
        let tabs = view.chips.iter().map(|chip| {
            let editing = renaming == Some(chip.id.as_str());
            // 이름만 숨겨 편집하는 동안에도 원래 글자 폭과 탭 테두리를 유지한다.
            let label = div()
                .min_w_0()
                .truncate()
                .child(chip.name.clone())
                .when(editing, |label| label.invisible());
            let tab = widgets::ledger_tab_content(
                label,
                chip.active,
                !editing && writable,
                widgets::Surface::Settings,
                theme,
                scale,
            )
            .h(height)
            // 탭 자리에서 이름을 편집할 때 기본 이름과 커서가 함께 들어가야 한다.
            .min_w(theme.px(80., scale))
            .max_w_full();
            if editing {
                let input = widgets::input_field(
                    &self.preset_name,
                    Some(preset::NAME_PLACEHOLDER),
                    true,
                    scale,
                    cx,
                )
                .absolute()
                .inset_0()
                .text_center();
                return tab
                    .relative()
                    .when(!chip.active, |tab| {
                        tab.border_color(theme.colors.focus_border)
                    })
                    .debug_selector(move || format!("settings-preset-{slug}-name"))
                    .child(input)
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| this.finish_preset_rename(cx)))
                    .into_any_element();
            }
            let id = chip.id.clone();
            let select_id = id.clone();
            let selector = format!("settings-preset-{slug}-chip-{id}");
            let element_id = SharedString::from(selector.clone());
            let target = MenuTarget::Preset { kind, id };
            Self::bind_press(
                tab.debug_selector(move || selector),
                element_id,
                writable,
                ButtonPress::Action,
                cx,
                move |this, cx| {
                    this.edit_preset(kind, cx, |model| kind.select(model, &select_id));
                },
            )
            .on_mouse_down(MouseButton::Right, Self::menu_on_right_click(target, cx))
            .into_any_element()
        });
        let can_add = writable && view.can_add && !self.is_applying(cx);
        let add = Self::bind_press(
            // 읽기 전용이면 탭 줄 전체가 흐려진다.
            widgets::add_tab(can_add || !writable, theme, scale)
                .h(height)
                .debug_selector(move || {
                    let state = if can_add { "" } else { "-disabled" };
                    format!("settings-preset-{slug}-new{state}")
                }),
            SharedString::from(format!("settings-preset-{slug}-new")),
            can_add,
            ButtonPress::Action,
            cx,
            move |this, cx| this.create_preset(kind, None, cx),
        );
        let tabs = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap_x(theme.px(4., scale))
            .border_b(theme::border_width(scale))
            .border_color(theme.colors.line)
            .debug_selector(move || format!("settings-preset-{slug}-tabs"))
            .children(tabs)
            .child(div().flex().flex_grow(1.).child(add));
        div().flex_shrink_0().child(tabs.disabled(!writable))
    }

    pub(in crate::ui::settings_window) fn preset_card(
        &self,
        kind: PresetKind,
        rows: impl IntoIterator<Item = Div>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let card = widgets::settings_box(theme, scale)
            .pt_0()
            .child(self.preset_tabs(kind, scale, cx))
            .children(rows);
        widgets::settings_section(kind.title(), [card], theme, scale)
            .debug_selector(move || format!("settings-preset-{}-card", kind.slug()))
    }
}
