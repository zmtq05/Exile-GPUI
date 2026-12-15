//! The gems tab: the acquisition plan, one row per PoB gem.

use super::super::{
    icon_set::IconSet,
    theme::{self, Theme},
};
use crate::session::Session;
use exile_core::{
    acquire::{Availability, GemPlan, Source},
    datapack::GemColor,
    guide::{Icon, SpanKind},
    state::GemChoice,
};
use gpui::{Context, Div, div};

use super::*;

impl CharacterSettings {
    pub(super) fn gem_section(
        &self,
        session: &Session,
        writable: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let plan = session.active_plan();
        let mut visible_gems = plan
            .into_iter()
            .flat_map(|plan| plan.gems.values())
            .filter(|gem| !self.unacquired_only || !gem.acquired)
            .peekable();
        let no_unacquired = self.unacquired_only
            && plan.is_some_and(|plan| !plan.gems.is_empty())
            && visible_gems.peek().is_none();
        let label = if self.mode == CharacterViewMode::Gems {
            "획득 계획"
        } else {
            "젬 계획"
        };
        let body = column()
            .child(
                row(theme, scale)
                    .justify_end()
                    .debug_selector(|| "character-gem-filter-toolbar".into())
                    .children([("전체", false), ("미획득", true)].map(
                        |(text, unacquired_only)| {
                            theme::filter_chip(
                                text,
                                self.unacquired_only == unacquired_only,
                                theme,
                                scale,
                            )
                            .id(("gem-filter", unacquired_only as usize))
                            .debug_selector(move || {
                                format!("character-gem-filter-{unacquired_only}")
                            })
                            .on_click(cx.listener(
                                move |this, click, _, cx| {
                                    if is_action_click(click)
                                        && this.unacquired_only != unacquired_only
                                    {
                                        this.unacquired_only = unacquired_only;
                                        cx.notify();
                                    }
                                },
                            ))
                        },
                    )),
            )
            .when(no_unacquired, |list| {
                list.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "character-gems-unacquired-empty".into())
                        .child("없음"),
                )
            })
            .children(
                visible_gems.map(|gem| gem_row(session, gem, writable, generation, scale, cx)),
            );
        column()
            .debug_selector(|| "character-gems".into())
            .child(theme::settings_group(
                label,
                theme::settings_card(theme, scale)
                    .py(theme.px(10., scale))
                    .child(body),
                theme,
                scale,
            ))
    }
}
fn gem_row(
    session: &Session,
    gem: &GemPlan,
    writable: bool,
    generation: u64,
    scale: f32,
    cx: &Context<CharacterSettings>,
) -> gpui::Stateful<Div> {
    let theme = cx.global::<Theme>();
    let pack = session.pack();
    let names = &pack.names;
    let name = names
        .gems
        .get(&gem.gem)
        .map_or(gem.gem.as_str(), |n| n.ko.as_str());
    let color = pack.gems.get(&gem.gem).map_or(GemColor::White, |g| g.color);
    let required = pack
        .gems
        .get(&gem.gem)
        .map(|g| g.required_level)
        .filter(|&level| level > 1);
    let mut header = row(theme, scale).flex_grow(1.).min_w_0();
    let mut source = None;
    if let Some(c) = &gem.selected {
        let (icon, label) = match c.source {
            Source::Quest => (
                Some(Icon::Quest),
                Some(format!(
                    "{}막 {} 보상",
                    c.act,
                    names
                        .quests
                        .get(&c.quest)
                        .map_or(c.quest.as_str(), |n| n.ko.as_str())
                )),
            ),
            Source::Vendor => (
                Some(Icon::Buy),
                Some(format!(
                    "{}막 {}",
                    c.act,
                    names
                        .npcs
                        .get(&c.npc)
                        .map_or(c.npc.as_str(), |n| n.ko.as_str())
                )),
            ),
            Source::Unknown => (None, None),
        };
        header = header
            .children(icon.and_then(|i| cx.global::<IconSet>().image(i, theme.px(18., scale))));
        source = label;
    }
    let source = source.or_else(|| match gem.availability {
        Availability::Yes => None,
        Availability::No => Some("획득 불가".into()),
        Availability::Unknown => Some("미상".into()),
    });
    header = header
        .child(
            div()
                .text_color(theme::span_color(SpanKind::Gem(color)))
                .child(name.to_owned()),
        )
        .children(required.map(|level| {
            let id = gem.gem.clone();
            div()
                .flex_shrink_0()
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme::MUTED_TEXT)
                .debug_selector(move || format!("character-gem-level-{}:{level}", id.as_str()))
                .child(format!("Lv {level}"))
        }))
        .children(source.map(|s| div().text_color(theme::MUTED_TEXT).child(format!("| {s}"))));
    let choose = |label: String, value| {
        let selected = session.active_state().gem_choices.get(&gem.gem).copied() == value;
        let item = theme::settings_gem_choice(label, selected, writable, theme, scale);
        CharacterSettings::action(
            item,
            CharacterEvent::Choice(gem.gem.clone(), value),
            generation,
            writable,
            cx,
        )
    };
    let candidate_acts = session
        .guide_acts()
        .filter(|&act| gem.candidates.iter().any(|candidate| candidate.act == act));
    let acquired = CharacterSettings::action(
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.px(8., scale))
            .pr(theme.px(8., scale))
            .child("획득")
            .child(theme::settings_toggle(gem.acquired, theme, scale))
            .when(writable, |item| theme::settings_control_hover(item, false)),
        CharacterEvent::Acquired(gem.gem.clone(), !gem.acquired),
        generation,
        writable,
        cx,
    );
    let choices = row(theme, scale)
        .justify_end()
        .child(choose("자동".into(), None))
        .children(candidate_acts.map(|act| choose(format!("{act}막"), Some(GemChoice::Act(act)))))
        .child(choose("제외".into(), Some(GemChoice::Skip)))
        .child(acquired);
    ruled_row(theme, scale)
        .py(theme.px(4., scale))
        .justify_between()
        .id(gem.gem.as_str().to_owned())
        .debug_selector(|| format!("character-gem-{}", gem.gem.as_str()))
        .flex_shrink_0()
        .child(header)
        .child(choices)
}
