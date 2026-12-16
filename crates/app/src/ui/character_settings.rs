use super::{
    SessionModel,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    text_input::{TextInput, TextInputEvent},
    theme::{self, ButtonKind, Theme},
};
use crate::{
    copy::{action, feature},
    session::{NoticeLevel, Session, SlotSummary},
    slots::ImportTarget,
};
use exile_core::{
    game::Game,
    guide::{Bandit, Conditions},
    ids::GemId,
    pob::milestones::title_level,
    state::GemChoice,
};
use gpui::{
    Bounds, ClickEvent, Context, Div, Entity, EventEmitter, FontWeight, MouseButton,
    MouseMoveEvent, Pixels, Point, ScrollHandle, Subscription, Window, canvas, div, prelude::*,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

pub(crate) mod gems;

pub(crate) fn gem_plan_counts(session: &Session) -> Option<(usize, usize)> {
    let gems = &session.active_plan()?.gems;
    if gems.is_empty() {
        return None;
    }
    let choices = &session.active_state().gem_choices;
    let mut acquired = 0;
    let mut total = 0;
    for gem in gems.values() {
        if choices.get(&gem.gem) != Some(&GemChoice::Skip) {
            total += 1;
            acquired += usize::from(gem.acquired);
        }
    }
    Some((acquired, total))
}

const HOLD_DURATION: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub enum CharacterEvent {
    PermanentBonus(&'static str, bool),
    Select(u8),
    Add,
    Rename(String),
    Delete(u8),
    ResetProgress,
    Import(ImportTarget),
    CopyPob { generation: u64 },
    ConfirmConditions(Conditions),
    SkillSet(usize, bool),
    SkillSetsAll(bool),
    Tree(usize, bool),
    TreesAll(bool),
    Choice(GemId, Option<GemChoice>),
    Acquired(GemId, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldTarget {
    Delete(u8),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRelease {
    Confirmed(HoldTarget),
    TooShort,
    Canceled,
}

#[derive(Default)]
pub struct ConfirmHold(Option<Press>);
struct Press {
    target: HoldTarget,
    generation: u64,
    start: Instant,
    bounds: Bounds<Pixels>,
}
impl ConfirmHold {
    pub fn begin(
        &mut self,
        target: HoldTarget,
        generation: u64,
        start: Instant,
        bounds: Bounds<Pixels>,
    ) {
        self.0 = Some(Press {
            target,
            generation,
            start,
            bounds,
        });
    }
    pub fn track(&mut self, position: Point<Pixels>, active: bool, generation: u64) {
        if self
            .0
            .as_ref()
            .is_some_and(|p| !active || p.generation != generation || !p.bounds.contains(&position))
        {
            self.0 = None;
        }
    }
    pub fn release(
        &mut self,
        position: Point<Pixels>,
        active: bool,
        generation: u64,
        now: Instant,
    ) -> HoldRelease {
        self.track(position, active, generation);
        match self.0.take() {
            Some(press) if now.saturating_duration_since(press.start) >= HOLD_DURATION => {
                HoldRelease::Confirmed(press.target)
            }
            Some(_) => HoldRelease::TooShort,
            None => HoldRelease::Canceled,
        }
    }
    fn target(&self) -> Option<HoldTarget> {
        self.0.as_ref().map(|p| p.target)
    }
    fn clear(&mut self) -> bool {
        self.0.take().is_some()
    }
    fn fill(&self, target: HoldTarget, now: Instant) -> Option<f32> {
        self.0.as_ref().filter(|p| p.target == target).map(|p| {
            now.saturating_duration_since(p.start)
                .div_duration_f32(HOLD_DURATION)
                .min(1.)
        })
    }
    fn is_animating(&self, now: Instant) -> bool {
        self.0
            .as_ref()
            .is_some_and(|p| now.saturating_duration_since(p.start) < HOLD_DURATION)
    }
}

#[derive(Default)]
struct HoldBounds {
    slots: [Cell<Option<Bounds<Pixels>>>; 9],
    reset: Cell<Option<Bounds<Pixels>>>,
}
impl HoldBounds {
    fn cell(&self, target: HoldTarget) -> &Cell<Option<Bounds<Pixels>>> {
        match target {
            HoldTarget::Delete(number) => &self.slots[usize::from(number - 1)],
            HoldTarget::Reset => &self.reset,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CharacterViewMode {
    #[default]
    All,
    Character,
}

pub struct CharacterSettings {
    model: Entity<SessionModel>,
    hold: ConfirmHold,
    bounds: Rc<HoldBounds>,
    rename: Option<Entity<TextInput>>,
    unacquired_only: bool,
    draft: Option<Conditions>,
    error: Option<String>,
    mode: CharacterViewMode,
    standalone_scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
    _rename_submit: Option<Subscription>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterModal {
    PermanentBonuses,
    Gems,
}

impl EventEmitter<CharacterModal> for CharacterSettings {}
impl EventEmitter<CharacterEvent> for CharacterSettings {}

impl CharacterSettings {
    pub(crate) fn emit_action(
        &mut self,
        event: CharacterEvent,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if self.model.read(cx).session.view_generation() == generation {
            cx.emit(event);
        }
    }
    pub(crate) fn unacquired_only(&self) -> bool {
        self.unacquired_only
    }
    pub(crate) fn set_unacquired_only(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.unacquired_only() != value {
            self.unacquired_only = value;
            cx.notify();
        }
    }
}
impl CharacterSettings {
    pub fn new(model: Entity<SessionModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = &model.read(cx).session;
        let mut generation = session.view_generation();
        let mut slot = session.active_slot();
        let mut conditions = session.active_state().conditions;
        let subscriptions = [
            cx.observe(&model, move |this, model, cx| {
                let session = &model.read(cx).session;
                let current = session.view_generation();
                if generation != current {
                    this.cancel_hold();
                    let current_slot = session.active_slot();
                    let current_conditions = session.active_state().conditions;
                    if slot != current_slot || conditions != current_conditions {
                        this.reset();
                        slot = current_slot;
                        conditions = current_conditions;
                    }
                    generation = current;
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.hold.clear() {
                    cx.notify();
                }
            }),
        ];
        Self {
            model,
            hold: Default::default(),
            bounds: Rc::new(Default::default()),
            rename: None,
            unacquired_only: false,
            draft: None,
            error: None,
            mode: CharacterViewMode::default(),
            standalone_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
            _rename_submit: None,
        }
    }
    pub(crate) fn set_mode(&mut self, mode: CharacterViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    pub(crate) fn cancel_hold(&mut self) {
        self.hold.clear();
    }

    pub(crate) fn reset(&mut self) {
        self.cancel_hold();
        self.draft = None;
        self.rename = None;
        self._rename_submit = None;
    }

    pub(crate) fn is_renaming_guide(&self) -> bool {
        self.rename.is_some()
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.model.read(cx).session.active_state();
        let name = if state.guide_name.is_empty() {
            state.character_name.clone()
        } else {
            state.guide_name.clone()
        };
        let input = cx.new(|cx| TextInput::new(name, cx));
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
        self._rename_submit = Some(cx.subscribe(&input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.commit_rename(cx),
        }));
        self.cancel_hold();
        self.rename = Some(input);
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.rename.take() {
            self._rename_submit = None;
            cx.emit(CharacterEvent::Rename(input.read(cx).text().to_owned()));
            cx.notify();
        }
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self._rename_submit = None;
        if self.rename.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    fn action(
        item: Div,
        event: CharacterEvent,
        generation: u64,
        enabled: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id: gpui::ElementId = match &event {
            CharacterEvent::Select(n) => ("slot", usize::from(*n)).into(),
            CharacterEvent::Add => "add-guide".into(),
            CharacterEvent::Rename(_) => "rename-guide".into(),
            CharacterEvent::Delete(_) => unreachable!("삭제 버튼은 길게 누르기로 별도 구성"),
            CharacterEvent::ResetProgress => unreachable!("초기화 버튼은 길게 누르기로 별도 구성"),
            CharacterEvent::Import(_) => "import-pob".into(),
            CharacterEvent::CopyPob { .. } => "copy-pob".into(),
            CharacterEvent::ConfirmConditions(_) => "confirm-conditions".into(),
            CharacterEvent::Tree(i, _) => ("tree", *i).into(),
            CharacterEvent::TreesAll(selected) => ("trees-all", *selected as usize).into(),
            CharacterEvent::SkillSet(i, _) => ("set", *i).into(),
            CharacterEvent::SkillSetsAll(selected) => ("sets-all", *selected as usize).into(),
            CharacterEvent::PermanentBonus(id, _) => (*id).into(),
            CharacterEvent::Acquired(..) => "acquired".into(),
            CharacterEvent::Choice(_, choice) => match choice {
                None => "auto".into(),
                Some(GemChoice::Skip) => "skip".into(),
                Some(GemChoice::Act(act)) => usize::from(*act).into(),
            },
        };
        item.id(id).when(enabled, |item| {
            item.on_click(cx.listener(move |view, click, _, cx| {
                if is_action_click(click) {
                    view.emit_action(event.clone(), generation, cx);
                }
            }))
        })
    }
    fn slot_row(
        &self,
        row: SlotSummary,
        active: u8,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let number = row.number;
        let can_delete = row.can_delete();
        let selected = number == active;
        let status = slot_status(&row);
        let label = guide_row_label(number, &row.label);
        let pick = div()
            .flex()
            .items_center()
            .self_stretch()
            .min_h(theme.px(28., scale))
            .pl(theme.px(8., scale))
            .pr(theme.px(
                if can_delete {
                    6.
                } else {
                    10. + DELETE_COLUMN_WIDTH
                },
                scale,
            ))
            .gap(theme.px(6., scale))
            .flex_1()
            .min_w_0()
            .debug_selector(|| format!("character-slot-{number}"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector({
                        let label = label.clone();
                        move || format!("character-slot-name-{number}:{label}")
                    })
                    .child(label),
            )
            .when(!status.is_empty(), |pick| {
                let status = status.join(" | ");
                pick.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_right()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(if selected {
                            theme::BODY_TEXT
                        } else {
                            theme::MUTED_TEXT
                        })
                        .debug_selector(|| format!("character-slot-status-{number}"))
                        .child(
                            div()
                                .debug_selector(|| {
                                    format!("character-slot-status-{number}:{status}")
                                })
                                .child(status),
                        ),
                )
            });
        let row =
            theme::settings_control_hover(theme::settings_choice(false, theme, scale), selected)
                .pl_0()
                .pr(theme.px(if can_delete { 4. } else { 0. }, scale))
                .w_full()
                .min_w_0()
                .gap_0()
                .when(selected, |row| {
                    theme::selected_label(row.bg(theme::SETTINGS_CHOICE)).child(
                        theme::selection_rail(scale)
                            .debug_selector(move || format!("character-slot-rail-{number}")),
                    )
                })
                .child(Self::action(
                    pick,
                    CharacterEvent::Select(number),
                    generation,
                    true,
                    cx,
                ));
        if can_delete {
            row.child(self.hold_button(HoldTarget::Delete(number), true, generation, scale, cx))
        } else {
            row
        }
    }

    fn hold_button(
        &self,
        target: HoldTarget,
        enabled: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let (label, id): (_, gpui::ElementId) = match target {
            HoldTarget::Delete(number) => {
                (action::DELETE, ("delete", usize::from(number - 1)).into())
            }
            HoldTarget::Reset => (action::RESET, "reset-progress".into()),
        };
        let bounds = self.bounds.clone();
        let button =
            theme::settings_choice(false, theme, scale)
                .when(matches!(target, HoldTarget::Delete(_)), |button| {
                    button
                        .px_0()
                        .w(theme.px(DELETE_COLUMN_WIDTH, scale))
                        .min_w(theme.px(DELETE_COLUMN_WIDTH, scale))
                        .justify_center()
                })
                .overflow_hidden()
                .font_weight(FontWeight::NORMAL)
                .whitespace_nowrap()
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::FILL_STRONG))
                        .children(self.hold.fill(target, cx.background_executor().now()).map(
                            |fill| {
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .h_full()
                                    .w(gpui::relative(fill))
                                    .rounded(theme.px(theme::SETTINGS_RADIUS, scale))
                                    .bg(theme::DANGER_BG)
                                    .debug_selector(move || match target {
                                        HoldTarget::Delete(number) => {
                                            format!("character-delete-hold-{number}")
                                        }
                                        HoldTarget::Reset => "character-reset-hold".into(),
                                    })
                            },
                        ))
                })
                .child(
                    div()
                        .relative()
                        .text_color(if enabled {
                            theme::DANGER_TEXT
                        } else {
                            theme::DIM_TEXT
                        })
                        .child(label),
                )
                .id(id)
                .debug_selector(move || match target {
                    HoldTarget::Delete(number) => format!("character-delete-{number}"),
                    HoldTarget::Reset => "character-reset-progress".into(),
                })
                .when(enabled, |button| {
                    button
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                if window.is_window_active()
                                    && this.model.read(cx).session.view_generation() == generation
                                    && let Some(bounds) = this.bounds.cell(target).get()
                                {
                                    this.hold.begin(
                                        target,
                                        generation,
                                        cx.background_executor().now(),
                                        bounds,
                                    );
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseUpEvent, window, cx| {
                                if this.hold.target() != Some(target) {
                                    return;
                                }
                                match this.hold.release(
                                    event.position,
                                    window.is_window_active(),
                                    this.model.read(cx).session.view_generation(),
                                    cx.background_executor().now(),
                                ) {
                                    HoldRelease::Confirmed(held) => cx.emit(match held {
                                        HoldTarget::Delete(slot) => CharacterEvent::Delete(slot),
                                        HoldTarget::Reset => {
                                            this.draft = None;
                                            CharacterEvent::ResetProgress
                                        }
                                    }),
                                    HoldRelease::TooShort | HoldRelease::Canceled => {}
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if this.hold.target() == Some(target) {
                                    this.cancel_hold();
                                    cx.notify();
                                }
                            }),
                        )
                });
        div()
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                bounds.cell(target).set(children.first().copied())
            })
            .child(button)
    }
}
pub(crate) fn is_action_click(click: &ClickEvent) -> bool {
    matches!(click, ClickEvent::Keyboard(_)) || is_left_click(click)
}
fn checkbox(label: impl gpui::IntoElement, checked: bool, theme: &Theme, scale: f32) -> Div {
    theme::settings_toggle(checked, theme, scale)
        .gap(theme.px(8., scale))
        .child(label)
}
fn button_kind(enabled: bool) -> ButtonKind {
    if enabled {
        ButtonKind::Normal
    } else {
        ButtonKind::Disabled
    }
}

const DELETE_COLUMN_WIDTH: f32 = 44.;

fn slot_status(row: &SlotSummary) -> Vec<String> {
    let mut status = Vec::new();
    if !row.writable {
        status.push("읽기 전용".into());
    }
    if let Some(act) = row.guide_max_act {
        status.push(format!("{act}막"));
    }
    status
}

/// `1. 이름` — the number reads as a list index, with the name after it.
fn guide_row_label(number: u8, label: &str) -> String {
    format!("{number}. {}", label.replace(['\r', '\n'], " "))
}

fn condition_toggle(label: &'static str, checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .flex_1()
        .min_w_0()
        .gap(theme.px(theme::SETTINGS_GAP, scale))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(theme::settings_toggle(checked, theme, scale))
}

fn column() -> Div {
    div().flex().flex_col().min_w_0().flex_1()
}
fn row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(theme.px(theme::SETTINGS_GAP, scale))
}

fn ruled_row(theme: &Theme, scale: f32) -> Div {
    row(theme, scale)
        .min_h(theme.px(28., scale))
        .border_b(theme::px(1., scale))
        .border_color(theme::LINE)
}

impl CharacterSettings {
    fn character_section(
        &self,
        session: &Session,
        writable: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let poe1 = session.game() == Game::Poe1;
        let active = session.active_slot();
        let can_copy_pob = session.selected_raw_pob().is_some();
        let state = session.active_state();
        let draft = self.draft.unwrap_or(state.conditions);
        let stage = |id: &'static str, item: Div, conditions| {
            item.when(writable, |item| theme::settings_control_hover(item, false))
                .debug_selector(move || format!("character-condition-{id}"))
                .id(id)
                .when(writable, |item| {
                    item.on_click(cx.listener(move |view, click, _, cx| {
                        if is_action_click(click)
                            && view.model.read(cx).session.view_generation() == generation
                        {
                            view.draft = Some(conditions);
                            cx.notify();
                        }
                    }))
                })
        };
        let button = |label: &'static str, event, enabled| {
            Self::action(
                theme::settings_control(label, button_kind(enabled), theme, scale),
                event,
                generation,
                enabled,
                cx,
            )
        };
        let summaries = session.slot_summaries();
        let can_add = summaries.iter().any(|summary| !summary.occupied);
        let active_summary = &summaries[usize::from(active - 1)];
        let active_label = guide_row_label(active_summary.number, &active_summary.label);
        let status = slot_status(active_summary).join(" | ");
        let actions_writable = writable && self.rename.is_none();
        let mut card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .px(theme.px(10., scale))
            .py(theme.px(8., scale))
            .rounded(theme.px(theme::RADIUS, scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::LINE)
            .bg(theme::SETTINGS_CONTROL)
            .debug_selector(|| "character-active-guide".into())
            .child(match &self.rename {
                Some(input) => row(theme, scale)
                    .flex_nowrap()
                    .debug_selector(|| "character-rename".into())
                    .child(div().flex().flex_1().min_w_0().child(input.clone()))
                    .child(
                        theme::settings_control(action::SAVE, ButtonKind::Primary, theme, scale)
                            .id("rename-save")
                            .debug_selector(|| "character-rename-save".into())
                            .on_click(cx.listener(|this, click, _, cx| {
                                if is_action_click(click) {
                                    this.commit_rename(cx);
                                }
                            })),
                    )
                    .child(
                        theme::settings_control(action::CANCEL, ButtonKind::Quiet, theme, scale)
                            .id("rename-cancel")
                            .debug_selector(|| "character-rename-cancel".into())
                            .on_click(cx.listener(|this, click, _, cx| {
                                if is_action_click(click) {
                                    this.cancel_rename(cx);
                                }
                            })),
                    ),
                None => row(theme, scale)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .min_w(theme.px(120., scale))
                            .gap(theme.px(6., scale))
                            .child(theme::selected_label(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .debug_selector({
                                        let label = active_label.clone();
                                        move || format!("character-active-guide-name:{label}")
                                    })
                                    .child(active_label),
                            ))
                            .when(!status.is_empty(), |group| {
                                group.child(
                                    div()
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .text_size(theme.px(theme::TEXT_SM, scale))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(theme::BODY_TEXT)
                                        .debug_selector(|| {
                                            format!("character-active-guide-status:{status}")
                                        })
                                        .child(status),
                                )
                            }),
                    )
                    .child(
                        theme::settings_control("이름 변경", button_kind(writable), theme, scale)
                            .id("rename-guide")
                            .debug_selector(|| "character-rename-start".into())
                            .when(writable, |item| {
                                item.on_click(cx.listener(move |view, click, window, cx| {
                                    if is_action_click(click)
                                        && view.model.read(cx).session.view_generation()
                                            == generation
                                    {
                                        view.start_rename(window, cx);
                                    }
                                }))
                            }),
                    ),
            })
            .child(if state.character_name.is_empty() {
                row(theme, scale)
                    .text_color(theme::MUTED_TEXT)
                    .child("다음 레벨업 시 해당 캐릭터를 추적합니다")
            } else {
                let tracked = state.character_name.clone();
                row(theme, scale)
                    .child(
                        div()
                            .flex_1()
                            .min_w(theme.px(120., scale))
                            .truncate()
                            .child(format!("추적 중: {tracked}")),
                    )
                    .child(
                        theme::settings_control(
                            "다음 레벨업으로 변경",
                            button_kind(writable),
                            theme,
                            scale,
                        )
                        .id("rebind-character")
                        .debug_selector(|| "character-rebind".into())
                        .when(writable, |item| {
                            item.on_click(cx.listener(move |view, click, _, cx| {
                                if is_action_click(click) {
                                    view.model.update(cx, |model, cx| {
                                        if model.session.view_generation() == generation
                                            && model.session.active_state().character_name
                                                == tracked
                                        {
                                            model.session.unbind_character();
                                            cx.notify();
                                        }
                                    });
                                }
                            }))
                        }),
                    )
            })
            .when(poe1, |card| {
                let line = row(theme, scale).justify_between();
                let muted = div().text_color(theme::MUTED_TEXT);
                if session.active_pob().is_none() {
                    return card.child(
                        line.child(feature::GEM_PLAN).child(
                            muted
                                .debug_selector(|| "character-gems-empty-pob".into())
                                .child("PoB를 가져오면 표시됩니다"),
                        ),
                    );
                }
                let Some((acquired, total)) = gem_plan_counts(session) else {
                    return card.child(
                        line.child(feature::GEM_PLAN).child(
                            muted
                                .debug_selector(|| "character-gems-empty".into())
                                .child("획득할 젬 없음"),
                        ),
                    );
                };
                card.child(
                    line.child(
                        row(theme, scale).child(feature::GEM_PLAN).child(
                            muted
                                .debug_selector(move || {
                                    format!("character-gems-summary:{acquired}/{total}")
                                })
                                .child(format!("{acquired}/{total}")),
                        ),
                    )
                    .child(
                        theme::settings_control("열기", ButtonKind::Normal, theme, scale)
                            .id("open-gems")
                            .debug_selector(|| "character-open-gems".into())
                            .on_click(cx.listener(|this, click, _, cx| {
                                if is_action_click(click) {
                                    this.cancel_hold();
                                    cx.emit(CharacterModal::Gems);
                                }
                            })),
                    ),
                )
            })
            .when(!poe1, |card| {
                use exile_core::permanent_bonuses::{BONUSES, max_selectable_count};
                let checked = BONUSES
                    .iter()
                    .filter(|b| state.permanent_bonuses.contains(b.id))
                    .count();
                let total = max_selectable_count();
                card.child(
                    row(theme, scale)
                        .justify_between()
                        .child(
                            row(theme, scale).child(feature::CAMPAIGN_BONUSES).child(
                                div()
                                    .text_color(theme::MUTED_TEXT)
                                    .debug_selector(move || {
                                        format!("character-bonuses-summary:{checked}/{total}")
                                    })
                                    .child(format!("{checked}/{total}")),
                            ),
                        )
                        .child(
                            theme::settings_control("열기", ButtonKind::Normal, theme, scale)
                                .id("open-permanent-bonuses")
                                .debug_selector(|| "character-open-bonuses".into())
                                .on_click(cx.listener(|this, click, _, cx| {
                                    if is_action_click(click) {
                                        this.cancel_hold();
                                        cx.emit(CharacterModal::PermanentBonuses);
                                    }
                                })),
                        ),
                )
            })
            .child(theme::divider(scale))
            .child(
                row(theme, scale)
                    .debug_selector(|| "character-guide-actions".into())
                    .child(
                        button(
                            "PoB 가져오기",
                            CharacterEvent::Import(ImportTarget::Current),
                            actions_writable,
                        )
                        .debug_selector(|| "character-import-pob".into()),
                    )
                    .child(
                        button(
                            "PoB 코드 복사",
                            CharacterEvent::CopyPob { generation },
                            can_copy_pob,
                        )
                        .debug_selector(|| "character-copy-pob".into()),
                    )
                    .child(
                        self.hold_button(
                            HoldTarget::Reset,
                            actions_writable,
                            generation,
                            scale,
                            cx,
                        )
                        .ml_auto(),
                    ),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|e| theme::settings_notice(false, theme, scale).child(e.clone())),
            )
            .children(session.pob_copy_notice().map(|notice| {
                div()
                    .text_color(if notice.level == NoticeLevel::Error {
                        theme::SETTINGS_ERROR
                    } else {
                        theme::POSITIVE_TEXT
                    })
                    .child(notice.text.clone())
            }))
            .child(theme::divider(scale))
            .child(
                div()
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::BODY_TEXT)
                    .debug_selector(|| "character-conditions-section".into())
                    .child("가이드 조건"),
            )
            .when(poe1, |left| {
                left.child(
                    ruled_row(theme, scale)
                        .justify_between()
                        .child(div().flex_shrink_0().child("도적"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.px(theme::SETTINGS_GAP, scale))
                                .children(
                                    [
                                        (Bandit::None, "모두 처치"),
                                        (Bandit::Alira, "알리라"),
                                        (Bandit::Kraityn, "크레이틴"),
                                        (Bandit::Oak, "오크"),
                                    ]
                                    .into_iter()
                                    .map(|(bandit, label)| {
                                        let selected = bandit == draft.bandit;
                                        stage(
                                            label,
                                            theme::settings_gem_choice(
                                                label.to_owned(),
                                                selected,
                                                // `stage` adds the hover and the pointer.
                                                false,
                                                theme,
                                                scale,
                                            ),
                                            Conditions { bandit, ..draft },
                                        )
                                    }),
                                ),
                        ),
                )
            })
            .child(ruled_row(theme, scale).child(stage(
                "league-start",
                condition_toggle("리그 시작", draft.league_start, theme, scale),
                Conditions {
                    league_start: !draft.league_start,
                    ..draft
                },
            )))
            .when(session.guide_uses_optionals(), |section| {
                section.child(ruled_row(theme, scale).child(stage(
                    "optionals",
                    condition_toggle("선택사항", draft.optionals, theme, scale),
                    Conditions {
                        optionals: !draft.optionals,
                        ..draft
                    },
                )))
            })
            .when(poe1, |section| {
                section.child(ruled_row(theme, scale).child(stage(
                    "library",
                    condition_toggle("도서관", draft.library, theme, scale),
                    Conditions {
                        library: !draft.library,
                        ..draft
                    },
                )))
            });
        if self.draft.is_some() && draft != state.conditions {
            card = card
                .when(draft.requires_progress_reset(state.conditions), |left| {
                    left.child("적용하면 진행이 초기화됩니다")
                })
                .child(
                    ruled_row(theme, scale)
                        .child(Self::action(
                            theme::settings_control(
                                action::APPLY,
                                ButtonKind::Primary,
                                theme,
                                scale,
                            ),
                            CharacterEvent::ConfirmConditions(draft),
                            generation,
                            writable,
                            cx,
                        ))
                        .child(
                            theme::settings_control(
                                action::CANCEL,
                                ButtonKind::Quiet,
                                theme,
                                scale,
                            )
                            .id("cancel-conditions")
                            .debug_selector(|| "character-conditions-cancel".into())
                            .on_click(cx.listener(
                                |this, click, _, cx| {
                                    if is_action_click(click) {
                                        this.draft = None;
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                );
        }
        let mut character = column()
            .flex_shrink_0()
            .child(
                theme::section_rule("저장된 가이드", theme, scale).child(
                    button("가이드 추가", CharacterEvent::Add, can_add)
                        .debug_selector(|| "character-add-guide".into()),
                ),
            )
            .children(
                summaries
                    .into_iter()
                    .filter(|summary| summary.occupied)
                    .map(|summary| self.slot_row(summary, active, generation, scale, cx)),
            )
            .child(theme::section_rule("활성 가이드", theme, scale))
            .child(card);
        if let Some(pob) = session.active_pob() {
            character = character.child(
                theme::section_rule("빌드 선택", theme, scale)
                    .debug_selector(|| "character-build-section".into()),
            );
            let selection_header = |title, group, enabled, event: fn(bool) -> CharacterEvent| {
                row(theme, scale)
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_size(theme.px(theme::TEXT_MD, scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::BODY_TEXT)
                            .flex_1()
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(theme.px(theme::SETTINGS_GAP, scale))
                            .children([("모두", true), ("해제", false)].map(
                                |(label, selected)| {
                                    Self::action(
                                        theme::settings_control(
                                            label,
                                            button_kind(enabled),
                                            theme,
                                            scale,
                                        ),
                                        event(selected),
                                        generation,
                                        enabled,
                                        cx,
                                    )
                                    .debug_selector(
                                        move || format!("character-{group}-all-{selected}"),
                                    )
                                },
                            )),
                    )
            };
            // Shows the level a title switches at, so users see which titles the level alert reads.
            let label = |title: &str, fallback: String, selector: String| {
                let shown = if title.trim().is_empty() {
                    fallback
                } else {
                    title.to_owned()
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(div().min_w_0().truncate().child(shown))
                    .when_some(title_level(title), |label, level| {
                        label.child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme.px(theme::TEXT_SM, scale))
                                .text_color(theme::DIM_TEXT)
                                .debug_selector(move || selector)
                                .child(format!("Lv.{level}")),
                        )
                    })
            };
            let sets_enabled = writable && state.skill_set_selection.len() == pob.skill_sets.len();
            let sets = column()
                .child(selection_header(
                    "스킬 세트",
                    "sets",
                    sets_enabled,
                    CharacterEvent::SkillSetsAll,
                ))
                .children(pob.skill_sets.iter().enumerate().map(|(i, set)| {
                    let checked = state.skill_set_selection.get(i).copied().unwrap_or(false);
                    let item = checkbox(
                        label(
                            &set.title,
                            format!("스킬 세트 {}", i + 1),
                            format!("character-set-level-{i}"),
                        ),
                        checked,
                        theme,
                        scale,
                    )
                    .when(sets_enabled, |item| {
                        theme::settings_control_hover(item, false)
                    });
                    Self::action(
                        item,
                        CharacterEvent::SkillSet(i, !checked),
                        generation,
                        sets_enabled,
                        cx,
                    )
                    .debug_selector(move || format!("character-set-{i}"))
                }));
            character = character.child(
                div()
                    .flex()
                    .items_start()
                    .gap(theme.px(12., scale))
                    .child(sets)
                    .when(poe1, |row| {
                        let selected = &state.tree_selection;
                        let trees_enabled = writable && selected.len() == pob.specs.len();
                        let trees = column()
                            .child(selection_header(
                                "트리",
                                "trees",
                                trees_enabled,
                                CharacterEvent::TreesAll,
                            ))
                            .children(pob.specs.iter().enumerate().map(|(i, tree)| {
                                let checked = selected.get(i).copied().unwrap_or(false);
                                let item = checkbox(
                                    label(
                                        &tree.title,
                                        format!("트리 {}", i + 1),
                                        format!("character-tree-level-{i}"),
                                    ),
                                    checked,
                                    theme,
                                    scale,
                                )
                                .when(trees_enabled, |item| {
                                    theme::settings_control_hover(item, false)
                                });
                                Self::action(
                                    item,
                                    CharacterEvent::Tree(i, !checked),
                                    generation,
                                    trees_enabled,
                                    cx,
                                )
                                .debug_selector(move || format!("character-tree-{i}"))
                            }));
                        row.child(trees)
                    }),
            );
        }
        character
    }
}

impl Render for CharacterSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let poe1 = session.game() == Game::Poe1;
        let generation = session.view_generation();
        let active = session.active_slot();
        let rows = session.slot_summaries();
        let writable = rows[usize::from(active - 1)].writable;
        // Win32 captures the mouse on button down. Listen in the capture phase,
        // including moves outside our element/window, rather than using hover.
        let view = cx.weak_entity();
        if self.hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let content = column()
            .flex_shrink_0()
            .child(self.character_section(session, writable, generation, scale, cx))
            .when(
                poe1 && self.mode != CharacterViewMode::Character,
                |content| content.child(self.gem_section(session, writable, generation, scale, cx)),
            )
            .pb(theme.px(10., scale));
        let root = div().relative();
        let root = if self.mode == CharacterViewMode::All {
            root.size_full()
                .child(
                    div()
                        .size_full()
                        .id("character-controls")
                        .overflow_y_scroll()
                        .track_scroll(&self.standalone_scroll)
                        .pr(theme::px(TRACK_WIDTH, scale))
                        .child(content),
                )
                .child(vertical_scrollbar(
                    &self.standalone_scroll,
                    "character-controls",
                    scale,
                ))
        } else {
            root.child(content)
        };
        root.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let up_view = view.clone();
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Capture && e.button != MouseButton::Left {
                            let _ = up_view.update(cx, |this, cx| {
                                if this.hold.clear() {
                                    cx.notify();
                                }
                            });
                        }
                    });
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Capture {
                            let _ = view.update(cx, |this, cx| {
                                if this.hold.target().is_some() {
                                    if e.pressed_button == Some(MouseButton::Left) {
                                        this.hold.track(
                                            e.position,
                                            window.is_window_active(),
                                            this.model.read(cx).session.view_generation(),
                                        );
                                    } else {
                                        this.cancel_hold();
                                    }
                                    if this.hold.target().is_none() {
                                        cx.notify();
                                    }
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_rows_put_a_period_after_the_number() {
        assert_eq!(guide_row_label(1, "이름"), "1. 이름");
        assert_eq!(guide_row_label(9, "두\r\n줄"), "9. 두  줄");
    }
}
