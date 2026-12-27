use exile_core::{
    colored_text::ColoredText,
    notepad::{self, MAX_NOTE_LINES, MAX_NOTE_TABS, NotepadStore},
};
use gpui::{prelude::*, *};
use std::collections::BTreeMap;

use super::{
    editing::{setting_label, with_help},
    qol::{NoteColor, note_input, note_tab_title, save_notes},
};
use crate::ui::{
    notepad::QolModel,
    text_input::{Overflow, TextInput},
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

/// 설정 창이 창 위에 띄우는 것들.
#[derive(Clone, Copy)]
pub(super) enum NoteEditorEvent {
    TabMenu {
        tab: usize,
        position: Point<Pixels>,
    },
    PickColor {
        target: NoteColor,
        position: Point<Pixels>,
    },
}

/// 설정 `메모`의 스티커 메모 탭과 편집기.
pub(super) struct NoteEditor {
    model: Entity<QolModel>,
    /// 제목과 본문. 고른 탭이 없으면 비어 있다.
    inputs: Vec<Entity<TextInput>>,
    /// 저장이 거절돼 입력 칸에만 남은 글. 열쇠는 `inputs`의 번호다.
    drafts: BTreeMap<usize, ColoredText>,
    error: Option<String>,
    enabled: bool,
    _model: Subscription,
}

impl EventEmitter<NoteEditorEvent> for NoteEditor {}

impl NoteEditor {
    pub(super) fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe(&model, |_, _, cx| cx.notify());
        let mut this = Self {
            model,
            inputs: Vec::new(),
            drafts: BTreeMap::new(),
            error: None,
            enabled: true,
            _model: observer,
        };
        this.refresh_inputs(cx);
        this
    }

    /// 기능을 끄면 입력 칸에 남은 글을 더 저장하지 않는다.
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(super) fn inputs(&self) -> &[Entity<TextInput>] {
        &self.inputs
    }

    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(super) fn has_drafts(&self) -> bool {
        !self.drafts.is_empty()
    }

    #[cfg(test)]
    pub(super) fn draft(&self, index: usize) -> Option<&str> {
        self.drafts.get(&index).map(ColoredText::text)
    }

    pub(super) fn body_overflow(&self, cx: &App) -> Option<Overflow> {
        self.inputs
            .get(1)
            .and_then(|input| input.read(cx).overflow())
    }

    /// 제목 입력칸과 본문 편집기를 다시 만든다. 커서와 되돌리기 기록도 비운다.
    pub(super) fn refresh_inputs(&mut self, cx: &mut Context<Self>) {
        self.inputs.clear();
        let notes = &self.model.read(cx).notes;
        let Some(tab) = notes.tabs.get(notes.active_tab) else {
            return;
        };
        let (title, body) = (tab.title.clone(), tab.body());
        let background = tab.background.as_deref().and_then(notepad::parse_hex);
        let title =
            cx.new(|cx| TextInput::new(title, cx).with_max_chars(notepad::MAX_NOTE_LINE_CHARS));
        let body = cx.new(|cx| {
            TextInput::multiline(body, MAX_NOTE_LINES, cx)
                .with_max_chars(notepad::MAX_NOTE_LINE_CHARS)
        });
        body.update(cx, |body, cx| body.set_background(background, cx));
        for (index, input) in [title, body].into_iter().enumerate() {
            cx.observe(&input, move |this, input, cx| {
                if this.inputs.get(index) != Some(&input) || !this.enabled {
                    return;
                }
                let field = input.read(cx);
                let text = field.colored_text().clone();
                if field.paste_failed() {
                    cx.notify();
                }
                let notes = &this.model.read(cx).notes;
                let saved = notes.tabs.get(notes.active_tab).map(|tab| {
                    if index == 0 {
                        tab.title.as_str().into()
                    } else {
                        tab.body()
                    }
                });
                if this.drafts.get(&index).or(saved.as_ref()) == Some(&text) {
                    return;
                }
                if saved.as_ref() == Some(&text) {
                    this.drafts.remove(&index);
                } else {
                    this.drafts.insert(index, text);
                }
                this.save_drafts(cx);
            })
            .detach();
            self.inputs.push(input);
        }
    }

    pub(super) fn set_color(
        &mut self,
        target: NoteColor,
        rgb: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(body) = self.inputs.get(1).cloned() else {
            return;
        };
        match target {
            NoteColor::Text => body.update(cx, |body, cx| {
                body.recolor(rgb, cx);
                window.focus(&body.focus_handle(cx), cx);
            }),
            NoteColor::Background => {
                if self.edit(cx, |notes| notes.set_tab_background(rgb)) {
                    body.update(cx, |body, cx| body.set_background(rgb, cx));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn save_drafts(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |_| {});
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotepadStore)) -> bool {
        let mut notes = self.model.read(cx).notes.clone();
        for (&index, text) in &self.drafts {
            if index == 0 {
                notes.rename_tab(text.text());
            } else {
                notes.set_body(text.clone());
            }
        }
        change(&mut notes);
        if self.save(notes, cx) {
            self.drafts.clear();
            self.error = None;
            true
        } else {
            false
        }
    }

    fn save(&mut self, notes: NotepadStore, cx: &mut Context<Self>) -> bool {
        let previous_error = self.error.take();
        let result = save_notes(&self.model, notes, cx);
        let saved = result.is_ok();
        self.error = result.err();
        if saved && !self.drafts.is_empty() {
            // A tab menu operation can save independently of a pending text edit.
            self.error = previous_error;
        }
        cx.notify();
        saved
    }

    pub(super) fn pin_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut notes = self.model.read(cx).notes.clone();
        notes.toggle_pin(index);
        self.save(notes, cx);
    }

    /// 탭을 고르고 제목 칸에서 바로 고치게 한다.
    pub(super) fn rename_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).notes.active_tab != index {
            if !self.edit(cx, |notes| notes.select_tab(index)) {
                return;
            }
            self.refresh_inputs(cx);
        }
        if let Some(title) = self.inputs.first() {
            title.update(cx, |title, cx| title.select_all(cx));
            window.focus(&title.read(cx).focus_handle(cx), cx);
        }
    }

    pub(super) fn delete_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut notes = self.model.read(cx).notes.clone();
        let deleting_active = notes.active_tab == index;
        notes.delete_tab(index);
        let deleted = self.save(notes, cx);
        if deleted {
            self.model
                .update(cx, |model, _| model.forget_tab_page(index));
        }
        if deleted && deleting_active {
            self.drafts.clear();
            self.error = None;
            self.refresh_inputs(cx);
        }
    }

    /// `기본`, 바로 고르는 색, `다른 색`을 한 줄에 두고 지금 색에 테두리를 두른다.
    /// `current`가 없으면 고른 글자의 색이 섞여 있다.
    fn color_row(
        &self,
        target: NoteColor,
        current: Option<Option<u32>>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let (label, help, slug, palette) = match target {
            NoteColor::Text => (
                "글자색",
                Some(
                    "글자를 고르고 색을 누르면 그 색으로 바뀝니다. 고르지 않고 누르면 커서 자리부터 그 색으로 씁니다.",
                ),
                "text",
                theme::NOTE_TEXT_COLORS,
            ),
            NoteColor::Background => ("배경색", None, "bg", theme::NOTE_BACKGROUNDS),
        };
        let mark = |cell: Stateful<Div>, name: &str, marked: bool| {
            let selector = format!("qol-{slug}-color-{name}-current");
            div()
                .p(theme::px(1., scale))
                .border(theme::px(2., scale))
                .rounded(theme.radius(theme::Radius::Key, scale))
                .border_color(if marked {
                    theme.colors.accent.into()
                } else {
                    gpui::transparent_black()
                })
                .when(marked, |mark| mark.debug_selector(move || selector))
                .child(cell)
        };
        let cell = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(theme.px(20., scale))
                .rounded(theme.radius(theme::Radius::Key, scale))
                .bg(theme.colors.settings_control)
                .text_size(theme.px(theme::TEXT_SUB, scale))
        };
        let word = |label: &'static str| {
            cell()
                .px(theme.px(6., scale))
                .text_color(theme.colors.muted_text)
                .hover(|style| style.bg(theme.colors.settings_control_hover))
                .child(label)
        };
        let default_id = format!("qol-{slug}-color-default");
        let other_id = format!("qol-{slug}-color-other");
        let default = word("기본")
            .debug_selector({
                let id = default_id.clone();
                move || id
            })
            .pressable(
                SharedString::from(default_id),
                true,
                cx.listener(move |this, _, window, cx| {
                    this.set_color(target, None, window, cx);
                }),
            );
        let other = word("다른 색")
            .debug_selector({
                let id = other_id.clone();
                move || id
            })
            .pressable(
                SharedString::from(other_id),
                true,
                cx.listener(move |_, event: &ClickEvent, _, cx| {
                    cx.emit(NoteEditorEvent::PickColor {
                        target,
                        position: event.position(),
                    });
                }),
            );
        let custom = current
            .flatten()
            .is_some_and(|color| !palette.contains(&color));
        div()
            .flex()
            .items_center()
            .gap(theme.px(2., scale))
            .min_h(theme.px(30., scale))
            .child(
                div()
                    .w(theme.px(56., scale))
                    .flex_shrink_0()
                    .text_color(theme.colors.muted_text)
                    .child(setting_label(label, help, theme, scale)),
            )
            .child(mark(default, "default", current == Some(None)))
            .children(palette.map(|rgb| {
                let name = notepad::hex_label(rgb);
                let id = format!("qol-{slug}-color-{name}");
                let swatch = cell()
                    .w(theme.px(20., scale))
                    .map(|cell| match target {
                        NoteColor::Text => cell.text_color(gpui::rgb(rgb)).child("가"),
                        NoteColor::Background => cell.bg(gpui::rgb(rgb)),
                    })
                    .debug_selector({
                        let id = id.clone();
                        move || id
                    })
                    .pressable(
                        SharedString::from(id),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.set_color(target, Some(rgb), window, cx);
                        }),
                    );
                mark(swatch, &name, current == Some(Some(rgb)))
            }))
            .child(mark(other, "other", custom))
    }

    fn tabs(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let notes = &self.model.read(cx).notes;
        let height = theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale);
        let can_add = notes.tabs.len() < MAX_NOTE_TABS;
        div()
            .flex()
            .flex_wrap()
            .gap_x(theme.px(4., scale))
            .border_b(theme::border_width(scale))
            .border_color(theme.colors.line)
            .children(notes.tabs.iter().enumerate().map(|(index, tab)| {
                let title = note_tab_title(&tab.title);
                let id = SharedString::from(format!("qol-tab-{index}"));
                div()
                    .debug_selector(|| format!("qol-tab-title:{}", tab.title))
                    .when(tab.pinned, |wrapper| {
                        wrapper
                            .child(div().debug_selector(move || format!("qol-tab-{index}-pinned")))
                    })
                    .child(
                        widgets::ledger_tab_content(
                            div()
                                .flex()
                                .items_center()
                                .min_w_0()
                                .gap(theme.px(4., scale))
                                .when(tab.pinned, |row| {
                                    row.child(widgets::icon(
                                        widgets::Icon::Mark,
                                        theme.px(12., scale),
                                    ))
                                })
                                .child(div().min_w_0().truncate().child(title.to_owned())),
                            index == notes.active_tab,
                            true,
                            theme,
                            scale,
                        )
                        .h(height)
                        .debug_selector({
                            let id = id.clone();
                            move || id.to_string()
                        })
                        .when(index == notes.active_tab, |tab| {
                            tab.child(
                                widgets::more_button(theme, scale)
                                    .debug_selector(|| "qol-tab-menu".into())
                                    .pressable(
                                        "qol-tab-menu",
                                        true,
                                        cx.listener(move |_, event: &ClickEvent, _, cx| {
                                            // 탭 안에 놓이므로 탭까지 눌리지 않게 한다.
                                            cx.stop_propagation();
                                            cx.emit(NoteEditorEvent::TabMenu {
                                                tab: index,
                                                position: event.position(),
                                            });
                                        }),
                                    ),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                cx.emit(NoteEditorEvent::TabMenu {
                                    tab: index,
                                    position: event.position,
                                });
                            }),
                        )
                        .pressable(
                            id,
                            true,
                            cx.listener(move |this, _, _, cx| {
                                if this.model.read(cx).notes.active_tab != index
                                    && this.edit(cx, |notes| notes.select_tab(index))
                                {
                                    this.refresh_inputs(cx);
                                }
                            }),
                        ),
                    )
            }))
            .child(
                widgets::add_tab(can_add, theme, scale)
                    .h(height)
                    .debug_selector(|| "qol-add-tab".into())
                    .pressable(
                        "qol-add-tab",
                        can_add,
                        cx.listener(|this, _, _, cx| {
                            if this.edit(cx, NotepadStore::add_tab) {
                                this.refresh_inputs(cx);
                            }
                        }),
                    ),
            )
    }

    fn editor(&self, writing: bool, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let notes = &self.model.read(cx).notes;
        let editor = div()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .pt(theme.px(6., scale));
        let (Some(tab), [title, body]) = (notes.tabs.get(notes.active_tab), self.inputs.as_slice())
        else {
            return editor;
        };
        let background = tab.background.as_deref().and_then(notepad::parse_hex);
        editor
            .child(
                div()
                    .flex()
                    .child(note_input("qol-title", title, None, scale, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(self.color_row(
                        NoteColor::Text,
                        body.read(cx).current_color(),
                        scale,
                        cx,
                    ))
                    .child(
                        self.color_row(NoteColor::Background, Some(background), scale, cx)
                            .when_some(tab.background.clone(), |row, hex| {
                                row.debug_selector(move || format!("qol-bg-color-saved:{hex}"))
                            }),
                    ),
            )
            .child(
                div()
                    .id("qol-body-help")
                    .flex()
                    // 쓰는 동안에는 툴팁이 글을 가리지 않는다.
                    .when(!writing, |field| {
                        with_help(
                            field,
                            "#만 쓴 줄은 페이지를 나눕니다. 게임 위 메모에 마우스를 올리고 휠로 넘깁니다.",
                        )
                    })
                    .debug_selector(|| {
                        let body = tab.body();
                        let colors = body.colors().iter().map(|(range, rgb)| {
                            let color = notepad::hex_label(*rgb);
                            format!("|{color}:{}", &body.text()[range.clone()])
                        });
                        let colors = colors.collect::<String>();
                        format!("qol-body-value:{}{colors}", body.text())
                    })
                    .child(note_input("qol-body", body, None, scale, cx)),
            )
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let writing = self
            .inputs
            .get(1)
            .is_some_and(|body| body.read(cx).focus_handle(cx).is_focused(window));
        div()
            .child(self.tabs(scale, cx))
            .child(self.editor(writing, scale, cx))
    }
}
