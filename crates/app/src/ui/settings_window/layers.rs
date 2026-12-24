use gpui::{App, Context, Stateful, Window, div, prelude::*};

use super::{SettingsSection, SettingsWindow};

/// 설정 창 위에 뜬 것. ESC와 바깥 클릭은 맨 위 하나만 닫는다(R10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layer {
    Menu,
    NoteColor,
    PriceLeagues,
    Recording,
    AreaPicker,
    CharacterModal,
    FontModal,
    /// 줄 안의 이름 입력. 떠 있지 않아 바깥 클릭으로는 닫지 않는다.
    PresetDraft,
}

impl Layer {
    /// 위에서 아래 차례.
    const ORDER: [Self; 8] = [
        Self::Menu,
        Self::NoteColor,
        Self::PriceLeagues,
        Self::Recording,
        Self::AreaPicker,
        Self::CharacterModal,
        Self::FontModal,
        Self::PresetDraft,
    ];

    fn floats(self) -> bool {
        self != Self::PresetDraft
    }
}

impl SettingsWindow {
    fn is_open(&self, layer: Layer) -> bool {
        match layer {
            Layer::Menu => self.context_menu.is_some(),
            Layer::NoteColor => self.note_color_popup.is_some(),
            Layer::PriceLeagues => {
                self.section.get() == SettingsSection::General && self.price_leagues.is_open()
            }
            Layer::Recording => self.edits.recording_target().is_some(),
            Layer::AreaPicker => {
                self.section.get() == SettingsSection::SearchStrings && self.search.picker_open()
            }
            Layer::CharacterModal => self.character_modal.is_some(),
            Layer::FontModal => self.font_modal,
            Layer::PresetDraft => self.preset_draft.is_some(),
        }
    }

    pub(super) fn top_layer(&self) -> Option<Layer> {
        let mut open = Layer::ORDER
            .into_iter()
            .filter(|&layer| self.is_open(layer));
        let top = open.next();
        // 막이 누름을 막고 Tab도 넘어가지 않아, 떠 있는 것 위에 또 띄울 길이 없다.
        debug_assert!(
            !open.any(Layer::floats),
            "{top:?} 아래에 떠 있는 것이 또 있다"
        );
        top
    }

    /// 다른 것을 띄울 수 없게 하는 것이 이미 떠 있는지.
    pub(super) fn blocks_menu(&self) -> bool {
        self.top_layer()
            .is_some_and(|layer| layer.floats() && layer != Layer::Menu)
    }

    pub(super) fn close_layer(
        &mut self,
        layer: Layer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match layer {
            Layer::Menu => self.close_menu(cx),
            Layer::NoteColor => {
                self.note_color_popup = None;
                window.focus(&self.focus_handle, cx);
            }
            Layer::PriceLeagues => {
                self.price_leagues.close();
            }
            Layer::Recording => {
                self.edits.cancel_recording();
            }
            Layer::AreaPicker => self.search.close_picker(),
            Layer::CharacterModal => self.close_character_modal(cx),
            Layer::FontModal => {
                self.font_modal = false;
                window.focus(&self.focus_handle, cx);
            }
            Layer::PresetDraft => self.cancel_preset_rename(cx),
        }
        cx.notify();
    }

    /// 화면을 옮길 때 떠 있는 것을 모두 닫는다.
    pub(super) fn close_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(layer) = self.top_layer().filter(|layer| layer.floats()) {
            self.close_layer(layer, window, cx);
        }
    }

    /// 떠 있는 목록과 키 기록의 바깥 클릭을 받는 투명한 막. 모달은 자기 막을 그린다.
    pub(super) fn layer_backdrop(&self, cx: &Context<Self>) -> Option<Stateful<gpui::Div>> {
        let layer = self.top_layer()?;
        match layer {
            Layer::Menu
            | Layer::NoteColor
            | Layer::PriceLeagues
            | Layer::Recording
            | Layer::AreaPicker => {}
            Layer::CharacterModal | Layer::FontModal | Layer::PresetDraft => return None,
        }
        Some(
            div()
                .id("settings-layer-backdrop")
                .debug_selector(|| "settings-layer-backdrop".into())
                .absolute()
                .inset_0()
                .occlude()
                .on_any_mouse_down(cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.close_layer(layer, window, cx);
                })),
        )
    }

    pub(super) fn dismiss_layer(
        layer: Layer,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static + use<> {
        let view = cx.weak_entity();
        move |_, window, cx| {
            view.update(cx, |this, cx| this.close_layer(layer, window, cx))
                .ok();
        }
    }
}
