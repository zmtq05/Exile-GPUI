use crate::ui::widgets::Pressable as _;
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use exile_core::{
    geometry::PhysicalSize,
    pob::notes::{NoteLine, PobNotes, notes_from_raw},
    settings::OverlayKind,
};
use gpui::{
    ClickEvent, Context, Entity, EventEmitter, FontWeight, Point, ScrollHandle, Subscription,
    Window, div, prelude::*, px, rgb,
};

use super::{
    SessionModel,
    keep_all::keep_all,
    theme::{self, Theme},
    widgets::{self},
};
use crate::copy::feature;

/// The button shown while the notes are collapsed. No panel sits behind it.
fn collapsed_toggle(theme: &Theme, scale: f32) -> gpui::Div {
    widgets::tile_button(
        feature::POB_NOTES,
        widgets::ButtonKind::Normal,
        theme,
        scale,
    )
    .px(theme.px(8., scale))
    .text_size(theme.px(theme::TEXT_MD, scale))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PobNotesEvent {
    Size(Option<PhysicalSize>),
}

pub struct PobNotesView {
    session: Entity<SessionModel>,
    view_generation: u64,
    raw_hash: Option<u64>,
    notes: Option<Rc<PobNotes>>,
    current: Option<usize>,
    expanded: bool,
    limits: PhysicalSize,
    scroll: ScrollHandle,
    scroll_to: Rc<Cell<Option<usize>>>,
    reported: Rc<Cell<Option<PhysicalSize>>>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<PobNotesEvent> for PobNotesView {}

impl PobNotesView {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            // 숨은 동안에도 슬롯이 바뀌면 이전 슬롯의 노트가 펼쳐진 것으로 남지 않게 한다.
            _session_subscription: cx.observe(&session, |view, _, cx| {
                if view.sync_notes(cx) {
                    cx.notify();
                }
            }),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            view_generation: 0,
            raw_hash: None,
            notes: None,
            current: None,
            expanded: false,
            limits: PhysicalSize {
                width: 440,
                height: 400,
            },
            scroll: ScrollHandle::new(),
            scroll_to: Rc::default(),
            reported: Rc::default(),
        };
        view.sync_notes(cx);
        view
    }

    pub fn set_limits(&mut self, limits: PhysicalSize, cx: &mut Context<Self>) {
        if self.limits != limits {
            self.limits = limits;
            cx.notify();
        }
    }

    pub fn expanded(&self) -> bool {
        self.expanded && self.notes.is_some()
    }

    fn sync_notes(&mut self, cx: &Context<Self>) -> bool {
        let session = &self.session.read(cx).session;
        let raw = session
            .active_state()
            .pob
            .as_ref()
            .map(|pob| pob.raw.as_str());
        // 슬롯 선택과 빌드 가져오기는 세대를 올리지만 타이머 갱신은 올리지 않는다.
        let raw_hash = if self.view_generation == session.view_generation() {
            self.raw_hash
        } else {
            self.view_generation = session.view_generation();
            raw.map(|raw| {
                let mut hasher = DefaultHasher::new();
                raw.hash(&mut hasher);
                hasher.finish()
            })
        };
        let changed = raw_hash != self.raw_hash;
        if changed {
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
            return true;
        }
        changed
    }
}

fn note_line(line: &NoteLine, heading: bool, theme: &Theme, scale: f32) -> gpui::Div {
    let empty = line.iter().all(|span| span.text.trim().is_empty());
    div()
        .flex()
        .flex_wrap()
        .min_h(theme.px(17., scale))
        .text_size(theme.px(theme::TEXT_MD, scale))
        .line_height(theme.px(17., scale))
        .text_color(theme.colors.body_text)
        .when(heading, |line| {
            line.font_weight(FontWeight::BOLD)
                .text_color(theme.colors.bone)
        })
        .when(!empty, |div| {
            div.children(line.iter().map(|span| {
                gpui::div()
                    .when_some(span.rgb, |span, color| span.text_color(rgb(color)))
                    .child(keep_all(&span.text))
            }))
        })
}

