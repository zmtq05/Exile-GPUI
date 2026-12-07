use gpui::{
    ClickEvent, Context, Entity, EventEmitter, ScrollHandle, Subscription, Window, div, point,
    prelude::*, px,
};

use super::{
    SessionModel,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, ButtonKind, Theme},
};

pub fn physical_size(font_size: u8, rows: usize) -> (u32, u32) {
    let ratio = f32::from(font_size) / theme::FONT_SIZE;
    let row = (4. + theme::FONT_SIZE * 1.35) * ratio + 2. * theme::BORDER_WIDTH;
    let height = 2. * theme::BORDER_WIDTH
        + (2. * theme::PANEL_PADDING_Y + 12. + 2. * theme::BUTTON_HEIGHT) * ratio
        + rows as f32 * row;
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
    scroll: ScrollHandle,
    occupied_slots: Vec<u8>,
}
impl EventEmitter<GuideSelectEvent> for GuideSelect {}
impl GuideSelect {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _model: cx.observe(&model, |_, _, cx| cx.notify()),
            model,
            scroll: ScrollHandle::new(),
            occupied_slots: Vec::new(),
        }
    }

    pub fn reset_scroll(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}
impl Render for GuideSelect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let mut rows = session.guide_slot_summaries();
        rows.retain(|row| row.occupied);
        let occupied_slots: Vec<_> = rows.iter().map(|row| row.number).collect();
        if self.occupied_slots != occupied_slots {
            self.reset_scroll();
            self.occupied_slots = occupied_slots;
        }
        let send = |event| {
            cx.listener(move |this, click: &ClickEvent, _, cx| {
                let m = this.model.read(cx);
                if is_left_click(click)
                    && m.debug.game_foreground
                    && m.session.view_generation() == generation
                {
                    cx.emit(event);
                }
            })
        };
        let mut list = div()
            .id("guide-select-rows")
            .debug_selector(|| "guide-select-rows".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pr(theme::px(TRACK_WIDTH, scale));
        for row in rows {
            let number = row.number;
            list = list.child(
                theme::selectable(session.active_slot() == number, theme, scale)
                    .flex_shrink_0()
                    .id(("guide-select", number as usize))
                    .debug_selector(move || format!("guide-slot-{number}"))
                    .child(format!("{number} · {}", row.label))
                    .on_click(send(GuideSelectEvent::Select(number))),
            );
        }
        theme::panel(theme, scale)
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .h(theme.px(theme::BUTTON_HEIGHT, scale))
                    .child(div().text_color(theme::MUTED_TEXT).child("가이드 선택"))
                    .child(
                        header_close(theme, scale)
                            .id("guide-close")
                            .debug_selector(|| "guide-close".into())
                            .on_click(send(GuideSelectEvent::Close)),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(vertical_scrollbar(&self.scroll, "guide-select", scale)),
            )
            .child(
                theme::button("가져오기", ButtonKind::Normal, theme, scale)
                    .flex_shrink_0()
                    .id("guide-import")
                    .debug_selector(|| "guide-import".into())
                    .on_click(send(GuideSelectEvent::Import)),
            )
    }
}

pub(super) fn header_close(theme: &Theme, scale: f32) -> gpui::Div {
    theme::close_button(theme, scale)
        .relative()
        .top_0()
        .right_0()
        .border_0()
        .flex_shrink_0()
        .cursor_pointer()
}
