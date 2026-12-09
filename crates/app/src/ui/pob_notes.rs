//! PoB notes beside the guide: a tab that opens into the notes, starting at the current act
//! or level section. Notes are shown here only and never logged.

use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use exile_core::pob::notes::{NoteLine, PobNotes, notes_from_raw};
use gpui::{
    ClickEvent, Context, Entity, EventEmitter, FontWeight, Point, ScrollHandle, Subscription,
    Window, div, prelude::*, px, rgb,
};

use super::{
    SessionModel,
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, ButtonKind, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PobNotesEvent {
    /// Physical size of the panel, or `None` when the active PoB has no notes.
    Size(Option<(u32, u32)>),
}

/// Last size sent, so a frame with the same size sends nothing. Outer `None`: none sent yet.
type Reported = Rc<Cell<Option<Option<(u32, u32)>>>>;

pub struct PobNotesView {
    session: Entity<SessionModel>,
    raw_hash: Option<u64>,
    notes: Option<Rc<PobNotes>>,
    current: Option<usize>,
    expanded: bool,
    /// Physical `(width, max height)` set from the guide and game window.
    limits: (u32, u32),
    scroll: ScrollHandle,
    scroll_to: Rc<Cell<Option<usize>>>,
    reported: Reported,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<PobNotesEvent> for PobNotesView {}

impl PobNotesView {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |_, _, cx| cx.notify()),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            raw_hash: None,
            notes: None,
            current: None,
            expanded: false,
            limits: (440, 400),
            scroll: ScrollHandle::new(),
            scroll_to: Rc::default(),
            reported: Rc::default(),
        }
    }

    pub fn set_limits(&mut self, limits: (u32, u32), cx: &mut Context<Self>) {
        if self.limits != limits {
            self.limits = limits;
            cx.notify();
        }
    }

    pub fn expanded(&self) -> bool {
        self.expanded
    }

    fn sync_notes(&mut self, cx: &Context<Self>) {
        let session = &self.session.read(cx).session;
        let raw = session
            .active_state()
            .pob
            .as_ref()
            .map(|pob| pob.raw.as_str());
        let raw_hash = raw.map(|raw| {
            let mut hasher = DefaultHasher::new();
            raw.hash(&mut hasher);
            hasher.finish()
        });
        if raw_hash != self.raw_hash {
            self.raw_hash = raw_hash;
            self.notes = raw.and_then(notes_from_raw).map(Rc::new);
            self.current = None;
            self.scroll.set_offset(Point::default());
        }
        let current = self.notes.as_ref().and_then(|notes| {
            notes.current_section(session.displayed_act(), session.active_state().last_level)
        });
        if current != self.current {
            self.current = current;
            self.scroll_to.set(Some(current.unwrap_or(0)));
        }
    }
}

fn note_line(line: &NoteLine, heading: bool, theme: &Theme, scale: f32) -> gpui::Div {
    let empty = line.iter().all(|span| span.text.trim().is_empty());
    div()
        .flex()
        .flex_wrap()
        .min_h(theme.px(17., scale))
        .text_size(theme.px(12.5, scale))
        .line_height(theme.px(17., scale))
        .text_color(theme::BODY_TEXT)
        .when(heading, |line| {
            line.font_weight(FontWeight::BOLD).text_color(theme::BONE)
        })
        .when(!empty, |div| {
            div.children(line.iter().map(|span| {
                gpui::div()
                    .when_some(span.color, |span, color| span.text_color(rgb(color)))
                    .child(span.text.clone())
            }))
        })
}

impl Render for PobNotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_notes(cx);
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let reported = Rc::clone(&self.reported);
        let measure = move |size: (u32, u32), cx: &mut gpui::App, view: &Entity<Self>| {
            if reported.replace(Some(Some(size))) != Some(Some(size)) {
                view.update(cx, |_, cx| cx.emit(PobNotesEvent::Size(Some(size))));
            }
        };
        let entity = cx.entity();
        let Some(notes) = self.notes.clone() else {
            // Rendering holds this entity, so emit directly rather than through `measure`.
            if self.reported.replace(Some(None)) != Some(None) {
                cx.emit(PobNotesEvent::Size(None));
            }
            return div().size_full();
        };

        let toggle_label = if self.expanded {
            "접기"
        } else {
            "PoB 노트"
        };
        let toggle = theme::button(toggle_label, ButtonKind::Normal, theme, scale)
            .px(theme.px(8., scale))
            .text_size(theme.px(11.5, scale))
            .id("pob-notes-toggle")
            .debug_selector(|| "pob-notes-toggle".into())
            .on_click(cx.listener(|view, event: &ClickEvent, _, cx| {
                if is_left_click(event) {
                    view.expanded = !view.expanded;
                    if view.expanded {
                        view.scroll_to.set(Some(view.current.unwrap_or(0)));
                    }
                    cx.notify();
                }
            }));

        let (width, max_height) = self.limits;
        let panel = if self.expanded {
            let current = self.current;
            let scroll_to = Rc::clone(&self.scroll_to);
            let scroll = self.scroll.clone();
            let view = cx.weak_entity();
            let sections = div()
                .flex()
                .flex_col()
                .gap(theme.px(8., scale))
                .children(notes.sections.iter().enumerate().map(|(index, section)| {
                    let is_current = current == Some(index);
                    div()
                        .debug_selector(move || format!("pob-notes-section-{index}"))
                        .relative()
                        .pl(theme.px(10., scale))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(theme.px(3., scale))
                                .when(is_current, |rail| {
                                    rail.bg(theme::ACCENT)
                                        .debug_selector(|| "pob-notes-current".into())
                                }),
                        )
                        .children(section.lines.iter().enumerate().map(|(line, text)| {
                            note_line(text, line == 0 && section.key.is_some(), theme, scale)
                        }))
                }))
                .on_children_prepainted(move |bounds, _, cx| {
                    if let Some(target) = scroll_to.take()
                        && let (Some(first), Some(target)) = (bounds.first(), bounds.get(target))
                    {
                        let top = target.origin.y - first.origin.y;
                        scroll.set_offset(Point { x: px(0.), y: -top });
                        // A refresh while drawing is dropped; redraw once this frame is done.
                        let view = view.clone();
                        cx.defer(move |cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                });
            theme::panel_frame(theme, scale)
                .gap_0()
                .overflow_hidden()
                .debug_selector(|| "pob-notes-panel".into())
                .flex_shrink_0()
                .w(theme::px(width as f32, scale))
                .max_h(theme::px(max_height as f32, scale))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .px(theme.px(12., scale))
                        .py(theme.px(6., scale))
                        .border_b(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::LINE)
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_size(theme.px(12.5, scale))
                                .text_color(theme::BONE)
                                .child("PoB 노트"),
                        )
                        .child(toggle),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id("pob-notes-body")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .px(theme.px(12., scale))
                                .py(theme.px(8., scale))
                                .child(sections),
                        )
                        .child(vertical_scrollbar_in_gutter(
                            &self.scroll,
                            "pob-notes",
                            scale,
                        )),
                )
        } else {
            div().flex_shrink_0().child(toggle)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_end()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, window, cx| {
                let scale = window.scale_factor();
                if let Some(panel) = bounds.first() {
                    let size = (
                        (f32::from(panel.size.width) * scale).ceil() as u32,
                        (f32::from(panel.size.height) * scale).ceil() as u32,
                    );
                    measure(size, cx, &entity);
                }
            })
            .child(panel)
    }
}
