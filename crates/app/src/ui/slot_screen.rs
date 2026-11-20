//! Click-only slot and acquisition controls. The app owns I/O and window lifetime.

use exile_core::{
    acquire::{Availability, GemPlan, Source},
    guide::{Bandit, Conditions},
    ids::GemId,
    pob::Pob,
    state::GemChoice,
};
use exile_platform::hook::tick_ms;
use gpui::{
    Context, Div, ElementId, Entity, EventEmitter, HoverListenerMode, MouseButton, MouseDownEvent,
    MouseUpEvent, Stateful, Subscription, Window, div, prelude::*,
};

use super::{SessionModel, theme};
use crate::{
    session::{Session, SlotSummary},
    slots::ImportTarget,
};

#[derive(Clone)]
pub enum SlotScreenEvent {
    Select(u8),
    Delete(u8),
    Import(ImportTarget),
    ConfirmConditions(Conditions),
    SkillSet {
        index: usize,
        selected: bool,
    },
    GemChoice {
        gem: GemId,
        choice: Option<GemChoice>,
    },
    Acquired {
        gem: GemId,
        acquired: bool,
    },
    Close,
}

impl SlotSummary {
    pub fn select_event(&self) -> Option<SlotScreenEvent> {
        self.occupied
            .then_some(SlotScreenEvent::Select(self.number))
    }

    pub fn replace_event(&self) -> Option<SlotScreenEvent> {
        self.can_delete()
            .then_some(SlotScreenEvent::Import(ImportTarget::Current))
    }

    pub fn can_delete(&self) -> bool {
        self.occupied && self.writable
    }
}

#[derive(Default)]
pub struct SlotScreenState {
    deleting: Option<(u8, u32)>,
    conditions: Option<Conditions>,
}

impl SlotScreenState {
    pub fn begin_delete(&mut self, slot: u8, now: u32) {
        self.deleting = Some((slot, now));
    }

    pub fn end_delete(&mut self, now: u32) -> Option<u8> {
        let (slot, start) = self.deleting.take()?;
        (now.wrapping_sub(start) >= 500).then_some(slot)
    }

    pub fn cancel_delete(&mut self) {
        self.deleting = None;
    }

    pub fn pointer_down(&mut self, row: &SlotSummary, button: MouseButton, now: u32) {
        if button == MouseButton::Right && row.can_delete() {
            self.begin_delete(row.number, now);
        }
    }

    pub fn pointer_up(
        &mut self,
        slot: u8,
        button: MouseButton,
        now: u32,
    ) -> Option<SlotScreenEvent> {
        if button != MouseButton::Right {
            return None;
        }
        self.end_delete(now)
            .filter(|&held_slot| held_slot == slot)
            .map(SlotScreenEvent::Delete)
    }

    pub fn pointer_left(&mut self, slot: u8) -> bool {
        let leaving = self
            .deleting
            .is_some_and(|(held_slot, _)| held_slot == slot);
        if leaving {
            self.cancel_delete();
        }
        leaving
    }

    pub fn reset_interaction(&mut self) {
        self.cancel_delete();
        self.cancel_conditions();
    }

    pub fn stage_conditions(&mut self, conditions: Conditions) {
        self.conditions = Some(conditions);
    }

    pub fn cancel_conditions(&mut self) {
        self.conditions = None;
    }

    pub fn confirm_conditions(&mut self) -> Option<SlotScreenEvent> {
        self.conditions
            .take()
            .map(SlotScreenEvent::ConfirmConditions)
    }
}

pub struct SkillSetRow<'a> {
    pub title: &'a str,
    index: usize,
    selected: bool,
}

impl SkillSetRow<'_> {
    pub fn toggle(&self) -> SlotScreenEvent {
        SlotScreenEvent::SkillSet {
            index: self.index,
            selected: !self.selected,
        }
    }
}

pub fn skill_rows<'a>(
    pob: &'a Pob,
    selection: &'a [bool],
) -> impl Iterator<Item = SkillSetRow<'a>> {
    pob.skill_sets
        .iter()
        .enumerate()
        .map(|(index, set)| SkillSetRow {
            title: &set.title,
            index,
            selected: selection.get(index).copied().unwrap_or(false),
        })
}

