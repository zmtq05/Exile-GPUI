//! In-game selection only. The normal settings window owns editing.
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

use super::{
    SessionModel,
    theme::{self, ButtonKind, Theme},
};

/// Physical window size (builder decision): 250 px wide at font 14, growing with the
/// font size, and exactly as tall as the occupied rows, panel padding, gap and button.
pub fn physical_size(font_size: u8, rows: usize) -> (u32, u32) {
    let ratio = f32::from(font_size) / theme::FONT_SIZE;
    let row = (4. + theme::FONT_SIZE * 1.35) * ratio + 2. * theme::BORDER_WIDTH;
    let height =
        2. * theme::BORDER_WIDTH + (16. + 6. + theme::BUTTON_HEIGHT) * ratio + rows as f32 * row;
    ((250. * ratio).ceil() as u32, height.ceil() as u32)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GuideSelectEvent {
    Select(u8),
    Import,
    Close,
}

pub struct GuideSelect {
    model: Entity<SessionModel>,
    _model: Subscription,
}
impl EventEmitter<GuideSelectEvent> for GuideSelect {}
impl GuideSelect {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _model: cx.observe(&model, |_, _, cx| cx.notify()),
            model,
        }
    }
}
impl Render for GuideSelect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let send = |event| {
            cx.listener(move |this, _, _, cx| {
                let m = this.model.read(cx);
                if m.debug.game_foreground && m.session.view_generation() == generation {
                    cx.emit(event);
                }
            })
        };
        let mut list = div()
            .id("guide-select-rows")
            .min_h_0()
            .overflow_y_scroll()
            .mr(theme.px(12., scale));
        for row in session
            .guide_slot_summaries()
            .into_iter()
            .filter(|r| r.occupied)
        {
            let number = row.number;
            list = list.child(
                theme::selectable(session.active_slot() == number, theme, scale)
                    .id(("guide-select", number as usize))
                    .debug_selector(move || format!("guide-slot-{number}"))
                    .child(format!("{number} · {}", row.label))
                    .on_click(send(GuideSelectEvent::Select(number))),
            );
        }
        theme::panel(theme, scale)
            .size_full()
            .child(list)
            .child(
                theme::button("PoB 가져오기", ButtonKind::Normal, theme, scale)
                    .id("guide-import")
                    .debug_selector(|| "guide-import".into())
                    .on_click(send(GuideSelectEvent::Import)),
            )
            .child(
                theme::close_button(theme, scale)
                    .id("guide-close")
                    .debug_selector(|| "guide-close".into())
                    .on_click(send(GuideSelectEvent::Close)),
            )
    }
}
