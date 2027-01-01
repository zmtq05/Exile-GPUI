use std::{cell::Cell, rc::Rc};

use super::{
    SessionModel,
    settings_window::{SettingsStore, setting_label},
    text_input::{TextInput, TextInputEvent},
    theme::{self, Theme},
    widgets::{self, ButtonKind, Disable, single_line},
};
use crate::ui::widgets::Pressable as _;
use crate::{
    copy::{action, display, feature, status},
    session::{Session, SlotSummary, UiNotice},
    slots::ImportTarget,
};
use exile_core::{
    game::Game,
    guide::{Bandit, Conditions},
    ids::GemId,
    state::GemChoice,
};
use gpui::{
    Bounds, Context, Div, Entity, EventEmitter, FontWeight, MouseButton, MouseDownEvent, Pixels,
    Point, Subscription, Window, div, prelude::*,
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

#[derive(Clone, Debug)]
pub enum CharacterEvent {
    PermanentBonus(&'static str, bool),
    Select(u8),
    Add,
    Duplicate(u8),
    MoveSlot { slot: u8, to: usize },
    Rename { slot: u8, name: String },
    Delete(u8),
    ResetProgress(u8),
    Import(ImportTarget),
    CopyPob { slot: u8, generation: u64 },
    ConfirmConditions(Conditions),
    SkillSet(usize, bool),
    SkillSetsAll(bool),
    Tree(usize, bool),
    TreesAll(bool),
    Choice(GemId, Option<GemChoice>),
    Acquired(GemId, bool),
}

/// 슬롯 행을 우클릭했다. 메뉴는 설정 창이 연다.
#[derive(Clone, Copy, Debug)]
pub struct CharacterMenuRequest {
    pub slot: u8,
    pub generation: u64,
    pub position: Point<Pixels>,
}

pub struct CharacterSettings {
    model: Entity<SessionModel>,
    settings: Entity<SettingsStore>,
    pub(super) slot_switch_anchor: Option<gpui::ScrollAnchor>,
    tracked: Entity<TextInput>,
    /// 거절된 이름과 그 까닭. 입력칸의 글이 달라지면 보이지 않는다.
    tracked_error: Option<(String, UiNotice)>,
    tracked_blur: Option<Subscription>,
    /// 이름 목록이 바로 아래에 뜨도록, 그릴 때마다 적는 입력칸의 자리.
    tracked_bounds: Rc<Cell<Bounds<Pixels>>>,
    tracked_focused: bool,
    rename: Option<SlotRename>,
    unacquired_only: bool,
    draft: Option<Conditions>,
    error: Option<String>,
    _subscriptions: [Subscription; 3],
}

struct SlotRename {
    slot: u8,
    epoch: u64,
    /// 마지막으로 보낸 이름. 입력칸의 글이 이것과 다르면 바로 보낸다.
    name: String,
    input: Entity<TextInput>,
    _edit: Subscription,
    _submit: Subscription,
}

impl SlotRename {
    fn is_current(&self, session: &Session) -> bool {
        session.slot_epoch(self.slot) == Some(self.epoch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterModal {
    PermanentBonuses,
    Gems,
}

impl EventEmitter<CharacterModal> for CharacterSettings {}
impl EventEmitter<CharacterEvent> for CharacterSettings {}
impl EventEmitter<CharacterMenuRequest> for CharacterSettings {}

/// 추적 캐릭터 입력칸의 화살표를 눌렀다. 목록은 설정 창이 연다.
#[derive(Clone, Copy, Debug)]
pub struct SeenCharactersRequest {
    pub slot: u8,
    pub generation: u64,
    pub position: Point<Pixels>,
}

impl EventEmitter<SeenCharactersRequest> for CharacterSettings {}

impl CharacterSettings {
    pub(crate) fn emit_action(
        &mut self,
        event: CharacterEvent,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let session = &self.model.read(cx).session;
        if session.view_generation() == generation {
            if let CharacterEvent::ResetProgress(slot) = event
                && slot == session.active_slot()
            {
                self.draft = None;
            }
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
    pub fn new(
        model: Entity<SessionModel>,
        settings: Entity<SettingsStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let registered = |session: &Session| {
            let slot = session.active_slot();
            let name = session.active_state().character_name.clone();
            (slot, session.slot_epoch(slot), name)
        };
        let mut shown = registered(&model.read(cx).session);
        let tracked = cx.new(|cx| TextInput::new(shown.2.clone(), cx).frameless());
        let draft_source = |session: &Session| {
            let slot = session.active_slot();
            let epoch = session.slot_epoch(slot);
            (slot, epoch, session.active_state().conditions)
        };
        let mut previous = draft_source(&model.read(cx).session);
        let observer = cx.observe(&model, move |this, model, cx| {
            let session = &model.read(cx).session;
            let current = draft_source(session);
            if previous.0 != current.0 {
                this.reset_view_drafts();
            } else if previous != current {
                this.draft = None;
            }
            previous = current;
            let current = registered(session);
            let input = this.tracked.read(cx);
            let refresh = shown.0 != current.0
                || shown.1 != current.1
                || (shown.2 != current.2
                    && !input.is_composing()
                    && input.text() == super::text_input::single_line(&shown.2).as_ref());
            shown = current;
            if refresh {
                this.discard_tracked(cx);
            } else if let Some((name, notice)) = &mut this.tracked_error
                && notice.key == "tracked-character"
            {
                match session.tracking_conflict(shown.0, name) {
                    Some(conflict) => *notice = conflict,
                    None => this.tracked_error = None,
                }
            }
            let session = &model.read(cx).session;
            if this
                .rename
                .as_ref()
                .is_some_and(|rename| !rename.is_current(session))
            {
                this.rename = None;
            }
            cx.notify();
        });
        let submit = cx.subscribe(&tracked, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.submit_tracked(cx),
        });
        let typed = cx.observe(&tracked, |_, _, cx| cx.notify());
        Self {
            model,
            settings,
            slot_switch_anchor: None,
            tracked,
            tracked_error: None,
            tracked_blur: None,
            tracked_bounds: Rc::default(),
            tracked_focused: false,
            rename: None,
            unacquired_only: false,
            draft: None,
            error: None,
            _subscriptions: [observer, submit, typed],
        }
    }
    pub(crate) fn reset_view_drafts(&mut self) {
        self.draft = None;
        self.rename = None;
    }

    pub(super) fn tracked_input(&self) -> &Entity<TextInput> {
        &self.tracked
    }

    pub(super) fn has_tracked_draft(&self, cx: &gpui::App) -> bool {
        let input = self.tracked.read(cx);
        let name = &self.model.read(cx).session.active_state().character_name;
        input.is_composing() || input.text() != super::text_input::single_line(name).as_ref()
    }

    pub(super) fn discard_tracked(&mut self, cx: &mut Context<Self>) {
        let session = &self.model.read(cx).session;
        let name = session.active_state().character_name.clone();
        self.tracked
            .update(cx, |input, cx| input.set_text(name, cx));
        self.tracked_error = None;
    }

    pub(super) fn submit_tracked(&mut self, cx: &mut Context<Self>) {
        let input = self.tracked.read(cx);
        if input.is_composing() {
            return;
        }
        let slot = self.model.read(cx).session.active_slot();
        let name = input.text().to_owned();
        self.track(slot, &name, cx);
    }

    pub(super) fn track(&mut self, slot: u8, name: &str, cx: &mut Context<Self>) {
        let tracked = self.model.update(cx, |model, cx| {
            cx.notify();
            model.session.track_character(slot, name)
        });
        // 등록된 이름이 그대로면 관찰자가 입력칸을 고치지 않는다. 거절된 이름은 오류와 함께 보인다.
        let name = name.trim();
        if self.tracked.read(cx).text() != name {
            self.tracked
                .update(cx, |input, cx| input.set_text(name, cx));
        }
        self.tracked_error = tracked.err().map(|notice| (name.to_owned(), notice));
        cx.notify();
    }

    fn slot_switch_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let on = self.settings.read(cx).live().guide.slot_switch;
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .id("slot-switch-row")
                .anchor_scroll(self.slot_switch_anchor.clone())
                .child(setting_label(
                    display::SLOT_SWITCH,
                    Some("추적 캐릭터가 레벨업하거나 사망하면 그 캐릭터의 슬롯으로 전환합니다. PoE2에서는 영구 보상을 받을 때도 전환합니다."),
                    theme,
                    scale,
                ))
                .child(
                    widgets::switch_stop(
                        widgets::settings_control_hover(
                            widgets::settings_toggle(on, theme, scale),
                            false,
                            theme,
                        )
                        .debug_selector(|| "character-slot-switch".into())
                        .pressable(
                            "slot-switch",
                            true,
                            cx.listener(|this, _, _, cx| {
                                this.settings.update(cx, |store, cx| {
                                    let mut live = store.live().clone();
                                    live.guide.slot_switch = !live.guide.slot_switch;
                                    store.apply_live(live, cx);
                                });
                            }),
                        ),
                        display::SLOT_SWITCH,
                        on,
                        true,
                        scale,
                        cx,
                    ),
                ),
        )
    }

    fn tracked_character_row(
        &self,
        slot: u8,
        writable: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl gpui::IntoElement + use<> {
        let theme = cx.global::<Theme>();
        let typed = self.tracked.read(cx).text();
        let error = self
            .tracked_error
            .as_ref()
            .filter(|(refused, _)| refused == typed);
        let bounds = self.tracked_bounds.clone();
        let drawn = bounds.clone();
        let below = theme.px(2., scale);
        let listed = !self.model.read(cx).session.seen_characters().is_empty();
        widgets::settings_single_row(theme, scale)
            .child(div().flex_shrink_0().child("추적 캐릭터"))
            .when_some(error, |row, (_, error)| {
                row.child(
                    widgets::settings_field_message(
                        "tracked-character-error",
                        error.level,
                        error.text.clone(),
                        theme,
                        scale,
                    )
                    .debug_selector(|| "character-tracked-error".into()),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(
                        gpui::canvas(move |at, _, _| drawn.set(at), |_, (), _, _| ())
                            .absolute()
                            .size_full(),
                    )
                    .child(widgets::invalid_frame(
                        div().child(
                            widgets::settings_field(theme, scale)
                                .flex_row()
                                .items_center()
                                .justify_start()
                                .flex_shrink_0()
                                .p_0()
                                .w(theme.px(theme::SETTINGS_FIELD_WIDTH, scale))
                                .overflow_hidden()
                                .when(self.tracked_focused, |field| {
                                    field.border_color(theme.colors.focus_border)
                                })
                                .debug_selector(|| "character-tracked".into())
                                .child(widgets::input_with_placeholder(
                                    self.tracked.clone(),
                                    typed.is_empty().then_some("다음 레벨업 캐릭터"),
                                    theme,
                                    scale,
                                ))
                                .child(
                                    widgets::list_arrow(listed, theme, scale)
                                        .debug_selector(|| "character-tracked-list".into())
                                        .pressable(
                                            "tracked-list",
                                            listed,
                                            cx.listener(move |_, _, _, cx| {
                                                cx.emit(SeenCharactersRequest {
                                                    slot,
                                                    generation,
                                                    position: bounds.get().bottom_left()
                                                        + gpui::point(gpui::px(0.), below),
                                                });
                                            }),
                                        )
                                        .disabled(!listed),
                                ),
                        ),
                        error.is_some(),
                        theme,
                        scale,
                    )),
            )
            .disabled(!writable)
    }

    pub(super) fn rename_input(&self) -> Option<&Entity<TextInput>> {
        self.rename.as_ref().map(|rename| &rename.input)
    }

    pub(crate) fn is_renaming_guide(&self) -> bool {
        self.rename.is_some()
    }

    pub fn start_rename(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        let session = &self.model.read(cx).session;
        let Some(state) = session.slot_state(slot) else {
            return;
        };
        let epoch = session
            .slot_epoch(slot)
            .expect("occupied slot has an epoch");
        let name = if state.guide_name.is_empty() {
            state.character_name.clone()
        } else {
            state.guide_name.clone()
        };
        let input = cx.new(|cx| TextInput::new(name, cx).inline());
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
        let submit = cx.subscribe(&input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.finish_rename(cx),
        });
        let edit = cx.observe(&input, |this, _, cx| this.save_rename(cx));
        self.rename = Some(SlotRename {
            slot,
            epoch,
            name: input.read(cx).text().to_owned(),
            input,
            _edit: edit,
            _submit: submit,
        });
        cx.notify();
    }

    fn save_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = &mut self.rename else {
            return;
        };
        let input = rename.input.read(cx);
        if input.text() == rename.name {
            return;
        }
        rename.name = input.text().to_owned();
        if rename.is_current(&self.model.read(cx).session) {
            cx.emit(CharacterEvent::Rename {
                slot: rename.slot,
                name: rename.name.clone(),
            });
        }
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn pending_conditions(
        &self,
        cx: &gpui::App,
    ) -> Option<(Conditions, bool, u64, bool)> {
        let draft = self.draft?;
        let session = &self.model.read(cx).session;
        let current = session.active_state().conditions;
        if draft == current {
            return None;
        }
        let active = session.active_slot();
        let writable = session.slot_summaries()[usize::from(active - 1)].writable;
        Some((
            draft,
            draft.requires_progress_reset(current),
            session.view_generation(),
            writable,
        ))
    }

    pub(crate) fn cancel_conditions(&mut self, cx: &mut Context<Self>) {
        if self.draft.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn confirm_conditions(
        &mut self,
        draft: Conditions,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.emit_action(CharacterEvent::ConfirmConditions(draft), generation, cx);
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
            CharacterEvent::Duplicate(_)
            | CharacterEvent::MoveSlot { .. }
            | CharacterEvent::Rename { .. }
            | CharacterEvent::Delete(_)
            | CharacterEvent::ResetProgress(_)
            | CharacterEvent::CopyPob { .. } => {
                unreachable!("슬롯 작업은 메뉴가 보냄")
            }
            CharacterEvent::Import(_) => "import-pob".into(),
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
        item.pressable(
            id,
            enabled,
            cx.listener(move |view, _, _, cx| {
                view.emit_action(event.clone(), generation, cx);
            }),
        )
    }

    fn request_menu(
        &mut self,
        slot: u8,
        generation: u64,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.rename.is_none() {
            cx.emit(CharacterMenuRequest {
                slot,
                generation,
                position,
            });
        }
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
        let rank = self.model.read(cx).session.slot_rank(number);
        let selected = number == active;
        let base = widgets::settings_choice(selected, theme, scale)
            .w_full()
            .min_w_0();
        let rename = self.rename.as_ref().filter(|rename| rename.slot == number);
        if let Some(rename) = rename {
            return self.rename_row(base, rename, rank, scale, cx);
        }
        let character = row
            .character
            .as_deref()
            .map_or(status::NO_CHARACTER.into(), single_line);
        // 캐릭터 이름이 길면 이름만 줄고 뒤의 막은 남는다.
        let status: String = slot_status(&row)
            .iter()
            .map(|status| format!(" | {status}"))
            .collect();
        let label = guide_row_label(rank, &row.label);
        let pick = div()
            .flex()
            .items_center()
            .self_stretch()
            .min_h(theme.px(28., scale))
            .rounded(theme.radius(theme::Radius::Control, scale))
            .pl(theme.px(8., scale) - theme::border_width(scale))
            .pr(theme.px(10., scale) - theme::border_width(scale))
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
            .child(
                div()
                    .flex()
                    .justify_end()
                    .min_w_0()
                    .max_w(gpui::relative(0.5))
                    .whitespace_nowrap()
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(if selected {
                        theme.colors.text
                    } else {
                        theme.colors.muted_text
                    })
                    .debug_selector({
                        let shown = format!("{character}{status}");
                        move || format!("character-slot-status-{number}:{shown}")
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .debug_selector(move || format!("character-slot-character-{number}"))
                            .child(character),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(move || format!("character-slot-act-{number}"))
                            .child(status),
                    ),
            );
        widgets::settings_control_hover(base, selected, theme)
            .pl_0()
            .pr_0()
            .gap_0()
            .when(selected, |row| {
                row.debug_selector(move || format!("character-slot-selected-{number}"))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.request_menu(number, generation, event.position, cx);
                }),
            )
            .child(widgets::framed_tab_stop(
                Self::action(pick, CharacterEvent::Select(number), generation, true, cx),
                true,
                scale,
                cx,
            ))
    }

    /// 이름을 고치는 줄. 그 슬롯의 줄 자리에 같은 높이로 들어가 다른 줄을 밀지 않는다.
    fn rename_row(
        &self,
        base: Div,
        rename: &SlotRename,
        rank: u8,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        base.debug_selector(|| "character-rename".into())
            .child(format!("{rank}. "))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "character-rename-input".into())
                    .child(rename.input.clone()),
            )
            .child(
                widgets::settings_control(action::DONE, ButtonKind::Quiet, theme, scale)
                    .debug_selector(|| "character-rename-done".into())
                    .pressable(
                        "rename-done",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.finish_rename(cx);
                        }),
                    ),
            )
    }
}

fn checkbox(label: impl gpui::IntoElement, checked: bool, theme: &Theme, scale: f32) -> Div {
    widgets::settings_toggle(checked, theme, scale)
        .gap(theme.px(8., scale))
        .child(label)
}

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

pub(crate) fn guide_row_label(number: u8, label: &str) -> String {
    format!("{number}. {}", single_line(label))
}

fn condition_toggle(
    label: &'static str,
    checked: bool,
    writable: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let toggle = div()
        .flex()
        .items_center()
        .justify_between()
        .flex_1()
        .min_w_0()
        .gap(theme.px(theme::SETTINGS_GAP, scale))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(widgets::settings_toggle(checked, theme, scale));
    if writable {
        widgets::settings_control_hover(toggle, false, theme)
    } else {
        toggle
    }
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

fn control_row(theme: &Theme, scale: f32) -> Div {
    row(theme, scale).min_h(theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale))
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
        let state = session.active_state();
        let draft = self.draft.unwrap_or(state.conditions);
        let stage = |id: &'static str, item: Div, conditions| {
            item.debug_selector(move || format!("character-condition-{id}"))
                .pressable(
                    id,
                    writable,
                    cx.listener(move |view, _, _, cx| {
                        if view.model.read(cx).session.view_generation() == generation {
                            view.draft = Some(conditions);
                            cx.notify();
                        }
                    }),
                )
        };
        let condition = |id, label, checked, conditions| {
            let toggle = condition_toggle(label, checked, writable, theme, scale);
            let toggle = stage(id, toggle, conditions);
            // 초점 테두리가 줄을 높이지 않게 한다.
            widgets::switch_stop(toggle, label, checked, writable, scale, cx)
                .when(writable, |toggle| toggle.my(-theme::border_width(scale)))
        };
        let mut summaries = session.slot_summaries();
        let can_add = summaries.iter().any(|summary| !summary.occupied);
        let active_summary = &summaries[usize::from(active - 1)];
        let active_label = guide_row_label(session.slot_rank(active), &active_summary.label);
        let status = slot_status(active_summary).join(" | ");
        let actions_writable = writable && self.rename.is_none();
        let pob_section = if let Some(pob) = session.active_pob() {
            let title = session.pob_title(pob);
            let gems = poe1.then(|| gem_plan_counts(session));
            let replace = Self::action(
                widgets::settings_control("PoB 교체", ButtonKind::Quiet, theme, scale),
                CharacterEvent::Import(ImportTarget::Current),
                generation,
                actions_writable,
                cx,
            )
            .debug_selector(|| "character-import-pob".into())
            .disabled(!actions_writable);
            let mut info = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme.px(2., scale))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.colors.text)
                        .debug_selector({
                            let title = title.clone();
                            move || format!("character-pob-title:{title}")
                        })
                        .child(title),
                );
            if let Some(counts) = gems {
                info = info.child(match counts {
                    Some((acquired, total)) => div()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .debug_selector(move || {
                            format!("character-gems-summary:{acquired}/{total}")
                        })
                        .child(format!("젬 {acquired}/{total} 획득")),
                    None => div()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .debug_selector(|| "character-gems-empty".into())
                        .child("획득할 젬 없음"),
                });
            }
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .w_full()
                .min_w_0()
                .px(theme.px(12., scale))
                .py(theme.px(10., scale))
                .rounded(theme.radius(theme::Radius::Card, scale))
                .bg(theme.colors.settings_box)
                .debug_selector(|| "character-pob-card".into())
                .child(info)
                .when(gems.flatten().is_some(), |card| {
                    card.child(widgets::tab_stop(
                        widgets::settings_control(
                            feature::GEM_PLAN,
                            ButtonKind::Normal,
                            theme,
                            scale,
                        )
                        .debug_selector(|| "character-open-gems".into())
                        .pressable(
                            "open-gems",
                            true,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(CharacterModal::Gems);
                            }),
                        ),
                        true,
                        cx,
                    ))
                })
                .child(replace)
        } else {
            div().w_full().child(
                widgets::tab_stop(
                    Self::action(
                        widgets::settings_add("PoB 붙여넣기", true, theme, scale),
                        CharacterEvent::Import(ImportTarget::Current),
                        generation,
                        actions_writable,
                        cx,
                    ),
                    actions_writable,
                    cx,
                )
                .debug_selector(|| "character-import-pob".into())
                .disabled(!actions_writable),
            )
        };
        let card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .debug_selector(|| "character-active-guide".into())
            .child(
                row(theme, scale).child(
                    div()
                        .flex()
                        .items_center()
                        .flex_1()
                        .min_w(theme.px(120., scale))
                        .gap(theme.px(6., scale))
                        .child(widgets::selected_label(
                            div()
                                .min_w_0()
                                .truncate()
                                .debug_selector({
                                    let label = active_label.clone();
                                    move || format!("character-active-guide-name:{label}")
                                })
                                .child(active_label),
                            theme,
                        ))
                        .when(!status.is_empty(), |group| {
                            group.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.colors.muted_text)
                                    .debug_selector(|| {
                                        format!("character-active-guide-status:{status}")
                                    })
                                    .child(status),
                            )
                        }),
                ),
            )
            .child(self.tracked_character_row(active, writable, generation, scale, cx))
            .child(pob_section)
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
                            row(theme, scale)
                                .child(setting_label(
                                    feature::CAMPAIGN_BONUSES,
                                    Some("퀘스트나 보스 보상으로 얻는 영구 보너스입니다. 로그로 확인할 수 없는 보상은 직접 체크하세요."),
                                    theme,
                                    scale,
                                ))
                                .child(
                                div()
                                    .text_color(theme.colors.muted_text)
                                    .debug_selector(move || {
                                        format!("character-bonuses-summary:{checked}/{total}")
                                    })
                                    .child(format!("{checked}/{total}")),
                            ),
                        )
                        .child(
                            widgets::tab_stop(
                                widgets::settings_control("열기", ButtonKind::Normal, theme, scale)
                                    .debug_selector(|| "character-open-bonuses".into())
                                    .pressable(
                                        "open-permanent-bonuses",
                                        true,
                                        cx.listener(|_, _, _, cx| {
                                            cx.emit(CharacterModal::PermanentBonuses);
                                        }),
                                    ),
                                true,
                                cx,
                            ),
                        ),
                )
            })
            .child(
                widgets::settings_title("가이드 조건", theme, scale)
                    .mt(theme.px(theme::SETTINGS_GROUP_GAP - theme::SETTINGS_GAP, scale))
                    .debug_selector(|| "character-conditions-section".into()),
            )
            .when(poe1, |left| {
                left.child(
                    control_row(theme, scale)
                        .justify_between()
                        .child(div().flex_shrink_0().child("도적"))
                        .child(
                            widgets::joined_group(widgets::Surface::Settings, theme, scale)
                                .children(
                                    Bandit::ALL.into_iter().map(|bandit| {
                                        let label = match bandit {
                                            Bandit::None => "모두 처치",
                                            Bandit::Alira => "알리라",
                                            Bandit::Kraityn => "크레이틴",
                                            Bandit::Oak => "오크",
                                        };
                                        let selected = bandit == draft.bandit;
                                        widgets::tab_stop(
                                            stage(
                                                label,
                                                widgets::joined_cell(
                                                    label,
                                                    selected,
                                                    writable,
                                                    widgets::Surface::Settings,
                                                    theme,
                                                    scale,
                                                ),
                                                Conditions { bandit, ..draft },
                                            ),
                                            writable,
                                            cx,
                                        )
                                    }),
                                ),
                        )
                        .disabled(!writable),
                )
            })
            .child(
                control_row(theme, scale)
                    .child(condition(
                            "league-start",
                            "리그 시작",
                            draft.league_start,
                            Conditions {
                            league_start: !draft.league_start,
                            ..draft
                        },
                        ))
                    .disabled(!writable),
            )
            .when(session.guide_uses_optionals(), |section| {
                section.child(
                    control_row(theme, scale)
                        .child(condition(
                            "optionals",
                            "선택사항",
                            draft.optionals,
                            Conditions {
                                optionals: !draft.optionals,
                                ..draft
                            },
                        ))
                        .disabled(!writable),
                )
            })
            .when(poe1, |section| {
                section.child(
                    control_row(theme, scale)
                        .child(condition(
                            "library",
                            "도서관",
                            draft.library,
                            Conditions {
                                library: !draft.library,
                                ..draft
                            },
                        ))
                        .disabled(!writable),
                )
            });
        let add = div().pt(theme.px(theme::SETTINGS_GAP, scale)).child(
            widgets::tab_stop(
                Self::action(
                    widgets::settings_add("슬롯 추가", can_add, theme, scale),
                    CharacterEvent::Add,
                    generation,
                    can_add,
                    cx,
                ),
                can_add,
                cx,
            )
            .debug_selector(|| "character-add-guide".into()),
        );
        summaries.retain(|row| row.occupied);
        summaries.sort_by_key(|row| session.slot_rank(row.number));
        let slots = summaries
            .into_iter()
            .map(|summary| self.slot_row(summary, active, generation, scale, cx))
            .chain([add, self.slot_switch_row(scale, cx)]);
        let slots = widgets::settings_section("슬롯 목록", slots, theme, scale)
            .debug_selector(|| "character-slots".into());
        let active = widgets::settings_section("활성 슬롯", [card], theme, scale)
            .debug_selector(|| "character-active-section".into());
        let build = session.active_pob().map(|pob| {
            let selection_header = |title, group, enabled, event: fn(bool) -> CharacterEvent| {
                row(theme, scale)
                    .whitespace_nowrap()
                    .child(
                        widgets::settings_title(title, theme, scale)
                            .text_color(theme.colors.muted_text)
                            .flex_1(),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(theme.px(theme::SETTINGS_GAP, scale))
                            .children([("모두", true), ("해제", false)].map(
                                |(label, selected)| {
                                    Self::action(
                                        widgets::settings_control(
                                            label,
                                            ButtonKind::Normal.enabled(enabled),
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
            let label = |shown: String, start: Option<u32>, selector: String| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(div().min_w_0().truncate().child(shown))
                    .when_some(start, |label, level| {
                        label.child(
                            widgets::level_label(level, theme, scale)
                                .text_color(theme.colors.muted_text)
                                .debug_selector(move || selector),
                        )
                    })
            };
            let selection_row =
                |i: usize,
                 label: Div,
                 selected: &[bool],
                 enabled: bool,
                 event: fn(usize, bool) -> CharacterEvent| {
                    let checked = selected.get(i).copied().unwrap_or(false);
                    let item = checkbox(label, checked, theme, scale).when(enabled, |item| {
                        widgets::settings_control_hover(item, false, theme)
                    });
                    Self::action(item, event(i, !checked), generation, enabled, cx)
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
                    selection_row(
                        i,
                        label(
                            display::skill_set_title(&set.title, i).into_owned(),
                            pob.skill_set_start_level(set),
                            format!("character-set-level-{i}"),
                        ),
                        &state.skill_set_selection,
                        sets_enabled,
                        CharacterEvent::SkillSet,
                    )
                    .debug_selector(move || format!("character-set-{i}"))
                }));
            let choices = div()
                .flex()
                .items_start()
                .gap(theme.px(12., scale))
                .child(sets.disabled(!sets_enabled))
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
                            selection_row(
                                i,
                                label(
                                    if tree.title.trim().is_empty() {
                                        format!("트리 {}", i + 1)
                                    } else {
                                        tree.title.to_string()
                                    },
                                    tree.start_level,
                                    format!("character-tree-level-{i}"),
                                ),
                                selected,
                                trees_enabled,
                                CharacterEvent::Tree,
                            )
                            .debug_selector(move || format!("character-tree-{i}"))
                        }));
                    row.child(trees.disabled(!trees_enabled))
                });
            widgets::settings_section(
                if poe1 {
                    "PoB 스킬 세트 / 트리"
                } else {
                    "PoB 스킬 세트"
                },
                [choices],
                theme,
                scale,
            )
            .debug_selector(|| "character-build-section".into())
        });
        widgets::settings_groups([slots, active].into_iter().chain(build), theme, scale)
    }
}

impl Render for CharacterSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = gpui::Focusable::focus_handle(self.tracked.read(cx), cx);
        self.tracked_focused = focus.is_focused(window);
        if self.tracked_blur.is_none() {
            self.tracked_blur =
                Some(cx.on_blur(&focus, window, |this, _, cx| this.submit_tracked(cx)));
        }
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let active = session.active_slot();
        let rows = session.slot_summaries();
        let writable = rows[usize::from(active - 1)].writable;

        let content = column()
            .flex_shrink_0()
            .child(self.character_section(session, writable, generation, scale, cx))
            .pb(theme.px(10., scale));
        self.slot_switch_anchor = None;
        div().relative().child(content)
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