impl Render for PobNotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::PobNotes);
        let reported = Rc::clone(&self.reported);
        let measure = move |size: PhysicalSize, cx: &mut gpui::App, view: &Entity<Self>| {
            if reported.replace(Some(size)) != Some(size) {
                view.update(cx, |_, cx| cx.emit(PobNotesEvent::Size(Some(size))));
            }
        };
        let entity = cx.entity();
        let Some(notes) = self.notes.clone() else {
            // Rendering holds this entity, so emit directly rather than through `measure`.
            if self.reported.take().is_some() {
                cx.emit(PobNotesEvent::Size(None));
            }
            return div().size_full();
        };

        let toggle = |view: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            view.expanded = !view.expanded;
            if view.expanded {
                view.scroll_to.set(Some(view.current.unwrap_or(0)));
            }
            cx.notify();
        };

        let limits = self.limits;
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
                                .w(theme::px(3., scale))
                                .when(is_current, |rail| {
                                    rail.bg(theme.colors.accent)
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
            let close = widgets::OverlayTitleBar::new(
                feature::POB_NOTES,
                widgets::CloseAction::new("pob-notes-toggle", cx.listener(toggle)),
            );
            let padding = theme.px(12., scale);
            let list = div()
                .id("pob-notes-body")
                .size_full()
                .pl(padding)
                .pr(padding.max(theme::px(widgets::TRACK_WIDTH, scale)))
                .py(theme.px(8., scale))
                .child(sections);
            widgets::overlay_panel(
                close,
                widgets::OverlayBody::Scroll(widgets::OverlayScroll::new(
                    list,
                    &self.scroll,
                    "pob-notes",
                    widgets::OverlayScrollbar::Overlay,
                )),
                None,
                theme,
                scale,
            )
            .debug_selector(|| "pob-notes-panel".into())
            .flex_shrink_0()
            .w(theme::px(limits.width as f32, scale))
            .max_h(theme::px(limits.height as f32, scale))
        } else {
            div().flex_shrink_0().child(
                collapsed_toggle(theme, scale)
                    .debug_selector(|| "pob-notes-toggle".into())
                    .pressable("pob-notes-toggle", true, cx.listener(toggle)),
            )
        };

        widgets::measured_viewport(panel, move |panel, window, cx| {
            let scale = window.scale_factor();
            let size = PhysicalSize {
                width: (f32::from(panel.size.width) * scale).ceil() as u32,
                height: (f32::from(panel.size.height) * scale).ceil() as u32,
            };
            measure(size, cx, &entity);
        })
        .items_end()
    }
}

#[cfg(test)]
mod tests {
    use gpui::Styled as _;

    use super::{Theme, collapsed_toggle};

    #[test]
    fn collapsed_toggle_keeps_the_overlay_opacity() {
        for overlay_opacity in [20, 65, 100] {
            let theme = Theme::new(
                "Malgun Gothic".into(),
                &exile_core::settings::DisplaySettings {
                    overlay_opacity,
                    ..Default::default()
                },
            );
            let mut toggle = collapsed_toggle(&theme, 1.);
            assert_eq!(
                toggle.style().background,
                Some(theme.background().into()),
                "{overlay_opacity}"
            );
        }
    }

    #[gpui::test]
    fn collapsed_toggle_uses_theme_font(app: &mut gpui::TestAppContext) {
        use std::{path::PathBuf, sync::Arc};

        use exile_core::{
            datapack::DataPack,
            guide::{guide_files_in, read_guide_files},
            ids::{AreaId, StepId},
            progress::StepPos,
            settings::Settings,
            state::{Loaded, PobRaw, SlotState},
        };
        use gpui::{AppContext as _, PlatformTextSystem as _, VisualTestContext, px, size};

        use crate::{
            overlay::OverlayWindow,
            session::Session,
            slots::SlotBank,
            ui::{DebugState, SessionModel, pob_notes::PobNotesView, theme},
        };

        theme::install_test_theme(app, "Georgia", 14);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack =
            DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let pos = StepPos {
            act: 2,
            step: StepId("a2-001".into()),
        };
        let slot = SlotState {
            progress: exile_core::progress::Progress {
                display: pos.clone(),
                max: pos,
                last_area: Some(AreaId::from("1_1_town")),
                last_manual_at: None,
            },
            pob: Some(PobRaw {
                raw: "<PathOfBuilding><Build className=\"Ranger\"/><Notes>Act 1\nnote</Notes></PathOfBuilding>".into(),
                imported_at: "synthetic".into(),
            }),
            ..Default::default()
        };
        let bank = SlotBank::new(
            [(
                1,
                Loaded {
                    value: slot,
                    writable: true,
                    notices: vec![],
                },
            )]
            .into(),
            1,
            &pack,
            &guide,
        )
        .unwrap();
        let session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
        let model = app.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let window = app
            .update(|cx| {
                OverlayWindow::open_test_window(
                    cx,
                    crate::overlay::WindowTheme::Overlay(
                        exile_core::settings::OverlayKind::PobNotes,
                    ),
                    |_, cx| PobNotesView::new(model, cx),
                )
            })
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.handle().into(), app);
        cx.simulate_resize(size(px(300.), px(200.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("pob-notes-toggle").is_some());

        let id = gpui::NoopTextSystem
            .font_id(&gpui::font("Georgia"))
            .unwrap();
        let font = app.read(|cx| cx.text_system().get_font_for_id(id));
        assert_eq!(font.map(|font| font.family), Some("Georgia".into()));
    }
}
