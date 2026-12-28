use crate::ui::widgets::Pressable as _;
use exile_core::settings::OverlayKind;
use gpui::{
    ClickEvent, Context, Div, Entity, EventEmitter, FontWeight, ScrollHandle, Subscription, Window,
    div, point, prelude::*, px,
};

use crate::copy::{feature, status};
use crate::session::{NoticeLevel, Session, SlotSummary};

use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};

const EMPTY_HINT: &str = "PoB 코드를 복사한 뒤 붙여넣으세요";
const ADD_BLANK: &str = "새 슬롯";
const ADD_POB: &str = "PoB 붙여넣어 슬롯 추가";
const ADDING: &str = "붙여넣는 중…";
const FULL: &str = "빈 슬롯 없음";
const NO_POB: &str = "PoB 없음";
const SLOTS: usize = 9;

const WIDTH: f32 = 300.;
const ROW_PADDING_Y: f32 = 5.;
const ROW_GAP: f32 = 2.;
const TITLE_LINE: f32 = theme::FONT_SIZE * 1.35;
const SUB_LINE: f32 = 15.;

fn pause_hint(session: &Session) -> &'static str {
    if session.campaign_timer_enabled() {
        "슬롯을 골라 재개하세요. 타이머는 직접 시작하세요"
    } else {
        "슬롯을 고를 때까지 진행을 기록하지 않습니다"
    }
}

pub fn physical_size(font_size: u8, rows: usize, paused: bool) -> (u32, u32) {
    let whole = |base: f32| theme::whole_px(base, font_size);
    let border = theme::BORDER_WIDTH as u32;
    let row = 2 * whole(ROW_PADDING_Y) + whole(TITLE_LINE) + whole(SUB_LINE);
    let list_height = if rows == 0 {
        2 * whole(16.) + whole(theme::LINE_HEIGHT)
    } else {
        rows as u32 * row + (rows as u32 - 1) * whole(ROW_GAP)
    };
    let notice = if paused {
        whole(theme::BUTTON_HEIGHT) + whole(ROW_GAP)
    } else {
        0
    };
    // 창 테두리, 제목 줄, 목록 위아래 여백, 아래 안내와 단추 칸.
    let height = 2 * border
        + whole(theme::OVERLAY_HEADER_HEIGHT)
        + 2 * whole(4.)
        + list_height
        + border
        + whole(6.)
        + notice
        + 2 * whole(theme::BUTTON_HEIGHT)
        + whole(ROW_GAP)
        + whole(8.);
    let width = (WIDTH * f32::from(font_size) / theme::FONT_SIZE).ceil() as u32;
    (width, height)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GuideSelectEvent {
    Select(u8),
    Add,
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
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Guide);
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let importing = (self.import_pending)(session);
        let mut rows = session.guide_slot_summaries();
        rows.retain(|row| row.occupied);
        rows.sort_by_key(|row| session.slot_rank(row.number));
        let full = rows.len() >= SLOTS;
        let occupied_slots: Vec<_> = rows.iter().map(|row| row.number).collect();
        if self.occupied_slots != occupied_slots {
            self.reset_scroll();
            self.occupied_slots = occupied_slots;
        }
        let send = |event| {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                let m = this.model.read(cx);
                if m.debug.game_foreground && m.session.view_generation() == generation {
                    cx.emit(event);
                }
            })
        };
        let mut close = widgets::OverlayTitleBar::new(
            feature::SLOT_SELECT,
            widgets::CloseAction::new("guide-close", send(GuideSelectEvent::Close)),
        )
        .subtitle(format!("{}/{SLOTS}", rows.len()));
        if session.guide_paused() {
            close = close.trailing(
                widgets::ledger_tag("가이드 일시정지", theme.colors.warning_text, theme, scale)
                    .debug_selector(|| "guide-select-paused".into()),
            );
        }
        let mut list = div()
            .id("guide-select-rows")
            .debug_selector(|| "guide-select-rows".into())
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme.px(ROW_GAP, scale))
            .when(rows.is_empty(), |list| {
                list.child(widgets::empty_state_with_hint(
                    "저장된 슬롯이 없습니다",
                    EMPTY_HINT,
                    theme,
                    scale,
                ))
            });
        let hints: Vec<_> = rows.iter().map(|row| collision_hint(row, &rows)).collect();
        for (row, hint) in rows.into_iter().zip(hints) {
            let number = row.number;
            let active = session.active_slot() == number;
            list = list.child(slot_row(row, active, hint, theme, scale).pressable(
                ("guide-select", number as usize),
                true,
                send(GuideSelectEvent::Select(number)),
            ));
        }
        let body = widgets::OverlayBody::Scroll(
            widgets::OverlayScroll::new(
                list,
                &self.scroll,
                "guide-select",
                widgets::OverlayScrollbar::InGutter,
            )
            .padding(8., 4., 4.),
        );
        let enabled = !importing && !full;
        let footer_button = |id: &'static str, label: &'static str, enabled: bool, event| {
            let look = ButtonKind::Quiet
                .enabled(enabled)
                .look(widgets::Surface::Overlay.fills(theme));
            let add = look
                .apply(div())
                .debug_selector(move || id.into())
                .flex()
                .w_full()
                .items_center()
                .gap(theme.px(8., scale))
                .h(theme.px(theme::BUTTON_HEIGHT, scale))
                .px(theme.px(8., scale))
                .rounded(theme.radius(theme::Radius::Control, scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .child(widgets::icon(widgets::Icon::Plus, theme.px(14., scale)))
                .child(
                    div()
                        .debug_selector(move || format!("{id}-label:{label}"))
                        .child(label),
                )
                .when(full, |row| {
                    row.child(
                        div()
                            .ml_auto()
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .debug_selector(move || format!("{id}-full"))
                            .child(FULL),
                    )
                });
            add.pressable(id, enabled, send(event))
        };
        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .px(theme.px(8., scale))
                .pb(theme.px(8., scale))
                .flex_col()
                .items_stretch()
                .gap(theme.px(ROW_GAP, scale))
                .when(session.guide_paused(), |footer| {
                    let message = widgets::OverlayMessage {
                        level: NoticeLevel::Warning,
                        text: pause_hint(session).into(),
                    };
                    footer.child(widgets::footer_line(Some(message), div(), theme, scale))
                })
                .child(footer_button(
                    "guide-add",
                    ADD_BLANK,
                    enabled,
                    GuideSelectEvent::Add,
                ))
                .child(footer_button(
                    "guide-import",
                    if importing { ADDING } else { ADD_POB },
                    enabled,
                    GuideSelectEvent::Import,
                ))
        });
        widgets::overlay_panel(close, body, Some(footer), theme, scale).size_full()
    }
}