pub fn availability_label(availability: Availability) -> Option<&'static str> {
    match availability {
        Availability::Yes => None,
        Availability::Unknown => Some("획득처 미상"),
        Availability::No => Some("해당 직업 획득 불가"),
    }
}

pub struct SlotScreen {
    model: Entity<SessionModel>,
    state: SlotScreenState,
    clock_ms: fn() -> u32,
    _subscription: Subscription,
}

impl EventEmitter<SlotScreenEvent> for SlotScreen {}

impl SlotScreen {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self::with_clock(model, tick_ms, cx)
    }

    /// Creates a slot screen with a custom millisecond clock for delete holds.
    pub fn with_clock(
        model: Entity<SessionModel>,
        clock_ms: fn() -> u32,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut generation = model.read(cx).session.view_generation();
        let subscription = cx.observe(&model, move |view, model, cx| {
            let model = model.read(cx);
            let current = model.session.view_generation();
            if !model.debug.game_foreground || generation != current {
                view.state.reset_interaction();
            }
            generation = current;
            cx.notify();
        });
        Self {
            model,
            state: SlotScreenState::default(),
            clock_ms,
            _subscription: subscription,
        }
    }

    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        self.state.reset_interaction();
        cx.notify();
    }

    fn is_current(&self, generation: u64, cx: &Context<Self>) -> bool {
        let model = self.model.read(cx);
        model.debug.game_foreground && model.session.view_generation() == generation
    }
}

impl Render for SlotScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let active = session.active_slot();
        let rows = session.slot_summaries();
        let active_row = &rows[usize::from(active - 1)];
        let writable = active_row.writable;
        let replacement = active_row.replace_event();
        let state = session.active_state();
        let hint = if self.state.deleting.is_some() {
            "0.5초 이상 누른 뒤 같은 줄에서 놓으면 삭제됩니다"
        } else {
            "삭제: 슬롯 줄에서 오른쪽 버튼을 0.5초간 누르세요"
        };
        let mut details = div()
            .id("slot-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(theme::px(theme::GAP, scale))
            .children(
                rows.into_iter()
                    .map(|row| slot_row(row, active, generation, scale, cx)),
            )
            .child(condition_controls(
                state.conditions,
                writable,
                generation,
                scale,
                cx,
            ));

        if let Some(pob) = session.active_pob() {
            let selection = &state.skill_set_selection;
            let editable = writable && selection.len() == pob.skill_sets.len();
            details = details
                .child("스킬 세트")
                .children(skill_rows(pob, selection).map(|row| {
                    let label = format!("{} {}", check(row.selected), row.title);
                    let item = button(
                        ("skill-set", row.index),
                        label,
                        editable,
                        row.selected,
                        scale,
                    );
                    bind_event(item, editable.then(|| row.toggle()), generation, cx)
                }));
        }
        if let Some(plan) = session.active_plan().filter(|plan| !plan.gems.is_empty()) {
            details = details.child("젬 획득").children(
                plan.gems
                    .values()
                    .map(|gem| gem_row(session, gem, writable, generation, scale, cx)),
            );
        }
        let mut root = theme::panel(cx.global::<theme::Theme>(), scale)
            .size_full()
            .child(controls(scale).child(div().flex_1().child("슬롯")).child(
                button("close-slots", "닫기", true, false, scale).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.reset(cx);
                        cx.emit(SlotScreenEvent::Close);
                    },
                )),
            ))
            .child(
                controls(scale)
                    .child(bind_event(
                        button("import-new", "클립보드에서 새 슬롯으로", true, false, scale),
                        Some(SlotScreenEvent::Import(ImportTarget::New)),
                        generation,
                        cx,
                    ))
                    .child(bind_event(
                        button(
                            "import-current",
                            "클립보드에서 현재 슬롯 교체",
                            writable,
                            false,
                            scale,
                        ),
                        replacement,
                        generation,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(theme::MUTED_TEXT)
                    .child(hint),
            );
        if let Some(draft) = self.state.conditions {
            let summary = format!(
                "도적: {} · {} 리그 시작 · {} 도서관",
                bandit_label(draft.bandit),
                check(draft.league_start),
                check(draft.library),
            );
            root = root.child(
                div()
                    .flex_shrink_0()
                    .text_color(theme::ACCENT)
                    .child("조건을 바꾸면 현재 슬롯의 진행 위치가 초기화됩니다.")
                    .child(div().child(summary))
                    .child(
                        controls(scale)
                            .child(
                                button("confirm-conditions", "초기화하고 적용", true, true, scale)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if view.is_current(generation, cx)
                                            && view.state.conditions == Some(draft)
                                            && let Some(event) = view.state.confirm_conditions()
                                        {
                                            cx.emit(event);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                button("cancel-conditions", "취소", true, false, scale).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.state.cancel_conditions();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            );
        }
        root.child(details)
    }
}

fn slot_row(
    mut row: SlotSummary,
    active: u8,
    generation: u64,
    scale: f32,
    cx: &Context<SlotScreen>,
) -> Stateful<Div> {
    let number = row.number;
    let selected = number == active;
    let label = std::mem::take(&mut row.label);
    let label = format!(
        "{number} · {label}{}",
        if selected { " (현재)" } else { "" }
    );
    let item = button(
        ("slot-row", usize::from(number)),
        label,
        row.occupied,
        selected,
        scale,
    )
    .debug_selector(|| format!("slot-row-{number}"));
    let item = bind_event(item, row.select_event(), generation, cx);
    if !row.can_delete() {
        return item;
    }
    item.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |view, event: &MouseDownEvent, _, cx| {
            if view.is_current(generation, cx) {
                view.state
                    .pointer_down(&row, event.button, (view.clock_ms)());
                cx.notify();
            }
        }),
    )
    .on_mouse_up(
        MouseButton::Right,
        cx.listener(move |view, event: &MouseUpEvent, _, cx| {
            if view.state.deleting.is_some() {
                let event = view
                    .state
                    .pointer_up(number, event.button, (view.clock_ms)());
                if view.is_current(generation, cx)
                    && let Some(event) = event
                {
                    cx.emit(event);
                }
                cx.notify();
            }
        }),
    )
    .on_mouse_up_out(
        MouseButton::Right,
        cx.listener(move |view, _, _, cx| {
            if view.state.pointer_left(number) {
                cx.notify();
            }
        }),
    )
    .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
    .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
        if !*hovered && view.state.pointer_left(number) {
            cx.notify();
        }
    }))
}

