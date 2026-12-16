use gpui::{
    ClickEvent, Context, Entity, EventEmitter, FontWeight, ScrollHandle, Subscription, Window, div,
    point, prelude::*, px,
};

use crate::copy::feature;
use crate::session::Session;

use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self, ButtonKind, is_left_click, vertical_scrollbar_in_gutter},
};

const EMPTY_HINT: &str = "PoB 코드 복사 후 ‘가져오기’를 누르세요";

pub fn physical_size(font_size: u8, rows: usize) -> (u32, u32) {
    let ratio = f32::from(font_size) / theme::FONT_SIZE;
    let row = (8. + theme::FONT_SIZE * 1.35) * ratio;
    let list_height = if rows == 0 {
        (32. + theme::FONT_SIZE * 1.35) * ratio
    } else {
        rows as f32 * row
    };
    let height = 2. * theme::BORDER_WIDTH
        + (theme::OVERLAY_HEADER_HEIGHT + 8. + 15. + theme::BUTTON_HEIGHT) * ratio
        + list_height;
    ((260. * ratio).ceil() as u32, height.ceil() as u32)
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
    import_pending: Box<dyn Fn(&Session) -> bool>,
}
impl EventEmitter<GuideSelectEvent> for GuideSelect {}
impl GuideSelect {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _model: cx.observe(&model, |_, _, cx| cx.notify()),
            model,
            scroll: ScrollHandle::new(),
            occupied_slots: Vec::new(),
            import_pending: Box::new(|_| false),
        }
    }

    pub fn with_import_pending(mut self, pending: impl Fn(&Session) -> bool + 'static) -> Self {
        self.import_pending = Box::new(pending);
        self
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
        let importing = (self.import_pending)(session);
        let (import_label, import_kind) = if importing {
            ("가져오는 중", ButtonKind::Disabled)
        } else {
            ("가져오기", ButtonKind::Primary)
        };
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
            .when(rows.is_empty(), |list| {
                list.child(widgets::empty_state_with_hint(
                    "선택할 가이드가 없습니다",
                    EMPTY_HINT,
                    theme,
                    scale,
                ))
            });
        for row in rows {
            let number = row.number;
            let active = session.active_slot() == number;
            list = list.child(
                widgets::rail_row(active, None, theme, scale)
                    .px(theme.px(8., scale))
                    .py(theme.px(3., scale))
                    .when(active, |row| row.font_weight(FontWeight::BOLD))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme.px(8., scale))
                    .id(("guide-select", number as usize))
                    .debug_selector(move || format!("guide-slot-{number}"))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if active {
                                theme::ACCENT
                            } else {
                                theme::DIM_TEXT
                            })
                            .child(format!("{number:02}")),
                    )
                    .child(div().flex_shrink_0().child(row.label))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme::MUTED_TEXT)
                            .when_some(row.name, |cell, name| {
                                cell.debug_selector(move || format!("guide-slot-{number}-name"))
                                    .child(name)
                            }),
                    )
                    .on_click(send(GuideSelectEvent::Select(number))),
            );
        }
        let header = widgets::overlay_header(feature::GUIDE_SELECT, None, theme, scale)
            .child(div().flex_1())
            .child(
                widgets::header_close(theme, scale)
                    .id("guide-close")
                    .debug_selector(|| "guide-close".into())
                    .on_click(send(GuideSelectEvent::Close)),
            );
        widgets::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(theme.px(8., scale))
                    .py(theme.px(4., scale))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .child(vertical_scrollbar_in_gutter(
                                &self.scroll,
                                "guide-select",
                                scale,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .flex_shrink_0()
                    .px(theme.px(8., scale))
                    .pt(theme.px(6., scale))
                    .pb(theme.px(8., scale))
                    .border_t(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::LINE)
                    .child(
                        widgets::button(import_label, import_kind, theme, scale)
                            .id("guide-import")
                            .debug_selector(|| "guide-import".into())
                            .when(!importing, |button| {
                                button.on_click(send(GuideSelectEvent::Import))
                            }),
                    ),
            )
    }
}