fn collision_hint(row: &SlotSummary, rows: &[SlotSummary]) -> Option<String> {
    let group = rows.iter().filter(|other| {
        other.title == row.title
            && other.character == row.character
            && other.level == row.level
            && other.league == row.league
            && other.has_pob == row.has_pob
            && other.has_raw_pob == row.has_raw_pob
            && other.writable == row.writable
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
    Some(format!("구분 {}", char::from(b'A' + index)))
}

fn slot_row(
    row: SlotSummary,
    active: bool,
    hint: Option<String>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let number = row.number;
    let fills = widgets::Surface::Overlay.fills(theme);
    let parent = theme.over_white();
    let fill = if active { fills.selected } else { fills.hover };
    let base = parent.blend(fill);
    let dim = theme.fg_on(base, theme.colors.muted_text);
    let faint = |text: &'static str, id: &'static str| {
        div()
            .flex_shrink_0()
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .font_weight(FontWeight::NORMAL)
            .text_color(dim)
            .debug_selector(move || format!("guide-slot-{number}-{id}"))
            .child(text)
    };
    let title = div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .h(theme.px(TITLE_LINE, scale))
        .line_height(theme.px(TITLE_LINE, scale))
        .child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("guide-slot-{number}-title"))
                .child(row.title.clone()),
        )
        .when(!row.writable, |line| {
            line.child(faint("읽기 전용", "read-only"))
        })
        .when(!row.has_pob && row.has_raw_pob, |line| {
            line.child(faint("PoB 읽기 오류", "pob-error"))
        })
        .when(row.writable && !row.has_pob && !row.has_raw_pob, |line| {
            line.child(faint(NO_POB, "no-pob"))
        })
        .child(div().flex_1())
        .when(active, |line| {
            line.child(
                faint("활성 슬롯", "active")
                    .text_color(theme.fg_on(base, theme.colors.accent_text))
                    .font_weight(FontWeight::BOLD),
            )
        })
        .when_some(row.league, |line, league| {
            line.child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(dim)
                    .debug_selector(move || format!("guide-slot-{number}-league"))
                    .child(league),
            )
        });
    let no_character = row.writable && row.character.is_none();
    // A slot without a PoB is titled by its character, so the name is not repeated.
    let character = row.character.filter(|name| *name != row.title);
    let level = row.level.map(|level| format!("Lv.{level}"));
    let sub = div()
        .flex()
        .items_center()
        .gap(theme.px(10., scale))
        .h(theme.px(SUB_LINE, scale))
        .line_height(theme.px(SUB_LINE, scale))
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .font_weight(FontWeight::NORMAL)
        .text_color(theme.fg_on(base, theme.colors.muted_text))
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
            line.child(faint(status::NO_CHARACTER, "no-character"))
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
    widgets::list_row(active, theme, scale)
        .flex_col()
        .items_stretch()
        .flex_shrink_0()
        .px(theme.px(10., scale))
        .py(theme.px(ROW_PADDING_Y, scale))
        .debug_selector(move || format!("guide-slot-{number}"))
        .child(title)
        .child(sub)
}