fn condition_controls(
    conditions: Conditions,
    writable: bool,
    generation: u64,
    scale: f32,
    cx: &Context<SlotScreen>,
) -> Div {
    let bandits = [Bandit::None, Bandit::Alira, Bandit::Kraityn, Bandit::Oak];
    let stage = |item: Stateful<Div>, draft: Conditions| {
        if !writable || draft == conditions {
            return item;
        }
        item.on_click(cx.listener(move |view, _, _, cx| {
            if view.is_current(generation, cx) {
                view.state.stage_conditions(draft);
                cx.notify();
            }
        }))
    };
    div()
        .flex_shrink_0()
        .child("가이드 조건")
        .child(
            controls(scale)
                .child("도적:")
                .children(bandits.into_iter().enumerate().map(|(index, bandit)| {
                    let selected = bandit == conditions.bandit;
                    stage(
                        button(
                            ("bandit", index),
                            bandit_label(bandit),
                            writable,
                            selected,
                            scale,
                        ),
                        Conditions {
                            bandit,
                            ..conditions
                        },
                    )
                })),
        )
        .child(
            controls(scale)
                .child(stage(
                    button(
                        "league-start",
                        format!("{} 리그 시작", check(conditions.league_start)),
                        writable,
                        conditions.league_start,
                        scale,
                    ),
                    Conditions {
                        league_start: !conditions.league_start,
                        ..conditions
                    },
                ))
                .child(stage(
                    button(
                        "library",
                        format!("{} 도서관", check(conditions.library)),
                        writable,
                        conditions.library,
                        scale,
                    ),
                    Conditions {
                        library: !conditions.library,
                        ..conditions
                    },
                )),
        )
}

