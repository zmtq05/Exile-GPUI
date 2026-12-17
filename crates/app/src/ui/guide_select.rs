use gpui::{
    ClickEvent, Context, Div, Entity, EventEmitter, FontWeight, ScrollHandle, Subscription, Window,
    div, point, prelude::*, px,
};

use crate::copy::feature;
use crate::session::{Session, SlotSummary};

use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self, is_left_click},
};

const EMPTY_HINT: &str = "PoB 코드를 복사한 뒤 붙여넣으세요";
const ADD: &str = "PoB 붙여넣어 새 빌드";
const ADDING: &str = "붙여넣는 중";
const FULL: &str = "슬롯이 가득 찼어요";
const NO_POB: &str = "PoB 없음";
const NO_CHARACTER: &str = "캐릭터 없음";
const SLOTS: usize = 9;

const WIDTH: f32 = 300.;
const ROW_PADDING_Y: f32 = 5.;
const ROW_GAP: f32 = 2.;
const TITLE_LINE: f32 = theme::FONT_SIZE * 1.35;
const SUB_LINE: f32 = theme::TEXT_SM * 1.35;

pub fn physical_size(font_size: u8, rows: usize) -> (u32, u32) {
    let ratio = f32::from(font_size) / theme::FONT_SIZE;
    let row = 2. * ROW_PADDING_Y + TITLE_LINE + SUB_LINE;
    let list_height = if rows == 0 {
        32. + theme::FONT_SIZE * 1.35
    } else {
        rows as f32 * row + (rows - 1) as f32 * ROW_GAP
    };
    let height = 2. * theme::BORDER_WIDTH
        + (theme::OVERLAY_HEADER_HEIGHT + 8. + 15. + theme::BUTTON_HEIGHT + list_height) * ratio;
    ((WIDTH * ratio).ceil() as u32, height.ceil() as u32)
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
        let mut rows = session.guide_slot_summaries();
        rows.retain(|row| row.occupied);
        let full = rows.len() >= SLOTS;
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
        let header = widgets::overlay_header(
            feature::GUIDE_SELECT,
            Some(format!("{}/{SLOTS}", rows.len()).into()),
            theme,
            scale,
        )
        .child(div().flex_1())
        .child(widgets::close_button(
            "guide-close",
            send(GuideSelectEvent::Close),
            theme,
            scale,
        ));
        let mut list = div()
            .id("guide-select-rows")
            .debug_selector(|| "guide-select-rows".into())
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme.px(ROW_GAP, scale))
            .when(rows.is_empty(), |list| {
                list.child(widgets::empty_state_with_hint(
                    "선택할 빌드가 없습니다",
                    EMPTY_HINT,
                    theme,
                    scale,
                ))
            });
        let hints: Vec<_> = rows.iter().map(|row| collision_hint(row, &rows)).collect();
        for (row, hint) in rows.into_iter().zip(hints) {
            let number = row.number;
            let active = session.active_slot() == number;
            list = list.child(
                slot_row(row, active, hint, theme, scale)
                    .id(("guide-select", number as usize))
                    .on_click(send(GuideSelectEvent::Select(number))),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(theme.px(8., scale))
            .py(theme.px(4., scale))
            .child(
                widgets::scroll_area_in_gutter(list, &self.scroll, "guide-select", scale).flex_1(),
            );
        let enabled = !importing && !full;
        let add = div()
            .id("guide-import")
            .debug_selector(|| "guide-import".into())
            .flex()
            .flex_1()
            .items_center()
            .gap(theme.px(8., scale))
            .h(theme.px(theme::BUTTON_HEIGHT, scale))
            .px(theme.px(8., scale))
            .rounded(theme.px(theme::RADIUS, scale))
            .text_size(theme.px(theme::TEXT_MD, scale))
            .child(widgets::symbol(theme::glyph::PLUS))
            .child(if importing { ADDING } else { ADD })
            .when(full, |row| {
                row.child(
                    div()
                        .ml_auto()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .debug_selector(|| "guide-import-full".into())
                        .child(FULL),
                )
            });
        let add = if enabled {
            add.text_color(theme::MUTED_TEXT)
                .cursor_pointer()
                .hover(|style| style.bg(theme::FILL_STRONG).text_color(theme::BONE))
                .on_click(send(GuideSelectEvent::Import))
        } else {
            add.text_color(theme::DIM_TEXT)
        };
        let footer = widgets::panel_footer(theme, scale)
            .px(theme.px(8., scale))
            .pb(theme.px(8., scale))
            .child(add);
        widgets::overlay_panel(header, body, Some(footer), theme, scale).size_full()
    }
}

