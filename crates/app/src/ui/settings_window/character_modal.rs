use super::{CharacterModal, SettingsWindow};
use crate::copy::{action, feature};
use crate::ui::{
    character_settings::{CharacterEvent, gem_plan_counts, gems, is_action_click},
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, ButtonKind, Theme},
};
use exile_core::permanent_bonuses::{BONUSES, Bonus, max_selectable_count, selectable_count};
use gpui::{Context, Div, FontWeight, Window, div, point, prelude::*, px};

impl SettingsWindow {
    pub(super) fn open_character_modal(&mut self, modal: CharacterModal, cx: &mut Context<Self>) {
        self.edits.cancel_recording();
        self.character.update(cx, |v, _| v.cancel_hold());
        self.character_modal = Some(modal);
        self.modal_active_slot = self.session.read(cx).session.active_slot();
        self.modal_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
    pub(super) fn close_character_modal(&mut self, cx: &mut Context<Self>) {
        if self.character_modal.take().is_some() {
            cx.notify();
        }
    }
    pub fn with_character_modal(mut self, modal: CharacterModal, cx: &mut Context<Self>) -> Self {
        self.open_character_modal(modal, cx);
        self
    }

    pub(super) fn character_modal(
        &self,
        window: &Window,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let theme = cx.global::<Theme>();
        let viewport = window.viewport_size();
        let padding = theme.px(14., scale);
        let (width, selector, content) = match self.character_modal? {
            CharacterModal::PermanentBonuses => (
                480.,
                "character-bonuses-modal",
                self.bonuses_content(scale, cx),
            ),
            CharacterModal::Gems => (732., "character-gems-modal", self.gems_content(scale, cx)),
        };
        let close = || {
            cx.listener(|this, click: &gpui::ClickEvent, _, cx| {
                if is_action_click(click) {
                    this.close_character_modal(cx);
                }
            })
        };
        let backdrop = div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::rgba(0x000000aa))
            .id("character-modal-backdrop")
            .debug_selector(|| "character-modal-backdrop".into())
            .on_click(close());
        let footer = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .px(padding)
            .py(theme.px(10., scale))
            .child(
                theme::settings_control(action::CLOSE, ButtonKind::Normal, theme, scale)
                    .gap(theme.px(5., scale))
                    .child(theme::keycap_sm("Esc", theme, scale).text_color(theme::DIM_TEXT))
                    .id("character-modal-close")
                    .debug_selector(|| "character-modal-close".into())
                    .on_click(close()),
            );
        let height = viewport.height - theme.px(48., scale);
        let panel = div()
            .occlude()
            .flex()
            .flex_col()
            .w(theme
                .px(width, scale)
                .min(viewport.width - theme.px(32., scale)))
            .h(theme.px(680., scale).min(height))
            .max_h(height)
            .bg(theme::SETTINGS_BACKGROUND)
            .border_1()
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .rounded(theme.px(theme::PANEL_RADIUS, scale))
            .debug_selector(move || selector.into())
            .children(content)
            .child(theme::divider(scale))
            .child(footer);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(backdrop)
                .child(panel),
        )
    }

    fn gems_content(&self, scale: f32, cx: &Context<Self>) -> [Div; 3] {
        let theme = cx.global::<Theme>();
        let session = &self.session.read(cx).session;
        let generation = session.view_generation();
        let slot = &session.slot_summaries()[usize::from(session.active_slot() - 1)];
        let writable = slot.writable;
        let (acquired, total) = gem_plan_counts(session).unwrap_or_default();
        let filtered = self.character.read(cx).unacquired_only();
        let padding = theme.px(14., scale);
        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(6., scale))
            .p(padding)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.px(8., scale))
                            .child(
                                div()
                                    .text_size(theme.px(theme::TEXT_LG, scale))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::BONE)
                                    .child(feature::GEM_PLAN),
                            )
                            .child(
                                div()
                                    .text_color(theme::MUTED_TEXT)
                                    .debug_selector(move || {
                                        format!("character-gems-count:{acquired}/{total}")
                                    })
                                    .child(format!("{acquired}/{total}")),
                            ),
                    )
                    .child(gems::filters(filtered, scale, cx, |this, value, cx| {
                        this.character
                            .update(cx, |v, cx| v.set_unacquired_only(value, cx));
                        this.modal_scroll.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .truncate()
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(theme::BODY_TEXT)
                    .child(format!(
                        "{}. {}",
                        slot.number,
                        slot.label.replace(['\r', '\n'], " ")
                    )),
            )
            .when(!writable, |header| {
                header.child(
                    div()
                        .text_color(theme::WARNING_TEXT)
                        .debug_selector(|| "character-gems-readonly".into())
                        .child("읽기 전용 가이드입니다"),
                )
            });
        let list = gems::list(session, writable, filtered, scale, cx, |item, event, id| {
            item.id(id).when(writable, |item| {
                item.on_click(cx.listener(move |this, click, _, cx| {
                    if is_action_click(click) {
                        this.character
                            .update(cx, |v, cx| v.emit_action(event.clone(), generation, cx));
                    }
                }))
            })
        })
        .px(padding)
        .pb(padding);
        [
            header,
            theme::divider(scale),
            self.modal_body("character-gems-scroll", list, scale),
        ]
    }

    fn bonuses_content(&self, scale: f32, cx: &Context<Self>) -> [Div; 3] {
        let theme = cx.global::<Theme>();
        let session = &self.session.read(cx).session;
        let generation = session.view_generation();
        let slot = &session.slot_summaries()[usize::from(session.active_slot() - 1)];
        let writable = slot.writable;
        let selected = &session.active_state().permanent_bonuses;
        let count = |items: &[Bonus]| items.iter().filter(|b| selected.contains(b.id)).count();
        let checked = count(BONUSES);
        let total = max_selectable_count();
        let small = theme.px(theme::TEXT_SM, scale);
        let gap = theme.px(6., scale);
        let padding = theme.px(14., scale);
        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(gap)
            .p(padding)
            .text_size(small)
            .text_color(theme::BODY_TEXT)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme.px(theme::TEXT_LG, scale))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::BONE)
                    .child(feature::CAMPAIGN_BONUSES)
                    .child(
                        div()
                            .debug_selector(move || {
                                format!("character-bonuses-count:{checked}/{total}")
                            })
                            .child(format!("{checked}/{total}")),
                    ),
            )
            .child(div().truncate().child(format!(
                "{}. {}",
                slot.number,
                slot.label.replace(['\r', '\n'], " ")
            )))
            .child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("퀘스트, 보스 보상으로 얻는 영구 보너스입니다. 로그로 자동 체크됩니다."),
            )
            .when(!writable, |header| {
                header.child(
                    div()
                        .text_color(theme::WARNING_TEXT)
                        .debug_selector(|| "character-bonuses-readonly".into())
                        .child("읽기 전용 가이드입니다"),
                )
            });
        let mut list = div()
            .flex()
            .flex_col()
            .gap(gap)
            .px(padding)
            .pb(padding)
            .text_color(theme::BODY_TEXT);
        for bonuses in BONUSES.chunk_by(|a, b| a.act == b.act) {
            let act = bonuses[0].act;
            list = list.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .pt(gap)
                    .font_weight(FontWeight::SEMIBOLD)
                    .debug_selector(move || format!("character-bonus-act-{act}"))
                    .child(format!("{act}막"))
                    .child(
                        div()
                            .text_size(small)
                            .text_color(theme::MUTED_TEXT)
                            .child(format!("{}/{}", count(bonuses), selectable_count(bonuses))),
                    ),
            );
            for items in bonuses.chunk_by(|a, b| a.exclusive_group == b.exclusive_group) {
                let group = items[0].exclusive_group;
                if let Some(group) = group {
                    list = list.child(
                        div()
                            .flex_shrink_0()
                            .text_size(small)
                            .text_color(theme::MUTED_TEXT)
                            .debug_selector(move || format!("character-bonus-group-{group}"))
                            .child(format!("{} | 택1", items[0].source)),
                    );
                }
                for bonus in items {
                    let checked = selected.contains(bonus.id);
                    let row = theme::settings_toggle(checked, theme, scale)
                        .w_full()
                        .justify_start()
                        .flex_shrink_0()
                        .gap(gap)
                        .py(theme.px(3., scale))
                        .when(group.is_some(), |row| row.pl(padding))
                        .when(group.is_none(), |row| {
                            row.child(
                                div()
                                    .w(theme.px(112., scale))
                                    .flex_shrink_0()
                                    .text_color(theme::MUTED_TEXT)
                                    .child(bonus.source),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(bonus.effect))
                        .debug_selector(move || format!("character-bonus-{}", bonus.id))
                        .when(writable, |row| theme::settings_control_hover(row, false))
                        .id(bonus.id)
                        .when(writable, |row| {
                            row.on_click(cx.listener(move |this, click, _, cx| {
                                if is_action_click(click) {
                                    this.character.update(cx, |v, cx| {
                                        v.emit_action(
                                            CharacterEvent::PermanentBonus(bonus.id, !checked),
                                            generation,
                                            cx,
                                        )
                                    });
                                }
                            }))
                        });
                    list = list.child(row);
                }
            }
        }
        [
            header,
            theme::divider(scale),
            self.modal_body("character-bonuses-scroll", list, scale),
        ]
    }

    fn modal_body(&self, id: &'static str, list: Div, scale: f32) -> Div {
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.modal_scroll)
                    .pr(theme::px(TRACK_WIDTH, scale))
                    .child(list),
            )
            .child(vertical_scrollbar(&self.modal_scroll, id, scale))
    }
}