fn gem_row(
    session: &Session,
    gem: &GemPlan,
    writable: bool,
    generation: u64,
    scale: f32,
    cx: &Context<SlotScreen>,
) -> Stateful<Div> {
    let names = &session.pack().names;
    let name = names
        .gems
        .get(&gem.gem)
        .map_or(gem.gem.as_str(), |name| name.ko.as_str());
    let choice = session.active_state().gem_choices.get(&gem.gem).copied();
    let choice_control = |id: ElementId, title: String, value| {
        bind_event(
            button(id, title, writable, value == choice, scale),
            writable.then(|| SlotScreenEvent::GemChoice {
                gem: gem.gem.clone(),
                choice: value,
            }),
            generation,
            cx,
        )
    };
    let mut acts = [false; 11];
    for candidate in &gem.candidates {
        if let Some(present) = acts.get_mut(usize::from(candidate.act)) {
            *present = true;
        }
    }
    let mut choices = controls(scale).child(choice_control("auto".into(), "자동".into(), None));
    for (act, present) in acts.into_iter().enumerate().skip(1) {
        if present {
            choices = choices.child(choice_control(
                act.into(),
                format!("{act}막"),
                Some(GemChoice::Act(act as u8)),
            ));
        }
    }
    let mut row = div()
        .id(gem.gem.as_str().to_owned())
        .flex_shrink_0()
        .child(name.to_owned());
    if let Some(label) = availability_label(gem.availability) {
        row = row.child(div().text_color(theme::MUTED_TEXT).child(label));
    }
    if let Some(source) = &gem.selected {
        let npc = names
            .npcs
            .get(&source.npc)
            .map_or(source.npc.as_str(), |name| name.ko.as_str());
        let act = source.act;
        let label = match source.source {
            Source::Quest => Some(format!("{act}막 {npc} 보상")),
            Source::Vendor => Some(format!(
                "{act}막 {npc} 판매 · 출처: PoE Wiki (CC BY-NC-SA 3.0)"
            )),
            Source::Unknown => None,
        };
        row = row.children(label);
    }
    row.child(
        choices
            .child(choice_control(
                "skip".into(),
                "건너뛰기 (Skip)".into(),
                Some(GemChoice::Skip),
            ))
            .child(bind_event(
                button(
                    "acquired",
                    format!("{} 획득함", check(gem.acquired)),
                    writable,
                    gem.acquired,
                    scale,
                ),
                writable.then(|| SlotScreenEvent::Acquired {
                    gem: gem.gem.clone(),
                    acquired: !gem.acquired,
                }),
                generation,
                cx,
            )),
    )
}

fn bandit_label(bandit: Bandit) -> &'static str {
    match bandit {
        Bandit::None => "모두 처치",
        Bandit::Alira => "알리라",
        Bandit::Kraityn => "크레이틴",
        Bandit::Oak => "오크",
    }
}

fn check(selected: bool) -> &'static str {
    if selected { "☑" } else { "☐" }
}

fn controls(scale: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .flex_shrink_0()
        .gap(theme::px(theme::GAP, scale))
}

fn button(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    enabled: bool,
    selected: bool,
    scale: f32,
) -> Stateful<Div> {
    let color = if !enabled {
        theme::MUTED_TEXT
    } else if selected {
        theme::ACCENT
    } else {
        theme::TEXT
    };
    let item = div()
        .id(id)
        .flex_shrink_0()
        .px(theme::px(5.0, scale))
        .py(theme::px(3.0, scale))
        .text_color(color)
        .child(label);
    if enabled {
        item.cursor_pointer().hover(|style| style.bg(theme::BORDER))
    } else {
        item
    }
}

fn bind_event(
    item: Stateful<Div>,
    event: Option<SlotScreenEvent>,
    generation: u64,
    cx: &Context<SlotScreen>,
) -> Stateful<Div> {
    match event {
        Some(event) => item.on_click(cx.listener(move |view, _, _, cx| {
            if view.is_current(generation, cx) {
                cx.emit(event.clone());
            }
        })),
        None => item,
    }
}