fn collision_hint(row: &SlotSummary, rows: &[SlotSummary]) -> Option<String> {
    let group = rows.iter().filter(|other| {
        other.title == row.title
            && other.character == row.character
            && other.level == row.level
            && other.league == row.league
            && other.has_pob == row.has_pob
    });
    group.clone().nth(1)?;
    if let Some(act) = row.guide_max_act
        && group
            .clone()
            .filter(|other| other.guide_max_act == Some(act))
            .count()
            == 1
    {
        return Some(format!("진행 기준 {act}막"));
    }
    // The letter is local to these rows, not a slot number or creation order.
    let index = group.take_while(|other| other.number != row.number).count() as u8;
    Some(format!("빌드 {}", char::from(b'A' + index)))
}

/// Line one names the build, line two the character on it.
fn slot_row(
    row: SlotSummary,
    active: bool,
    hint: Option<String>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let number = row.number;
    let faint = |text: &'static str, size: f32, id: &'static str| {
        div()
            .flex_shrink_0()
            .text_size(theme.px(size, scale))
            .font_weight(FontWeight::NORMAL)
            .text_color(theme::DIM_TEXT)
            .debug_selector(move || format!("guide-slot-{number}-{id}"))
            .child(text)
    };
    let title = div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .line_height(theme.px(TITLE_LINE, scale))
        .child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("guide-slot-{number}-title"))
                .child(row.title.clone()),
        )
        .when(!row.has_pob, |line| {
            line.child(faint(NO_POB, theme::TEXT_XS, "no-pob"))
        })
        .child(div().flex_1())
        .when_some(row.league, |line, league| {
            line.child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(theme::DIM_TEXT)
                    .debug_selector(move || format!("guide-slot-{number}-league"))
                    .child(league),
            )
        });
    let no_character = row.character.is_none();
    // A slot without a PoB is titled by its character, so the name is not repeated.
    let character = row.character.filter(|name| *name != row.title);
    let level = row.level.map(|level| format!("Lv.{level}"));
    let sub = div()
        .flex()
        .items_center()
        .gap(theme.px(10., scale))
        .h(theme.px(SUB_LINE, scale))
        .line_height(theme.px(SUB_LINE, scale))
        .text_size(theme.px(theme::TEXT_SM, scale))
        .font_weight(FontWeight::NORMAL)
        .text_color(theme::MUTED_TEXT)
        .when_some(character, |line, name| {
            line.child(
                div()
                    .min_w_0()
                    .truncate()
                    .debug_selector(move || format!("guide-slot-{number}-character"))
                    .child(name),
            )
        })
        .when(no_character, |line| {
            line.child(faint(NO_CHARACTER, theme::TEXT_SM, "no-character"))
        })
        .when_some(level, |line, level| {
            line.child(
                div()
                    .flex_shrink_0()
                    .debug_selector(move || format!("guide-slot-{number}-level"))
                    .child(level),
            )
        })
        .when_some(hint, |line, hint| {
            line.debug_selector(move || format!("guide-slot-{number}-collision"))
                .child(
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .debug_selector(|| format!("guide-slot-{number}-hint:{hint}"))
                        .child(hint),
                )
        });
    widgets::rail_row(active, None, theme, scale)
        .flex_col()
        .items_stretch()
        .flex_shrink_0()
        .px(theme.px(10., scale))
        .py(theme.px(ROW_PADDING_Y, scale))
        .debug_selector(move || format!("guide-slot-{number}"))
        .child(title)
        .child(sub)
}
