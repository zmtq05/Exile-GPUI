use super::{CharacterModal, SettingsWindow};
use crate::copy::{action, feature};
use crate::ui::widgets::Pressable as _;
use crate::ui::{
    character_settings::{CharacterEvent, gem_plan_counts, gems},
    theme::{self, Theme},
    widgets::{self, ButtonKind, Disable, TRACK_WIDTH, single_line},
};
use exile_core::permanent_bonuses::{BONUSES, Bonus, max_selectable_count, selectable_count};
use gpui::{Context, Div, FontWeight, Window, div, point, prelude::*, px};

const READ_ONLY_SLOT: &str = "읽기 전용 슬롯입니다.";

impl SettingsWindow {
    pub(super) fn open_character_modal(&mut self, modal: CharacterModal, cx: &mut Context<Self>) {
        self.edits.cancel_recording();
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
            cx.listener(|this, _, _, cx| {
                this.close_character_modal(cx);
            })
        };

        let footer = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .px(padding)
            .py(theme.px(10., scale))
            .child(
                widgets::with_esc_keycap(
                    widgets::settings_control(action::CLOSE, ButtonKind::Normal, theme, scale),
                    theme,
                    scale,
                )
                .debug_selector(|| "character-modal-close".into())
                .pressable("character-modal-close", true, close()),
            );
        let max_height = theme
            .px(680., scale)
            .min(viewport.height - theme.px(48., scale));
        let panel = widgets::modal_card(theme, scale)
            .w(theme
                .px(width, scale)
                .min(viewport.width - theme.px(32., scale)))
            .max_h(max_height)
            .debug_selector(move || selector.into())
            .children(content)
            .child(widgets::divider(theme, scale))
            .child(footer);
        Some(widgets::modal_frame(
            panel,
            "character-modal-backdrop",
            theme,
            scale,
            close(),
        ))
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
                                    .text_size(theme.px(theme::TEXT_HEAD, scale))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.colors.text)
                                    .child(feature::GEM_PLAN),
                            )
                            .child(
                                div()
                                    .text_color(theme.colors.muted_text)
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
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
                    .child(format!(
                        "{}. {}",
                        session.slot_rank(slot.number),
                        single_line(&slot.label)
                    )),
            )
            .when(!writable, |header| {
                header.child(
                    div()
                        .text_color(theme.colors.warning_text)
                        .debug_selector(|| "character-gems-readonly".into())
                        .child(READ_ONLY_SLOT),
                )
            });
        let list = gems::list(session, writable, filtered, scale, cx, |item, event, id| {
            item.pressable(
                id,
                writable,
                cx.listener(move |this, _, _, cx| {
                    this.character
                        .update(cx, |v, cx| v.emit_action(event.clone(), generation, cx));
                }),
            )
        })
        .px(padding)
        .pt(theme.px(6., scale))
        .pb(padding);
        [
            header,
            widgets::divider(theme, scale),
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
        let small = theme.px(theme::TEXT_SUB, scale);
        let gap = theme.px(6., scale);
        let padding = theme.px(14., scale);
        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(gap)
            .p(padding)
            .text_size(small)
            .text_color(theme.colors.muted_text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme.px(theme::TEXT_HEAD, scale))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.colors.text)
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
                session.slot_rank(slot.number),
                single_line(&slot.label)
            )))
            .when(!writable, |header| {
                header.child(
                    div()
                        .text_color(theme.colors.warning_text)
                        .debug_selector(|| "character-bonuses-readonly".into())
                        .child(READ_ONLY_SLOT),
                )
            });
        let mut list = div()
            .flex()
            .flex_col()
            .gap(gap)
            .px(padding)
            .pb(padding)
            .text_color(theme.colors.muted_text);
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
                            .text_color(theme.colors.muted_text)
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
                            .text_color(theme.colors.muted_text)
                            .debug_selector(move || format!("character-bonus-group-{group}"))
                            .child(format!("{} | 하나만 선택", items[0].source)),
                    );
                }
                for bonus in items {
                    let checked = selected.contains(bonus.id);
                    let row = widgets::settings_toggle(checked, theme, scale)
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
                                    .text_color(theme.colors.muted_text)
                                    .child(bonus.source),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(bonus.effect))
                        .debug_selector(move || format!("character-bonus-{}", bonus.id))
                        .when(writable, |row| {
                            widgets::settings_control_hover(row, false, theme)
                        })
                        .pressable(
                            bonus.id,
                            writable,
                            cx.listener(move |this, _, _, cx| {
                                this.character.update(cx, |v, cx| {
                                    v.emit_action(
                                        CharacterEvent::PermanentBonus(bonus.id, !checked),
                                        generation,
                                        cx,
                                    )
                                });
                            }),
                        );
                    list = list.child(row.disabled(!writable));
                }
            }
        }
        [
            header,
            widgets::divider(theme, scale),
            self.modal_body("character-bonuses-scroll", list, scale),
        ]
    }

    fn modal_body(&self, id: &'static str, list: Div, scale: f32) -> Div {
        widgets::scroll_area(
            div()
                .id(id)
                .w_full()
                .pr(theme::px(TRACK_WIDTH, scale))
                .child(list),
            &self.modal_scroll,
            id,
            scale,
        )
    }
}
