use exile_core::state::MAX_PRESET_NAME_CHARS;
use gpui::{Context, Div, MouseButton, MouseDownEvent, SharedString, div, prelude::*};

use super::super::context_menu::MenuTarget;
use super::{
    super::ButtonPress, super::InputPress, super::SettingsWindow, SettingsSection, button_kind,
    issue,
};
use crate::copy::{action, preset};
use crate::presets::{PresetChip, PresetModel};
use crate::session::UiNotice;
use crate::ui::{
    theme::{self, Theme},
    widgets,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum PresetKind {
    MapMods,
    Betrayal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum DraftMode {
    Add,
    Duplicate(String),
    Rename(String),
}

/// 열려 있는 이름 입력. 저장하거나 취소할 때까지 설정 창의 미저장 편집으로 센다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) struct PresetDraft {
    pub(in crate::ui::settings_window) kind: PresetKind,
    pub(in crate::ui::settings_window) mode: DraftMode,
}

pub(in crate::ui::settings_window) struct PresetView {
    pub(in crate::ui::settings_window) chips: Vec<PresetChip>,
    pub(in crate::ui::settings_window) can_add: bool,
    pub(in crate::ui::settings_window) writable: bool,
    save_error: Option<String>,
}

impl PresetKind {
    pub(in crate::ui::settings_window) fn section(self) -> SettingsSection {
        match self {
            Self::MapMods => SettingsSection::MapInfo,
            Self::Betrayal => SettingsSection::CheatSheets,
        }
    }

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
            Self::MapMods => PresetView {
                chips: model.map_mod_chips(),
                can_add: model.map_mod_book().can_add(),
                writable: model.map_mod_writable(),
                save_error: model.map_mod_error().map(str::to_owned),
            },
            Self::Betrayal => PresetView {
                chips: model.betrayal_chips(),
                can_add: model.betrayal_book().can_add(),
                writable: model.betrayal_writable(),
                save_error: model.betrayal_error().map(str::to_owned),
            },
        }
    }

    fn select(self, model: &mut PresetModel, id: &str) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.select_map_mod_preset(id),
            Self::Betrayal => model.select_betrayal_preset(id),
        }
    }

    pub(in crate::ui::settings_window) fn delete(
        self,
        model: &mut PresetModel,
        id: &str,
    ) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.delete_map_mod_preset(id),
            Self::Betrayal => model.delete_betrayal_preset(id),
        }
    }

    pub(in crate::ui::settings_window) fn can_reset(self, model: &PresetModel, id: &str) -> bool {
        match self {
            Self::MapMods => model.can_reset_map_mod_preset(id),
            Self::Betrayal => model.can_reset_betrayal_preset(id),
        }
    }

    pub(in crate::ui::settings_window) fn reset(
        self,
        model: &mut PresetModel,
        id: &str,
    ) -> Result<bool, UiNotice> {
        match self {
            Self::MapMods => model.reset_map_mod_preset(id),
            Self::Betrayal => model.reset_betrayal_preset(id),
        }
    }

    fn commit(
        self,
        model: &mut PresetModel,
        mode: &DraftMode,
        name: &str,
    ) -> Result<bool, UiNotice> {
        match (self, mode) {
            (Self::MapMods, DraftMode::Add) => model.add_map_mod_preset(name),
            (Self::MapMods, DraftMode::Duplicate(id)) => model.duplicate_map_mod_preset(id, name),
            (Self::MapMods, DraftMode::Rename(id)) => model.rename_map_mod_preset(id, name),
            (Self::Betrayal, DraftMode::Add) => model.add_betrayal_preset(name),
            (Self::Betrayal, DraftMode::Duplicate(id)) => model.duplicate_betrayal_preset(id, name),
            (Self::Betrayal, DraftMode::Rename(id)) => model.rename_betrayal_preset(id, name),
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

    fn can_start_preset_draft(&self, cx: &Context<Self>) -> bool {
        self.preset_draft.is_none() && !self.is_applying(cx)
    }

    pub(in crate::ui::settings_window) fn start_preset_draft(
        &mut self,
        kind: PresetKind,
        mode: DraftMode,
        cx: &mut Context<Self>,
    ) {
        if !self.can_start_preset_draft(cx) {
            return;
        }
        let name = |id: &str| {
            kind.view(self.presets.read(cx))
                .chips
                .into_iter()
                .find(|chip| chip.id == id)
                .map(|chip| chip.name)
                .unwrap_or_default()
        };
        let text = match &mode {
            DraftMode::Add => String::new(),
            DraftMode::Duplicate(id) => {
                let suffix = " 복사";
                name(id)
                    .chars()
                    .take(MAX_PRESET_NAME_CHARS - suffix.chars().count())
                    .chain(suffix.chars())
                    .collect()
            }
            DraftMode::Rename(id) => name(id),
        };
        self.preset_name
            .update(cx, |input, cx| input.set_text(text, cx));
        self.preset_draft = Some(PresetDraft { kind, mode });
        self.preset_error = None;
        self.focus_preset_name = true;
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn cancel_preset_draft(&mut self, cx: &mut Context<Self>) {
        if self.preset_draft.take().is_some() {
            self.preset_name
                .update(cx, |input, cx| input.set_text("", cx));
            self.preset_error = None;
            cx.notify();
        }
    }

    pub(in crate::ui::settings_window) fn commit_preset_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.preset_draft.clone() else {
            return;
        };
        if self.any_composing(cx) {
            return;
        }
        let name = self.preset_name.read(cx).text().to_owned();
        if self.edit_preset(draft.kind, cx, |model| {
            draft.kind.commit(model, &draft.mode, &name)
        }) {
            self.cancel_preset_draft(cx);
        }
    }

    fn preset_button(
        &self,
        slot: (PresetKind, &'static str),
        label: &'static str,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let (kind, name) = slot;
        let selector = format!("settings-preset-{}-{name}", kind.slug());
        let id = SharedString::from(selector.clone());
        let selector = if enabled {
            selector
        } else {
            format!("{selector}-disabled")
        };
        Self::bind_button(
            widgets::settings_control(label, button_kind(enabled, false), theme, scale)
                .id(id)
                .debug_selector(move || selector.clone()),
            enabled,
            ButtonPress::Left,
            cx,
            run,
        )
    }

    /// 지도 모드와 배신 순위가 함께 쓰는 프리셋 카드. 바뀐 내용은 설정 저장 버튼과 별개로 바로 저장된다.
    pub(in crate::ui::settings_window) fn preset_card(
        &self,
        kind: PresetKind,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let model = self.presets.read(cx);
        let view = kind.view(model);
        let slug = kind.slug();
        let writable = view.writable;
        let draft = self
            .preset_draft
            .as_ref()
            .filter(|draft| draft.kind == kind);
        let busy = draft.is_some();
        let can_start = writable && self.can_start_preset_draft(cx);
        let error = self
            .preset_error
            .as_ref()
            .filter(|(error_kind, _)| *error_kind == kind)
            .map(|(_, text)| text.clone())
            .or(view.save_error.clone());

        let header = widgets::settings_card_row(theme, scale)
            .child(
                div()
                    .debug_selector(move || format!("settings-preset-{slug}-title"))
                    .text_color(theme::BONE)
                    .child(format!("{} ({})", kind.title(), preset::SAVED_NOW)),
            )
            .child(widgets::settings_secondary(theme, scale).child(preset::SAVED_NOW_HELP));

        let chips = widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme.px(6., scale))
                .children(view.chips.iter().map(|chip| {
                    let id = chip.id.clone();
                    let select_id = id.clone();
                    let selector = format!("settings-preset-{slug}-chip-{id}");
                    Self::bind_button(
                        widgets::filter_chip(
                            chip.name.clone(),
                            widgets::ChipState::on(chip.active),
                            writable && !busy,
                            theme,
                            scale,
                        )
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone()),
                        writable && !busy,
                        ButtonPress::Left,
                        cx,
                        move |this, cx| {
                            this.edit_preset(kind, cx, |model| kind.select(model, &select_id));
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            let target = MenuTarget::Preset {
                                kind,
                                id: id.clone(),
                            };
                            this.open_menu(target, event.position, window, cx);
                        }),
                    )
                })),
        );

        let actions = widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme.px(theme::SETTINGS_GAP, scale))
                .child(self.preset_button(
                    (kind, "new"),
                    preset::NEW,
                    can_start && view.can_add,
                    scale,
                    cx,
                    move |this, cx| this.start_preset_draft(kind, DraftMode::Add, cx),
                )),
        );

        let name_row = draft.map(|_| {
            let input = widgets::input_with_placeholder(
                self.preset_name.clone(),
                self.preset_name
                    .read(cx)
                    .text()
                    .is_empty()
                    .then_some(preset::NAME_PLACEHOLDER),
                theme,
                scale,
            )
            .debug_selector(move || format!("settings-preset-{slug}-name"))
            .capture_any_mouse_down(Self::input_press(
                &self.preset_name,
                InputPress::PreventDefault,
                cx,
            ));
            widgets::settings_card_row(theme, scale).child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(theme::SETTINGS_GAP, scale))
                    .child(input)
                    .child(self.preset_button(
                        (kind, "save"),
                        action::SAVE,
                        true,
                        scale,
                        cx,
                        |this, cx| this.commit_preset_draft(cx),
                    ))
                    .child(self.preset_button(
                        (kind, "cancel"),
                        action::CANCEL,
                        true,
                        scale,
                        cx,
                        |this, cx| this.cancel_preset_draft(cx),
                    )),
            )
        });

        let error_row = error.map(|text| {
            let selector = format!("settings-preset-{slug}-error:{text}");
            widgets::settings_card_row(theme, scale)
                .child(issue(text.into(), false).debug_selector(move || selector.clone()))
        });

        widgets::settings_card_rows(
            [header, chips, actions]
                .into_iter()
                .chain(name_row)
                .chain(error_row),
            theme,
            scale,
        )
        .flex_shrink_0()
        .debug_selector(move || format!("settings-preset-{slug}-card"))
    }
}
