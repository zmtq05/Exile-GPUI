use super::super::{
    icon_set::IconSet,
    theme::{self, Theme},
    widgets::{self, is_action_click},
};
use crate::copy::{feature, status};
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
        column()
            .debug_selector(|| "character-gems".into())
            .child(widgets::section_rule(feature::GEM_PLAN, theme, scale))
            .child(filters(
                self.unacquired_only,
                scale,
                cx,
                Self::set_unacquired_only,
            ))
            .child(list(
                session,
                writable,
                self.unacquired_only,
                scale,
                cx,
                |item, event, _| Self::action(item, event, generation, writable, cx),
            ))
    }
}

pub(crate) fn filters<V: 'static>(
    selected: bool,
    scale: f32,
    cx: &Context<V>,
    set: fn(&mut V, bool, &mut Context<V>),
) -> Div {
    let theme = cx.global::<Theme>();
    row(theme, scale)
        .justify_end()
        .debug_selector(|| "character-gem-filter-toolbar".into())
        .children([("전체", false), ("미획득", true)].map(|(text, value)| {
            widgets::filter_chip(
                text,
                widgets::ChipState::on(selected == value),
                true,
                theme,
                scale,
            )
            .id(("gem-filter", value as usize))
            .debug_selector(move || format!("character-gem-filter-{value}"))
            .on_click(cx.listener(move |this, click, _, cx| {
                if is_action_click(click) {
                    set(this, value, cx);
                }
            }))
        }))
}

pub(crate) fn list(
    session: &Session,
    writable: bool,
    unacquired_only: bool,
    scale: f32,
    cx: &gpui::App,
    bind: impl Fn(Div, CharacterEvent, gpui::ElementId) -> gpui::Stateful<Div>,
) -> Div {
    let list = div().flex().flex_col().text_color(theme::BODY_TEXT);
    let Some(plan) = session.active_plan().filter(|plan| !plan.gems.is_empty()) else {
        return widgets::empty_state("획득할 젬 없음", cx.global::<Theme>(), scale)
            .py_0()
            .text_left()
            .text_color(theme::BODY_TEXT);
    };
    let mut visible = plan
        .gems
        .values()
        .filter(|gem| !unacquired_only || !gem.acquired)
        .peekable();
    if visible.peek().is_none() {
        return widgets::empty_state(status::NONE, cx.global::<Theme>(), scale)
            .py_0()
            .text_left()
            .debug_selector(|| "character-gems-unacquired-empty".into());
    }
    list.children(visible.map(|gem| gem_row(session, gem, writable, scale, cx, &bind)))
}

fn gem_row(
    session: &Session,
    gem: &GemPlan,
    writable: bool,
    scale: f32,
    cx: &gpui::App,
    bind: &impl Fn(Div, CharacterEvent, gpui::ElementId) -> gpui::Stateful<Div>,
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
            widgets::level_label(level, theme, scale)
                .debug_selector(move || format!("character-gem-level-{}:{level}", id.as_str()))
        }))
        .children(source.map(|s| div().text_color(theme::MUTED_TEXT).child(format!("| {s}"))));
    let choose = |label: String, value| {
        let selected = session.active_state().gem_choices.get(&gem.gem).copied() == value;
        let item = widgets::settings_gem_choice(label.clone(), selected, writable, theme, scale);
        bind(
            item.debug_selector(|| format!("character-gem-choice-{}-{label}", gem.gem.as_str())),
            CharacterEvent::Choice(gem.gem.clone(), value),
            label.into(),
        )
    };
    let candidate_acts = session
        .guide_acts()
        .filter(|&act| gem.candidates.iter().any(|candidate| candidate.act == act));
    let acquired = bind(
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.px(8., scale))
            .pr(theme.px(8., scale))
            .debug_selector(|| format!("character-gem-acquired-{}", gem.gem.as_str()))
            .child("획득")
            .child(widgets::settings_toggle(gem.acquired, theme, scale))
            .when(writable, |item| {
                widgets::settings_control_hover(item, false)
            }),
        CharacterEvent::Acquired(gem.gem.clone(), !gem.acquired),
        "acquired".into(),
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
